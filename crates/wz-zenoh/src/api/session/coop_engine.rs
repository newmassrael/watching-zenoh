//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one, a module of this crate's `session.rs`: the session's opening,
// close and peers over the cooperative engine, where upstream's session opens over a runtime of
// its own.

//! The cooperative engine's session (`engine-coop`, docs/design/tokio-engine-exit.md, T7): opened
//! from the configuration through the engine's factory of the open plan, over the host's sockets and clock. On a POSIX host it is read by a task of the
//! receive runtime and its keep-alives are sent by a task of the transmit runtime (the async driver
//! of 2.3 and 2.5, `wz-driver-tokio`), as upstream's receive and transmit tasks run there; on
//! Windows, where the reactor cannot wait on the stack's handles, by a read task and a keep-alive
//! thread of the engine's (the driver thread of 2.3). What the engine does not carry for this crate
//! is refused by name, never taken and left undone.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use wz_capi_coop::open_plan::{CoopBuild, CoopChoices, PlanNotOpened, PlannedOpen};
use wz_capi_coop::scout::autoconnect::Connecting;
use wz_capi_coop::scout::scouted::{NotStarted, ScoutedPlan};
use wz_capi_coop::session_time::TimedLinks;
#[cfg(not(unix))]
use wz_capi_coop::LeaseTask;
use wz_capi_coop::{CoopDrive, LeaseBesideRead, OpenError, OpenKeyIds, Session};
#[cfg(any(feature = "internal", feature = "unstable"))]
use wz_capi_coop::{EngineHandle, EngineHold};

#[cfg(any(unix, feature = "program-driver"))]
use wz_capi_port::{DrivenRun, DrivenSession};
use wz_capi_port::{EntityRow, KeyHolds, SessionApi};
use wz_open_plan::open_plan::{
    EngineBuild, EngineCarries, OpenPlan, SessionReach, StatedEndpoints,
};
use wz_open_plan::secret_text::SecretText;
#[cfg(all(feature = "unstable", feature = "shared-memory"))]
use wz_open_plan::session_defaults::ShmPromotion;
use wz_open_plan::session_defaults::{PromotedMessages, PublicationQos};
use wz_session_core::policy::SessionPolicy;
use wz_session_core::policy_document::Resolved;
use wz_session_core::reply_acceptance::ReplyKeyDialect;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::transport_refusal::{EndpointAt, EndpointRefusal, LinkOpenError, Refusal};
use zenoh_config::qos::PublisherQoSConfig;
use zenoh_config::wrappers::ZenohId;
use zenoh_protocol::core::WhatAmI;
use zenoh_result::ZResult;

use super::{
    open_document, port_glue, query_glue, GetsOwner, LivelinessRequest, LivelinessSubscription,
    Publication, PublisherDeclaration, QuerierDeclaration, QueryRequest, QueryableDeclaration,
    Subscription,
};
#[cfg(feature = "unstable")]
use crate::api::info::FaceSink;
use crate::api::{
    cancellation::SyncGroupNotifier,
    config::Config,
    handlers::Callback,
    key_expr::PrefixHold,
    matching::{MatchingStatus, MatchingStatusType},
    sample::{Links, Locality},
    Id,
};

/// The cooperative engine as this ABI reads a plan for it: [`CoopBuild`]'s carriage, with links
/// that read the certificate material where each is made, from what the plan kept unread
/// (`links::made`), where the build has a `tls/` or a `quic/` link.
enum ZenohCoop {}

impl EngineBuild for ZenohCoop {
    const CARRIES: EngineCarries = EngineCarries {
        tls_at_link: cfg!(any(feature = "transport_tls", feature = "transport_quic")),
        ..CoopBuild::CARRIES
    };
}

/// What the host gives the engine: its sockets as the session's links, `tcp/` ones and, where the
/// build carries them (`transport_udp`), `udp/` ones; the clock that times them; and the random
/// source a zid is minted from. They are `wz-runtime-posix`'s by the names it gives them on either
/// host (`wz_runtime_posix::host`): a POSIX host's sockets, clock and kernel random source, or
/// Winsock's, the performance counter and the system's generator.
mod host {
    use wz_capi_coop::ComposedLinks;

    #[cfg(feature = "transport_udp")]
    type Made = wz_runtime_posix::host::Links;
    #[cfg(not(feature = "transport_udp"))]
    type Made = wz_runtime_posix::host::StreamLinks;
    /// [`Made`], counted as the engine's sessions count the parts of a link, and drawing from the
    /// host's source.
    #[cfg(feature = "transport_udp")]
    pub(super) type Counted =
        <wz_runtime_posix::host::Links<wz_capi_coop::LinkCount> as ComposedLinks>::Drawing<Entropy>;
    #[cfg(not(feature = "transport_udp"))]
    pub(super) type Counted =
        <wz_runtime_posix::host::StreamLinks<wz_capi_coop::LinkCount> as ComposedLinks>::Drawing<
            Entropy,
        >;
    pub(super) type Links = <super::group::Joined as ComposedLinks>::Closed;
    /// The host's clock.
    #[cfg(not(all(
        any(test, feature = "test-support"),
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    )))]
    pub(super) type Clock = wz_runtime_posix::host::Clock;
    /// The tests' own in a build that has their simulated world: the host's clock but for a
    /// session of the world, which stamps by the world's.
    #[cfg(all(
        any(test, feature = "test-support"),
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    pub(super) type Clock = crate::api::sim_world::Clock;
    /// The host's random source, which the session's links draw from.
    #[cfg(not(all(
        any(test, feature = "test-support"),
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    )))]
    pub(super) type Entropy = wz_runtime_posix::host::Entropy;
    /// The tests' own in a build that has their simulated world: the host's source but for a
    /// session of the world, which draws from the world's seed.
    #[cfg(all(
        any(test, feature = "test-support"),
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    pub(super) type Entropy = crate::api::sim_world::Entropy;
    /// The host's datagram socket a scout asks and listens on, and a group is joined on.
    pub(super) type Multicast = wz_runtime_posix::host::UdpSocket;

    /// Links bound on every IPv4 interface of the host, joining the session's groups under
    /// `policy`, each `tcp/` socket given `layer` where its endpoint states no buffer; a dial to
    /// an IPv6 locator binds the unspecified IPv6 address, so both families are reached.
    pub(super) fn links(
        policy: &wz_session_core::policy::SessionPolicy,
        layer: wz_session_core::locator_grammar::StreamBuffers,
    ) -> Links {
        let counted = Made::new(
            core::net::Ipv4Addr::UNSPECIFIED,
            wz_runtime_posix::host::TcpDial::of_layer(layer).keeping_alive(policy.tcp_keepalive()),
        )
        .binding_interfaces(policy.udp_interface_bind())
        .counted_by::<wz_capi_coop::LinkCount>()
        .drawing::<Entropy>();
        super::group::joined(counted, policy)
            .closed()
            .waited_by_owner()
    }

    #[cfg(not(all(
        any(test, feature = "test-support"),
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    )))]
    pub(super) fn clock() -> Clock {
        wz_runtime_posix::host::Clock
    }

    #[cfg(all(
        any(test, feature = "test-support"),
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    pub(super) fn clock() -> Clock {
        crate::api::sim_world::Clock::of_the_open()
    }

    #[cfg(not(all(
        any(test, feature = "test-support"),
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    )))]
    pub(super) fn entropy() -> Entropy {
        wz_runtime_posix::host::Entropy
    }

    #[cfg(all(
        any(test, feature = "test-support"),
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    pub(super) fn entropy() -> Entropy {
        crate::api::sim_world::Entropy::of_the_open()
    }
}

/// The clock a session runs on: the time base the program supplies where its configuration hands
/// one (`Config::set_time_base`), and the host's otherwise.
type SessionClock = wz_capi_coop::session_time::SessionClock<host::Clock>;

mod group;
mod links;

/// The longest the read waits for a link to have something to read before it steps the session,
/// in milliseconds: it returns as soon as something is there, so the bound paces only the steps of
/// a session with nothing to read, as the zenoh-c ABI's session over this engine does.
pub(super) const READ_WAIT_MS: u32 = 100;

/// The keep-alives' turns of a session on a POSIX host: a task of the transmit runtime, ended
/// when the session closes or this is dropped, so the task lets go of the engine it holds then
/// rather than at its next turn.
#[cfg(unix)]
struct LeaseTurns(tokio::task::JoinHandle<()>);

#[cfg(unix)]
impl LeaseTurns {
    /// End the turns. A turn under way when the session closes finds it closed, or sends the
    /// keep-alive it owed before the links go.
    fn stop(&self) {
        self.0.abort();
    }
}

#[cfg(unix)]
impl Drop for LeaseTurns {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The turns of a session no other thread makes: its reader's in its seat and its keep-alives',
/// each made with the thread told so, since a callback in one may not wait
/// (`crate::api::handlers::InEngineTurn`).
#[cfg(any(unix, feature = "program-driver"))]
struct SeatTurns(wz_capi_coop::EngineHold<Session<links::Links, SessionClock>>);

#[cfg(any(unix, feature = "program-driver"))]
impl DrivenSession for SeatTurns {
    fn turn(
        &self,
        run: DrivenRun,
        most_ms: u32,
        waits: &mut Vec<wz_capi_port::DriveHandle>,
    ) -> wz_capi_port::DrivenTurn {
        let _turn = crate::api::handlers::InEngineTurn::enter();
        self.0.turn(run, most_ms, waits)
    }

    fn lease_turn(&self) -> Option<u64> {
        let _turn = crate::api::handlers::InEngineTurn::enter();
        self.0.lease_turn()
    }

    fn pace_batches(&self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) -> Option<u64> {
        self.0.pace_batches(wake)
    }

    fn batch_turn(&self) -> bool {
        self.0.batch_turn()
    }

    fn end_paced_batches(&self) {
        self.0.end_paced_batches();
    }

    fn watch_lease(&self, lease: std::task::Waker) {
        self.0.watch_lease(lease);
    }

