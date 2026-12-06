// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cooperative engine's session (`engine-coop`, docs/design/tokio-engine-exit.md, T7): opened
//! from the configuration through the engine's factory of the open plan, as the tokio engine's is
//! through its own, over the host's sockets and clock, and driven by a read task and a keep-alive
//! thread beside it (the driver thread of 2.3). What the engine does not carry for this crate is
//! refused by name ([`not_carried`]), never taken and left undone.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use wz_capi_coop::open_plan::{CoopBuild, CoopChoices, PlanNotOpened, PlannedOpen};
use wz_capi_coop::{CoopDrive, CoopEngine, LeaseBesideRead, LeaseTask, OpenError, OpenKeyIds};

use wz_capi_port::{EntityRow, KeyHolds, SessionApi};
use wz_open_plan::open_plan::{EngineBuild, OpenPlan, SessionReach, StatedEndpoints};
use wz_open_plan::session_defaults::PromotedMessages;
#[cfg(all(feature = "unstable", feature = "shared-memory"))]
use wz_open_plan::session_defaults::ShmPromotion;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::policy_document::Resolved;
use wz_session_core::reply_acceptance::ReplyKeyDialect;
use wz_session_core::session_init_params::TxQueueConf;
use zenoh_config::wrappers::ZenohId;
use zenoh_protocol::core::WhatAmI;
use zenoh_result::ZResult;

use super::{
    open_document, port_glue, query_glue, GetsOwner, Publication, QueryRequest,
    QueryableDeclaration, Subscription,
};
use crate::api::{config::Config, key_expr::PrefixHold, Id};

/// What the host gives the engine: its sockets as the session's links, `tcp/` ones and, where the
/// build carries them (`transport_udp`), `udp/` ones; the clock that times them; and the random
/// source a zid is minted from.
#[cfg(not(windows))]
mod host {
    use wz_capi_coop::ComposedLinks;

    #[cfg(feature = "transport_udp")]
    type Made = wz_runtime_posix::links::PosixLinks;
    #[cfg(not(feature = "transport_udp"))]
    type Made = wz_runtime_posix::links::PosixStreamLinks;
    /// [`Made`], counted as the engine's sessions count the parts of a link.
    #[cfg(feature = "transport_udp")]
    type Counted = wz_runtime_posix::links::PosixLinks<wz_capi_coop::LinkCount>;
    #[cfg(not(feature = "transport_udp"))]
    type Counted = wz_runtime_posix::links::PosixStreamLinks<wz_capi_coop::LinkCount>;
    pub(super) type Links = <Counted as ComposedLinks>::Closed;
    pub(super) type Clock = wz_runtime_posix::PosixClock;

    /// Links bound on every IPv4 interface of the host; a dial to an IPv6 locator binds the
    /// unspecified IPv6 address, so both families are reached.
    pub(super) fn links() -> Links {
        Made::new(
            core::net::Ipv4Addr::UNSPECIFIED,
            wz_runtime_posix::stream::PosixTcpDial,
        )
        .counted_by::<wz_capi_coop::LinkCount>()
        .closed()
        .waited_by_owner()
    }

    pub(super) fn clock() -> Clock {
        wz_runtime_posix::PosixClock
    }

    pub(super) fn entropy() -> wz_runtime_posix::PosixEntropy {
        wz_runtime_posix::PosixEntropy
    }
}

/// [`host`] on Windows: Winsock's sockets, the performance counter and the system's generator.
#[cfg(windows)]
mod host {
    use wz_capi_coop::ComposedLinks;

    #[cfg(feature = "transport_udp")]
    type Made = wz_runtime_posix::windows::links::WindowsLinks;
    #[cfg(not(feature = "transport_udp"))]
    type Made = wz_runtime_posix::windows::links::WindowsStreamLinks;
    #[cfg(feature = "transport_udp")]
    type Counted = wz_runtime_posix::windows::links::WindowsLinks<wz_capi_coop::LinkCount>;
    #[cfg(not(feature = "transport_udp"))]
    type Counted = wz_runtime_posix::windows::links::WindowsStreamLinks<wz_capi_coop::LinkCount>;
    pub(super) type Links = <Counted as ComposedLinks>::Closed;
    pub(super) type Clock = wz_runtime_posix::windows::WindowsClock;

    /// See the POSIX host's.
    pub(super) fn links() -> Links {
        Made::new(
            core::net::Ipv4Addr::UNSPECIFIED,
            wz_runtime_posix::windows::stream::WindowsTcpDial,
        )
        .counted_by::<wz_capi_coop::LinkCount>()
        .closed()
        .waited_by_owner()
    }

    pub(super) fn clock() -> Clock {
        wz_runtime_posix::windows::WindowsClock
    }

    pub(super) fn entropy() -> wz_runtime_posix::windows::WindowsEntropy {
        wz_runtime_posix::windows::WindowsEntropy
    }
}

/// The longest the read task waits for a link to have something to read before it steps the
/// session, in milliseconds: it returns as soon as something is there, so the bound paces only the
/// steps of a session with nothing to read, as the zenoh-c ABI's session over this engine does.
const READ_WAIT_MS: u32 = 100;

/// What a session of this crate applies itself of the keys only a session applies, on this
/// engine: shared memory in a build with it, and, with the provider of the session as well
/// (`unstable`), the copy of a large put, query value and reply
/// (`api::shm::transport::Promoter`), each message the document lists.
/// A document that states one of the others otherwise than its default is refused by the key
/// (`open_document::refuse_unmapped`); a shared-memory key is acted on by nothing in a build
/// without shared memory, as upstream's built so ignores it.
const SESSION_REACH: SessionReach = SessionReach {
    publication_qos: false,
    shared_memory: cfg!(feature = "shared-memory"),
    promotion: if cfg!(all(feature = "shared-memory", feature = "unstable")) {
        PromotedMessages::ALL
    } else {
        PromotedMessages::NONE
    },
};

/// A session on the cooperative engine: the drive that closes it when it is dropped, and the
/// thread that sends its keep-alives beside its read.
pub(super) struct CoopSession {
    /// Declared first, so it is dropped first: the keep-alives stop before the drive closes the
    /// session.
    lease: LeaseTask,
    drive: CoopDrive<host::Links, host::Clock>,
    /// The policies the session runs under, as its open resolved them and the engine holds them.
    policy: SessionPolicy,
    /// The row of each entity the session declared, by the id the API names it by: the engine
    /// names an entity by its row and the wire by its id ([`SessionApi::entity_id_of`]), and an
    /// undeclaration is handed the id.
    rows: Mutex<HashMap<Id, EntityRow>>,
    /// Which large payloads the session copies into its provider, as the open compiled it.
    #[cfg(all(feature = "unstable", feature = "shared-memory"))]
    shm_promotion: ShmPromotion,
}

impl CoopSession {
    /// Open the session the configuration describes under `snapshot`, the policies and the
    /// limits the open resolved (`Config::resolve_policies`), with the id it stands on; its
    /// shared memory reads through `shm_clients` when the application gave them.
    pub(super) fn open(
        config: &Config,
        snapshot: Resolved,
        #[cfg(feature = "shared-memory")] shm_clients: Option<
            std::sync::Arc<zenoh_shm::api::client_storage::ShmClientStorage>,
        >,
    ) -> ZResult<(Self, ZenohId)> {
        let expanded = config.0.clone().expanded();
        let mode = expanded.mode();
        // The router node is the tokio engine's alone: announcing the role over a session that
        // does not forward between its faces would be the silent fallback this refuses.
        if mode == WhatAmI::Router {
            bail!("`mode` = \"router\": the cooperative engine does not run a router");
        }
        let zid = expanded.id();
        let role = open_document::role_of(mode);
        let stated = StatedEndpoints {
            connect: open_document::connect_endpoints(&expanded, mode)?,
            listen: Vec::new(),
        };
        let document = open_document::document_of(&expanded, role, &zid)?;
        open_document::refuse_repeated_ids(&document)?;
        let plan =
            OpenPlan::resolve_under::<CoopBuild>(role, stated, Some(&document.to_string()), |_| {
                snapshot
            })
            .map_err(open_document::refusal_error)?;
        plan.refuse_uncarried_south(role, CoopBuild::CARRIES.router_node)
            .map_err(open_document::refusal_error)?;
        open_document::refuse_unmapped::<CoopBuild>(&plan.ignored, &document, SESSION_REACH)?;
        plan.admit_process_limits()
            .map_err(open_document::refusal_error)?;
        // The engine says which endpoint did not answer by its row, and upstream names the list
        // it was told to dial: an open that was only to dial says so in upstream's words.
        let dialled =
            (!plan.connect.is_empty() && plan.listen.is_empty() && plan.groups.is_empty())
                .then(|| open_document::peers_text(&expanded, mode));
        let choices = CoopChoices {
            tx_queue: TxQueueConf::of_snapshot(&plan.session_policy, &plan.session_limits),
            idle_wait_ms: READ_WAIT_MS,
            // Upstream's peer ends what it sends a new peer with the initial interest's Final.
            initial_interest: true,
            reply_keys: ReplyKeyDialect::Zenoh,
            liveliness_to_self: None,
            clock_moves: None,
            // Upstream sends the keep-alives from each link's transmit task, apart from the task
            // that calls the callbacks, so a callback that blocks does not starve the lease.
            lease_beside_read: Some(LeaseBesideRead),
        };
        let PlannedOpen {
            config,
            policy,
            #[cfg(all(feature = "unstable", feature = "shared-memory"))]
            session,
            ..
        } = PlannedOpen::of(plan, choices).map_err(|refused| match refused {
            PlanNotOpened::Refused(refusal) => open_document::refusal_error(refusal),
            other => zerror!("this configuration cannot be opened: {other:?}").into(),
        })?;
        // The plan gives a session whose document enables shared memory the reader of the
        // process; one opened over the application's clients reads through them instead and lists
        // their protocols to its peers, as upstream's transport manager reads through the clients
        // its session was built with (`io/zenoh-transport/src/manager.rs` @
        // `let shm_context = ShmContext::new(self.shm, self.shm_reader)?;`).
        #[cfg(feature = "shared-memory")]
        let config = match shm_clients {
            Some(storage) if config.shared_memory.is_some() => wz_capi_coop::CoopConfig {
                shared_memory: Some(wz_capi_coop::SessionShm::over_clients(storage).map_err(
                    |refused| {
                        zerror!(
                            "the shared-memory clients the session was opened with map more \
                             protocols than a link lists: {refused:?}"
                        )
                    },
                )?),
                ..config
            },
            _ => config,
        };
        let engine = CoopEngine::open_with_key_ids(
            host::links(),
            host::clock(),
            host::entropy(),
            config,
            policy,
            OpenKeyIds::none(),
        )
        .map_err(|error| open_error(error, dialled))?;
        let drive = CoopEngine::into_drive(engine);
        // A session whose read task cannot start is one that could not be established; the
        // drive closes it as it drops.
        drive
            .start_read_task()
            .map_err(|refused| zerror!("the session's read task did not start: {refused:?}"))?;
        let lease = drive
            .start_lease_task()
            .ok_or_else(|| zerror!("the session's keep-alive thread did not start"))?;
        let zid = ZenohId::try_from(drive.engine_ref().session_zid().as_slice())
            .map_err(|error| zerror!("the engine's zid is not one zenoh holds: {error}"))?;
        Ok((
            Self {
                lease,
                drive,
                policy,
                rows: Mutex::new(HashMap::new()),
                #[cfg(all(feature = "unstable", feature = "shared-memory"))]
                shm_promotion: session.shm_promotion,
            },
            zid,
        ))
    }

    /// Which large payloads the session copies into its provider, as the open compiled it.
    #[cfg(all(feature = "unstable", feature = "shared-memory"))]
    pub(super) fn shm_promotion(&self) -> ShmPromotion {
        self.shm_promotion
    }

    pub(super) fn is_closed(&self) -> bool {
        self.drive.is_closed()
    }

    /// Stop the keep-alives and the read task and close the links. Closing a closed session is no
    /// error.
    pub(super) fn close(&self) {
        self.lease.stop();
        self.drive.close();
    }

    pub(super) fn policy(&self) -> &SessionPolicy {
        &self.policy
    }

    /// The next entity id, or `None` once the engine has handed out every `u32` one.
    pub(super) fn next_entity_id(&self) -> Option<Id> {
        SessionApi::next_entity_id(self.drive.engine_ref())
    }