    fn end(&self, run: DrivenRun) {
        self.0.end(run);
    }
}

/// The keep-alives' turns on Windows: the engine's thread.
#[cfg(not(unix))]
type LeaseTurns = LeaseTask;

/// Turn the process's owners of faces (`read-team`) on the receive runtime, once, on a POSIX host:
/// each owner a task of that runtime, turned on its set's readiness
/// (`wz_driver_tokio::owner_turns`), and each face an owner of its own, as upstream runs the
/// receive task of each link on that runtime (`io/zenoh-transport/src/unicast/universal/link.rs` @
/// `.spawn_with_rt(zenoh_runtime::ZRuntime::RX, task);`). So as many callbacks run at once as the
/// runtime has workers, whatever the host's CPUs (`commons/zenoh-runtime/src/lib.rs` @
/// `#[param(worker_threads = 2)]`, which `ZENOH_RUNTIME` names otherwise), each on one of them,
/// and any two links' callbacks may be the two. A callback that blocks for what another link brings
/// takes neither: its owner is marked, and its worker's place given to another thread
/// (`api::handlers::callback`'s `wait_for`), until the wait would take the last owner of the pool,
/// which is refused by name; a pool named one owner wide refuses every one. On Windows, where the
/// reactor cannot wait on the stack's handles, the owners are the pool's threads, as many as its
/// default width.
#[cfg(unix)]
fn team_on_the_receive_runtime() {
    static DRIVEN: std::sync::Once = std::sync::Once::new();
    DRIVEN.call_once(|| {
        let _ = wz_capi_coop::drive_read_team(|owner| {
            // By the runtime's own handle, so in no span: `ZRuntime::spawn` would carry the span of
            // the session that starts the owners into every other session's turns.
            let receive: &tokio::runtime::Handle = &zenoh_runtime::ZRuntime::RX;
            drop(receive.spawn(wz_driver_tokio::owner_turns(owner)));
        });
    });
}

/// Read the session `drive` holds by a task of the receive runtime and send its keep-alives, write
/// what its senders leave in their links' windows and end its gets at their deadlines by a task of
/// the transmit runtime (`wz_driver_tokio::lease_turns`), as upstream's receive and transmit tasks run on those runtimes:
/// the engine arms its read for the driver, which turns it on the reactor's readiness of the
/// handles each turn names. The tasks run in the span of the caller, as upstream's spawns do,
/// where `tracing-instrument` is on (`ZRuntime::spawn`).
/// The session's faces go to the process's owners as each link is up (`read-team`), which turn
/// them on tasks of the receive runtime (`team_on_the_receive_runtime`), so the callbacks of two
/// links run at once on two of its workers as upstream's receive tasks do; one that blocks without
/// saying so holds the other links for 20 ms at the most (`receive_watch`).
#[cfg(unix)]
fn start_turns(drive: &CoopDrive<links::Links, SessionClock>) -> ZResult<LeaseTurns> {
    crate::api::receive_watch::watch(&zenoh_runtime::ZRuntime::RX)
        .map_err(|error| zerror!("the receive runtime's watch did not start: {error}"))?;
    team_on_the_receive_runtime();
    let run = drive
        .engine_ref()
        .arm_driven_team()
        .map_err(|refused| zerror!("the session's read did not start: {refused:?}"))?;
    // The run ends when the driver's task does, so the read's handle is not kept: a close waits
    // for that end itself.
    drop(
        zenoh_runtime::ZRuntime::RX.spawn(wz_driver_tokio::read_turns(
            SeatTurns(drive.engine_hold().clone()),
            run,
            READ_WAIT_MS,
        )),
    );
    Ok(LeaseTurns(zenoh_runtime::ZRuntime::TX.spawn(
        wz_driver_tokio::lease_turns(SeatTurns(drive.engine_hold().clone())),
    )))
}

/// Read the session `drive` holds by a read task of the engine's and send its keep-alives by a
/// thread beside it: Windows, where the reactor cannot wait on the stack's handles.
#[cfg(not(unix))]
fn start_turns(drive: &CoopDrive<links::Links, SessionClock>) -> ZResult<LeaseTurns> {
    // A session whose read task cannot start is one that could not be established; the drive
    // closes it as it drops.
    wz_capi_port::ReadTaskStartRefused::of_an_open(drive.start_read_task())
        .map_err(|refused| zerror!("the session's read task did not start: {refused:?}"))?;
    drive
        .start_lease_task()
        .ok_or_else(|| zerror!("the session's keep-alive thread did not start").into())
}

/// What a session of this crate applies itself of the keys only a session applies, on this
/// engine: the QoS `qos/publication` gives its publications
/// ([`CoopSession::publisher_qos_overwrite`]); shared memory in a build with it, and, with the
/// provider of the session as well (`unstable`), the copy of a large put, query value and reply
/// (`api::shm::transport::Promoter`), each message the document lists; and the plugins the
/// `plugins` section configures, in a build with them (`api::plugins`), each started on the
/// session's node reading its own member of the section. A document that states one of the others
/// otherwise than its default is refused by the key (`open_document::refuse_unmapped`); a
/// shared-memory key is acted on by nothing in a build without shared memory, as upstream's built
/// so ignores it.
pub(super) const SESSION_REACH: SessionReach = SessionReach {
    publication_qos: true,
    shared_memory: cfg!(feature = "shared-memory"),
    promotion: if cfg!(all(feature = "shared-memory", feature = "unstable")) {
        PromotedMessages::ALL
    } else {
        PromotedMessages::NONE
    },
    plugin_host: cfg!(feature = "plugins"),
    plugin_loader: cfg!(feature = "plugin-dynamic-loading"),
};

/// The session's engine as a driver of the program's turns it (`program-driver`), and the run the
/// open armed for that driver: it keeps the engine's memory standing while the program holds it,
/// and nothing else of the session, and ends the run when it goes, so a close that waits for the
/// run returns.
#[cfg(feature = "program-driver")]
pub(super) struct Driver {
    engine: SeatTurns,
    run: DrivenRun,
}

#[cfg(feature = "program-driver")]
impl Driver {
    pub(super) fn run(&self) -> DrivenRun {
        self.run
    }

    /// A turn of the session: what it reads is handed to each callback in place, on this
    /// thread, whatever runtime the thread drives (`InDriverTurn`).
    pub(super) fn turn(
        &self,
        run: DrivenRun,
        most_ms: u32,
        waits: &mut Vec<wz_capi_port::DriveHandle>,
    ) -> wz_capi_port::DrivenTurn {
        let _turn = crate::api::handlers::InDriverTurn::enter();
        DrivenSession::turn(&self.engine, run, most_ms, waits)
    }

    pub(super) fn lease_turn(&self) -> Option<u64> {
        DrivenSession::lease_turn(&self.engine)
    }

    pub(super) fn pace_batches(&self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) -> Option<u64> {
        DrivenSession::pace_batches(&self.engine, wake)
    }

    pub(super) fn batch_turn(&self) -> bool {
        DrivenSession::batch_turn(&self.engine)
    }

    pub(super) fn end_paced_batches(&self) {
        DrivenSession::end_paced_batches(&self.engine);
    }

    pub(super) fn watch_lease(&self, lease: std::task::Waker) {
        DrivenSession::watch_lease(&self.engine, lease);
    }