    /// The id and the announced role of every established peer, the role in its 2-bit wire form
    /// (0 router, 1 peer, 2 client), read through the port.
    pub(super) fn peer_identities(&self) -> Vec<(Vec<u8>, u8)> {
        let mut peers = Vec::new();
        wz_capi_port::each_peer(self.drive.engine_ref(), |peer| {
            peers.push((peer.zid.as_slice().to_vec(), peer.whatami));
        });
        peers
    }

    /// Declare `keyexpr` on the session, as the tokio engine's session declares one: `None` once
    /// the engine has no entity id left, which names the key whole.
    pub(super) fn acquire_keyexpr(&self, keyexpr: &str) -> ZResult<Option<PrefixHold>> {
        match SessionApi::acquire_keyexpr(self.drive.engine_ref(), keyexpr) {
            Ok(hold) => Ok(Some(PrefixHold {
                expr_id: hold.mapping_id(),
                row: hold.row().map(|row| row.to_bits()),
            })),
            Err(wz_capi_port::Refusal::NoEntityId) => Ok(None),
            Err(refused) => {
                Err(zerror!("the engine refused a key expression declaration: {refused}").into())
            }
        }
    }

    /// Let go of `hold` by its row, which the engine counts a declaration's holders in.
    pub(super) fn release_keyexpr(&self, hold: PrefixHold) {
        if let Some(row) = hold
            .row
            .and_then(wz_session_core::session_tables::KeyexprHandle::from_bits)
        {
            KeyHolds::release_keyexpr(self.drive.engine_ref(), row);
        }
    }

    /// Put or delete `publication` on every link and to the session's own subscribers its
    /// destination allows, as the tokio engine's session does through the same port. A put whose
    /// payload is a buffer of shared memory, or one its promotion copies into the provider, is sent
    /// as the buffer: its descriptor to a peer that negotiated shared memory, its bytes to any
    /// other, and the buffer to a subscriber of the session.
    pub(super) fn publish(&self, publication: &Publication<'_>) -> ZResult<()> {
        let attachment = port_glue::attachment_bytes(publication);
        let options = port_glue::publish_options(publication, attachment.as_deref());
        let wire = port_glue::wire_key(publication);
        #[cfg(feature = "shared-memory")]
        if publication.kind == crate::api::sample::SampleKind::Put {
            let engine = self.drive.engine_ref();
            if let Some(handle) =
                port_glue::put_buffer(publication, || SessionApi::has_shm_peer(engine))
            {
                return SessionApi::publish_shm_on_wire_all(
                    engine,
                    publication.key,
                    &wire,
                    handle,
                    &options,
                )
                .map(|_delivered| ())
                .map_err(|refusal| port_glue::publish_error(refusal, publication));
            }
        }
        let payload = publication.payload.to_bytes();
        SessionApi::publish_on_wire_all(
            self.drive.engine_ref(),
            publication.key,
            &wire,
            &payload,
            &options,
        )
        .map(|_delivered| ())
        .map_err(|refusal| port_glue::publish_error(refusal, publication))
    }

    /// Take samples for what `subscription` says, through the port's one entry for an entity,
    /// until [`Self::undeclare_subscriber`] is called with the id returned.
    pub(super) fn declare_subscriber(&self, subscription: Subscription<'_>) -> ZResult<Id> {
        let Subscription {
            key,
            scope,
            suffix,
            origin,
            links,
            callback,
            notifier,
            keeps,
            #[cfg(feature = "unstable")]
            timestamps,
        } = subscription;
        let wire =
            port_glue::wire_key_of(scope, suffix).keeping(wz_capi_port::lodge::Kept::shared(keeps));
        let declared = SessionApi::declare_entity_on_link_set(
            self.drive.engine_ref(),
            key,
            wire,
            links,
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: port_glue::engine_locality(origin),
                sink: port_glue::subscriber_sink(
                    callback,
                    notifier,
                    #[cfg(feature = "unstable")]
                    timestamps,
                ),
            },
        )
        .map_err(|refused| zerror!("the engine refused a subscriber: {refused}"))?;
        self.keep_row(declared.id, "subscriber")
    }

    /// Answer the queries for what `queryable` says through the engine, until
    /// [`Self::undeclare_queryable`] is called with the id returned: the queries of the session
    /// itself and of its peers, as the origin allows. A query is kept past its callback through a
    /// hold of the engine that keeps nothing standing, as the queryable lives in the engine.
    pub(super) fn declare_queryable(&self, queryable: QueryableDeclaration<'_>) -> ZResult<Id> {
        let QueryableDeclaration {
            key,
            scope,
            suffix,
            complete,
            origin,
            links,
            callback,
            notifier,
            keeps,
            zid,
            eid,
            #[cfg(feature = "unstable")]
            timestamps,
            #[cfg(all(feature = "unstable", feature = "shared-memory"))]
            shm_promoter,
            ..
        } = queryable;
        let wire =
            port_glue::wire_key_of(scope, suffix).keeping(wz_capi_port::lodge::Kept::shared(keeps));
        #[cfg(all(feature = "unstable", feature = "shared-memory"))]
        let promotion = shm_promoter.map(|promoter| {
            query_glue::ReplyPromotion::of_held(promoter, self.drive.engine_hold())
        });
        let declared = SessionApi::declare_entity_on_link_set(
            self.drive.engine_ref(),
            key,
            wire,
            links,
            None,
            wz_capi_port::EntityOrder::Queryable {
                history: false,
                complete,
                allowed_origin: port_glue::engine_locality(origin),
                sink: query_glue::queryable_sink(
                    self.drive.engine_hold(),
                    callback,
                    notifier,
                    zid,
                    eid,
                    #[cfg(feature = "unstable")]
                    timestamps,
                    #[cfg(all(feature = "unstable", feature = "shared-memory"))]
                    promotion,
                ),
            },
        )
        .map_err(|refused| zerror!("the engine refused a queryable: {refused}"))?;
        self.keep_row(declared.id, "queryable")
    }

    /// Stop the queries to the queryable `id` and let go of what it keeps; returns at once.
    pub(super) fn undeclare_queryable(&self, id: Id) {
        if let Some(row) = self.take_row(id) {
            SessionApi::undeclare_entity_detached(self.drive.engine_ref(), row);
        }
    }

    /// Ask the query `request` says, of the session's own queryables and its peers as its
    /// destination allows, each reply handed to its callback on the thread that reads it.
    pub(super) fn query(&self, request: QueryRequest<'_>) -> ZResult<()> {
        query_glue::ask(self.drive.engine_ref(), request)
    }

    /// End every get `owner` asked that is still under way, without waiting for their callbacks.
    pub(super) fn cancel_gets_of(&self, owner: GetsOwner) {
        SessionApi::cancel_gets_of(self.drive.engine_ref(), owner, false);
    }

    /// Keep `row`, the entity of `kind` just declared, under the id the wire names it by, which
    /// is the id the API is handed. An entity the engine names by no id is undeclared again and
    /// refused, as nothing could undeclare it after.
    fn keep_row(&self, row: EntityRow, kind: &str) -> ZResult<Id> {
        let engine = self.drive.engine_ref();
        let Some(id) = SessionApi::entity_id_of(engine, row) else {
            SessionApi::undeclare_entity_detached(engine, row);
            bail!("the engine named a {kind} by no id");
        };
        self.rows_held().insert(id, row);
        Ok(id)
    }

    /// The row the entity `id` names, let go of: `None` for an id the session holds no entity by.
    fn take_row(&self, id: Id) -> Option<EntityRow> {
        self.rows_held().remove(&id)
    }

    fn rows_held(&self) -> std::sync::MutexGuard<'_, HashMap<Id, EntityRow>> {
        self.rows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Stop the delivery to the subscription `id` and let go of what it keeps; returns at once,
    /// as upstream's undeclare does.
    pub(super) fn undeclare_subscriber(&self, id: Id) {
        if let Some(row) = self.take_row(id) {
            SessionApi::undeclare_entity_detached(self.drive.engine_ref(), row);
        }
    }

    /// The next timestamp off the node's clock, or `None` for a node that holds none, as the
    /// tokio engine's session reads it through the port.
    pub(super) fn node_timestamp(&self) -> Option<uhlc::Timestamp> {
        SessionApi::node_timestamp(self.drive.engine_ref())
            .as_ref()
            .and_then(port_glue::timestamp_from)
    }

    /// The locators the session listens on, as the engine lists them.
    #[cfg(any(feature = "unstable", feature = "internal"))]
    pub(super) fn listen_locators(&self) -> Vec<String> {
        SessionApi::listen_locators(self.drive.engine_ref())
    }
}

/// The refusal of what the session's engine does not carry for this crate, named by `what`: a
/// call that would otherwise be taken and do nothing.
pub(super) fn not_carried(what: &str) -> zenoh_result::Error {
    zerror!("the cooperative engine does not carry {what} for this session").into()
}

/// An open that was carried out and failed: in upstream's words where the session was only to
/// dial and reached none of its endpoints, and by the engine's refusal otherwise.
fn open_error(error: OpenError, dialled: Option<String>) -> zenoh_result::Error {
    match (error, dialled) {
        (OpenError::Unreachable(_), Some(peers)) => {
            zerror!("Unable to connect to any of {}! ", peers).into()
        }
        (error, _) => zerror!("the session could not be opened: {:?}", error).into(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use zenoh_core::Wait;

    use crate::api::config::Config;

    /// A loopback port nothing holds, below every platform's ephemeral range, so a session that
    /// listens on port 0 is never handed it between the choice and the use; each number is handed
    /// out once, as the tests of a process run side by side.
    fn free_port() -> u16 {
        use std::sync::atomic::{AtomicU16, Ordering};

        static HANDED_OUT: AtomicU16 = AtomicU16::new(0);
        let start = 30_000 + (std::process::id() % 2_000) as u16;
        (0..2_000)
            .map(|_| start + HANDED_OUT.fetch_add(1, Ordering::Relaxed) % 2_000)
            .find(|port| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok())
            .expect("a free port below the ephemeral range")
    }

    /// A peer that looks for nobody, listening on `listen` and dialling `connect`.
    fn peer(listen: &str, connect: &str) -> Config {
        Config::from_json5(&format!(
            r#"{{ mode: "peer",
                  listen: {{ endpoints: [{listen}] }},
                  connect: {{ endpoints: [{connect}] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration zenoh reads")
    }

    /// The ids `session` sees as peers, once it sees one or after five seconds.
    fn peers_of(session: &crate::Session) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let peers: Vec<String> = session
                .info()
                .peers_zid()
                .wait()
                .map(|zid| zid.to_string())
                .collect();
            if !peers.is_empty() || Instant::now() > deadline {
                return peers;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Two sessions of the engine, one that listens and one that dials it, each see the other by
    /// the id it opened with, and each closes. Turned red by an open that starts no read task (the
    /// dial is never answered) or a peer list read off anything but the engine's faces.
    #[test]
    fn two_sessions_of_the_engine_open_and_see_each_other() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        assert_ne!(listener.zid(), dialler.zid());
        assert_eq!(peers_of(&dialler), vec![listener.zid().to_string()]);
        assert_eq!(peers_of(&listener), vec![dialler.zid().to_string()]);
        dialler.close().wait().expect("closes");
        listener.close().wait().expect("closes");
        assert!(dialler.is_closed() && listener.is_closed());
    }

    /// What the engine does not run is refused by name and opens nothing: the router role, and a
    /// namespace, which a build of the engine without its decorator reads and does not apply.
    #[test]
    fn a_role_or_a_key_the_engine_does_not_carry_is_refused_by_name() {
        let router = Config::from_json5(
            r#"{ mode: "router", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                 scouting: { multicast: { enabled: false } } }"#,
        )
        .expect("a configuration zenoh reads");
        let Err(refused) = crate::open(router).wait() else {
            panic!("a router is refused");
        };
        assert!(
            refused.to_string().contains("`mode` = \"router\""),
            "{refused}"
        );
        let namespaced = Config::from_json5(
            r#"{ mode: "peer", namespace: "lab", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                 scouting: { multicast: { enabled: false } } }"#,
        )
        .expect("a configuration zenoh reads");
        let Err(refused) = crate::open(namespaced).wait() else {
            panic!("a namespace is refused");
        };
        assert!(refused.to_string().contains("namespace"), "{refused}");
    }

    /// An entity the engine does not carry for this crate yet is refused by its kind, on a session
    /// that is open, and not declared to do nothing.
    #[test]
    fn an_entity_the_engine_does_not_carry_is_refused_by_its_kind() {
        let session = crate::open(peer(r#""tcp/127.0.0.1:0""#, ""))
            .wait()
            .expect("a peer opens alone");
        let Err(refused) = session.declare_querier("lab/a").wait() else {
            panic!("a querier is refused");
        };
        assert!(refused.to_string().contains("a querier"), "{refused}");
        let Err(refused) = session.declare_publisher("lab/a").wait() else {
            panic!("a publisher is refused");
        };
        assert!(refused.to_string().contains("a publisher"), "{refused}");
    }

    /// What a subscriber's callback is handed, as `key kind payload`, and the receiver it is sent
    /// to.
    fn heard() -> (
        impl Fn(crate::sample::Sample) + Send + Sync + 'static,
        std::sync::mpsc::Receiver<String>,
    ) {
        let (sender, received) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        (
            move |sample: crate::sample::Sample| {
                let payload = sample.payload().to_bytes().into_owned();
                let _ = sender.lock().unwrap().send(format!(
                    "{} {:?} {}",
                    sample.key_expr(),
                    sample.kind(),
                    String::from_utf8_lossy(&payload)
                ));
            },
            received,
        )
    }

    /// Put `payload` on `key` from `from` until `received` hears something or five seconds pass:
    /// a subscription reaches the other session over the link a little after it is declared, and
    /// a put before then has nobody to go to.
    fn put_until_heard(
        from: &crate::Session,
        key: &str,
        payload: &str,
        received: &std::sync::mpsc::Receiver<String>,
    ) -> Option<String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            from.put(key, payload).wait().expect("puts");
            if let Ok(heard) = received.recv_timeout(Duration::from_millis(100)) {
                return Some(heard);
            }
        }
        None
    }

    /// A put of either session reaches the other's subscriber, and a delete after it; once the
    /// subscriber is undeclared, nothing more reaches its callback. Turned red by a publish that
    /// is not handed to the engine, or a subscription the engine does not declare to its peer.
    #[test]
    fn a_put_and_a_delete_cross_two_sessions_of_the_engine_each_way() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        for (from, to, key) in [
            (&dialler, &listener, "lab/coop/in"),
            (&listener, &dialler, "lab/coop/out"),
        ] {
            let (callback, received) = heard();
            let subscriber = to
                .declare_subscriber(key)
                .callback(callback)
                .wait()
                .expect("declares");
            // A subscriber that stays declared: what it is handed after the undeclaration was
            // sent after the put to the undeclared one, over the same link, so it is read after.
            let marker = format!("{key}/marker");
            let (marker_callback, marker_received) = heard();
            let _marker = to
                .declare_subscriber(marker.as_str())
                .callback(marker_callback)
                .wait()
                .expect("declares");
            assert!(put_until_heard(from, &marker, "ready", &marker_received).is_some());
            assert_eq!(
                put_until_heard(from, key, "one", &received).as_deref(),
                Some(format!("{key} Put one").as_str())
            );
            from.delete(key).wait().expect("deletes");
            // The puts before it may still be arriving; the delete is the last thing sent.
            let deadline = Instant::now() + Duration::from_secs(2);
            let mut deleted = false;
            while !deleted && Instant::now() < deadline {
                if let Ok(heard) = received.recv_timeout(Duration::from_millis(100)) {
                    deleted = heard == format!("{key} Delete ");
                }
            }
            assert!(deleted, "the delete reached the subscriber of {key}");
            subscriber.undeclare().wait().expect("undeclares");
            from.put(key, "two").wait().expect("puts");
            from.put(marker.as_str(), "after").wait().expect("puts");
            let after = format!("{marker} Put after");
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut marked = false;
            while !marked && Instant::now() < deadline {
                if let Ok(heard) = marker_received.recv_timeout(Duration::from_millis(100)) {
                    marked = heard == after;
                }
            }
            assert!(marked, "the put after the undeclaration reached {marker}");
            assert_eq!(
                received.try_recv().ok(),
                None,
                "an undeclared subscriber was handed a sample"
            );
        }
    }

    /// A queryable of `session` on `key` that answers each query with `answer`, on the query's key.
    fn answering(
        session: &crate::Session,
        key: &str,
        answer: &'static str,
    ) -> crate::query::Queryable<()> {
        session
            .declare_queryable(key)
            .callback(move |query| {
                let key = query.key_expr().clone();
                query.reply(key, answer).wait().expect("replies");
            })
            .wait()
            .expect("declares")
    }

    /// The payloads of the replies a get of `key` from `from` is handed, once its replies end.
    fn answers(from: &crate::Session, key: &str) -> Vec<String> {
        from.get(key)
            .timeout(Duration::from_secs(2))
            .wait()
            .expect("asks")
            .iter()
            .map(|reply| {
                let sample = reply.result().expect("a sample");
                String::from_utf8_lossy(&sample.payload().to_bytes()).into_owned()
            })
            .collect()
    }

    /// A get of either session is answered by the other's queryable, and by its own; once the
    /// queryable is undeclared, a get of it ends with no reply. Turned red by a query the engine
    /// is not handed, or a reply the queryable's sink cannot send through its hold of the engine.
    #[test]
    fn a_get_is_answered_by_the_queryables_of_both_sessions_of_the_engine() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        for (from, to, key) in [
            (&dialler, &listener, "lab/coop/ask-in"),
            (&listener, &dialler, "lab/coop/ask-out"),
        ] {
            let queryable = answering(to, key, "answer");
            // The queryable reaches the other session over the link a little after it is
            // declared, and a get before then is asked of nobody.
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut got = Vec::new();
            while got.is_empty() && Instant::now() < deadline {
                got = answers(from, key);
            }
            assert_eq!(got, ["answer"], "the get of {key} across the link");
            assert_eq!(
                answers(to, key),
                ["answer"],
                "the get of {key} by its own session"
            );
            queryable.undeclare().wait().expect("undeclares");
            assert_eq!(
                answers(to, key),
                Vec::<String>::new(),
                "an undeclared queryable"
            );
        }
    }

    /// The message of a panic the closure `step` ends with, or `None` when it returns.
    fn panicked<R>(step: impl FnOnce() -> R) -> Option<String> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(step))
            .err()
            .map(|panic| panic.downcast_ref::<String>().cloned().unwrap_or_default())
    }

    /// A wait for a get's replies inside a callback of the engine, which would wait for the thread
    /// that runs the callback, is refused by name: a receive with its error, and a step of an
    /// iteration, which cannot return one, with a panic that says it; the same get received on
    /// another thread is answered. Turned red by a callback the engine runs outside the guard, or
    /// a receive or a step that does not ask it, which waits until the deadline below.
    #[test]
    fn a_blocking_wait_inside_a_callback_is_refused_by_name() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        let _queryable = answering(&listener, "lab/d4/ask", "answer");
        assert_eq!(
            answers(&listener, "lab/d4/ask"),
            ["answer"],
            "the get outside a callback"
        );
        let (told, heard) = std::sync::mpsc::channel();
        let told = std::sync::Mutex::new(told);
        let asking = listener.clone();
        let subscriber = listener
            .declare_subscriber("lab/d4/put")
            .callback(move |_| {
                let ask = || asking.get("lab/d4/ask").wait().expect("asks");
                let received = ask().recv().err().map(|error| error.to_string());
                let replies = ask();
                let iterated = panicked(|| replies.iter().count());
                let owned = panicked(|| ask().into_iter().count());
                let _ = told.lock().unwrap().send([received, iterated, owned]);
            })
            .wait()
            .expect("declares");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut refusals = None;
        while refusals.is_none() && Instant::now() < deadline {
            dialler.put("lab/d4/put", "go").wait().expect("puts");
            refusals = heard.recv_timeout(Duration::from_millis(100)).ok();
        }
        let Some(refusals) = refusals else {
            panic!("the callback that waits returned no verdict before the deadline");
        };
        for (wait, refused) in ["a receive", "an iteration", "an owned iteration"]
            .into_iter()
            .zip(refusals)
        {
            let Some(refused) = refused else {
                panic!("{wait} inside the callback was not refused");
            };
            assert!(
                refused.contains("inside a callback of the cooperative engine"),
                "{wait}: {refused}"
            );
        }
        subscriber.undeclare().wait().expect("undeclares");
    }

    /// A session's own put reaches its own subscriber, as upstream's does, and one that takes
    /// samples from other sessions only is not handed it.
    #[test]
    fn a_sessions_own_put_reaches_its_own_subscriber_as_its_origin_allows() {
        let session = crate::open(peer(r#""tcp/127.0.0.1:0""#, ""))
            .wait()
            .expect("a peer opens alone");
        let (callback, received) = heard();
        let _subscriber = session
            .declare_subscriber("lab/self")
            .callback(callback)
            .wait()
            .expect("declares");
        let (remote_only, remote_received) = heard();
        let _remote = session
            .declare_subscriber("lab/self")
            .allowed_origin(crate::sample::Locality::Remote)
            .callback(remote_only)
            .wait()
            .expect("declares");
        let (marker_callback, marker_received) = heard();
        let _marker = session
            .declare_subscriber("lab/marker")
            .callback(marker_callback)
            .wait()
            .expect("declares");
        session.put("lab/self", "mine").wait().expect("puts");
        // The session's own puts are delivered in the order they were put, so once the one after
        // it is delivered, every subscriber has been offered this one.
        session.put("lab/marker", "after").wait().expect("puts");
        assert_eq!(
            marker_received
                .recv_timeout(Duration::from_secs(2))
                .as_deref(),
            Ok("lab/marker Put after")
        );
        assert_eq!(received.try_recv().as_deref(), Ok("lab/self Put mine"));
        assert_eq!(
            remote_received.try_recv().ok(),
            None,
            "a subscriber of remote samples was handed the session's own"
        );
    }

    /// Shared memory between two sessions of the engine, in a build with it and with the provider
    /// of a session (`unstable`).
    #[cfg(all(feature = "shared-memory", feature = "unstable"))]
    mod shared_memory {
        use std::sync::{mpsc, Arc, Mutex};
        use std::time::{Duration, Instant};

        use zenoh_core::Wait;
        use zenoh_shm::api::provider::shm_provider::ShmProviderBuilder;

        use super::{free_port, peers_of};
        use crate::api::{bytes::ZBytes, config::Config};
        use crate::net::runtime::ShmProviderState;

        /// A payload as a receiver tells it: its bytes, and whether it is shared memory.
        type Told = (Vec<u8>, bool);

        fn seen(payload: &ZBytes) -> Told {
            (payload.to_bytes().into_owned(), payload.as_shm().is_some())
        }

        /// A peer that looks for nobody, listening on `listen` and dialling `connect`, whose
        /// shared memory is `enabled` and copies a large message as `optimization`, the members of
        /// `transport/shared_memory/transport_optimization`, say.
        fn peer(listen: &str, connect: &str, enabled: bool, optimization: &str) -> Config {
            Config::from_json5(&format!(
                r#"{{ mode: "peer",
                      listen: {{ endpoints: [{listen}] }},
                      connect: {{ endpoints: [{connect}] }},
                      scouting: {{ multicast: {{ enabled: false }} }},
                      transport: {{ shared_memory: {{ enabled: {enabled},
                          transport_optimization: {{ {optimization} }} }} }} }}"#
            ))
            .expect("a configuration zenoh reads")
        }

        /// A listening session and one that dials it, linked, both with shared memory
        /// `enabled` and copying from `threshold` bytes; the listener reads through clients the
        /// application gave it.
        fn linked(enabled: bool, threshold: usize) -> (crate::Session, crate::Session) {
            linked_over(enabled, &format!("message_size_threshold: {threshold}"))
        }

        /// `linked`, both sessions copying a large message as `optimization` says (`peer`).
        fn linked_over(enabled: bool, optimization: &str) -> (crate::Session, crate::Session) {
            let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
            let clients = Arc::new(
                zenoh_shm::api::client_storage::ShmClientStorage::builder()
                    .with_default_client_set()
                    .build(),
            );
            let listener = crate::open(peer(&endpoint, "", enabled, optimization))
                .with_shm_clients(clients)
                .wait()
                .expect("the listening peer opens");
            let dialler = crate::open(peer("", &endpoint, enabled, optimization))
                .wait()
                .expect("the dialling peer opens");
            assert_eq!(peers_of(&dialler), vec![listener.zid().to_string()]);
            (listener, dialler)
        }

        /// A queryable of `session` on `key` that tells `to` the value of each query and
        /// answers it with `answer()`.
        fn telling(
            session: &crate::Session,
            key: &'static str,
            to: mpsc::Sender<Told>,
            answer: impl Fn() -> ZBytes + Send + Sync + 'static,
        ) -> crate::query::Queryable<()> {
            let to = Mutex::new(to);
            session
                .declare_queryable(key)
                .callback(move |query| {
                    let value = query.payload().map_or((Vec::new(), false), seen);
                    let _ = to.lock().unwrap().send(value);
                    // A reply that is refused is seen as a get that is never answered.
                    let _ = query.reply(key, answer()).wait();
                })
                .wait()
                .expect("declares")
        }

        /// Ask `asker` for `key` with `value()` until the queryable is told the value and a reply
        /// comes; what the queryable was told, and the reply as the asker sees it.
        fn ask_until_answered(
            asker: &crate::Session,
            key: &str,
            value: impl Fn() -> ZBytes,
            told: &mpsc::Receiver<Told>,
        ) -> (Told, Told) {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let replies = asker
                    .get(key)
                    .payload(value())
                    .timeout(Duration::from_secs(2))
                    .wait()
                    .expect("asks");
                if let Ok(Some(reply)) = replies.recv_timeout(Duration::from_millis(500)) {
                    let reply = seen(reply.result().expect("a sample, not an error").payload());
                    let value = told
                        .recv_timeout(Duration::from_secs(1))
                        .expect("the queryable that answered was told the value");
                    return (value, reply);
                }
                // The queryable's declaration reaches the asker a little after it is made.
                assert!(
                    Instant::now() < deadline,
                    "the get of {key} was never answered"
                );
                while told.try_recv().is_ok() {}
            }
        }

        /// A subscriber of `session` on `key` that tells what it is handed, and the receiver it
        /// tells.
        fn telling_subscriber(
            session: &crate::Session,
            key: &'static str,
        ) -> (crate::api::subscriber::Subscriber<()>, mpsc::Receiver<Told>) {
            let (to, told) = mpsc::channel();
            let to = Mutex::new(to);
            let subscriber = session
                .declare_subscriber(key)
                .callback(move |sample: crate::sample::Sample| {
                    let _ = to.lock().unwrap().send(seen(sample.payload()));
                })
                .wait()
                .expect("declares");
            (subscriber, told)
        }

        /// Put `payload()` on `key` from `from` until `told` hears it, and what it heard: the
        /// subscription reaches the putting session a little after it is declared, and a put
        /// before then has nobody to go to.
        fn put_until_told(
            from: &crate::Session,
            key: &str,
            payload: impl Fn() -> ZBytes,
            told: &mpsc::Receiver<Told>,
        ) -> Told {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                from.put(key, payload()).wait().expect("puts");
                if let Ok(heard) = told.recv_timeout(Duration::from_millis(200)) {
                    return heard;
                }
                assert!(
                    Instant::now() < deadline,
                    "the put on {key} was never heard"
                );
            }
        }

        /// Each session's provider, once it is made: a copy is made only into a provider that
        /// is ready, and one is made on the first ask.
        fn providers_ready(sessions: [&crate::Session; 2]) {
            for session in sessions {
                let deadline = Instant::now() + Duration::from_secs(5);
                while !matches!(session.get_shm_provider(), ShmProviderState::Ready(_)) {
                    assert!(Instant::now() < deadline, "the provider was never made");
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }

        /// A get whose value is a buffer of shared memory reaches the queryable of the other
        /// session as one, and the reply it answers with in a buffer reaches the getter as one, each
        /// way across the link, the listener reading through the clients it was opened with. The
        /// second way sends from the listener on the program's thread what its read task sent
        /// before. Turned red by an open that refuses or drops shared memory, a value or a reply
        /// read back as bytes, a reader over the application's clients that lists protocols it does
        /// not map, or a session's value of shared memory reached by two threads under no lock in
        /// common (the lockset check of a debug build).
        #[test]
        fn a_value_and_a_reply_in_shared_memory_cross_the_link_as_shared_memory() {
            const VALUE: &[u8] = b"a value in shared memory";
            const REPLY: &[u8] = b"a reply in shared memory";
            let (listener, dialler) = linked(true, 3072);
            let provider = ShmProviderBuilder::default_backend(1usize << 16)
                .wait()
                .expect("a provider");
            let in_shm = Arc::new(move |body: &[u8]| {
                let mut buffer = provider.alloc(body.len()).wait().expect("a buffer");
                buffer.copy_from_slice(body);
                ZBytes::from(buffer)
            });
            for (who, asker, answerer, key) in [
                ("the dialler", &dialler, &listener, "lab/coop/shm/in"),
                ("the listener", &listener, &dialler, "lab/coop/shm/out"),
            ] {
                let (to, told) = mpsc::channel();
                let answers = Arc::clone(&in_shm);
                let _queryable = telling(answerer, key, to, move || (*answers)(REPLY));
                let (value, reply) = ask_until_answered(asker, key, || (*in_shm)(VALUE), &told);
                assert_eq!(value, (VALUE.to_vec(), true), "the value {who} asked with");
                assert_eq!(reply, (REPLY.to_vec(), true), "the reply {who} was given");
            }
        }

        /// A large plain value and a large plain reply, from the threshold the document states,
        /// reach the other session in shared memory: the sender copies each into its provider for
        /// the link that negotiated it. One below the threshold goes as its bytes. Turned red by
        /// a session that copies nothing, or that copies by another threshold than its document's.
        #[test]
        fn a_large_value_and_reply_are_copied_into_shared_memory_from_the_threshold() {
            let (listener, dialler) = linked(true, 1024);
            providers_ready([&listener, &dialler]);
            for (size, copied) in [(2048usize, true), (512, false)] {
                let key: &'static str = if copied {
                    "lab/coop/shm/large"
                } else {
                    "lab/coop/shm/small"
                };
                let body: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
                let (to, told) = mpsc::channel();
                let answer = body.clone();
                let _queryable = telling(&listener, key, to, move || ZBytes::from(answer.clone()));
                let (value, reply) =
                    ask_until_answered(&dialler, key, || ZBytes::from(body.clone()), &told);
                assert_eq!(value, (body.clone(), copied), "a value of {size} bytes");
                assert_eq!(reply, (body.clone(), copied), "a reply of {size} bytes");
            }
        }

        /// A put whose payload is a buffer of shared memory reaches the subscriber of the other
        /// session as one, each way across the link, and the putting session's own subscriber as
        /// one. Turned red by a put that is sent as its bytes (`CoopSession::publish` passing
        /// over `port_glue::put_buffer`), or a session's own subscriber handed a copy.
        #[test]
        fn a_put_in_shared_memory_reaches_each_subscriber_as_shared_memory() {
            const BODY: &[u8] = b"a put in shared memory";
            let (listener, dialler) = linked(true, 3072);
            let provider = ShmProviderBuilder::default_backend(1usize << 16)
                .wait()
                .expect("a provider");
            let in_shm = move || {
                let mut buffer = provider.alloc(BODY.len()).wait().expect("a buffer");
                buffer.copy_from_slice(BODY);
                ZBytes::from(buffer)
            };
            for (who, from, to, key) in [
                ("the dialler", &dialler, &listener, "lab/coop/shm/put/in"),
                ("the listener", &listener, &dialler, "lab/coop/shm/put/out"),
            ] {
                let (_remote, told) = telling_subscriber(to, key);
                let (_own, own_told) = telling_subscriber(from, key);
                let heard = put_until_told(from, key, &in_shm, &told);
                assert_eq!(
                    heard,
                    (BODY.to_vec(), true),
                    "the put {who} sent, at its peer"
                );
                let own = own_told
                    .recv_timeout(Duration::from_secs(1))
                    .expect("the session's own subscriber was handed the put");
                assert_eq!(own, (BODY.to_vec(), true), "the put {who} sent, at itself");
            }
        }

        /// A large plain put, from the threshold the document states, reaches the other session in
        /// shared memory: the putting session copies it into its provider for the link that
        /// negotiated it. One below the threshold goes as its bytes. Turned red by a session that
        /// copies no put, or copies one by another threshold than its document's.
        #[test]
        fn a_large_put_is_copied_into_shared_memory_from_the_threshold() {
            let (listener, dialler) = linked(true, 1024);
            providers_ready([&listener, &dialler]);
            for (size, copied) in [(2048usize, true), (512, false)] {
                let key: &'static str = if copied {
                    "lab/coop/shm/put/large"
                } else {
                    "lab/coop/shm/put/small"
                };
                let body: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
                let (_subscriber, told) = telling_subscriber(&listener, key);
                let heard = put_until_told(&dialler, key, || ZBytes::from(body.clone()), &told);
                assert_eq!(heard, (body.clone(), copied), "a put of {size} bytes");
            }
        }

        /// With shared memory disabled the link negotiates none, and a put, a value and a reply
        /// that are buffers of shared memory reach the other session as their bytes. Turned red by
        /// a session that offers shared memory its document turned off.
        #[test]
        fn with_shared_memory_disabled_a_buffer_crosses_as_its_bytes() {
            const BODY: &[u8] = b"a buffer over a plain link";
            let (listener, dialler) = linked(false, 3072);
            let provider = Arc::new(
                ShmProviderBuilder::default_backend(1usize << 16)
                    .wait()
                    .expect("a provider"),
            );
            let buffer = move || {
                let mut buffer = provider.alloc(BODY.len()).wait().expect("a buffer");
                buffer.copy_from_slice(BODY);
                ZBytes::from(buffer)
            };
            let (_subscriber, heard) = telling_subscriber(&listener, "lab/coop/shm/off/put");
            let put = put_until_told(&dialler, "lab/coop/shm/off/put", &buffer, &heard);
            assert_eq!(put, (BODY.to_vec(), false), "the put");
            let (to, told) = mpsc::channel();
            let _queryable = telling(&listener, "lab/coop/shm/off", to, buffer.clone());
            let (value, reply) = ask_until_answered(&dialler, "lab/coop/shm/off", buffer, &told);
            assert_eq!(value, (BODY.to_vec(), false), "the value");
            assert_eq!(reply, (BODY.to_vec(), false), "the reply");
        }

        /// A document that lists the messages to copy has the session copy those alone: listing
        /// a put, a large put reaches the other session in shared memory, and a large query value
        /// and reply reach it as their bytes. Turned red by a refusal of the list (the session's
        /// reach naming fewer messages than it copies), or a copy of a message the list leaves
        /// out.
        #[test]
        fn a_list_of_messages_to_copy_is_what_the_session_copies() {
            const PUT: &str = "lab/coop/shm/listed/put";
            const GET: &str = "lab/coop/shm/listed/get";
            let (listener, dialler) =
                linked_over(true, r#"message_size_threshold: 1024, messages: ["put"]"#);
            providers_ready([&listener, &dialler]);
            let body: Vec<u8> = (0..2048usize).map(|i| (i % 251) as u8).collect();
            let (_subscriber, heard) = telling_subscriber(&listener, PUT);
            let put = put_until_told(&dialler, PUT, || ZBytes::from(body.clone()), &heard);
            assert_eq!(put, (body.clone(), true), "a put the list names");
            let (to, told) = mpsc::channel();
            let answer = body.clone();
            let _queryable = telling(&listener, GET, to, move || ZBytes::from(answer.clone()));
            let (value, reply) =
                ask_until_answered(&dialler, GET, || ZBytes::from(body.clone()), &told);
            assert_eq!(value, (body.clone(), false), "a value the list leaves out");
            assert_eq!(reply, (body.clone(), false), "a reply the list leaves out");
        }
    }

    /// A build without shared memory opens a document that enables it and does nothing with it,
    /// as upstream's built so ignores the keys. Turned red by a refusal of the inert keys.
    #[cfg(not(feature = "shared-memory"))]
    #[test]
    fn a_build_without_shared_memory_opens_a_document_that_enables_it() {
        let enabled = Config::from_json5(
            r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                 scouting: { multicast: { enabled: false } },
                 transport: { shared_memory: { enabled: true,
                     transport_optimization: { message_size_threshold: 1024 } } } }"#,
        )
        .expect("a configuration zenoh reads");
        let session = crate::open(enabled).wait().expect("opens");
        session.close().wait().expect("closes");
    }
}