    pub(super) fn end(&self, run: DrivenRun) {
        DrivenSession::end(&self.engine, run);
    }
}

#[cfg(feature = "program-driver")]
impl Drop for Driver {
    fn drop(&mut self) {
        DrivenSession::end(&self.engine, self.run);
    }
}

/// What holds this engine, as a host of zenoh-ext's entities keeps it (`advanced_host`).
#[cfg(feature = "advanced-host")]
pub(super) type Hold = EngineHold<Session<links::Links, SessionClock>>;

/// A session on the cooperative engine: the drive that closes it when it is dropped, and the
/// turns that send its keep-alives beside its read.
pub(super) struct CoopSession {
    /// The thread the session autoconnects on for its life: declared first, so the thread, which
    /// holds the engine, ends before the keep-alives stop and the drive closes the session. `None`
    /// for a session that autoconnects to nobody, and for one its driver turns over the program's
    /// transport, which finds what its turns bring up and holds no window on the host's clock.
    _connecting: Option<Connecting>,
    /// Dropped before the drive: the keep-alives stop before the drive closes the session. `None`
    /// for a session opened for a driver of the program's, whose driver makes the keep-alives'
    /// turns.
    lease: Option<LeaseTurns>,
    drive: CoopDrive<links::Links, SessionClock>,
    /// The policies the session runs under, as its open resolved them and the engine holds them.
    policy: SessionPolicy,
    /// The rules of `qos/publication`, as the open compiled them (`PlannedOpen::session`).
    publication_qos: PublicationQos,
    /// The runtime admin space the document enables (`adminspace/enabled`), declared once the
    /// session stands ([`CoopSession::host_admin_space`]); `None` where it does not.
    admin_space: Option<wz_capi_coop::admin_space::AdminSpace>,
    /// The role the node opened as, which its lifecycle queries' keys name.
    #[cfg(feature = "session-lifecycle")]
    whatami: wz_session_core::WhatAmI,
    /// Whether the node hosts its lifecycle queries ([`CoopSession::host_session_lifecycle`]).
    #[cfg(feature = "session-lifecycle")]
    hosts_lifecycle: std::sync::atomic::AtomicBool,
    /// The row of each entity the session declared, by the id the API names it by: the engine
    /// names an entity by its row and the wire by its id ([`SessionApi::entity_id_of`]), and an
    /// undeclaration is handed the id.
    rows: Mutex<HashMap<Id, EntityRow>>,
    /// Which large payloads the session copies into its provider, as the open compiled it.
    #[cfg(all(feature = "unstable", feature = "shared-memory"))]
    shm_promotion: ShmPromotion,
    /// The peer keys the session's public-key authentication admits: the one set every link's
    /// method reads, shared with the engine, so a key added here is admitted from the next
    /// handshake on ([`CoopSession::add_pubkey`]). `None` for a session whose document names no
    /// identity, whose links run no public-key authentication.
    #[cfg(feature = "internal")]
    peer_keys: Option<wz_auth::pubkey::PubKeyLookup>,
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
        #[cfg(feature = "program-driver")] turned_by: super::TurnedBy,
    ) -> ZResult<(Self, ZenohId)> {
        let expanded = config.0.clone().expanded();
        let mode = expanded.mode();
        let zid = expanded.id();
        let role = open_document::role_of(mode);
        let stated = StatedEndpoints {
            connect: open_document::connect_endpoints(&expanded, mode)?.into(),
            listen: Default::default(),
        };
        let document = open_document::document_of(&expanded, role, &zid)?;
        open_document::refuse_repeated_ids(&document)?;
        let text = SecretText::of(&document);
        let mut plan =
            OpenPlan::resolve_under::<ZenohCoop>(role, stated, Some(text.expose()), |_| snapshot)
                .map_err(open_document::refusal_error)?;
        // Refused after the document is read, so a router's document that no engine opens is
        // refused in upstream's words first, as upstream's runtime refuses it before it runs any
        // role.
        refuse_unrouted_router(mode, CoopBuild::CARRIES.router_node)?;
        // What the program's transport cannot carry is refused before anything is bound or
        // dialled, as the other ABIs refuse it.
        #[cfg(feature = "app-transport")]
        if config.transport().is_some() {
            refuse_uncarried_by_the_transport(&plan)?;
        }
        plan.refuse_uncarried_south(role, CoopBuild::CARRIES.router_node)
            .map_err(open_document::refusal_error)?;
        open_document::refuse_unmapped::<ZenohCoop>(&plan.ignored, &document, SESSION_REACH)?;
        plan.admit_process_limits()
            .map_err(open_document::refusal_error)?;
        // The engine says which endpoint did not answer by its row, and upstream names the list
        // it was told to dial: an open that was only to dial says so in upstream's words.
        // A listener it could not bind it names by its row, which upstream names in the words of
        // the listener's link.
        let scope = OpenScope {
            dialled: (!plan.connect.is_empty() && plan.listen.is_empty() && plan.groups.is_empty())
                .then(|| open_document::peers_text(&expanded, mode)),
            listen: plan.listen.to_vec(),
            listen_deadline: plan.listen_phase.policy.budget.deadline().is_some(),
        };
        // What the open says it could not connect to where its connect phase is out of time.
        let bounded = plan
            .dial
            .policy
            .budget
            .deadline()
            .map(|_| open_document::peers_text(&expanded, mode));
        // The rows of its endpoints are the engine's from here.
        plan = wz_capi_coop::open_plan::tried_once_first(plan);
        // What the session's scouting reads of the plan once the session is open: the nodes it
        // autoconnects to and the window its open waits for them, as upstream's runtime starts
        // its scouting beside the open.
        let scouting = ScoutedPlan::of(&plan);
        let choices = CoopChoices {
            tx_queue: TxQueueConf::of_snapshot(&plan.session_policy, &plan.session_limits),
            idle_wait_ms: READ_WAIT_MS,
            // Upstream's peer ends what it sends every new peer with the initial interest's Final.
            initial_final: wz_capi_coop::InitialFinal::EVERY_PEER_LINK,
            reply_keys: ReplyKeyDialect::Zenoh,
            // Upstream's wire, where zenoh and zenoh-pico write an act apart.
            wire_dialect: wz_session_core::wire_dialect::WireDialect::Zenoh,
            // Upstream's session tells its own tokens to its own liveliness subscribers and answers
            // its own liveliness gets with them.
            liveliness_to_self: Some(wz_capi_coop::LivelinessToSelf::EachKey),
            // The word of the session's time base, which its assembly sets (`Session::assemble_timed`).
            clock_moves: None,
            // Upstream sends the keep-alives from each link's transmit task, apart from the task
            // that calls the callbacks, so a callback that blocks does not starve the lease.
            lease_beside_read: Some(LeaseBesideRead),
        };
        // The time base the configuration hands, which the session's clock reads and its word is
        // watched from, and the program's transport: the links are made over that clock as the
        // engine is assembled, of the plan's certificate material, which the engine's config does
        // not carry and is taken out of the plan before the plan is made into that config.
        #[cfg(feature = "time-base")]
        let time_base = config
            .time_base()
            .map(crate::api::time_base::TimeBase::hold);
        #[cfg(not(feature = "time-base"))]
        let time_base = None;
        #[cfg(feature = "app-transport")]
        let app_transport = config.transport();
        let host_plan = links::HostPlan::take(&mut plan);
        // A session its driver turns over the program's transport is opened only as far as its
        // first dial is begun: the program's stack moves only while the program runs, so the
        // driver's turns complete the handshake, and no thread of the library's waits for it.
        #[cfg(all(feature = "app-transport", feature = "program-driver"))]
        let program_turns = config.transport().is_some() && turned_by == super::TurnedBy::Driver;
        #[cfg(not(all(feature = "app-transport", feature = "program-driver")))]
        let program_turns = false;
        // The key ids the configuration's `zext/key-ids` states, which a link names keys by where
        // its form says so. The plan's document is zenoh's configuration alone, so they are read
        // off the member. A build without the capability hands none, and the engine refuses any
        // form but `declared` rather than open a session that names its keys otherwise.
        // Read before the plan's config takes this one's name.
        #[cfg(feature = "internal")]
        let handshake_offer = config.handshake_offer();
        #[cfg(feature = "shared-key-ids")]
        let key_ids = OpenKeyIds::new(config.resolve_key_ids()?);
        #[cfg(not(feature = "shared-key-ids"))]
        let key_ids = OpenKeyIds::none();
        // The texts the open is handed views of, made of the plan before its factory takes it.
        let dial_texts = wz_capi_coop::open_plan::engine_texts(&plan.connect);
        let listen_texts = wz_capi_coop::open_plan::engine_texts(&plan.listen);
        let groups = plan.groups.clone();
        let runtime_limits = plan.runtime_limits;
        let PlannedOpen {
            config,
            asks,
            limits,
            policy,
            session,
            admin_space,
        } = PlannedOpen::of(plan, choices).map_err(|refused| match refused {
            PlanNotOpened::Refused(refusal) => open_document::refusal_error(refusal),
            // A router, or a peer or a client that keeps its south apart, routes between its
            // faces, and what its router does not carry is not left to the session beside it.
            PlanNotOpened::NotOnNode(ask) => node_refusal(ask),
            other => zerror!("this configuration cannot be opened: {other:?}").into(),
        })?;
        // The space is the session's under the role its config opens it as.
        let whatami = config.whatami;
        #[cfg(feature = "internal")]
        let peer_keys = asks.pubkey.as_ref().map(|auth| auth.lookup().clone());
        #[cfg(feature = "internal")]
        let asks = wz_capi_coop::OpenAsks {
            handshake_offer: Some(handshake_offer),
            ..asks
        };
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
        // The arena in the system's fresh pages: reserved whole here and resident only as the
        // session writes it (docs/design/coop-zenoh-c-open-memory.md).
        let until = if program_turns {
            wz_capi_coop::OpenUntil::DialBegun
        } else {
            wz_capi_coop::OpenUntil::LinkUp
        };
        // The open reads the endpoints' texts as views of the plan's, which outlive it.
        let dial_views: Vec<_> = dial_texts
            .iter()
            .map(|text| wz_capi_coop::open_source::RowText::of(text))
            .collect();
        let listen_views: Vec<_> = listen_texts
            .iter()
            .map(|text| wz_capi_coop::open_source::RowText::of(text))
            .collect();
        let group_views: Vec<_> = groups
            .iter()
            .map(|join| join.with_endpoint(String::as_str))
            .collect();
        // The parts of the session's links, where the open keeps them until it makes the links.
        let mut parts = core::mem::MaybeUninit::uninit();
        let mut config_at = core::mem::MaybeUninit::uninit();
        let mut input = core::mem::MaybeUninit::uninit();
        let engine = Session::assemble_timed(
            (TimedLinks {
                time_base,
                host: host::clock(),
                links: links::Made {
                    plan: &host_plan,
                    #[cfg(feature = "transport_ws")]
                    accept_pending: config.accept_pending,
                    #[cfg(feature = "app-transport")]
                    limits: &limits,
                    #[cfg(feature = "app-transport")]
                    transport: app_transport,
                },
            })
            .clocked(&mut parts)?,
            host::entropy(),
            wz_capi_coop::open_source::OpenInput::of(
                config,
                asks,
                &mut config_at,
                &limits,
                &dial_views,
                &listen_views,
            )
            .joining(&group_views)
            .written_at(&mut input),
            &policy,
            key_ids,
            wz_capi_coop::arena::OpenStorage {
                memory: wz_capi_coop::arena::AnyMemory::of(&wz_capi_coop::arena::HostPages),
                plan: wz_capi_coop::arena::PlanFrom::config(),
            },
        )
        .and_then(|engine| Session::open_assembled_until(engine, until));
        let engine = engine.map_err(|error| open_error(error, scope))?;
        let drive = Session::into_drive(engine);
        // The session declares its subscribers and publishers under the configuration's
        // aggregates, as upstream's session reads `aggregation/*` at its open, before the
        // application can declare anything.
        if !drive
            .engine_ref()
            .set_declaration_aggregation(session.aggregation.clone())
        {
            return Err(zerror!("the session closed before it took its aggregates").into());
        }
        // A session the program's driver turns is armed for it as it is handed over
        // (`Self::hand_to_driver`): no task of the library's reads it.
        #[cfg(feature = "program-driver")]
        let lease = match turned_by {
            super::TurnedBy::Library => Some(start_turns(&drive)?),
            super::TurnedBy::Driver => None,
        };
        #[cfg(not(feature = "program-driver"))]
        let lease = Some(start_turns(&drive)?);
        let connecting = if program_turns {
            None
        } else {
            wz_capi_coop::scout::scouted::start_on_session_clock::<host::Multicast, _, _, _>(
                scouting,
                &policy,
                drive.engine_hold(),
            )
            .map_err(|refused| not_started(refused, bounded))?
        };
        let zid = ZenohId::try_from(drive.engine_ref().session_zid().as_slice())
            .map_err(|error| zerror!("the engine's zid is not one zenoh holds: {error}"))?;
        let admin_space = admin_space.map(|statement| {
            wz_capi_coop::admin_space::AdminSpace::new(
                drive.zid(),
                whatami,
                env!("CARGO_PKG_VERSION"),
                statement.read,
                statement.metadata_json,
                statement.config_json,
                &runtime_limits,
            )
        });
        Ok((
            Self {
                _connecting: connecting,
                lease,
                drive,
                policy,
                publication_qos: session.publication_qos,
                admin_space,
                #[cfg(feature = "session-lifecycle")]
                whatami,
                #[cfg(feature = "session-lifecycle")]
                hosts_lifecycle: std::sync::atomic::AtomicBool::new(false),
                rows: Mutex::new(HashMap::new()),
                #[cfg(all(feature = "unstable", feature = "shared-memory"))]
                shm_promotion: session.shm_promotion,
                #[cfg(feature = "internal")]
                peer_keys,
            },
            zid,
        ))
    }

    /// The axes the handshake of each face of a link that stands settled, beside its peer's zid
    /// (`wz_capi_coop::Session::negotiated_axes`).
    #[cfg(feature = "internal")]
    pub(super) fn negotiated_axes(
        &self,
    ) -> Vec<(ZenohId, wz_session_core::handshake_axes::NegotiatedAxes)> {
        self.drive
            .engine_ref()
            .negotiated_axes()
            .into_iter()
            .filter_map(|(zid, axes)| Some((ZenohId::try_from(zid.as_slice()).ok()?, axes)))
            .collect()
    }

    /// Admit the peer whose RSA public key is `public_key_pem` (PKCS#1) on the links the session
    /// takes from the next handshake on, as upstream's `AuthPubKey::add_pubkey` adds to the set its
    /// test door hands out (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `pub fn get_auth_handle_unicast(&self) -> Arc<Auth> {`). A key the set holds already is
    /// admitted as it was. Refused for a session that runs no public-key authentication, whose
    /// upstream test door finds no method to add to, and for text that is no such key.
    #[cfg(feature = "internal")]
    pub(super) fn add_pubkey(&self, public_key_pem: &str) -> ZResult<()> {
        use wz_auth::pubkey::rsa::{pkcs1::DecodeRsaPublicKey, RsaPublicKey};

        let Some(peer_keys) = &self.peer_keys else {
            return Err(zerror!(
                "the session runs no public-key authentication: its configuration names no \
                 identity (`transport/auth/pubkey`), so it has no set of peer keys"
            )
            .into());
        };
        let key = RsaPublicKey::from_pkcs1_pem(public_key_pem)
            .map_err(|error| zerror!("not a PKCS#1 RSA public key: {error}"))?;
        peer_keys.add_pubkey(key);
        Ok(())
    }

    /// Which large payloads the session copies into its provider, as the open compiled it.
    #[cfg(all(feature = "unstable", feature = "shared-memory"))]
    pub(super) fn shm_promotion(&self) -> ShmPromotion {
        self.shm_promotion
    }

    pub(super) fn is_closed(&self) -> bool {
        self.drive.is_closed()
    }

    /// Whether the calling thread is inside a call one of the session's links makes into the
    /// program's transport, where the session takes nothing of it and a wait for it is a wait for
    /// the thread itself (`wz_capi_coop::Shut::InCall`).
    #[cfg(feature = "app-transport")]
    pub(super) fn is_in_program_call(&self) -> bool {
        self.drive.engine_ref().is_in_program_call()
    }

    /// Stop the keep-alives and the read and close the links: the close returns once the read's
    /// driver, a task or the read task, has ended its run. Closing a closed session is no error.
    pub(super) fn close(&self) {
        if let Some(lease) = &self.lease {
            lease.stop();
        }
        self.drive.close();
    }

    /// Hand the session to the driver its open was for: its read armed for that driver, as
    /// `start_turns` arms it for the library's tasks. From here nothing of the library reads the
    /// session.
    #[cfg(feature = "program-driver")]
    pub(super) fn hand_to_driver(&self) -> ZResult<Driver> {
        let run = self
            .drive
            .engine_ref()
            .arm_driven_reader()
            .map_err(|refused| zerror!("the session was not armed for its driver: {refused:?}"))?;
        Ok(Driver {
            engine: SeatTurns(self.drive.engine_hold().clone()),
            run,
        })
    }

    pub(super) fn policy(&self) -> &SessionPolicy {
        &self.policy
    }

    /// Declare the runtime admin space the open enabled, as the engine's own space answers it:
    /// its queryables (`AdminSpace::queryables`), upstream's `@/<zid>/<whatami>/**` first, each
    /// query answered under the read permission, the metadata and the document `config` holds at
    /// that query, which the space's own `config/**` writes change, as upstream's runtime reads
    /// them there (`zenoh/src/net/runtime/adminspace.rs` @
    /// `if !conf.adminspace.permissions().read {`), and the plugins started on the node at that
    /// query, each with what it answers of its own part of the space. The session is held weakly,
    /// as the queryable lives in it. A session whose open did not enable the space declares
    /// nothing.
    pub(super) fn host_admin_space(
        &self,
        config: crate::api::config::Notifier<zenoh_config::ExpandedConfig>,
        #[cfg(feature = "plugins")] plugins: crate::api::plugins::PluginsStatus,
    ) {
        use wz_capi_coop::admin_space::AdminStated;
        use wz_capi_port::{EngineHolder, ListenerAsk, QblId, QueryRow, QueryableSink};
        use wz_session_core::query_sink::QueryRef;

        let Some(space) = self.admin_space.clone() else {
            return;
        };
        type Held = wz_capi_coop::EngineHold<Session<links::Links, SessionClock>>;
        let queryables = space.queryables();
        let session = <Held as EngineHolder>::downgrade(self.drive.engine_hold());
        let answer = move |query: &QueryRef<'_>, row: QueryRow, _queryable: QblId| {
            let statement = crate::api::runtime_admin::statement_of(&config);
            // A session that is gone answers nothing.
            if let Some(engine) = <Held as EngineHolder>::upgrade(&session) {
                #[cfg(feature = "plugins")]
                let records = plugins.records(query.keyexpr);
                let stated = AdminStated {
                    read: statement.read,
                    metadata_json: &statement.metadata_json,
                    config_json: &statement.config_json,
                    #[cfg(feature = "plugins")]
                    plugins: &records,
                    #[cfg(not(feature = "plugins"))]
                    plugins: &[],
                };
                let _ = space.answer_stated(&*engine, query, row, stated);
            }
        };
        let answers = std::iter::repeat_n(answer, queryables.len());
        for ((key, complete), answer) in queryables.into_iter().zip(answers) {
            let declared = SessionApi::declare_entity_on_wire(
                self.drive.engine_ref(),
                &key,
                port_glue::wire_key_of(0, None),
                None,
                ListenerAsk::queryable(
                    port_glue::engine_locality(Locality::Any),
                    complete,
                    false,
                    QueryableSink::shared(answer),
                ),
            );
            if let Err(refused) = declared {
                tracing::error!("Unable to serve the admin space: {refused}");
            }
        }
    }

    /// Host the lifecycle queries of the node under `policy`, a queryable on each of their key
    /// expressions as the node's own, which its close ends. A node whose policy holds no key of its
    /// zid hosts them and refuses every sealed command, saying why.
    #[cfg(feature = "session-lifecycle")]
    pub(super) fn host_session_lifecycle(
        &self,
        policy: crate::api::session_lifecycle::LifecyclePolicy,
    ) -> ZResult<crate::api::session_lifecycle::HostedLifecycle> {
        use std::sync::atomic::Ordering;

        use wz_capi_coop::lifecycle::{SessionLifecycle, COMPLETE};
        use wz_capi_port::{ListenerAsk, QueryRow, QueryableSink};
        use wz_open_plan::lifecycle_seal::{
            lifecycle_reset_seed_from_os_entropy, lifecycle_seal_from_os_entropy,
            LifecycleSealError,
        };
        use wz_session_core::query_sink::QueryRef;

        // Read before the node is marked, so a refused host leaves it free to be asked again.
        let seed = lifecycle_reset_seed_from_os_entropy()
            .map_err(|error| zerror!("no entropy for the table of the resets taken: {error}"))?;
        let zid = wz_session_core::zid_hex::zid_to_zenoh_hex(&self.drive.zid());
        let seal = match policy.node_key {
            None => Err(String::from("the node was given no key of its zid")),
            Some(key) => match lifecycle_seal_from_os_entropy(&zid, &policy.grants, key) {
                Ok(seal) => Ok(seal),
                Err(error @ LifecycleSealError::Entropy(_)) => {
                    return Err(zerror!("{error}").into());
                }
                Err(error) => Err(error.to_string()),
            },
        };
        if self.hosts_lifecycle.swap(true, Ordering::Relaxed) {
            return Err(zerror!("the node hosts its lifecycle queries already").into());
        }
        let queries =
            SessionLifecycle::new(self.drive.engine_hold(), self.whatami, policy.grants, seed);
        let (queries, unsealed) = match seal {
            Ok(seal) => (queries.with_seal(seal), None),
            Err(why) => (queries, Some(why)),
        };
        let key_exprs = queries.patterns();
        let queries = std::sync::Arc::new(queries);
        for key in &key_exprs {
            let queries = std::sync::Arc::clone(&queries);
            let sink = QueryableSink::shared(move |query: &QueryRef<'_>, row: QueryRow, _| {
                if let Some(answered) = queries.answer(query, row) {
                    tracing::debug!("lifecycle query {}: {answered:?}", query.keyexpr);
                }
            });
            SessionApi::declare_entity_on_wire(
                self.drive.engine_ref(),
                key,
                port_glue::wire_key_of(0, None),
                None,
                ListenerAsk::queryable(
                    port_glue::engine_locality(Locality::Any),
                    COMPLETE,
                    false,
                    sink,
                ),
            )
            .map_err(|refused| {
                zerror!("the lifecycle queries on {key} are not hosted: {refused}")
            })?;
        }
        Ok(crate::api::session_lifecycle::HostedLifecycle {
            key_exprs,
            unsealed,
        })
    }

    /// The quality of service `qos/publication` sets for a publication on `key_expr`, from the
    /// rules the open compiled ([`port_glue::publisher_qos_overwrite`]): what a put, a delete and
    /// a publisher's declaration write over what the application states, as upstream's builders
    /// do (`zenoh/src/api/builders/publisher.rs` @
    /// `pub(crate) fn apply_qos_overwrites(self) -> Self {`).
    pub(super) fn publisher_qos_overwrite(&self, key_expr: &str) -> PublisherQoSConfig {
        port_glue::publisher_qos_overwrite(&self.publication_qos, key_expr)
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

    /// Declare `keyexpr` on the session: `None` once
    /// the engine has no entity id left, which names the key whole.
    pub(super) fn acquire_keyexpr(&self, keyexpr: &str) -> ZResult<Option<PrefixHold>> {
        match SessionApi::acquire_keyexpr_id(self.drive.engine_ref(), keyexpr) {
            Ok((hold, expr_id)) => Ok(Some(PrefixHold {
                expr_id,
                row: hold.row().map(|row| row.to_bits()),
            })),
            Err(wz_capi_port::Refusal::NoEntityId) => Ok(None),
            Err(refused) => {
                Err(zerror!("the engine refused a key expression declaration: {refused}").into())
            }
        }
    }

    /// The key expression declarations the session holds, `(id, key)` in declaration order.
    #[cfg(test)]
    pub(super) fn keyexpr_declarations(&self) -> Vec<(zenoh_protocol::core::ExprId, String)> {
        self.drive.engine_ref().keyexpr_declarations()
    }

    /// Whether the engine holds the write filter `id`, through the port.
    #[cfg(test)]
    pub(super) fn write_filter_active(&self, id: Id) -> bool {
        SessionApi::write_filter_active(self.drive.engine_ref(), id)
    }

    /// Ask the get `order` names of the engine through the port, with `callback` for its
    /// replies.
    #[cfg(test)]
    pub(super) fn port_get(
        &self,
        order: &wz_capi_port::GetOrder<'_>,
        callback: wz_capi_port::ReplyCallback,
    ) -> Result<usize, wz_capi_port::Refusal> {
        SessionApi::issue_get(self.drive.engine_ref(), order, None, callback)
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
    /// destination allows. A put whose
    /// payload is a buffer of shared memory, or one its promotion copies into the provider, is sent
    /// as the buffer: its descriptor to a peer that negotiated shared memory, its bytes to any
    /// other, and the buffer to a subscriber of the session. The payload is taken out of the
    /// publication, which holds no reference to the buffer while those subscribers are called.
    pub(super) fn publish(&self, mut publication: Publication<'_>) -> ZResult<()> {
        let payload = std::mem::take(&mut publication.payload);
        let publication = &publication;
        let attachment = port_glue::attachment_bytes(publication);
        let mut options = port_glue::publish_options(publication, attachment.as_deref());
        // A publication the caller gave no time takes the node's where the role stamps, before it
        // is routed, as upstream's session gives a put or a delete its time
        // (`zenoh/src/api/session.rs` @ `let timestamp = timestamp.or_else(|| self.0.runtime.new_timestamp());`).
        if options.timestamp.is_none() {
            if let Some(timestamp) = self.drive.engine_ref().node_clock().view().stamp() {
                options.set_timestamp(timestamp);
            }
        }
        let wire = port_glue::wire_key(publication);
        let engine = self.drive.engine_ref();
        #[cfg(feature = "shared-memory")]
        let payload = match port_glue::put_buffer(payload, publication, || {
            SessionApi::has_shm_peer(engine)
        }) {
            Ok(handle) => {
                let answer = SessionApi::publish_shm_on_wire_all(
                    engine,
                    publication.key,
                    &wire,
                    handle,
                    &options,
                );
                return port_glue::publish_answer(
                    answer,
                    self.policy.send_without_link(),
                    publication,
                );
            }
            Err(payload) => payload,
        };
        let answer = SessionApi::publish_on_wire_all(
            engine,
            publication.key,
            &wire,
            &payload.to_bytes(),
            &options,
        );
        port_glue::publish_answer(answer, self.policy.send_without_link(), publication)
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
            #[cfg(feature = "unstable")]
            timestamps,
        } = subscription;
        let wire = port_glue::wire_key_of(scope, suffix);
        let declared = SessionApi::declare_entity_on_link_set(
            self.drive.engine_ref(),
            key,
            wire,
            links,
            None,
            wz_capi_port::ListenerAsk::subscriber(
                port_glue::engine_locality(origin),
                port_glue::subscriber_sink(
                    callback,
                    notifier,
                    #[cfg(feature = "unstable")]
                    timestamps,
                ),
            ),
        )
        .map_err(|refused| zerror!("the engine refused a subscriber: {refused}"))?;
        self.keep_row(declared.id, "subscriber")
    }

    /// Declare the publisher `publisher` says: the engine keeps a filter of the subscribers
    /// matching its key, the session's own counted unless the publisher writes to its peers alone,
    /// and asks the peers behind its links for theirs as upstream's declaration does, unless the
    /// publisher writes to the session itself. Its data goes by the put path, each put stating its
    /// own links, retry and form. The id is released by [`Self::undeclare_publisher`].
    pub(super) fn declare_publisher(&self, publisher: PublisherDeclaration<'_>) -> ZResult<Id> {
        let PublisherDeclaration {
            key,
            scope,
            suffix,
            destination,
            links,
        } = publisher;
        let wire = port_glue::wire_key_of(scope, suffix.clone());
        let declared = SessionApi::declare_write_filter_on_link_set(
            self.drive.engine_ref(),
            wz_capi_port::FilterOrder {
                plane: wz_capi_port::FilterPlane::Subscribers,
                keyexpr: key,
                wire: &wire,
                ask: port_glue::interest_ask(scope, suffix.as_deref(), destination),
                destination: port_glue::engine_locality(destination),
                schema: None,
            },
            links,
        )
        .map_err(|refused| zerror!("the engine refused a publisher: {refused}"))?;
        // A filter's id is the 32 bits an `Id` holds.
        Ok(declared.id)
    }

    /// Let go of the publisher `id`: the engine retracts its interest once no other publisher on
    /// the key holds it.
    pub(super) fn undeclare_publisher(&self, id: Id) {
        SessionApi::undeclare_write_filter(self.drive.engine_ref(), id);
    }

    /// Tell `callback` whether anything `kind` counts matches `key` among the declarations
    /// `destination` admits, now if it does and each time that changes, until
    /// [`Self::undeclare_matching_listener`] is called with the id returned. `notifier` is let go
    /// with the callback.
    pub(super) fn declare_matching_listener(
        &self,
        kind: MatchingStatusType,
        key: &str,
        destination: Locality,
        callback: Callback<MatchingStatus>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<Id> {
        let id = SessionApi::declare_matching_listener_in(
            self.drive.engine_ref(),
            port_glue::plane_of(kind),
            key,
            port_glue::matching_sink(callback, notifier),
            port_glue::engine_locality(destination),
        )
        .map_err(|refused| zerror!("the engine refused a matching listener: {refused}"))?;
        match Id::try_from(id) {
            Ok(id) => Ok(id),
            Err(_) => {
                SessionApi::undeclare_matching_listener(self.drive.engine_ref(), id);
                bail!("the engine numbered a matching listener {id}, more than an id holds")
            }
        }
    }

    /// Stop the matching listener `id` and let go of its callback.
    pub(super) fn undeclare_matching_listener(&self, id: Id) {
        SessionApi::undeclare_matching_listener(self.drive.engine_ref(), u64::from(id));
    }

    /// Tell `callback` what the peers of the session's links declare and retract of `kind` on a
    /// key that intersects `key` (every key with none), until [`Self::undeclare_decl_watch`] is
    /// called with the word returned. `notifier` is let go with the callback.
    #[cfg(feature = "declaration-watch")]
    pub(super) fn declare_decl_watch(
        &self,
        kind: crate::api::declaration_watch::DeclarationKind,
        key: Option<&str>,
        callback: Callback<crate::api::declaration_watch::DeclarationEvent>,
        notifier: Option<SyncGroupNotifier>,
    ) -> ZResult<u64> {
        port_glue::declare_decl_watch(self.drive.engine_ref(), kind, key, callback, notifier)
    }

    /// Stop the declaration watch `row` names and let go of its callback.
    #[cfg(feature = "declaration-watch")]
    pub(super) fn undeclare_decl_watch(&self, row: u64) {
        port_glue::undeclare_decl_watch(self.drive.engine_ref(), row)
    }

    /// Whether anything `kind` counts matches `key` among the declarations `destination`
    /// admits, read now.
    pub(super) fn matching_status(
        &self,
        kind: MatchingStatusType,
        key: &str,
        destination: Locality,
    ) -> ZResult<bool> {
        SessionApi::matching_status(
            self.drive.engine_ref(),
            port_glue::plane_of(kind),
            key,
            port_glue::engine_locality(destination),
        )
        .ok_or_else(|| zerror!("the engine has no matching status for {kind:?}").into())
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
            zid,
            #[cfg(feature = "unstable")]
            timestamps,
            #[cfg(all(feature = "unstable", feature = "shared-memory"))]
            shm_promoter,
            ..
        } = queryable;
        let wire = port_glue::wire_key_of(scope, suffix);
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
            wz_capi_port::ListenerAsk::queryable(
                port_glue::engine_locality(origin),
                complete,
                false,
                query_glue::queryable_sink(
                    self.drive.engine_hold(),
                    callback,
                    notifier,
                    zid,
                    #[cfg(feature = "unstable")]
                    timestamps,
                    #[cfg(all(feature = "unstable", feature = "shared-memory"))]
                    promotion,
                ),
            ),
        )
        .map_err(|refused| zerror!("the engine refused a queryable: {refused}"))?;
        self.keep_row(declared.id, "queryable")
    }

    /// Stop the queries to the queryable `id` and let go of what it keeps; returns at once, beside
    /// a callback of it that runs on another thread, as upstream's undeclare waits only where it is
    /// asked to (`zenoh/src/api/queryable.rs` @ `if self.wait_callbacks {`).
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

    /// Declare the querier `querier` says: the engine keeps a filter of the queryables on its key
    /// and asks the peers behind its links for theirs as upstream's declaration does
    /// (`zenoh/src/api/session.rs` @
    /// `options: InterestOptions::KEYEXPRS + InterestOptions::QUERYABLES,`), unless the querier asks
    /// the session itself: a peer tells a node beyond it what it holds only where it was asked, and
    /// the admin space of each lists the querier by its interest. Each get of it is asked as the
    /// session's own is ([`Self::query`]), with the querier's destination, links and target, and no
    /// filter holds one back. The id is released by [`Self::undeclare_querier`].
    pub(super) fn declare_querier(&self, querier: QuerierDeclaration<'_>) -> ZResult<Id> {
        let QuerierDeclaration {
            key,
            scope,
            suffix,
            destination,
            links,
        } = querier;
        let wire = port_glue::wire_key_of(scope, suffix.clone());
        let declared = SessionApi::declare_write_filter_on_link_set(
            self.drive.engine_ref(),
            wz_capi_port::FilterOrder {
                plane: wz_capi_port::FilterPlane::Queryables {
                    complete_required: false,
                },
                keyexpr: key,
                wire: &wire,
                ask: port_glue::interest_ask(scope, suffix.as_deref(), destination),
                destination: port_glue::engine_locality(destination),
                schema: None,
            },
            links,
        )
        .map_err(|refused| zerror!("the engine refused a querier: {refused}"))?;
        // A filter's id is the 32 bits an `Id` holds.
        Ok(declared.id)
    }

    /// Let go of the querier `id`: the engine retracts its interest. Its gets are ended by their
    /// owner ([`Self::cancel_gets_of`]).
    pub(super) fn undeclare_querier(&self, id: Id) {
        SessionApi::undeclare_write_filter(self.drive.engine_ref(), id);
    }

    /// End every get `owner` asked that is still under way, without waiting for their callbacks.
    pub(super) fn cancel_gets_of(&self, owner: GetsOwner) {
        SessionApi::cancel_gets_of(self.drive.engine_ref(), owner, false);
    }

    /// Announce a liveliness token on `key` to every peer, now and later, through the port's one
    /// entry, until [`Self::undeclare_liveliness_token`] is called with the id returned. The
    /// retraction names the token by its id alone, as upstream's does.
    pub(super) fn declare_liveliness_token(
        &self,
        key: &str,
        scope: zenoh_protocol::core::ExprId,
        suffix: Option<String>,
        links: Links,
    ) -> ZResult<Id> {
        let declared = SessionApi::declare_entity_on_link_set(
            self.drive.engine_ref(),
            key,
            port_glue::wire_key_of(scope, suffix),
            links,
            None,
            wz_capi_port::ListenerAsk::token(()),
        )
        .map_err(|refused| zerror!("the engine refused a liveliness token: {refused}"))?;
        self.keep_row(declared.id, "liveliness token")
    }

    /// Retract the liveliness token `id`, which tells the peers it is gone; returns at once.
    pub(super) fn undeclare_liveliness_token(&self, id: Id) {
        if let Some(row) = self.take_row(id) {
            SessionApi::undeclare_entity_detached(self.drive.engine_ref(), row);
        }
    }

    /// Take the changes of the liveliness tokens for what `subscription` says, the tokens already
    /// alive first where it asks for its history, until [`Self::undeclare_subscriber`] is called
    /// with the id returned, as the API undeclares every subscriber. A key is told once however
    /// many faces hold a token on it (`port_glue::liveliness_sink`).
    pub(super) fn declare_liveliness_subscriber(
        &self,
        subscription: LivelinessSubscription<'_>,
    ) -> ZResult<Id> {
        let LivelinessSubscription {
            key,
            scope,
            suffix,
            history,
            links,
            callback,
            notifier,
        } = subscription;
        let wire = port_glue::wire_key_of(scope, suffix);
        let declared = SessionApi::declare_entity_on_link_set(
            self.drive.engine_ref(),
            key,
            wire,
            links,
            None,
            wz_capi_port::ListenerAsk::liveliness_subscriber(
                history,
                port_glue::liveliness_sink(callback, notifier),
            ),
        )
        .map_err(|refused| zerror!("the engine refused a liveliness subscriber: {refused}"))?;
        self.keep_row(declared.id, "liveliness subscriber")
    }

    /// Ask which liveliness tokens are alive, as `request` says, of the peers on its links and of
    /// the session's own tokens: the engine's get of a snapshot, on the set of links it states.
    pub(super) fn liveliness_query(&self, request: LivelinessRequest<'_>) -> ZResult<()> {
        let (engine, links) = (self.drive.engine_ref(), request.links);
        query_glue::ask_liveliness(
            request,
            Box::new(move |key, wire, timeout_ms, token, reply| {
                let order = wz_capi_port::GetOrder {
                    links,
                    ..wz_capi_port::GetOrder::plain(
                        key,
                        wire,
                        wz_capi_port::GetOf::tokens(timeout_ms),
                    )
                };
                SessionApi::issue_get(engine, &order, token, reply)
            }),
        )
    }

    /// Tell `sink` each time a face or a link of one comes up or goes down, from now on, and with
    /// `history` first of the faces that stand, until [`Self::unwatch_faces`] is called with the id
    /// returned.
    #[cfg(feature = "unstable")]
    pub(super) fn watch_faces(&self, sink: FaceSink, history: bool) -> ZResult<u64> {
        self.drive
            .engine_ref()
            .watch_faces_with(port_glue::face_sink(sink), history)
            .map_err(|refused| zerror!("the engine refused a face watch: {refused}").into())
    }

    /// The transport of every established peer with the links under it, as the engine's
    /// connectivity lists them.
    #[cfg(feature = "unstable")]
    pub(super) fn faces(&self) -> Vec<crate::api::info::Face> {
        SessionApi::face_snapshots(self.drive.engine_ref())
            .iter()
            .filter_map(port_glue::face_of)
            .collect()
    }

    /// Stop the face watch `id` and let go of its sink.
    #[cfg(feature = "unstable")]
    pub(super) fn unwatch_faces(&self, id: u64) {
        SessionApi::unwatch_faces(self.drive.engine_ref(), id);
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
    /// beside a callback of it that runs on another thread, as upstream's undeclare waits for its
    /// callbacks only where it is asked to (`zenoh/src/api/subscriber.rs` @
    /// `if self.wait_callbacks {`), which the API's undeclaration does after this returns.
    pub(super) fn undeclare_subscriber(&self, id: Id) {
        if let Some(row) = self.take_row(id) {
            SessionApi::undeclare_entity_detached(self.drive.engine_ref(), row);
        }
    }

    /// The next timestamp off the node's clock, or `None` for a node that holds none.
    pub(super) fn node_timestamp(&self) -> Option<uhlc::Timestamp> {
        SessionApi::node_timestamp(self.drive.engine_ref())
            .as_ref()
            .and_then(port_glue::timestamp_from)
    }

    /// The wall clock's time the session's own clock tells, or `None` where it is the host's.
    pub(super) fn wall_time(&self) -> Option<uhlc::NTP64> {
        SessionApi::wall_ntp64(self.drive.engine_ref()).map(uhlc::NTP64)
    }

    /// What holds the engine, which a host of zenoh-ext's entities declares them on
    /// (`advanced_host`).
    #[cfg(feature = "advanced-host")]
    pub(super) fn engine_hold(&self) -> &Hold {
        self.drive.engine_hold()
    }

    /// The node's clock, reached without keeping the engine standing ([`CoopClock`]).
    #[cfg(any(feature = "internal", feature = "unstable"))]
    pub(super) fn clock(&self) -> CoopClock {
        CoopClock(EngineHold::downgrade(self.drive.engine_hold()))
    }

    /// The node's clock as the session lends it (`Session::hlc`): the reach of it, the identity
    /// its stamps carry and how far ahead of it a timestamp it is updated with may be; `None` for
    /// a node whose role does not stamp (`timestamping/enabled`), whose engine holds no clock.
    #[cfg(feature = "internal")]
    pub(super) fn lent_clock(&self) -> Option<(CoopClock, uhlc::ID, uhlc::NTP64)> {
        let view = self.drive.engine_ref().node_clock().view();
        let id = uhlc::ID::try_from(view.stamp_zid()?).ok()?;
        let delta = uhlc::NTP64(view.max_delta_word()?);
        Some((self.clock(), id, delta))
    }

    /// The locators the session listens on, as the engine lists them.
    #[cfg(any(feature = "unstable", feature = "internal"))]
    pub(super) fn listen_locators(&self) -> Vec<String> {
        SessionApi::listen_locators(self.drive.engine_ref())
    }
}

/// The node's clock of a session of this engine, which the engine keeps in its own place and lends
/// by a borrow of the engine: a reach of the engine that does not keep it standing, so a clock this
/// crate hands out (`NodeHlc`, the timestamp source's) reads it for the length of each use and
/// reads nothing once the engine is gone.
#[cfg(any(feature = "internal", feature = "unstable"))]
#[derive(Clone)]
pub(super) struct CoopClock(EngineHandle<Session<links::Links, SessionClock>>);

#[cfg(any(feature = "internal", feature = "unstable"))]
impl CoopClock {
    /// The next timestamp of the node's clock, with no stamping policy applied, as upstream's
    /// `Session::new_timestamp` reads its runtime's: `None` for a node whose role does not stamp
    /// and once the engine is gone.
    #[cfg(feature = "unstable")]
    pub(super) fn timestamp(&self) -> Option<uhlc::Timestamp> {
        let engine = self.0.upgrade()?;
        SessionApi::node_timestamp(&*engine)
            .as_ref()
            .and_then(port_glue::timestamp_from)
    }

    /// The next time word of the node's clock: `uhlc::HLC::new_timestamp`'s time.
    #[cfg(feature = "internal")]
    pub(super) fn next_word(&self) -> Option<u64> {
        self.0.upgrade()?.node_clock().view().next_word()
    }

    /// Update the node's clock with `remote`, a time word another clock made: `Some(false)` for
    /// one too far ahead of it, as `uhlc::HLC::update_with_timestamp` refuses it.
    #[cfg(feature = "internal")]
    pub(super) fn absorb_word(&self, remote: u64) -> Option<bool> {
        self.0.upgrade()?.node_clock().view().absorb_word(remote)
    }
}

/// Start a scout for the roles `what` names, on the group, the interfaces and the hop limit the
/// configuration states and nothing else of it, handing each Hello to `callback` as it arrives,
/// until what this returns is dropped: upstream's scout, which asks again in windows that double
/// and hands every answer on (`zenoh/src/api/scouting.rs` @
/// `let scout = Runtime::scout(&sockets, what, &addr, move |hello| {`), run on a thread of its own
/// where upstream runs a task. A Hello that names no role or an id of no length is left out, and so
/// is a locator that does not parse.
pub(super) fn start_scout(
    what: zenoh_protocol::core::WhatAmIMatcher,
    config: &Config,
    callback: crate::api::handlers::Callback<zenoh_config::wrappers::Hello>,
) -> ZResult<Box<dyn Send>> {
    use wz_open_plan::scouting_plan::ScoutingPlan;
    use wz_open_plan::zenoh_config::ZenohNodeConfig;

    let expanded = config.0.clone().expanded();
    // Upstream's scout asks nothing of the node it would be, so the document is read as a peer's,
    // which changes nothing the scout reads.
    let document = open_document::document_of(
        &expanded,
        open_document::role_of(WhatAmI::Peer),
        &expanded.id(),
    )?;
    let node = ZenohNodeConfig::from_json5(SecretText::of(&document).expose())
        .map_err(|error| zerror!("the configuration cannot be scouted with: {error:?}"))?
        .config;
    let asked = crate::api::scouting::roles_asked(what);
    let plan = ScoutingPlan::for_scout(&node, asked)
        .map_err(|error| zerror!("the configuration cannot be scouted with: {error:?}"))?;
    // The scout's snapshot, resolved from its configuration as an open resolves one.
    let policy = config.resolve_policies()?.policy;
    // A scout runs until it is dropped: its budget never passes.
    let ask = wz_capi_port::ScoutAsk::under(
        (plan.group, plan.port),
        plan.what(),
        None,
        u64::MAX,
        &policy,
    );
    let loopback = policy.multicast_loopback();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stopped = std::sync::Arc::clone(&stop);
    // In the span of the code that asked for the scout, as upstream's scout task is spawned in it.
    let caller = wz_platform::caller_span::CallerSpan::current();
    static SCOUT: wz_host_sync::ThreadRole = wz_host_sync::ThreadRole::new("zext-scout");
    let thread = SCOUT
        .builder()
        .spawn(move || {
            caller.in_scope(|| {
                let sockets = wz_capi_coop::scout::AskSockets {
                    interface: plan.interface.as_deref(),
                    of_locator: wz_capi_coop::scout::OfLocator::NO,
                    ttl: plan.ttl,
                    loopback,
                };
                let mut buffer = vec![0u8; wz_capi_coop::scout::DATAGRAM_BYTES];
                wz_capi_coop::scout::survey_until::<host::Multicast, _>(
                    &host::clock(),
                    ask,
                    sockets,
                    &mut buffer,
                    // A scout that is no session's answers no Scout, so it has none to pass over.
                    |_| {},
                    |hello| {
                        if let Some(hello) = hello_of(hello) {
                            callback.call(hello);
                        }
                        true
                    },
                    &|| stopped.load(std::sync::atomic::Ordering::Acquire),
                );
            })
        })
        .map_err(|error| zerror!("the scout cannot be started: {error}"))?;
    Ok(Box::new(ScoutThread {
        stop,
        thread: Some(thread),
    }))
}

/// A Hello as this crate tells it, or `None` for one whose id zenoh's own type does not hold.
fn hello_of(
    hello: &wz_session_core::scouting_host::ScoutedHello,
) -> Option<zenoh_config::wrappers::Hello> {
    use wz_session_core::WhatAmI as EngineWhatAmI;
    use zenoh_protocol::core::{Locator, ZenohIdProto};
    use zenoh_protocol::scouting::HelloProto;

    let whatami = match hello.whatami {
        EngineWhatAmI::Router => WhatAmI::Router,
        EngineWhatAmI::Peer => WhatAmI::Peer,
        EngineWhatAmI::Client => WhatAmI::Client,
    };
    let zid = ZenohIdProto::try_from(hello.zid.as_slice()).ok()?;
    let locators = hello
        .locators
        .iter()
        .filter_map(|text| Locator::try_from(text.as_str()).ok())
        .collect();
    Some(
        HelloProto {
            version: hello.version,
            whatami,
            zid,
            locators,
        }
        .into(),
    )
}

/// A scout's thread, stopped and waited for as it is dropped, so nothing reaches the callback
/// after: upstream's scout ends its task as it is dropped.
struct ScoutThread {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for ScoutThread {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(thread) = self.thread.take() {
            // A callback that panicked ended the thread already; there is nothing more to stop.
            let _ = thread.join();
        }
    }
}

/// Refuse `mode: "router"` to an engine whose build carries no node (`carries_node`, the
/// `router_node` of [`EngineBuild::CARRIES`]): its session would announce the role and forward
/// nothing between its faces, the silent fallback the refusals of the open exist against.
fn refuse_unrouted_router(mode: WhatAmI, carries_node: bool) -> ZResult<()> {
    // The rule is the open plan's, the one every surface refuses a router by; the words are this
    // API's.
    let role = open_document::role_of(mode);
    if wz_open_plan::open_plan::refuse_unrouted_router(role, carries_node).is_err() {
        bail!("`mode` = \"router\": this build of the cooperative engine carries no router");
    }
    Ok(())
}

/// Refuse an open of `plan` over the program's transport (`Config::set_transport`) for what the
/// transport cannot carry: a scout, whose search asks on the system's sockets the transport
/// replaces, and a locator that names no stream, a datagram's or a group's, which no port of this
/// crate is asked to open. A transport carries the links of a session or none of them, so the
/// open is refused rather than any of them made on the system's sockets.
#[cfg(feature = "app-transport")]
fn refuse_uncarried_by_the_transport(plan: &OpenPlan) -> ZResult<()> {
    use wz_session_core::app_link_table::{kind_for_locator, AppLinkKind};

    if plan.scouting.is_some() {
        bail!(
            "`scouting/multicast/enabled`: a session over the program's transport scouts on \
             nothing, as a scout asks on the system's sockets"
        );
    }
    let dialled = plan.connect.iter().map(|locator| (locator, false));
    let listened = plan
        .listen
        .iter()
        .chain(plan.groups.iter().map(|group| &group.endpoint))
        .map(|locator| (locator, true));
    for (locator, listen) in dialled.chain(listened) {
        let kind = kind_for_locator(locator, listen);
        if !matches!(
            kind,
            Some(AppLinkKind::StreamDial | AppLinkKind::StreamListen)
        ) {
            bail!(
                "`{}`: the program's transport carries streams alone, and this is none",
                wz_session_core::endpoint::ShownEndpoint(locator)
            );
        }
    }
    Ok(())
}

/// The refusal of a configuration that opens a node (a router, or a peer or a client that keeps
/// its south apart) and asks its router for `ask`, which the router does not carry: the session
/// beside the router is not left to do it instead.
fn node_refusal(ask: &str) -> zenoh_result::Error {
    zerror!("this configuration opens a node, whose router does not carry {ask} yet").into()
}

/// Why the start of a session's scouting and the hold of its open failed the open: in upstream's
/// words where its connect phase, over the endpoints `bounded` names, was out of time
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `Unable to connect to any of {:?}. Timeout!`).
fn not_started(refused: NotStarted, bounded: Option<String>) -> zenoh_result::Error {
    match (refused, bounded) {
        (NotStarted::ConnectTimedOut, Some(peers)) => {
            zerror!("Unable to connect to any of {}. Timeout!", peers).into()
        }
        (refused, _) => zerror!("the session's scouting did not start: {refused}").into(),
    }
}

/// What an open was to do, as far as its failure is said in upstream's words.
struct OpenScope {
    /// What the session was to dial, when that was all it was to do.
    dialled: Option<String>,
    /// The endpoints the session was to listen on, in the rows the engine names them by.
    listen: Vec<String>,
    /// Whether the bind phase had a deadline (`listen/timeout_ms` above zero).
    listen_deadline: bool,
}

/// An open that was carried out and failed: in upstream's words where the session could not bind
/// a listener or was only to dial and reached none of its endpoints, and by the engine's refusal
/// otherwise.
fn open_error(error: OpenError, scope: OpenScope) -> zenoh_result::Error {
    // A listener the stack could not bind. One of a protocol the stack opens no link of keeps the
    // engine's refusal, which says so, where upstream's words would say the address was at fault.
    let unbound = match error {
        OpenError::Listen(EndpointRefusal {
            endpoint: EndpointAt::Listen(row),
            why: Refusal::Link(why),
            ..
        }) if why != LinkOpenError::Unsupported => scope
            .listen
            .get(row)
            .and_then(|endpoint| open_document::listener_error(endpoint, scope.listen_deadline)),
        _ => None,
    };
    match (error, scope.dialled, unbound) {
        (_, _, Some(unbound)) => unbound,
        // A client whose lookup found no node within `scouting/timeout`, in upstream's words for
        // it (`zenoh/src/net/runtime/orchestrator.rs` @ `bail!("timeout")`).
        (
            OpenError::Unreachable(EndpointRefusal {
                why: Refusal::NoNodeFound | Refusal::ScoutNotSent | Refusal::ScoutSocketsLost,
                ..
            }),
            _,
            None,
        ) => zerror!("timeout").into(),
        (OpenError::Unreachable(_), Some(peers), None) => {
            zerror!("Unable to connect to any of {}! ", peers).into()
        }
        // The clock's own reason names the variable and the value it was told, as the tokio
        // engine's open says it.
        (OpenError::ClockRefused(refused), _, _) => zerror!("{refused}").into(),
        (error, _, _) => zerror!("the session could not be opened: {:?}", error).into(),
    }
}

#[cfg(test)]
mod tests {
    use zenoh_core::Wait;

    use crate::api::config::Config;

    // The sessions of these meet in the simulated world, over the program's transport, on its time
    // and turned by its driver. What the host itself decides is in `tests/system/`.
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod auth;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod callbacks;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod compression;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod gossip;
    #[cfg(all(
        feature = "unstable",
        feature = "internal",
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod handshake;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod interceptors;
    #[cfg(all(
        feature = "unstable",
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod known_tokens;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod lean_transport;
    #[cfg(all(
        feature = "unstable",
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod links;
    #[cfg(all(
        feature = "unstable",
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod multilink;
    #[cfg(all(
        feature = "unstable",
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod node_admin;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod own_puts;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod peer_admin;
    #[cfg(all(
        feature = "plugins",
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod plugins;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod program_calls;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod queries;
    #[cfg(all(
        feature = "unstable",
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod regions;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod router_clients;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod router_rules;
    #[cfg(all(
        feature = "unstable",
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod routers;
    #[cfg(all(
        feature = "session-lifecycle",
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod session_lifecycle;
    #[cfg(all(
        feature = "shared-memory",
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod shared_memory;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod stamps;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod through_a_peer;
    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
    mod two_peers;

    /// A peer that states `stated`, looks for nobody, and listens and dials nowhere, so its open
    /// makes no socket.
    fn alone(stated: &str) -> Config {
        Config::from_json5(&format!(
            r#"{{ mode: "peer", scouting: {{ multicast: {{ enabled: false }} }}, {stated} }}"#
        ))
        .expect("a configuration zenoh reads")
    }

    /// The open's own statement of a policy wins over the document's `zext` member, the profile it
    /// names is the layer below the member, and the engine runs under the snapshot the session
    /// says it resolved. Turned red by an open on this engine that drops the open's layer, or an
    /// engine handed another snapshot than the one the session reports.
    #[cfg(feature = "open-policies")]
    #[test]
    fn the_opens_own_layer_of_policies_reaches_the_engine() {
        use crate::config::Origin;
        use wz_session_core::policy::{SessionPolicy, POLICIES};

        let entry = POLICIES
            .iter()
            .find(|entry| entry.id() == "subscriber-overload")
            .expect("`subscriber-overload` is a policy of the build");
        let default = entry.value_in(&SessionPolicy::defaults());
        let other = entry
            .values()
            .iter()
            .find(|value| *value != default && entry.domain().contains(value))
            .expect("a hosted build allows a second value of `subscriber-overload`");
        let mut config = alone(&format!(
            r#"zext: {{ policies: {{ "subscriber-overload": "{other}" }} }}"#
        ));
        config
            .state_policy("subscriber-overload", default)
            .expect("the build's own value");
        config
            .state_profile("standard")
            .expect("a hosted build allows every value the `standard` profile states");
        let session = crate::open(config).wait().expect("opens");
        let resolved = session.resolved_policies();
        assert_eq!(resolved.policy.subscriber_overload().id(), default);
        assert_eq!(
            resolved.provenance.origin("subscriber-overload"),
            Some(Origin::Api)
        );
        assert_eq!(
            resolved.provenance.origin("key-set"),
            Some(Origin::Profile("standard"))
        );
        assert_eq!(resolved.policy, *session.0.engine.session_policy());
    }

    /// Every key this engine acts on (`key_state` of what `ZenohCoop` carries), driven alone
    /// off its default, moves the plan of its open: none is read and then left undone. Turned red by
    /// a capability stated carried whose key the plan does not hold.
    #[test]
    fn every_key_this_engine_acts_on_reaches_its_plan() {
        use wz_open_plan::open_plan::mapped_keys_the_plan_does_not_read;

        assert_eq!(
            mapped_keys_the_plan_does_not_read::<super::ZenohCoop>(super::SESSION_REACH, &[]),
            Vec::<&str>::new()
        );
    }

    /// A document whose `plugins` section configures a plugin opens on this engine in a build
    /// that hosts plugins, and the session keeps the member the plugin reads when it starts on the
    /// node; a key the engine does not act on still refuses the open (the CONTROL). Turned red by
    /// the section judged as the engine's (`SESSION_REACH` hosting no plugin, or
    /// `engine_key_state` answering it), which refuses the open by the key.
    #[cfg(feature = "plugins")]
    #[test]
    fn a_document_that_configures_a_plugin_opens_on_this_engine() {
        let refused = alone("transport: { link: { tx: { threads: 2 } } }");
        assert!(crate::open(refused).wait().is_err(), "CONTROL");
        let configured = alone(
            r#"plugins: { storage_manager: {
                   storages: { demo: { key_expr: "demo/**", volume: "memory" } } } }"#,
        );
        let opened = crate::open(configured)
            .wait()
            .expect("a document that configures a plugin opens");
        let member = opened
            .config()
            .get("plugins/storage_manager")
            .expect("the member the plugin reads");
        assert!(member.contains("demo/**"), "{member}");
    }

    /// A document that states how long a current interest waits opens as the same peer without it
    /// does (the CONTROL): the engine holds the session's own to it. Turned red by
    /// `CoopBuild`'s `interest_timeout` left unstated, whose key the open then refuses.
    #[test]
    fn a_document_that_states_an_interests_wait_opens() {
        for stated in ["", "routing: { interests: { timeout: 5000 } }"] {
            if let Err(refused) = crate::open(alone(stated)).wait() {
                panic!("{stated}: {refused}");
            }
        }
    }

    /// A document that states `routing/peer` opens, and is warned of as it is read, as upstream's is,
    /// which gives the section no effect. CONTROL: a document without it is read with no such warning.
    /// Turned red by a configuration that writes the section into the document the plan reads, whose
    /// mode the engine then refuses the open by, or that reads the section and says nothing.
    #[test]
    fn a_document_that_states_the_deprecated_peer_routing_is_warned_of_and_opens() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

        /// How many events said that a key they name is deprecated.
        struct Deprecations(Arc<AtomicUsize>);
        struct Said(bool);
        impl tracing::field::Visit for Said {
            fn record_debug(&mut self, _: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0 |= format!("{value:?}").contains("deprecated and have no effect");
            }
        }
        impl<S: tracing::Subscriber> Layer<S> for Deprecations {
            fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
                let mut said = Said(false);
                event.record(&mut said);
                self.0.fetch_add(usize::from(said.0), Ordering::Relaxed);
            }
        }

        let warned = |stated: &str| {
            let told = Arc::new(AtomicUsize::new(0));
            let told_to = tracing_subscriber::registry().with(Deprecations(told.clone()));
            let config = tracing::subscriber::with_default(told_to, || alone(stated));
            if let Err(refused) = crate::open(config).wait() {
                panic!("{stated}: {refused}");
            }
            told.load(Ordering::Relaxed) > 0
        };
        assert!(
            !warned("routing: { interests: { timeout: 5000 } }"),
            "CONTROL"
        );
        assert!(warned(r#"routing: { peer: { mode: "linkstate" } }"#));
    }

    /// A document that states a key this engine does not act on is refused by the key, where the same
    /// peer without it opens (`a_peer_with_nothing_to_open_starts_alone`). Turned red by an open that
    /// reads a key and leaves it undone (`refuse_unmapped` handed another engine's carriage, or
    /// `resolve` leaving the key out of `ignored`).
    #[test]
    fn a_key_the_engine_does_not_act_on_refuses_the_open() {
        // A key upstream acts on and no engine of wz does (`UNHONOURED_UPSTREAM_CONFIG_KEYS`), stated
        // away from its default.
        const NOT_ACTED_ON: &str = "transport/link/tx/threads";
        let mut config = alone("");
        config
            .insert_json5(NOT_ACTED_ON, "2")
            .expect("a key zenoh reads");
        let refused = crate::open(config)
            .wait()
            .expect_err("a key the engine does not act on refuses the open");
        assert!(refused.to_string().contains(NOT_ACTED_ON), "{refused}");
    }

    /// CONTROL: the refusal of the role stands where the engine's build carries no node, by its
    /// name, and falls on no other role. Turned red by an open that takes `mode: "router"`
    /// whatever the build carries.
    #[test]
    fn a_router_is_refused_by_name_where_the_build_carries_no_node() {
        use super::{refuse_unrouted_router, WhatAmI};

        let refused = refuse_unrouted_router(WhatAmI::Router, false)
            .expect_err("a router on a build that carries no node");
        assert!(
            refused.to_string().contains("`mode` = \"router\""),
            "{refused}"
        );
        assert!(refuse_unrouted_router(WhatAmI::Router, true).is_ok());
        for mode in [WhatAmI::Peer, WhatAmI::Client] {
            assert!(refuse_unrouted_router(mode, false).is_ok(), "{mode:?}");
        }
    }

    /// A router told to join a second multicast group is refused by name and opens nothing: its
    /// router holds one group as a face. Turned red by a node opened with both groups.
    #[cfg(feature = "transport_udp")]
    #[test]
    fn a_router_that_joins_two_multicast_groups_is_refused_by_name() {
        let router = Config::from_json5(
            r#"{ mode: "router", scouting: { multicast: { enabled: false } },
                 listen: { endpoints: ["udp/224.0.0.225:7447", "udp/224.0.0.226:7447"] } }"#,
        )
        .expect("a configuration zenoh reads");
        let Err(refused) = crate::open(router).wait() else {
            panic!("a router that joins two groups opened");
        };
        assert!(
            refused
                .to_string()
                .contains("more than one multicast group"),
            "{refused}"
        );
    }

    /// A document no engine opens is refused in upstream's words before the role this engine
    /// does not run is: a router told to dial a group, as upstream's runtime refuses it. Turned
    /// red by an open that refuses the router before it reads the document.
    #[test]
    fn a_routers_document_no_engine_opens_is_refused_in_upstreams_words() {
        let router = Config::from_json5(
            r#"{ mode: "router", connect: { endpoints: ["udp/224.0.0.224:7446"] },
                 scouting: { multicast: { enabled: false } } }"#,
        )
        .expect("a configuration zenoh reads");
        let Err(refused) = crate::open(router).wait() else {
            panic!("a router that dials a group is refused");
        };
        assert!(
            refused
                .to_string()
                .contains("Forbidden multicast endpoint in connect list!"),
            "{refused}"
        );
    }

    /// A peer that neither listens nor dials opens alone, as zenoh's peer starts with nothing to
    /// open, under the policy zenoh's preset turns on (`listen-in-background`); a client with
    /// nothing to dial and no scouting is still refused in upstream's words. Turned red by a build
    /// of this engine without that policy's capability, which refuses the peer.
    #[test]
    fn a_peer_with_nothing_to_open_starts_alone() {
        let opened = crate::open(alone(""))
            .wait()
            .expect("a peer with nothing to open opens");
        assert_eq!(opened.info().peers_zid().wait().count(), 0);
        let mut client = alone("");
        client
            .insert_json5("mode", r#""client""#)
            .expect("a key zenoh reads");
        let Err(refused) = crate::open(client).wait() else {
            panic!("CONTROL: a client with nothing to dial is refused");
        };
        assert!(
            refused
                .to_string()
                .contains("No peer specified and multicast scouting deactivated!"),
            "{refused}"
        );
    }

    #[cfg(all(
        feature = "app-transport",
        feature = "program-driver",
        feature = "time-base"
    ))]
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

    /// A listener the stack could not bind is named, by the row the engine gives it, in the words
    /// of upstream's link, or by the deadline's own error when the bind phase had one; one of a
    /// protocol the stack opens no link of, or of a link whose words were not read, keeps the
    /// engine's refusal. Turned red by a mapping that reads another row than the refusal's, that
    /// leaves the deadline out, or that blames the address for a protocol the stack does not open.
    #[test]
    fn a_listener_the_stack_cannot_bind_is_named_in_the_words_of_its_link() {
        use super::{open_error, OpenScope};
        use wz_session_core::transport_refusal::{
            EndpointAt, EndpointRefusal, LinkOpenError, Refusal,
        };
        let refused = |row, why| {
            super::OpenError::Listen(EndpointRefusal::new(
                EndpointAt::Listen(row),
                Refusal::Link(why),
            ))
        };
        let scope = |listen_deadline| OpenScope {
            dialled: None,
            listen: vec![
                "tcp/127.0.0.1:0".to_owned(),
                "tcp/8.8.8.8:8".to_owned(),
                "udp/8.8.8.8:8".to_owned(),
            ],
            listen_deadline,
        };
        let untimed = open_error(refused(1, LinkOpenError::Refused), scope(false)).to_string();
        assert!(
            untimed.starts_with("Can not create a new TCP listener bound to 8.8.8.8:8"),
            "{untimed}"
        );
        let held = open_error(refused(1, LinkOpenError::AddressInUse), scope(false)).to_string();
        assert!(
            held.starts_with("Can not create a new TCP listener bound to 8.8.8.8:8"),
            "{held}"
        );
        let timed = open_error(refused(1, LinkOpenError::Refused), scope(true));
        assert_eq!(format!("{timed:?}"), "Elapsed(())");
        assert_eq!(timed.to_string(), "deadline has elapsed");
        let unsupported =
            open_error(refused(1, LinkOpenError::Unsupported), scope(false)).to_string();
        assert!(
            unsupported.starts_with("the session could not be opened: Listen"),
            "{unsupported}"
        );
        let unread = open_error(refused(2, LinkOpenError::Refused), scope(false)).to_string();
        assert!(
            unread.starts_with("the session could not be opened: Listen"),
            "{unread}"
        );
    }

    /// A client whose lookup found no node fails in upstream's word for it, where a dial that
    /// reached none of the endpoints it was told keeps upstream's words for that (the CONTROL).
    /// Turned red by the lookup's refusal left to the dial's arm or to the engine's own words.
    #[test]
    fn a_lookup_that_found_no_node_fails_in_upstreams_word() {
        use super::{open_error, OpenScope};
        use wz_session_core::transport_refusal::{EndpointAt, EndpointRefusal, Refusal};
        let unreachable =
            |why| super::OpenError::Unreachable(EndpointRefusal::new(EndpointAt::Dial(0), why));
        let scope = |dialled: Option<&str>| OpenScope {
            dialled: dialled.map(str::to_owned),
            listen: Vec::new(),
            listen_deadline: false,
        };
        let reached_none = open_error(
            unreachable(Refusal::NoAnswerInTime),
            scope(Some("[tcp/10.0.0.1:7447]")),
        )
        .to_string();
        assert!(
            reached_none.starts_with("Unable to connect to any of [tcp/10.0.0.1:7447]"),
            "CONTROL: {reached_none}"
        );
        for none in [
            Refusal::NoNodeFound,
            Refusal::ScoutNotSent,
            Refusal::ScoutSocketsLost,
        ] {
            let found_none = open_error(unreachable(none), scope(None)).to_string();
            assert!(found_none.starts_with("timeout"), "{none:?}: {found_none}");
        }
    }

    #[cfg(any(
        feature = "admission-retry",
        feature = "atomic-publish",
        feature = "link-restriction",
        feature = "targeted-query"
    ))]
    fn assert_policy_decides<T>(
        on: bool,
        policy: &str,
        what: &str,
        result: zenoh_result::ZResult<T>,
    ) {
        match result {
            Ok(_) => assert!(on, "{what}: a build without {policy} took what it states"),
            Err(error) => {
                assert!(!on, "{what}: refused with {policy} on: {error}");
                let text = error.to_string();
                assert!(
                    text.contains(&format!("policy {policy} is off")),
                    "{what}: {text}"
                );
            }
        }
    }

    /// A set of links stated on each entity and operation the engine carries is taken where the
    /// build's `entity-link-restriction` is on and refused in the policy's words where it is off.
    /// Turned red, where the policy is on, by an engine built without its
    /// link sets, which refuses every set; and where it is off, by a set that reaches the engine
    /// unjudged, which the engine refuses in its own words.
    #[cfg(feature = "link-restriction")]
    #[test]
    fn a_set_of_links_is_decided_by_the_policy_on_the_engine() {
        let on = wz_session_core::policy::SessionPolicy::from_build().entity_link_restriction();
        let decides = |what: &str, result: zenoh_result::ZResult<()>| {
            assert_policy_decides(on, "entity-link-restriction", what, result)
        };
        let session = crate::open(alone("")).wait().expect("a peer opens alone");
        let links = crate::sample::LinkRestriction::only([1, 3]).expect("two slots");
        decides(
            "subscriber",
            session
                .declare_subscriber("lab/links")
                .allowed_links(links)
                .callback(|_| {})
                .wait()
                .map(drop),
        );
        decides(
            "queryable",
            session
                .declare_queryable("lab/links")
                .allowed_links(links)
                .callback(|_| {})
                .wait()
                .map(drop),
        );
        decides(
            "put",
            session.put("lab/links", "v").allowed_links(links).wait(),
        );
        decides(
            "get",
            session
                .get("lab/links")
                .allowed_links(links)
                .callback(|_| {})
                .wait(),
        );
    }

    /// A retry stated on a put and on a delete is taken where the build's
    /// `publisher-admission-retry` is on and refused in the policy's words where it is off.
    /// Turned red, where the policy is on, by an engine built without its
    /// retry, which refuses every one; and where it is off, by a retry that reaches the engine
    /// unjudged, which the engine refuses in its own words.
    #[cfg(feature = "admission-retry")]
    #[test]
    fn a_retry_is_decided_by_the_policy_on_the_engine() {
        let on = wz_session_core::policy::SessionPolicy::from_build().publisher_admission_retry();
        let decides = |what: &str, result: zenoh_result::ZResult<()>| {
            assert_policy_decides(on, "publisher-admission-retry", what, result)
        };
        let session = crate::open(alone("")).wait().expect("a peer opens alone");
        let retry = crate::sample::AdmissionRetry::new(2, 5_000).expect("a retry");
        decides(
            "put",
            session.put("lab/retry", "v").admission_retry(retry).wait(),
        );
        decides(
            "delete",
            session.delete("lab/retry").admission_retry(retry).wait(),
        );
    }

    /// The all-or-none form stated on a put and on a delete is taken where the build's
    /// `multi-route-atomic-tx` is on and refused in the policy's words where it is off.
    /// Turned red, where the policy is on, by an engine built without its
    /// `atomic-tx`, which refuses the form; and where it is off, by a form that reaches the engine
    /// unjudged, which the engine refuses in its own words.
    #[cfg(feature = "atomic-publish")]
    #[test]
    fn the_all_or_none_form_is_decided_by_the_policy_on_the_engine() {
        let on = wz_session_core::policy::SessionPolicy::from_build().multi_route_atomic_tx();
        let decides = |what: &str, result: zenoh_result::ZResult<()>| {
            assert_policy_decides(on, "multi-route-atomic-tx", what, result)
        };
        let session = crate::open(alone("")).wait().expect("a peer opens alone");
        decides(
            "put",
            session.put("lab/atomic", "v").all_links_or_none().wait(),
        );
        decides(
            "delete",
            session.delete("lab/atomic").all_links_or_none().wait(),
        );
    }

    /// A get addressed to one node is taken where the build's `targeted-query` is on and refused
    /// in the policy's words where it is off. Turned red, where the policy
    /// is on, by an engine built without its gets to a peer, which refuses every one; and where it
    /// is off, by a node that reaches the engine unjudged, which the engine refuses in its own
    /// words.
    #[cfg(feature = "targeted-query")]
    #[test]
    fn a_named_node_is_decided_by_the_policy_on_the_engine() {
        let on = wz_session_core::policy::SessionPolicy::from_build().targeted_query();
        let session = crate::open(alone("")).wait().expect("a peer opens alone");
        let zid: zenoh_config::wrappers::ZenohId = "c7d1a1".parse().expect("an id");
        assert_policy_decides(
            on,
            "targeted-query",
            "get",
            session
                .get("lab/target")
                .target_peer(zid)
                .callback(|_| {})
                .wait(),
        );
    }

    /// A build without shared memory opens a document that enables it and does nothing with it,
    /// as upstream's built so ignores the keys. Turned red by a refusal of the inert keys.
    #[cfg(not(feature = "shared-memory"))]
    #[test]
    fn a_build_without_shared_memory_opens_a_document_that_enables_it() {
        let enabled = alone(
            "transport: { shared_memory: { enabled: true,
                 transport_optimization: { message_size_threshold: 1024 } } }",
        );
        let session = crate::open(enabled).wait().expect("opens");
        session.close().wait().expect("closes");
    }

    /// `qos/publication` on this engine: every case the surfaces of the key are held to (the C ABI
    /// runs the same ones), through what a put writes over its own QoS before
    /// it is handed to the engine. A setting the case leaves unset is the builder's own. Turned
    /// red by a session that gives a put nothing (`CoopSession::publisher_qos_overwrite`
    /// answering the default), or by an open that refuses the key.
    #[test]
    fn a_put_is_given_what_its_key_is_configured_with() {
        use crate::qos::{CongestionControl, Priority};
        use wz_open_plan::session_defaults::PUBLICATION_QOS_CASES;
        use wz_session_core::qos::CongestionControl as Wire;

        let congestion = |wire: Wire| match wire {
            Wire::Drop => CongestionControl::Drop,
            Wire::Block => CongestionControl::Block,
            #[cfg(feature = "unstable")]
            Wire::BlockFirst => CongestionControl::BlockFirst,
            #[cfg(not(feature = "unstable"))]
            Wire::BlockFirst => unreachable!("no case states it"),
        };
        for case in PUBLICATION_QOS_CASES {
            if case.unstable && !cfg!(feature = "unstable") {
                continue;
            }
            let label = format!("{} on {}", case.rules, case.key);
            let mut config = alone("");
            config
                .insert_json5("qos/publication", case.rules)
                .expect("a key zenoh reads");
            let session = crate::open(config)
                .wait()
                .unwrap_or_else(|error| panic!("{label}: {error}"));
            let given = session.put(case.key, "x").publisher.apply_qos_overwrites();
            let expected = &case.expected;
            assert_eq!(
                given.priority as u8,
                expected
                    .priority
                    .map_or(Priority::DEFAULT as u8, |band| band as u8),
                "{label}"
            );
            assert_eq!(
                given.congestion_control,
                expected
                    .congestion_control
                    .map_or(CongestionControl::DEFAULT, congestion),
                "{label}"
            );
            assert_eq!(
                given.is_express,
                expected.express.unwrap_or(false),
                "{label}"
            );
            #[cfg(feature = "unstable")]
            {
                use crate::qos::Reliability;
                use crate::sample::Locality;
                use wz_session_core::locality::Locality as Reach;
                use wz_session_core::reliability::Reliability as Kind;
                assert_eq!(
                    given.reliability,
                    match expected.reliability {
                        Some(Kind::BestEffort) => Reliability::BestEffort,
                        Some(Kind::Reliable) | None => Reliability::Reliable,
                    },
                    "{label}"
                );
                assert_eq!(
                    given.destination,
                    match expected.allowed_destination {
                        Some(Reach::SessionLocal) => Locality::SessionLocal,
                        Some(Reach::Remote) => Locality::Remote,
                        Some(Reach::Any) | None => Locality::Any,
                    },
                    "{label}"
                );
            }
            session.close().wait().expect("closes");
        }
    }
}
