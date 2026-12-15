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
//! from the configuration through the engine's factory of the open plan, as the tokio engine's is
//! through its own, over the host's sockets and clock. On a POSIX host it is read by a task of the
//! receive runtime and its keep-alives are sent by a task of the transmit runtime (the async driver
//! of 2.3 and 2.5, `wz-driver-tokio`), as upstream's receive and transmit tasks run there; on
//! Windows, where the reactor cannot wait on the stack's handles, by a read task and a keep-alive
//! thread of the engine's (the driver thread of 2.3). What the engine does not carry for this crate
//! is refused by name, never taken and left undone.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use wz_capi_coop::open_plan::{CoopBuild, CoopChoices, PlanNotOpened, PlannedOpen};
use wz_capi_coop::scout::scouted::{Scouted, ScoutedPlan};
#[cfg(not(unix))]
use wz_capi_coop::LeaseTask;
use wz_capi_coop::{CoopDrive, LeaseBesideRead, OpenError, OpenKeyIds, Session};
#[cfg(any(feature = "internal", feature = "unstable"))]
use wz_capi_coop::{EngineHandle, EngineHold};

use wz_capi_port::{EntityRow, KeyHolds, SessionApi};
use wz_open_plan::open_plan::{
    EngineBuild, EngineCarries, OpenPlan, SessionReach, StatedEndpoints,
};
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
    /// [`Made`], counted as the engine's sessions count the parts of a link.
    #[cfg(feature = "transport_udp")]
    pub(super) type Counted = wz_runtime_posix::host::Links<wz_capi_coop::LinkCount>;
    #[cfg(not(feature = "transport_udp"))]
    pub(super) type Counted = wz_runtime_posix::host::StreamLinks<wz_capi_coop::LinkCount>;
    pub(super) type Links = <super::group::Joined as ComposedLinks>::Closed;
    pub(super) type Clock = wz_runtime_posix::host::Clock;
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
        .counted_by::<wz_capi_coop::LinkCount>();
        super::group::joined(counted, policy)
            .closed()
            .waited_by_owner()
    }

    pub(super) fn clock() -> Clock {
        wz_runtime_posix::host::Clock
    }

    pub(super) fn entropy() -> wz_runtime_posix::host::Entropy {
        wz_runtime_posix::host::Entropy
    }
}

/// The clock a session runs on: the time base the program supplies where its configuration hands
/// one (`Config::set_time_base`), and the host's otherwise.
#[cfg(feature = "time-base")]
type SessionClock = wz_capi_coop::time_base::TimeBaseClock<host::Clock>;
#[cfg(not(feature = "time-base"))]
type SessionClock = host::Clock;

/// The clock of a session opened with `config` ([`SessionClock`]).
#[cfg(feature = "time-base")]
fn session_clock(config: &Config) -> SessionClock {
    SessionClock::of(
        config
            .time_base()
            .map(crate::api::time_base::TimeBase::hold),
        host::clock(),
    )
}
#[cfg(not(feature = "time-base"))]
fn session_clock(_: &Config) -> SessionClock {
    host::clock()
}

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
/// and any two links' callbacks may be the two. On Windows, where the reactor cannot wait on the
/// stack's handles, the owners are the pool's threads, as many as its default width.
#[cfg(unix)]
fn team_on_the_receive_runtime() {
    static DRIVEN: std::sync::Once = std::sync::Once::new();
    DRIVEN.call_once(|| {
        let _ = wz_capi_coop::drive_read_team(|owner| {
            drop(zenoh_runtime::ZRuntime::RX.spawn(wz_driver_tokio::owner_turns(owner)));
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
/// links run at once on two of its workers as upstream's receive tasks do.
#[cfg(unix)]
fn start_turns(drive: &CoopDrive<links::Links, SessionClock>) -> ZResult<LeaseTurns> {
    team_on_the_receive_runtime();
    let run = drive
        .engine_ref()
        .arm_driven_team()
        .map_err(|refused| zerror!("the session's read did not start: {refused:?}"))?;
    // The run ends when the driver's task does, so the read's handle is not kept: a close waits
    // for that end itself.
    drop(
        zenoh_runtime::ZRuntime::RX.spawn(wz_driver_tokio::read_turns(
            drive.engine_hold().clone(),
            run,
            READ_WAIT_MS,
        )),
    );
    Ok(LeaseTurns(zenoh_runtime::ZRuntime::TX.spawn(
        wz_driver_tokio::lease_turns(drive.engine_hold().clone()),
    )))
}

/// Read the session `drive` holds by a read task of the engine's and send its keep-alives by a
/// thread beside it: Windows, where the reactor cannot wait on the stack's handles.
#[cfg(not(unix))]
fn start_turns(drive: &CoopDrive<links::Links, SessionClock>) -> ZResult<LeaseTurns> {
    // A session whose read task cannot start is one that could not be established; the drive
    // closes it as it drops.
    drive
        .start_read_task()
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
    engine: wz_capi_coop::EngineHold<Session<links::Links, SessionClock>>,
    run: wz_capi_port::DrivenRun,
}

#[cfg(feature = "program-driver")]
impl Driver {
    pub(super) fn run(&self) -> wz_capi_port::DrivenRun {
        self.run
    }

    /// A turn of the session: what it reads is handed to each callback in place, on this
    /// thread, whatever runtime the thread drives (`InDriverTurn`).
    pub(super) fn turn(
        &self,
        run: wz_capi_port::DrivenRun,
        most_ms: u32,
        waits: &mut Vec<wz_capi_port::DriveHandle>,
    ) -> wz_capi_port::DrivenTurn {
        let _turn = crate::api::handlers::InDriverTurn::enter();
        wz_capi_port::DrivenSession::turn(&self.engine, run, most_ms, waits)
    }

    pub(super) fn lease_turn(&self) -> Option<u64> {
        wz_capi_port::DrivenSession::lease_turn(&self.engine)
    }

    pub(super) fn pace_batches(&self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) -> Option<u64> {
        wz_capi_port::DrivenSession::pace_batches(&self.engine, wake)
    }

    pub(super) fn batch_turn(&self) -> bool {
        wz_capi_port::DrivenSession::batch_turn(&self.engine)
    }

    pub(super) fn end_paced_batches(&self) {
        wz_capi_port::DrivenSession::end_paced_batches(&self.engine);
    }

    pub(super) fn watch_lease(&self, lease: std::task::Waker) {
        wz_capi_port::DrivenSession::watch_lease(&self.engine, lease);
    }

    pub(super) fn end(&self, run: wz_capi_port::DrivenRun) {
        wz_capi_port::DrivenSession::end(&self.engine, run);
    }
}

#[cfg(feature = "program-driver")]
impl Drop for Driver {
    fn drop(&mut self) {
        wz_capi_port::DrivenSession::end(&self.engine, self.run);
    }
}

/// What holds this engine, as a host of zenoh-ext's entities keeps it (`advanced_host`).
#[cfg(feature = "advanced-host")]
pub(super) type Hold = EngineHold<Session<links::Links, SessionClock>>;

/// A session on the cooperative engine: the drive that closes it when it is dropped, and the
/// turns that send its keep-alives beside its read.
pub(super) struct CoopSession {
    /// What the session finds over the host's sockets for its life: declared first, so its
    /// thread, which holds the engine, ends before the keep-alives stop and the drive closes the
    /// session. `None` for a session its driver turns over the program's transport, which finds
    /// what its turns bring up and holds no window on the host's clock.
    _scouted: Option<Scouted>,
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
            connect: open_document::connect_endpoints(&expanded, mode)?,
            listen: Vec::new(),
        };
        let document = open_document::document_of(&expanded, role, &zid)?;
        open_document::refuse_repeated_ids(&document)?;
        let plan =
            OpenPlan::resolve_under::<ZenohCoop>(role, stated, Some(&document.to_string()), |_| {
                snapshot
            })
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
            listen: plan.listen.clone(),
            listen_deadline: plan.listen_phase.policy.budget.deadline().is_some(),
        };
        // What the session's scouting reads of the plan once the session is open: the nodes it
        // autoconnects to and the window its open waits for them, as upstream's runtime starts
        // its scouting beside the open.
        let scouting = ScoutedPlan::of(&plan);
        let clock = session_clock(config);
        // The program's word that its time moved on, which ends a wait of the session's reads
        // beside its links; none for a session on the host's clock, which moves by itself. Its
        // room is set aside here, so a heap that refuses it refuses the open.
        #[cfg(feature = "time-base")]
        let clock_moves = wz_capi_coop::time_base::clock_moves(
            config
                .time_base()
                .map(crate::api::time_base::TimeBase::hold),
        )
        .map_err(|_| zerror!("the heap refused the room of the session's time base"))?;
        #[cfg(not(feature = "time-base"))]
        let clock_moves = None;
        let choices = CoopChoices {
            tx_queue: TxQueueConf::of_snapshot(&plan.session_policy, &plan.session_limits),
            idle_wait_ms: READ_WAIT_MS,
            // Upstream's peer ends what it sends every new peer with the initial interest's Final.
            initial_final: wz_capi_coop::InitialFinal::EVERY_PEER_LINK,
            reply_keys: ReplyKeyDialect::Zenoh,
            // Upstream's wire, where zenoh and zenoh-pico write an act apart.
            wire_dialect: wz_session_core::wire_dialect::WireDialect::Zenoh,
            // Upstream's session tells its own tokens to its own liveliness subscribers and answers
            // its own liveliness gets with them, as the tokio engine's does.
            liveliness_to_self: Some(wz_capi_coop::LivelinessToSelf),
            clock_moves,
            // Upstream sends the keep-alives from each link's transmit task, apart from the task
            // that calls the callbacks, so a callback that blocks does not starve the lease.
            lease_beside_read: Some(LeaseBesideRead),
        };
        // The links are made of the plan's certificate material, which the engine's config does
        // not carry: material that cannot make a channel refuses the open here.
        let session_links = links::made(
            &plan,
            &clock,
            #[cfg(feature = "app-transport")]
            config.transport(),
            #[cfg(all(feature = "app-transport", feature = "time-base"))]
            config.time_base(),
        )?;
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
        let PlannedOpen {
            config,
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
        let peer_keys = config.pubkey.as_ref().map(|auth| auth.lookup().clone());
        #[cfg(feature = "internal")]
        let config = wz_capi_coop::CoopConfig {
            handshake_offer: Some(handshake_offer),
            ..config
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
        // session writes it (docs/design/coop-open-memory.md).
        #[cfg(not(feature = "app-transport"))]
        let engine = Session::open_in(
            session_links,
            clock,
            host::entropy(),
            config,
            policy,
            key_ids,
            &wz_capi_coop::arena::HostPages,
        );
        #[cfg(feature = "app-transport")]
        let engine = {
            use wz_capi_coop::open_source::OpenSource;
            let until = if program_turns {
                wz_capi_coop::OpenUntil::DialBegun
            } else {
                wz_capi_coop::OpenUntil::LinkUp
            };
            (|| config)
                .open_with(|input| {
                    Session::assemble(
                        session_links,
                        clock,
                        host::entropy(),
                        input,
                        policy,
                        key_ids,
                        wz_capi_coop::arena::OpenStorage {
                            memory: &wz_capi_coop::arena::HostPages,
                            plan: wz_capi_coop::arena::PlanFrom::config(),
                        },
                    )
                })
                .and_then(|engine| Session::open_assembled_until(engine, until))
        };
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
        let scouted = if program_turns {
            None
        } else {
            Some(
                wz_capi_coop::scout::scouted::start::<host::Multicast, _, _, _, _>(
                    clock,
                    scouting,
                    &policy,
                    drive.engine_hold(),
                )
                .map_err(|refused| zerror!("the session's scouting did not start: {refused}"))?,
            )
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
            )
        });
        Ok((
            Self {
                _scouted: scouted,
                lease,
                drive,
                policy,
                publication_qos: session.publication_qos,
                admin_space,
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
            engine: self.drive.engine_hold().clone(),
            run,
        })
    }

    pub(super) fn policy(&self) -> &SessionPolicy {
        &self.policy
    }

    /// Declare the runtime admin space the open enabled, as the engine's own space answers it:
    /// one queryable on `@/<zid>/<whatami>/**`, incomplete as upstream's runtime declares it, each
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
        use wz_capi_coop::admin_space::{AdminStated, COMPLETE};
        use wz_capi_port::{EngineHolder, EntityOrder, QueryRow, QueryableSink};
        use wz_session_core::query_sink::QueryRef;

        let Some(space) = self.admin_space.clone() else {
            return;
        };
        type Held = wz_capi_coop::EngineHold<Session<links::Links, SessionClock>>;
        let key = space.queryable_key();
        let session = <Held as EngineHolder>::downgrade(self.drive.engine_hold());
        let sink = QueryableSink::shared(move |query: &QueryRef<'_>, row: QueryRow, _queryable| {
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
        });
        let declared = SessionApi::declare_entity_on_wire(
            self.drive.engine_ref(),
            &key,
            port_glue::wire_key_of(0, None),
            None,
            EntityOrder::queryable(
                port_glue::engine_locality(Locality::Any),
                COMPLETE,
                false,
                sink,
            ),
        );
        if let Err(refused) = declared {
            tracing::error!("Unable to serve the admin space: {refused}");
        }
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

    /// Ask `ask` of the engine through the port, with `callback` for its replies.
    #[cfg(test)]
    pub(super) fn port_get(
        &self,
        ask: wz_capi_port::GetAsk<'_>,
        callback: wz_capi_port::ReplyCallback,
    ) -> Result<usize, wz_capi_port::Refusal> {
        SessionApi::get(self.drive.engine_ref(), ask, None, callback)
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
        #[cfg(feature = "shared-memory")]
        if publication.kind == crate::api::sample::SampleKind::Put {
            let engine = self.drive.engine_ref();
            if let Some(handle) =
                port_glue::put_buffer(publication, || SessionApi::has_shm_peer(engine))
            {
                let answer = SessionApi::publish_shm_on_wire_all(
                    engine,
                    publication.key,
                    &wire,
                    handle,
                    &options,
                );
                return port_glue::publish_answer(answer, publication);
            }
        }
        let payload = publication.payload.to_bytes();
        let answer = SessionApi::publish_on_wire_all(
            self.drive.engine_ref(),
            publication.key,
            &wire,
            &payload,
            &options,
        );
        port_glue::publish_answer(answer, publication)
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
            wz_capi_port::EntityOrder::subscriber(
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
            retry: _,
            atomic: _,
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
            keeps,
            zid,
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
            wz_capi_port::EntityOrder::queryable(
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
            peer: _,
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
            wz_capi_port::EntityOrder::token(),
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
    /// many faces hold a token on it (`port_glue::liveliness_legs`).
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
            keeps,
        } = subscription;
        let wire =
            port_glue::wire_key_of(scope, suffix).keeping(wz_capi_port::lodge::Kept::shared(keeps));
        let declared = SessionApi::declare_entity_on_link_set(
            self.drive.engine_ref(),
            key,
            wire,
            links,
            None,
            wz_capi_port::EntityOrder::liveliness_subscriber(
                history,
                wz_capi_port::LivelinessSink::per_leg(port_glue::liveliness_legs(
                    callback, notifier,
                )),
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
                SessionApi::get_on_link_set(
                    engine,
                    wz_capi_port::GetAsk {
                        keyexpr: key,
                        wire,
                        of: wz_capi_port::GetOf::Tokens {
                            timeout_ms,
                            told: wz_session_core::reply_sink::DeadlineTold::Reply,
                        },
                    },
                    links,
                    token,
                    reply,
                )
            }),
        )
    }

    /// Tell `sink` each time a face comes up or goes down, from now on, until
    /// [`Self::unwatch_faces`] is called with the id returned.
    #[cfg(feature = "unstable")]
    pub(super) fn watch_faces(&self, sink: FaceSink) -> ZResult<u64> {
        SessionApi::watch_faces(self.drive.engine_ref(), port_glue::face_sink(sink))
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

    /// The next timestamp off the node's clock, or `None` for a node that holds none, as the
    /// tokio engine's session reads it through the port.
    pub(super) fn node_timestamp(&self) -> Option<uhlc::Timestamp> {
        SessionApi::node_timestamp(self.drive.engine_ref())
            .as_ref()
            .and_then(port_glue::timestamp_from)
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
/// is a locator that does not parse, as the tokio engine's scout leaves them out.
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
    let node = ZenohNodeConfig::from_json5(&document.to_string())
        .map_err(|error| zerror!("the configuration cannot be scouted with: {error:?}"))?
        .config;
    let asked = [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client]
        .into_iter()
        .filter(|role| what.matches(*role))
        .fold(0u8, |bits, role| bits | role as u8);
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
            bail!("`{locator}`: the program's transport carries streams alone, and this is none");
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
                why: Refusal::NoNodeFound,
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
        // The refusal names the endpoint, the key, the value and the bound, which a dump of the
        // enum would leave to be decoded.
        (OpenError::EndpointBatch(refused), _, _) => zerror!("{refused}").into(),
        (error, _, _) => zerror!("the session could not be opened: {:?}", error).into(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use zenoh_core::Wait;

    use crate::api::config::Config;
    use wz_host_test_support::free_port;

    mod access_rules;
    mod auth;
    mod compression;
    // These meet in the simulated world, over the program's transport, on its time and turned by
    // its driver.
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
    mod interceptors;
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
    #[cfg(feature = "unstable")]
    mod links_host;
    #[cfg(feature = "unstable")]
    mod listen_names;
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
    mod router_rules;
    mod router_rules_host;

    /// The NICs the host names for its loopback address, as its stack answers a socket bound
    /// there: what a link over loopback keeps from its making.
    fn loopback_nics() -> Vec<String> {
        let mut names = Vec::new();
        assert!(
            wz_runtime_posix::interfaces::interface_names_of_address(
                std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
                &mut |name: &str| names.push(name.to_owned()),
            ),
            "the host's interface list is read"
        );
        names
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

    /// A put past a batch reaches a subscriber of another session as the storage its fragments
    /// were rejoined in, handed on as a reference to it and not a copy. CONTROL: a put that fits a
    /// batch, whose receive buffer the engine names no storage of to this crate, is copied.
    /// Turned red by `payload_of_sample` copying a payload whose storage the engine names, or a
    /// rejoined message handed up kept rather than lent (`OwnStaging::lend`, the lend of
    /// `face_rejoin`), or walked without its storage as the frame (`walk_rejoined`).
    #[test]
    fn a_put_past_a_batch_is_handed_on_as_the_storage_it_was_rejoined_in() {
        use std::sync::{mpsc, Mutex};

        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        let key = "lab/coop/rejoined";
        let (told, heard) = mpsc::channel();
        let told = Mutex::new(told);
        let _subscriber = listener
            .declare_subscriber(key)
            .callback(move |sample| {
                let payload = sample.payload();
                let lent = super::super::port_glue::lies_in_received_storage(payload);
                let _ = told.lock().map(|told| told.send((payload.len(), lent)));
            })
            .wait()
            .expect("declares");
        for (size, lent) in [(200_000, true), (64, false)] {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut reached = None;
            while reached.is_none() && Instant::now() < deadline {
                dialler.put(key, vec![7u8; size]).wait().expect("puts");
                reached = heard.recv_timeout(Duration::from_millis(200)).ok();
            }
            assert_eq!(reached, Some((size, lent)), "a put of {size} bytes");
            // What the puts before the first heard left in flight.
            while heard.recv_timeout(Duration::from_millis(100)).is_ok() {}
        }
        dialler.close().wait().expect("closes");
        listener.close().wait().expect("closes");
    }

    /// What a call made inside a callback answered, and how long it took.
    type Called = (Result<String, String>, Duration);

    /// The process's receive runtime for one test of two callbacks at once, until the guard
    /// drops. Its workers turn the faces of every session of the process, so a callback of another
    /// such test that waits holds one of them, as on upstream's runtime of the same two workers:
    /// these tests take the runtime in turn. CONTROL: the runtime has upstream's two workers
    /// whatever the host's CPUs, so two callbacks run at once on a host of one CPU too, each face
    /// an owner of its own on the runtime (`team_on_the_receive_runtime`). Turned red by a
    /// `ZENOH_RUNTIME` that names the receive runtime otherwise, which these tests do not read.
    fn the_receive_runtime_alone() -> std::sync::MutexGuard<'static, ()> {
        static RUNTIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
        // A test that failed holding it leaves nothing the next must not read.
        let alone = RUNTIME
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(
            zenoh_runtime::ZRuntime::RX.metrics().num_workers(),
            2,
            "CONTROL: the receive runtime's workers, upstream's default"
        );
        alone
    }

    /// Run `act` inside the callbacks of two peers' puts that a listener reads at once, on the
    /// threads of its read team, each callback waiting until both are inside or 3 s pass; `act`
    /// is handed the listener and its subscriber, which a callback may take. Answers what each call
    /// answered, and how many callbacks were inside at once: one call each where both callbacks
    /// run at once, and on one reader the first alone where its call ends what the second put
    /// would reach. A call that does not return within 10 s fails the test and leaves the sessions
    /// running, as their close would wait for it.
    fn called_in_two_callbacks_at_once(
        act: impl Fn(
                &crate::Session,
                &std::sync::Mutex<Option<crate::pubsub::Subscriber<()>>>,
            ) -> Result<String, String>
            + Send
            + Sync
            + 'static,
    ) -> (crate::Session, Vec<Called>, usize) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{mpsc, Arc, Mutex};

        let _alone = the_receive_runtime_alone();
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let peers = [
            crate::open(peer("", &endpoint))
                .wait()
                .expect("the first dialling peer opens"),
            crate::open(peer("", &endpoint))
                .wait()
                .expect("the second dialling peer opens"),
        ];
        let (inside, most, warm) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
        );
        let slot = Arc::new(Mutex::new(None));
        let (told, heard) = mpsc::channel::<Called>();
        let told = Mutex::new(told);
        let (calls, highest, warmed, held) = (
            Arc::clone(&inside),
            Arc::clone(&most),
            Arc::clone(&warm),
            Arc::clone(&slot),
        );
        let session = listener.clone();
        let subscriber = listener
            .declare_subscriber("lab/team/call")
            .callback(move |sample| {
                if sample.payload().try_to_string().ok().as_deref() == Some("warm") {
                    warmed.fetch_add(1, Ordering::SeqCst);
                    return;
                }
                let now = calls.fetch_add(1, Ordering::SeqCst) + 1;
                highest.fetch_max(now, Ordering::SeqCst);
                let bound = Instant::now() + Duration::from_secs(3);
                while highest.load(Ordering::SeqCst) < 2 && Instant::now() < bound {
                    std::thread::sleep(Duration::from_millis(1));
                }
                let asked = Instant::now();
                let answered = act(&session, &held);
                let _ = told.lock().unwrap().send((answered, asked.elapsed()));
                calls.fetch_sub(1, Ordering::SeqCst);
            })
            .wait()
            .expect("declares");
        *slot.lock().unwrap() = Some(subscriber);
        for peer in &peers {
            let before = warm.load(Ordering::SeqCst);
            let deadline = Instant::now() + Duration::from_secs(5);
            while warm.load(Ordering::SeqCst) == before {
                assert!(
                    Instant::now() < deadline,
                    "a peer's put never reached the listener"
                );
                peer.put("lab/team/call", "warm").wait().expect("puts");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        for peer in &peers {
            peer.put("lab/team/call", "go").wait().expect("puts");
        }
        let mut answers = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while answers.len() < 2 {
            let left = deadline.saturating_duration_since(Instant::now());
            match heard.recv_timeout(left) {
                Ok(answer) => answers.push(answer),
                // A callback still inside has a call that did not return, which holds the read: the
                // sessions are left to the process. None inside: a put after the call ended the
                // subscriber or the session was not handed to it.
                Err(_) if inside.load(Ordering::SeqCst) > 0 => {
                    std::mem::forget(peers);
                    std::mem::forget(listener);
                    panic!("a call inside a callback did not return within 10 s: {answers:?}");
                }
                Err(_) => break,
            }
        }
        drop(peers);
        (listener, answers, most.load(Ordering::SeqCst))
    }

    /// Calls made inside callbacks that run on the threads of the read team answer as the same
    /// calls made inside the one reader's callback do, as upstream's do on its receive workers: a
    /// blocking receive of a get's replies is refused by name (D4), an undeclaration of the
    /// callback's own subscriber returns at once, and a close of the session returns and closes
    /// it. The two callbacks run at once, so the calls are made beside each other on two threads
    /// of the team; that is asserted last, so the CONTROL, the same test on a build of one reader
    /// (`engine-coop` without `wz-capi-coop/read-team`), reads each call's answer and fails at
    /// that line alone. Turned red by a call that waits for the thread it is made on, which then
    /// does not return.
    #[test]
    fn a_get_inside_a_read_teams_callback_is_refused_by_name() {
        let (_listener, answers, at_once) = called_in_two_callbacks_at_once(|session, _| {
            let replies = session
                .get("lab/team/nobody")
                .timeout(Duration::from_millis(300))
                .wait()
                .map_err(|error| error.to_string())?;
            match replies.recv() {
                Ok(_) => Ok(String::from("received")),
                Err(error) => Err(error.to_string()),
            }
        });
        assert_eq!(answers.len(), 2, "both callbacks answered");
        for (answer, took) in &answers {
            match answer {
                Err(refused) => assert!(
                    refused.contains("inside a callback of the cooperative engine"),
                    "{refused}"
                ),
                Ok(what) => panic!("a blocking receive inside a callback was not refused: {what}"),
            }
            assert!(*took < Duration::from_secs(2), "the refusal took {took:?}");
        }
        assert_eq!(at_once, 2, "the two calls were made at once");
    }

    /// See [`a_get_inside_a_read_teams_callback_is_refused_by_name`]: the undeclaration of the
    /// subscriber whose callback runs, which one of the two callbacks makes, returns at once.
    #[test]
    fn an_undeclaration_inside_a_read_teams_callback_returns_at_once() {
        let (_listener, answers, at_once) = called_in_two_callbacks_at_once(|_, held| {
            let taken = held.lock().unwrap().take();
            match taken {
                Some(subscriber) => subscriber
                    .undeclare()
                    .wait()
                    .map(|()| String::from("undeclared"))
                    .map_err(|error| error.to_string()),
                None => Ok(String::from("taken by the other")),
            }
        });
        assert!(!answers.is_empty(), "no callback answered");
        let undeclared = answers
            .iter()
            .filter(|(answer, _)| answer.as_deref() == Ok("undeclared"))
            .count();
        assert_eq!(undeclared, 1, "one callback undeclared: {answers:?}");
        for (answer, took) in &answers {
            assert!(answer.is_ok(), "{answer:?}");
            assert!(*took < Duration::from_secs(2), "the call took {took:?}");
        }
        assert_eq!(at_once, 2, "the two calls were made at once");
    }

    /// See [`a_get_inside_a_read_teams_callback_is_refused_by_name`]: the close of the session,
    /// which both callbacks make, returns, and the session is closed. Turned red by a close from
    /// inside a callback moved to another thread as any other close is: that thread then joins the
    /// one the callback waits on, and neither call returns.
    #[test]
    fn a_close_inside_a_read_teams_callback_returns_and_closes_the_session() {
        let (listener, answers, at_once) = called_in_two_callbacks_at_once(|session, _| {
            session
                .close()
                .wait()
                .map(|()| String::from("closed"))
                .map_err(|error| error.to_string())
        });
        assert!(!answers.is_empty(), "no callback answered");
        for (answer, took) in &answers {
            assert_eq!(answer.as_deref(), Ok("closed"));
            assert!(*took < Duration::from_secs(2), "the close took {took:?}");
        }
        assert!(listener.is_closed(), "the session is closed");
        assert_eq!(at_once, 2, "the two calls were made at once");
    }

    /// The callbacks of two peers' puts run at once, each on the thread of the session's read team
    /// that owns its face, as upstream runs each link's receive task on the two workers of its
    /// receive runtime (`commons/zenoh-runtime/src/lib.rs` @ `#[param(worker_threads = 2)]`,
    /// the task spawned at `io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `.spawn_with_rt(zenoh_runtime::ZRuntime::RX, task);`). Each callback waits until two are
    /// inside or its bound passes. CONTROL: one peer's two puts, read off one face, run one at a
    /// time, so the count is not the harness's. Turned red by a session read by one thread
    /// (`engine-coop` without `wz-capi-coop/read-team`): the two peers' callbacks then run in
    /// turn, the first waiting out its bound.
    #[test]
    fn two_peers_callbacks_run_at_once_on_the_read_teams_owners() {
        use std::collections::HashSet;
        use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};
        use std::thread::ThreadId;

        #[derive(Default)]
        struct Meeting {
            inside: AtomicUsize,
            most: AtomicUsize,
            heard: AtomicUsize,
            bound_ms: AtomicU64,
            threads: Mutex<HashSet<ThreadId>>,
        }

        impl Meeting {
            fn begin(&self, bound_ms: u64) {
                self.most.store(0, Ordering::SeqCst);
                self.heard.store(0, Ordering::SeqCst);
                self.bound_ms.store(bound_ms, Ordering::SeqCst);
                self.threads.lock().unwrap().clear();
            }

            fn until_heard(&self, what: &str, puts: usize) {
                let deadline = Instant::now() + Duration::from_secs(15);
                while self.heard.load(Ordering::SeqCst) < puts {
                    assert!(Instant::now() < deadline, "{what}: not every put heard");
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }

        let _alone = the_receive_runtime_alone();
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let peers = [
            crate::open(peer("", &endpoint))
                .wait()
                .expect("the first dialling peer opens"),
            crate::open(peer("", &endpoint))
                .wait()
                .expect("the second dialling peer opens"),
        ];
        let warm = Arc::new(AtomicUsize::new(0));
        let warmed = Arc::clone(&warm);
        let _warm = listener
            .declare_subscriber("lab/team/warm")
            .callback(move |_| {
                warmed.fetch_add(1, Ordering::SeqCst);
            })
            .wait()
            .expect("declares");
        let meeting = Arc::new(Meeting::default());
        let met = Arc::clone(&meeting);
        let _meet = listener
            .declare_subscriber("lab/team/meet")
            .callback(move |_| {
                let now = met.inside.fetch_add(1, Ordering::SeqCst) + 1;
                met.most.fetch_max(now, Ordering::SeqCst);
                met.threads
                    .lock()
                    .unwrap()
                    .insert(std::thread::current().id());
                let bound =
                    Instant::now() + Duration::from_millis(met.bound_ms.load(Ordering::SeqCst));
                while met.most.load(Ordering::SeqCst) < 2 && Instant::now() < bound {
                    std::thread::sleep(Duration::from_millis(1));
                }
                met.inside.fetch_sub(1, Ordering::SeqCst);
                met.heard.fetch_add(1, Ordering::SeqCst);
            })
            .wait()
            .expect("declares");
        // Each peer's puts reach the listener once it has heard the subscriptions.
        for peer in &peers {
            let before = warm.load(Ordering::SeqCst);
            let deadline = Instant::now() + Duration::from_secs(5);
            while warm.load(Ordering::SeqCst) == before {
                assert!(
                    Instant::now() < deadline,
                    "a peer's put never reached the listener"
                );
                peer.put("lab/team/warm", "warm").wait().expect("puts");
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        meeting.begin(1_000);
        peers[0].put("lab/team/meet", "a").wait().expect("puts");
        peers[0].put("lab/team/meet", "b").wait().expect("puts");
        meeting.until_heard("CONTROL", 2);
        assert_eq!(
            meeting.most.load(Ordering::SeqCst),
            1,
            "CONTROL: one face's callbacks ran one at a time"
        );

        meeting.begin(5_000);
        let asked = Instant::now();
        peers[0].put("lab/team/meet", "a").wait().expect("puts");
        peers[1].put("lab/team/meet", "b").wait().expect("puts");
        meeting.until_heard("two peers", 2);
        let took = asked.elapsed();
        assert_eq!(
            meeting.most.load(Ordering::SeqCst),
            2,
            "two peers' callbacks ran at once (in {took:?})"
        );
        assert_eq!(
            meeting.threads.lock().unwrap().len(),
            2,
            "each on a thread of its own"
        );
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
        let mut config = Config::from_json5(&format!(
            r#"{{ mode: "peer",
                  listen: {{ endpoints: ["tcp/127.0.0.1:0"] }},
                  scouting: {{ multicast: {{ enabled: false }} }},
                  zext: {{ policies: {{ "subscriber-overload": "{other}" }} }} }}"#
        ))
        .expect("the member is held beside zenoh's configuration");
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
        let mut refused = peer(&format!(r#""tcp/127.0.0.1:{}""#, free_port()), "");
        refused
            .insert_json5("transport/link/tx/threads", "2")
            .expect("a key zenoh reads");
        assert!(crate::open(refused).wait().is_err(), "CONTROL");
        let mut config = peer(&format!(r#""tcp/127.0.0.1:{}""#, free_port()), "");
        config
            .insert_json5(
                "plugins/storage_manager",
                r#"{ storages: { demo: { key_expr: "demo/**", volume: "memory" } } }"#,
            )
            .expect("a plugin's member zenoh reads");
        let opened = crate::open(config)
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
        for stated in [None, Some("5000")] {
            let mut config = peer(&format!(r#""tcp/127.0.0.1:{}""#, free_port()), "");
            if let Some(value) = stated {
                config
                    .insert_json5("routing/interests/timeout", value)
                    .expect("a key zenoh reads");
            }
            if let Err(refused) = crate::open(config).wait() {
                panic!("{stated:?}: {refused}");
            }
        }
    }

    /// Two sessions whose endpoints state connection keys in their `#` config, which the open
    /// reads, open over them and see each other, as the same pair without the config does (the
    /// CONTROL, `two_sessions_of_the_engine_open_and_see_each_other`); an endpoint key upstream's
    /// link acts on and this engine's links do not refuses the open by its name. Turned red by a
    /// key the open reads handed to the engine, whose reader refuses the endpoint, or a key the
    /// links would drop let through.
    #[test]
    fn an_endpoints_connection_keys_open_and_a_key_its_links_drop_refuses_the_open() {
        let port = free_port();
        let listener = crate::open(peer(
            &format!(r#""tcp/127.0.0.1:{port}#retry_period_init_ms=250""#),
            "",
        ))
        .wait()
        .expect("a listener whose endpoint states connection keys opens");
        let dialler = crate::open(peer(
            "",
            &format!(r#""tcp/127.0.0.1:{port}#retry_period_max_ms=4000""#),
        ))
        .wait()
        .expect("a dial whose endpoint states connection keys opens");
        assert_eq!(peers_of(&dialler).len(), 1, "the dial reaches the listener");
        drop(dialler);
        drop(listener);
        let refused = crate::open(peer(
            &format!(r#""tcp/127.0.0.1:{}#iface=lo""#, free_port()),
            "",
        ))
        .wait()
        .expect_err("a key the links drop refuses the open");
        assert!(refused.to_string().contains("iface"), "{refused}");
    }

    /// A document that states a key this engine does not act on is refused by the key, where the
    /// same peer without it opens (the CONTROL); a `tcp/` link's socket buffers, which the engine
    /// gives the sockets of its dials and its listeners, open as the peer without them does. Turned
    /// red by an open that reads a key and leaves it undone (`refuse_unmapped` handed another
    /// engine's carriage, or `resolve` leaving the key out of `ignored`), or by the engine refusing
    /// the buffers it gives.
    #[test]
    fn a_key_the_engine_does_not_act_on_refuses_the_open_and_a_socket_buffer_opens() {
        let opened = crate::open(peer(&format!(r#""tcp/127.0.0.1:{}""#, free_port()), ""))
            .wait()
            .expect("CONTROL: the peer opens");
        drop(opened);
        let mut buffered = peer(&format!(r#""tcp/127.0.0.1:{}""#, free_port()), "");
        buffered
            .insert_json5("transport/link/tcp/so_rcvbuf", "65536")
            .expect("a key zenoh reads");
        let opened = crate::open(buffered)
            .wait()
            .expect("a socket buffer the engine gives opens");
        drop(opened);
        // A key upstream acts on and no engine of wz does (`UNHONOURED_UPSTREAM_CONFIG_KEYS`), stated
        // away from its default.
        const NOT_ACTED_ON: &str = "transport/link/tx/threads";
        let mut config = peer(&format!(r#""tcp/127.0.0.1:{}""#, free_port()), "");
        config
            .insert_json5(NOT_ACTED_ON, "2")
            .expect("a key zenoh reads");
        let refused = crate::open(config)
            .wait()
            .expect_err("a key the engine does not act on refuses the open");
        assert!(refused.to_string().contains(NOT_ACTED_ON), "{refused}");
    }

    /// A listener's socket is given the buffers the document states for `tcp/` links, and an
    /// endpoint's own `#config` is laid over them key by key, each read back from the kernel
    /// against a socket set to the same size directly; a peer that states none keeps the kernel's
    /// own (the CONTROL). Turned red by the host's dial made without the plan's layer
    /// (`TcpDial::DEFAULT` in `host::links`), or by the layer laid over the endpoint.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_listeners_socket_takes_the_documents_buffers_under_its_endpoints() {
        use wz_host_test_support::socket_buffers::{asked, of_listener};

        let listened = |endpoint: &str, document: &[(&str, &str)]| {
            let port = free_port();
            let mut config = peer(&format!(r#""tcp/127.0.0.1:{port}{endpoint}""#), "");
            for (key, value) in document {
                config.insert_json5(key, value).expect("a key zenoh reads");
            }
            let session = crate::open(config).wait().expect("the peer opens");
            let buffers = of_listener(port);
            drop(session);
            buffers
        };
        let stated = asked(8192, 16384);
        assert_ne!(
            listened("", &[]).receive,
            stated.receive,
            "CONTROL: the kernel's own buffer differs"
        );
        const DOCUMENT: &[(&str, &str)] = &[
            ("transport/link/tcp/so_sndbuf", "8192"),
            ("transport/link/tcp/so_rcvbuf", "16384"),
        ];
        assert_eq!(listened("", DOCUMENT), stated);
        assert_eq!(
            listened("#so_rcvbuf=32768", DOCUMENT),
            asked(8192, 32768),
            "the endpoint's own over the document's"
        );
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

    /// On a POSIX host a session is read by a task of the receive runtime, as upstream's receive
    /// tasks run there, and by no thread of the engine's: a subscriber's callback runs on a thread
    /// of that runtime, and a close returns once that task has ended the read. Turned red by an
    /// open that starts the engine's read task (`start_turns`), whose thread is not the runtime's,
    /// or a close that waits for a read no task ends.
    #[cfg(unix)]
    #[test]
    fn a_session_is_read_by_a_task_of_the_receive_runtime() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        let key = "lab/coop/driven";
        let (sender, threads) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let _subscriber = listener
            .declare_subscriber(key)
            .callback(move |_sample: crate::sample::Sample| {
                let name = std::thread::current().name().map(str::to_owned);
                let _ = sender.lock().unwrap().send(name);
            })
            .wait()
            .expect("declares");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut heard = None;
        while heard.is_none() && Instant::now() < deadline {
            dialler.put(key, "x").wait().expect("puts");
            heard = threads.recv_timeout(Duration::from_millis(100)).ok();
        }
        let name = heard
            .expect("the put was heard")
            .expect("the receive runtime names its threads");
        assert!(name.starts_with("rx-"), "the callback ran on {name}");
        dialler.close().wait().expect("closes");
        listener.close().wait().expect("closes");
        assert!(dialler.is_closed() && listener.is_closed());
    }

    /// A router that looks for nobody, listening on `listen`, whose open is held for `delay_ms`.
    fn router(listen: &str, delay_ms: u32) -> Config {
        Config::from_json5(&format!(
            r#"{{ mode: "router",
                  listen: {{ endpoints: [{listen}] }},
                  scouting: {{ delay: {delay_ms}, multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration zenoh reads")
    }

    /// A client of the node that listens on `connect`.
    fn client(connect: &str) -> Config {
        Config::from_json5(&format!(
            r#"{{ mode: "client",
                  connect: {{ endpoints: [{connect}] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration zenoh reads")
    }

    /// What `told` hears of `put`, called again until something is heard or five seconds pass: a
    /// node is told of a subscriber a little after it is declared, and a put before then is
    /// routed to nobody.
    fn heard_of(told: &std::sync::mpsc::Receiver<String>, put: &dyn Fn()) -> Option<String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            put();
            if let Ok(sample) = told.recv_timeout(Duration::from_millis(100)) {
                return Some(sample);
            }
            if Instant::now() > deadline {
                return None;
            }
        }
    }

    /// A router opens, each client of it sees it as a router, and a put and a get of one client
    /// reach the subscriber and the queryable of the other through it. Turned red by an open that
    /// refuses the role, or one that leaves the session's node unset (`CoopConfig::node`), which
    /// forwards nothing between the two clients.
    #[test]
    fn a_router_routes_a_put_and_a_get_between_two_clients() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let router = crate::open(router(&endpoint, 0))
            .wait()
            .expect("the router opens");
        let asker = crate::open(client(&endpoint))
            .wait()
            .expect("a client of the router opens");
        let other = crate::open(client(&endpoint))
            .wait()
            .expect("another client of the router opens");
        for session in [&asker, &other] {
            let routers: Vec<String> = session
                .info()
                .routers_zid()
                .wait()
                .map(|zid| zid.to_string())
                .collect();
            assert_eq!(routers, [router.zid().to_string()]);
        }
        let (hears, told) = heard();
        let _subscriber = other
            .declare_subscriber("lab/routed/**")
            .callback(hears)
            .wait()
            .expect("declares");
        let put = || asker.put("lab/routed/a", "through").wait().expect("puts");
        assert_eq!(
            heard_of(&told, &put).as_deref(),
            Some("lab/routed/a Put through")
        );
        let _queryable = answering(&other, "lab/routed/ask", "answer");
        assert_eq!(answers_once(&asker, "lab/routed/ask", 1), ["answer"]);
    }

    /// The router's own subscriber hears a client's put, its own queryable answers a client's
    /// get, and its own put reaches a client's subscriber. Turned red by a router whose session
    /// is not its local face: the router then routes between the clients and the session's own
    /// entities meet nobody.
    #[test]
    fn a_routers_own_entities_meet_its_clients() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let router = crate::open(router(&endpoint, 0))
            .wait()
            .expect("the router opens");
        let (hears, told) = heard();
        let _subscriber = router
            .declare_subscriber("lab/hub/in/**")
            .callback(hears)
            .wait()
            .expect("declares");
        let _queryable = answering(&router, "lab/hub/ask", "hub");
        let dialler = crate::open(client(&endpoint))
            .wait()
            .expect("a client of the router opens");
        let put = || dialler.put("lab/hub/in/a", "up").wait().expect("puts");
        assert_eq!(
            heard_of(&told, &put).as_deref(),
            Some("lab/hub/in/a Put up")
        );
        assert_eq!(answers_once(&dialler, "lab/hub/ask", 1), ["hub"]);

        let (hears, told) = heard();
        let _subscriber = dialler
            .declare_subscriber("lab/hub/out/**")
            .callback(hears)
            .wait()
            .expect("declares");
        let put = || router.put("lab/hub/out/a", "down").wait().expect("puts");
        assert_eq!(
            heard_of(&told, &put).as_deref(),
            Some("lab/hub/out/a Put down")
        );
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
        let groups = format!(
            r#""udp/224.0.0.225:{}", "udp/224.0.0.226:{}""#,
            free_port(),
            free_port()
        );
        let Err(refused) = crate::open(router(&groups, 0)).wait() else {
            panic!("a router that joins two groups opened");
        };
        assert!(
            refused
                .to_string()
                .contains("more than one multicast group"),
            "{refused}"
        );
    }

    /// A router and two clients of it, each handed the member's key ids under `shared`, route a
    /// put on the key the dictionary names: the asker names it by its id, the router reads that id
    /// by the dictionary its face's link holds and names the key by it again on the other face.
    /// Turned red by an open that refuses a node the form or the dictionary, or one that does not
    /// hand the router's session the member's key ids. The CONTROL is
    /// `a_router_routes_a_put_and_a_get_between_two_clients`, the same world under `declared`.
    #[cfg(feature = "shared-key-ids")]
    #[test]
    fn a_router_routes_a_key_named_by_its_id_between_two_clients() {
        const KEY_IDS: &str = r#"zext: {
            policies: { "key-wire-form": "shared" },
            "key-ids": { dictionary: [ { id: 40, key: "lab/rig" } ] } }"#;
        let endpoint = format!("tcp/127.0.0.1:{}", free_port());
        let open = |document: String| {
            crate::open(Config::from_json5(&document).expect("a configuration zenoh reads")).wait()
        };
        let _router = open(format!(
            r#"{{ mode: "router", listen: {{ endpoints: ["{endpoint}"] }},
                  scouting: {{ multicast: {{ enabled: false }} }}, {KEY_IDS} }}"#
        ))
        .expect("a router opens with the member's key ids");
        let client = || {
            open(format!(
                r#"{{ mode: "client", connect: {{ endpoints: ["{endpoint}"] }},
                      scouting: {{ multicast: {{ enabled: false }} }}, {KEY_IDS} }}"#
            ))
            .expect("a client of the router opens with the member's key ids")
        };
        let asker = client();
        let other = client();
        let (hears, told) = heard();
        let _subscriber = other
            .declare_subscriber("lab/**")
            .callback(hears)
            .wait()
            .expect("declares");
        let put = || asker.put("lab/rig", "by id").wait().expect("puts");
        assert_eq!(heard_of(&told, &put).as_deref(), Some("lab/rig Put by id"));
    }

    /// A router's open is held for its `scouting/delay` in full though it looks for nobody, and
    /// one whose delay is zero is not. Turned red by a router's open that returns before its
    /// delay; the second half is the control, an open that is slow for another reason.
    #[test]
    fn a_routers_open_is_held_for_its_scouting_delay() {
        const DELAY: Duration = Duration::from_millis(1_000);
        let opened_in = |delay_ms: u32| {
            let began = Instant::now();
            let session = crate::open(router(r#""tcp/127.0.0.1:0""#, delay_ms))
                .wait()
                .expect("the router opens");
            let took = began.elapsed();
            session.close().wait().expect("closes");
            took
        };
        let held = opened_in(1_000);
        assert!(held >= DELAY, "held {held:?}");
        let unheld = opened_in(0);
        assert!(unheld < DELAY, "an open with no delay took {unheld:?}");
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

    /// A peer whose one listener's port is taken is refused in the words the tokio engine's
    /// session says it in, which name the listener as upstream's link does
    /// (`open_document::listener_failure`); the engine's refusal names its row. Turned red by an
    /// open that reports the engine's refusal as it is.
    #[test]
    fn a_listener_on_a_taken_port_is_refused_in_upstreams_words() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = taken.local_addr().expect("its address").port();
        let Err(refused) = crate::open(peer(&format!(r#""tcp/127.0.0.1:{port}""#), "")).wait()
        else {
            panic!("a peer on a taken port is refused");
        };
        let words = format!(
            "Can not create a new TCP listener bound to 127.0.0.1:{port}: the address cannot be \
             bound"
        );
        assert!(refused.to_string().contains(&words), "{refused}");
    }

    /// A peer that neither listens nor dials opens alone, as zenoh's peer starts with nothing to
    /// open, under the policy zenoh's preset turns on (`listen-in-background`); a client with
    /// nothing to dial and no scouting is still refused in upstream's words. Turned red by a build
    /// of this engine without that policy's capability, which refuses the peer.
    #[test]
    fn a_peer_with_nothing_to_open_starts_alone() {
        let alone = crate::open(peer("", ""))
            .wait()
            .expect("a peer with nothing to open opens");
        assert_eq!(alone.info().peers_zid().wait().count(), 0);
        let mut client = peer("", "");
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

    /// A session with a namespace sends what it puts under it and hears what arrives under it with
    /// the namespace taken off, its program's keys bare, as upstream's session does through the
    /// decorator its runtime sets on each face (`zenoh/src/net/runtime/mod.rs` @
    /// `(face.state.id, Arc::new(Namespace::new(ns.clone(), face)))`). Turned red by a build
    /// without the decorator (the open is refused) or one that sends the program's key as it is.
    #[test]
    fn a_namespace_prefixes_what_the_session_sends_and_strips_what_it_hears() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let plain = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let namespaced = crate::open(
            Config::from_json5(&format!(
                r#"{{ mode: "peer", namespace: "lab",
                      connect: {{ endpoints: [{endpoint}] }},
                      scouting: {{ multicast: {{ enabled: false }} }} }}"#
            ))
            .expect("a configuration zenoh reads"),
        )
        .wait()
        .expect("a session with a namespace opens");
        let (callback, received) = heard();
        let _outside = plain
            .declare_subscriber("lab/coop/ns")
            .callback(callback)
            .wait()
            .expect("declares");
        assert_eq!(
            put_until_heard(&namespaced, "coop/ns", "in", &received).as_deref(),
            Some("lab/coop/ns Put in")
        );
        let (callback, received) = heard();
        let _inside = namespaced
            .declare_subscriber("coop/back")
            .callback(callback)
            .wait()
            .expect("declares");
        assert_eq!(
            put_until_heard(&plain, "lab/coop/back", "out", &received).as_deref(),
            Some("coop/back Put out")
        );
    }

    /// A publisher's put and delete reach the other session's subscriber, a put of a publisher
    /// that writes to its own session alone reaches that session's subscriber and not the peer's,
    /// and an undeclared publisher is one the session no longer holds. Turned red by a publisher
    /// the engine does not declare, or a publisher's put that does not keep its destination.
    #[test]
    fn a_publishers_data_reaches_the_subscribers_its_destination_names() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        let key = "lab/coop/published";
        let (callback, received) = heard();
        let _subscriber = listener
            .declare_subscriber(key)
            .callback(callback)
            .wait()
            .expect("declares");
        let publisher = dialler.declare_publisher(key).wait().expect("declares");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut first = None;
        while first.is_none() && Instant::now() < deadline {
            publisher.put("one").wait().expect("puts");
            first = received.recv_timeout(Duration::from_millis(100)).ok();
        }
        assert_eq!(first.as_deref(), Some(format!("{key} Put one").as_str()));
        publisher.delete().wait().expect("deletes");
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut deleted = false;
        while !deleted && Instant::now() < deadline {
            if let Ok(heard) = received.recv_timeout(Duration::from_millis(100)) {
                deleted = heard == format!("{key} Delete ");
            }
        }
        assert!(deleted, "the publisher's delete reached the subscriber");

        let own = "lab/coop/own";
        let (own_callback, own_received) = heard();
        let _own = dialler
            .declare_subscriber(own)
            .callback(own_callback)
            .wait()
            .expect("declares");
        let (peer_callback, peer_received) = heard();
        let _peer = listener
            .declare_subscriber(own)
            .callback(peer_callback)
            .wait()
            .expect("declares");
        let local = dialler
            .declare_publisher(own)
            .allowed_destination(crate::sample::Locality::SessionLocal)
            .wait()
            .expect("declares");
        local.put("here").wait().expect("puts");
        assert_eq!(
            next_heard(&own_received).as_deref(),
            Some(format!("{own} Put here").as_str())
        );
        assert_eq!(
            peer_received.recv_timeout(Duration::from_millis(500)).ok(),
            None,
            "a session-local publisher's put reached a peer"
        );
        publisher.undeclare().wait().expect("undeclares");
        local.undeclare().wait().expect("undeclares");
    }

    /// A publisher's matching listener is told when a peer's subscriber on its key comes and when
    /// it goes, and its matching status reads the same; a publisher that writes to its peers alone
    /// does not count its own session's subscriber. Turned red by a matching listener or status the
    /// engine does not carry, a destination not handed to the engine, or a peer's subscriber not
    /// counted.
    #[test]
    fn a_publishers_matching_follows_the_subscribers_its_destination_counts() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        let key = "lab/coop/matched";
        let publisher = dialler.declare_publisher(key).wait().expect("declares");
        let matching = |publisher: &crate::pubsub::Publisher<'_>| {
            publisher
                .matching_status()
                .wait()
                .expect("a matching status")
                .matching()
        };
        assert!(!matching(&publisher), "nothing subscribes yet");
        let (sender, told) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let _listening = publisher
            .matching_listener()
            .callback(move |status: crate::matching::MatchingStatus| {
                let _ = sender.lock().unwrap().send(status.matching());
            })
            .wait()
            .expect("a matching listener");
        let subscriber = listener
            .declare_subscriber(key)
            .callback(|_| {})
            .wait()
            .expect("declares");
        assert_eq!(told.recv_timeout(Duration::from_secs(5)).ok(), Some(true));
        assert!(matching(&publisher), "a peer's subscriber matches");
        subscriber.undeclare().wait().expect("undeclares");
        assert_eq!(told.recv_timeout(Duration::from_secs(5)).ok(), Some(false));
        assert!(!matching(&publisher), "the peer's subscriber is gone");

        let remote_only = dialler
            .declare_publisher(key)
            .allowed_destination(crate::sample::Locality::Remote)
            .wait()
            .expect("declares");
        let _own = dialler
            .declare_subscriber(key)
            .callback(|_| {})
            .wait()
            .expect("declares");
        assert!(matching(&publisher), "the session's own subscriber counts");
        assert!(
            !matching(&remote_only),
            "a publisher to the peers alone counts no subscriber of its own session"
        );
    }

    /// The replies a get of `selector` from `session` is answered with within a couple of
    /// seconds, as `(key, payload)`.
    fn admin_answers(session: &crate::Session, selector: &str) -> Vec<(String, String)> {
        let replies = session.get(selector).wait().expect("asks");
        let mut found = Vec::new();
        while let Ok(Some(reply)) = replies.recv_timeout(Duration::from_secs(2)) {
            if let Ok(sample) = reply.result() {
                found.push((
                    sample.key_expr().to_string(),
                    sample
                        .payload()
                        .try_to_string()
                        .expect("a text payload")
                        .into_owned(),
                ));
            }
        }
        found
    }

    /// A peer whose configuration enables its admin space answers its root to itself and to a
    /// peer linked to it, with its zid, the port it listens on, its `metadata` and the peer as its
    /// session; a write under `config/plugins/**`, the keys a running session lets be written, is
    /// read by the next answer of the `config` leg; and a peer whose space may not be read, or that
    /// leaves it off, answers nothing. Turned red by an admin space the session does not host on
    /// this engine, a document kept as the open stated it, or a read permission not read.
    #[test]
    fn a_peers_admin_space_answers_its_root_and_reads_its_config_at_each_query() {
        let admin = |endpoint: &str, read: bool, enabled: bool| {
            Config::from_json5(&format!(
                r#"{{ mode: "peer",
                      listen: {{ endpoints: ["{endpoint}"] }},
                      scouting: {{ multicast: {{ enabled: false }} }},
                      metadata: {{ name: "before" }},
                      adminspace: {{ enabled: {enabled},
                                     permissions: {{ read: {read}, write: true }} }} }}"#
            ))
            .expect("a configuration zenoh reads")
        };
        // The one answer `asker` is given for `selector` once `holds` it, or what it was last
        // given: a peer that dialled is told of the space's queryable after its open.
        let answered = |asker: &crate::Session, selector: &str, holds: &dyn Fn(&str) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let found = admin_answers(asker, selector);
                let done = matches!(found.as_slice(), [(_, body)] if holds(body));
                if done || Instant::now() >= deadline {
                    return found;
                }
            }
        };
        let endpoint = format!("tcp/127.0.0.1:{}", free_port());
        let listener = crate::open(admin(&endpoint, true, true))
            .wait()
            .expect("the peer opens with its admin space");
        let dialler = crate::open(peer("", &format!(r#""{endpoint}""#)))
            .wait()
            .expect("a peer dials it");
        let zid = listener.zid().to_string();
        let root = format!("@/{zid}/peer");
        let dialler_zid = dialler.zid().to_string();
        for asker in [&listener, &dialler] {
            let found = answered(asker, &root, &|body| body.contains(&dialler_zid));
            let [(key, body)] = found.as_slice() else {
                panic!("one root: {found:?}");
            };
            assert_eq!(key, &root);
            assert!(body.contains(&zid), "{body}");
            assert!(body.contains(&endpoint), "{body}");
            assert!(body.contains(&dialler_zid), "{body}");
            assert!(body.contains(r#""name":"before""#), "{body}");
        }

        let config = format!("{root}/config");
        let probe = r#""probe":42"#;
        let before = admin_answers(&dialler, &config);
        assert!(
            matches!(before.as_slice(), [(_, body)] if !body.contains(probe)),
            "the document before the write: {before:?}"
        );
        listener
            .put(format!("{config}/plugins/probe"), "42")
            .wait()
            .expect("writes the config");
        let found = answered(&dialler, &config, &|body| body.contains(probe));
        assert!(
            matches!(found.as_slice(), [(key, body)] if key == &config && body.contains(probe)),
            "the write is read: {found:?}"
        );

        for (read, enabled) in [(false, true), (true, false)] {
            let session = crate::open(admin("tcp/127.0.0.1:0", read, enabled))
                .wait()
                .expect("opens");
            let zid = session.zid();
            assert_eq!(
                admin_answers(&session, &format!("@/{zid}/peer/**")),
                Vec::<(String, String)>::new(),
                "read {read}, enabled {enabled}"
            );
        }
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

    /// What `received` hears next, waiting up to five seconds.
    fn next_heard(received: &std::sync::mpsc::Receiver<String>) -> Option<String> {
        received.recv_timeout(Duration::from_secs(5)).ok()
    }

    /// The keys of the tokens a liveliness get of `key` from `session` is answered with, sorted.
    fn tokens_alive(session: &crate::Session, key: &str) -> Vec<String> {
        let replies = session
            .liveliness()
            .get(key)
            .timeout(Duration::from_secs(1))
            .wait()
            .expect("the liveliness get is asked");
        let mut keys: Vec<String> = replies
            .iter()
            .filter_map(|reply| reply.result().ok().map(|s| s.key_expr().to_string()))
            .collect();
        keys.sort();
        keys
    }

    /// A token one session declares is told to the other session's liveliness subscriber, to one
    /// declared after it with its history, and answers the other's liveliness get; its
    /// undeclaration is told as a delete and leaves the get unanswered. Turned red by an engine
    /// that refuses the token, the subscriber or the get, by a subscriber declared with its
    /// history that is not told of a token already alive, or by a retraction that is not told.
    #[test]
    fn a_token_reaches_the_other_sessions_liveliness_subscribers_and_get() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        let (live, told) = heard();
        let _subscriber = listener
            .liveliness()
            .declare_subscriber("lab/live/**")
            .callback(live)
            .wait()
            .expect("a liveliness subscriber is declared");
        let token = dialler
            .liveliness()
            .declare_token("lab/live/a")
            .wait()
            .expect("a token is declared");
        assert_eq!(next_heard(&told).as_deref(), Some("lab/live/a Put "));

        let (late, told_late) = heard();
        let _late = listener
            .liveliness()
            .declare_subscriber("lab/live/**")
            .history(true)
            .callback(late)
            .wait()
            .expect("a liveliness subscriber with its history is declared");
        assert_eq!(next_heard(&told_late).as_deref(), Some("lab/live/a Put "));
        assert_eq!(tokens_alive(&listener, "lab/live/**"), ["lab/live/a"]);

        token.undeclare().wait().expect("the token is undeclared");
        assert_eq!(next_heard(&told).as_deref(), Some("lab/live/a Delete "));
        assert_eq!(
            next_heard(&told_late).as_deref(),
            Some("lab/live/a Delete ")
        );
        assert!(tokens_alive(&listener, "lab/live/**").is_empty());
    }

    /// A session's own token is told to its own liveliness subscriber and answers its own
    /// liveliness get, as upstream's session tells and answers it. Turned red by a session opened
    /// with its tokens told to its peers alone (`liveliness_to_self`).
    #[test]
    fn a_sessions_own_token_reaches_its_own_liveliness_subscriber_and_get() {
        let session = crate::open(peer(r#""tcp/127.0.0.1:0""#, ""))
            .wait()
            .expect("a peer opens alone");
        let (live, told) = heard();
        let _subscriber = session
            .liveliness()
            .declare_subscriber("lab/own/**")
            .callback(live)
            .wait()
            .expect("a liveliness subscriber is declared");
        let token = session
            .liveliness()
            .declare_token("lab/own/a")
            .wait()
            .expect("a token is declared");
        assert_eq!(next_heard(&told).as_deref(), Some("lab/own/a Put "));
        assert_eq!(tokens_alive(&session, "lab/own/**"), ["lab/own/a"]);
        token.undeclare().wait().expect("the token is undeclared");
        assert_eq!(next_heard(&told).as_deref(), Some("lab/own/a Delete "));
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
        let found_none = open_error(unreachable(Refusal::NoNodeFound), scope(None)).to_string();
        assert!(found_none.starts_with("timeout"), "{found_none}");
    }

    /// An endpoint's batch the open refused is told in the sentence of its refusal, which names
    /// the endpoint, the key, the value and the bound. Turned red by the refusal left to the arm
    /// of every other refusal, which dumps the enum without the key.
    #[test]
    fn a_refused_endpoint_batch_is_told_with_its_key_value_and_bound() {
        use super::{open_error, OpenScope};
        use wz_capi_coop::open_source::EndpointBatchRefusal;
        use wz_session_core::locator_grammar::EndpointBatchRefused;
        use wz_session_core::transport_refusal::EndpointAt;
        let refused = super::OpenError::EndpointBatch(EndpointBatchRefusal {
            at: EndpointAt::Dial(0),
            why: EndpointBatchRefused::PastSession {
                stated: 70_000,
                session: 2048,
            },
        });
        let scope = OpenScope {
            dialled: None,
            listen: Vec::new(),
            listen_deadline: false,
        };
        let told = open_error(refused, scope).to_string();
        for word in ["endpoint 0 to dial", "`batch_size`", "70000", "2048"] {
            assert!(told.contains(word), "{word} in {told}");
        }
    }

    /// A port named 0 is reported by the port the stack chose, where a peer then dials the
    /// session, and the peer is listed among the session's transports. Turned red by an engine
    /// that reports no locator (the provided empty answer), a locator still naming port 0, or
    /// transports listed as none while a peer is up.
    #[cfg(feature = "unstable")]
    #[test]
    fn a_port_named_0_is_reported_as_bound_and_dialled_there() {
        let listener = crate::open(peer(r#""tcp/127.0.0.1:0""#, ""))
            .wait()
            .expect("the listening peer opens");
        let locators: Vec<String> = listener
            .info()
            .locators()
            .wait()
            .iter()
            .map(ToString::to_string)
            .collect();
        let [bound] = locators.as_slice() else {
            panic!("one port, one locator: {locators:?}");
        };
        assert!(
            bound.starts_with("tcp/127.0.0.1:") && !bound.ends_with(":0"),
            "{bound}"
        );
        let dialler = crate::open(peer("", &format!(r#""{bound}""#)))
            .wait()
            .expect("the peer dials the reported locator");
        assert_eq!(peers_of(&dialler), vec![listener.zid().to_string()]);
        let zids: Vec<String> = listener
            .info()
            .transports()
            .wait()
            .map(|transport| transport.zid().to_string())
            .collect();
        assert_eq!(zids, vec![dialler.zid().to_string()]);
    }

    /// A face that comes up is told to a watch of the session's transports as a put of its peer's
    /// zid, and its going down as a delete. Turned red by a watch the engine refuses, or one told
    /// nothing as the peer dials and closes.
    #[cfg(feature = "unstable")]
    #[test]
    fn a_face_that_comes_and_goes_is_told_to_a_transport_events_listener() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let (sender, events) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let _watch = listener
            .info()
            .transport_events_listener()
            .history(false)
            .callback(move |event| {
                let _ = sender.lock().unwrap().send(format!(
                    "{} {:?}",
                    event.transport().zid(),
                    event.kind()
                ));
            })
            .wait()
            .expect("a watch of the transports is declared");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        let zid = dialler.zid().to_string();
        assert_eq!(next_heard(&events), Some(format!("{zid} Put")));
        dialler.close().wait().expect("closes");
        assert_eq!(next_heard(&events), Some(format!("{zid} Delete")));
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

    /// A message longer than a batch crosses in fragments and is rejoined whole by the session
    /// that receives it, up to the size upstream rejoins (`transport/link/rx/max_message_size`)
    /// and not only up to the zenoh-pico preset's bound of the build. Turned red by a build of this
    /// engine whose chains are held to that bound (`grow-with-peers` dropped from `engine-coop`).
    #[test]
    fn a_message_longer_than_a_batch_is_rejoined_whole() {
        const LENGTH: usize = 200_000;
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        let (sender, received) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let _subscriber = listener
            .declare_subscriber("lab/coop/long")
            .callback(move |sample: crate::sample::Sample| {
                let _ = sender
                    .lock()
                    .unwrap()
                    .send(sample.payload().to_bytes().into_owned());
            })
            .wait()
            .expect("declares");
        let payload: Vec<u8> = (0..LENGTH).map(|at| (at % 251) as u8).collect();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut heard = None;
        while heard.is_none() && Instant::now() < deadline {
            dialler
                .put("lab/coop/long", payload.clone())
                .wait()
                .expect("puts");
            heard = received.recv_timeout(Duration::from_millis(200)).ok();
        }
        assert_eq!(heard.as_deref().map(<[u8]>::len), Some(LENGTH));
        assert!(
            heard.as_deref() == Some(payload.as_slice()),
            "the bytes differ"
        );
    }

    /// A peer that states a batch of 64 bytes, under the room of its handshake's messages, opens a
    /// client that dials it, and a put longer than that batch crosses each way in fragments and is
    /// rejoined whole: the batch bounds what the link carries once open, not its handshake. Turned
    /// red by an acceptor whose handshake reads or writes at the batch it states, or whose
    /// fragments of a message overrun the batch it agreed.
    #[test]
    fn a_peer_of_a_batch_under_its_handshake_opens_a_client_and_rejoins_its_puts() {
        const LENGTH: usize = 300;
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let small = Config::from_json5(&format!(
            r#"{{ mode: "peer",
                  listen: {{ endpoints: [{endpoint}] }},
                  transport: {{ link: {{ tx: {{ batch_size: 64 }} }} }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration zenoh reads");
        let listener = crate::open(small)
            .wait()
            .expect("the peer of a small batch opens");
        let dialler = crate::open(client(&endpoint))
            .wait()
            .expect("a client of the peer of a small batch opens");
        let payload: Vec<u8> = (0..LENGTH).map(|at| (at % 251) as u8).collect();
        for (from, to, key) in [
            (&dialler, &listener, "lab/coop/small/up"),
            (&listener, &dialler, "lab/coop/small/down"),
        ] {
            let (sender, received) = std::sync::mpsc::channel();
            let sender = std::sync::Mutex::new(sender);
            let _subscriber = to
                .declare_subscriber(key)
                .callback(move |sample: crate::sample::Sample| {
                    let _ = sender
                        .lock()
                        .unwrap()
                        .send(sample.payload().to_bytes().into_owned());
                })
                .wait()
                .expect("declares");
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut heard = None;
            while heard.is_none() && Instant::now() < deadline {
                from.put(key, payload.clone()).wait().expect("puts");
                heard = received.recv_timeout(Duration::from_millis(200)).ok();
            }
            assert!(
                heard.as_deref() == Some(payload.as_slice()),
                "a put of {LENGTH} bytes on {key}: {:?} bytes heard",
                heard.as_deref().map(<[u8]>::len)
            );
        }
        dialler.close().wait().expect("closes");
        listener.close().wait().expect("closes");
    }

    /// A put a client sends just before it closes reaches the subscriber of the peer it dialled:
    /// the peer hands on what it read ahead of the client's `Close`, as upstream's receive task
    /// does. CONTROL: the client matches the subscriber before it puts, so the put is sent. Turned
    /// red by a face that drops what it read but has not delivered once the `Close` behind it is
    /// read, or by a close that does not send what was put before it.
    #[test]
    fn a_put_a_client_sends_just_before_it_closes_reaches_its_peer() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let (sender, received) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let _subscriber = listener
            .declare_subscriber("lab/coop/last")
            .callback(move |sample: crate::sample::Sample| {
                let _ = sender
                    .lock()
                    .unwrap()
                    .send(sample.payload().to_bytes().into_owned());
            })
            .wait()
            .expect("declares");
        let dialler = crate::open(client(&endpoint))
            .wait()
            .expect("the client opens");
        let publisher = dialler
            .declare_publisher("lab/coop/last")
            .wait()
            .expect("declares");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !publisher
            .matching_status()
            .wait()
            .expect("the matching status of a declared publisher")
            .matching()
        {
            assert!(
                Instant::now() < deadline,
                "CONTROL: the client matched the peer's subscriber"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        publisher.put("last").wait().expect("puts");
        drop(publisher);
        dialler.close().wait().expect("closes");
        assert_eq!(
            received
                .recv_timeout(Duration::from_secs(5))
                .ok()
                .as_deref(),
            Some(&b"last"[..])
        );
        listener.close().wait().expect("closes");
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

    /// The payloads of the replies a get of `key` from `from` is handed, once they number
    /// `count` or after five seconds: a session that has just met another may ask before the
    /// other's queryable is declared to it.
    fn answers_once(from: &crate::Session, key: &str, count: usize) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let answered = answers(from, key);
            if answered.len() >= count || Instant::now() > deadline {
                return answered;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// A peer that listens on `listen` and whose document enables the runtime admin space under
    /// the permissions `read` and `write`.
    fn admin_peer(listen: &str, read: bool, write: bool) -> crate::Session {
        crate::open(
            Config::from_json5(&format!(
                r#"{{ mode: "peer",
                      listen: {{ endpoints: [{listen}] }},
                      scouting: {{ multicast: {{ enabled: false }} }},
                      adminspace: {{ enabled: true,
                                     permissions: {{ read: {read}, write: {write} }} }} }}"#
            ))
            .expect("a configuration zenoh reads"),
        )
        .wait()
        .expect("a peer whose document enables the admin space opens")
    }

    /// A peer whose document enables the runtime admin space answers its root under its own role,
    /// to a peer it is linked to and to itself, and nothing under another role; a peer whose
    /// document does not enable it answers nothing (the control). Turned red by a space this
    /// engine does not declare, one declared under another role, or one declared where the
    /// document does not enable it.
    #[test]
    fn a_peer_answers_its_runtime_admin_space_under_its_own_role() {
        let port = free_port();
        let admin = admin_peer(&format!("\"tcp/127.0.0.1:{port}\""), true, false);
        let other = crate::open(peer("", &format!("\"tcp/127.0.0.1:{port}\"")))
            .wait()
            .expect("opens");
        assert!(!peers_of(&other).is_empty(), "the two peers meet");
        let zid = admin.zid();
        let roots = answers_once(&other, &format!("@/{zid}/peer"), 1);
        assert_eq!(
            roots.len(),
            1,
            "the peer's root, asked by the other: {roots:?}"
        );
        assert!(roots[0].contains("\"sessions\""), "{}", roots[0]);
        assert_eq!(
            answers_once(&admin, &format!("@/{zid}/peer"), 1).len(),
            1,
            "the peer's root, asked by the peer itself"
        );
        assert!(answers(&other, &format!("@/{zid}/router/**")).is_empty());
        let other_zid = other.zid();
        assert!(
            answers(&admin, &format!("@/{other_zid}/**")).is_empty(),
            "a peer whose document does not enable the space answers none of it"
        );
    }

    /// A peer whose document withholds the read permission answers a get of its admin space with
    /// nothing but its end, beside one that grants it (the control). Turned red by a space
    /// answered without the permission.
    #[test]
    fn a_peer_without_the_read_permission_answers_its_admin_space_nothing() {
        let closed = admin_peer("\"tcp/127.0.0.1:0\"", false, false);
        let zid = closed.zid();
        assert!(answers(&closed, &format!("@/{zid}/peer/**")).is_empty());
        let open = admin_peer("\"tcp/127.0.0.1:0\"", true, false);
        let zid = open.zid();
        assert!(!answers_once(&open, &format!("@/{zid}/peer/**"), 1).is_empty());
    }

    /// The configuration of a peer is written through its admin space when its document grants
    /// the write permission, by a key whose zid and role may be wildcards; the space's `config`
    /// leg then reports the document as written, and a delete removes what a put wrote. A peer
    /// granted no write is not changed. Turned red by a write applied without the permission, one
    /// not applied with it, or a `config` leg that reports the document the open read rather than
    /// the one the session holds.
    #[test]
    fn the_config_of_a_peer_is_written_through_its_admin_space() {
        let wait_for = |session: &crate::Session, key: &str, expected: Option<&str>| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let value = session.0.config.lock().get_json(key).ok();
                if value.as_deref() == expected || Instant::now() > deadline {
                    return value.as_deref() == expected;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };

        let writable = admin_peer("\"tcp/127.0.0.1:0\"", true, true);
        let zid = writable.zid();
        writable
            .put("@/*/peer/config/plugins/admin_wildcard/value", "1")
            .wait()
            .expect("puts");
        assert!(wait_for(
            &writable,
            "plugins/admin_wildcard/value",
            Some("1")
        ));
        let config = answers_once(&writable, &format!("@/{zid}/peer/config"), 1);
        assert!(
            config
                .iter()
                .any(|document| document.contains("admin_wildcard")),
            "the config leg reports the write: {config:?}"
        );
        writable
            .delete(format!("@/{zid}/*/config/plugins/admin_wildcard"))
            .wait()
            .expect("deletes");
        assert!(wait_for(&writable, "plugins/admin_wildcard", None));

        let read_only = admin_peer("\"tcp/127.0.0.1:0\"", true, false);
        read_only
            .put("@/*/peer/config/plugins/admin_refused/value", "1")
            .wait()
            .expect("puts");
        assert!(
            !wait_for(&read_only, "plugins/admin_refused/value", Some("1")),
            "a peer granted no write is not written"
        );
    }

    /// A node reads its read permission at each get, on one session of one client: granted, a get of
    /// the admin space is answered; withdrawn in the node's configuration it is not; granted again,
    /// it is. Turned red by a permission read once for the node or once for a session.
    #[test]
    fn a_node_reads_its_read_permission_at_each_get_of_one_session() {
        let port = free_port();
        let admin = admin_peer(&format!("\"tcp/127.0.0.1:{port}\""), true, true);
        let client = crate::open(peer("", &format!("\"tcp/127.0.0.1:{port}\"")))
            .wait()
            .expect("opens");
        let space = format!("@/{}/peer/**", admin.zid());
        assert!(!answers_once(&client, &space, 1).is_empty(), "granted");
        for granted in [false, true] {
            admin
                .0
                .config
                .lock()
                .insert_json5("adminspace/permissions/read", &granted.to_string())
                .expect("a permission the document states");
            assert_eq!(!answers(&client, &space).is_empty(), granted);
        }
    }

    /// A node's read permission is not written through its admin space: where the document grants
    /// the write permission and withholds the read one, a put of upstream's key of the read one
    /// changes nothing, while a key under `plugins/` put after it is written. Turned red by a node
    /// that applies the write, which would let a client that may write grant itself the read.
    #[test]
    fn the_read_permission_of_a_node_is_not_written_through_its_admin_space() {
        let admin = admin_peer("\"tcp/127.0.0.1:0\"", false, true);
        let config = format!("@/{}/peer/config", admin.zid());
        let held = |key: &str| admin.0.config.lock().get_json(key).ok();
        for (key, value) in [
            ("adminspace/permissions/read", "true"),
            ("plugins/after", "1"),
        ] {
            admin
                .put(format!("{config}/{key}"), value)
                .wait()
                .expect("puts");
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while held("plugins/after").as_deref() != Some("1") {
            assert!(Instant::now() < deadline, "the later write is applied");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            held("adminspace/permissions/read").as_deref(),
            Some("false")
        );
    }

    /// A plugin started on a peer whose document enables the runtime admin space is put each write
    /// under `config/plugins/<name>` before it lands, with the path below the plugin and the
    /// document the write makes, and a write it refuses does not land; a plugin of another name is
    /// not asked (the control). Turned red by an admin space that does not hang the check on the
    /// node's configuration, by a refused write that lands, or by a check put to another plugin.
    #[cfg(feature = "plugins")]
    #[test]
    fn a_started_plugin_is_put_each_write_of_its_configuration_through_the_admin_space() {
        use std::sync::{Arc, Mutex};

        use zenoh_util::ffi::JsonKeyValueMap;

        type Asked = Arc<Mutex<Vec<(String, String)>>>;
        struct Volumes(Asked);
        impl crate::internal::plugins::RunningPluginTrait for Volumes {
            fn plugin_version(&self) -> &'static str {
                "0.0.1"
            }

            fn plugin_long_version(&self) -> &'static str {
                "v0.0.1"
            }

            fn config_checker(
                &self,
                path: &str,
                _current: &JsonKeyValueMap,
                new: &JsonKeyValueMap,
            ) -> zenoh_result::ZResult<Option<JsonKeyValueMap>> {
                let new: serde_json::Map<String, serde_json::Value> = new.into();
                let volume = new
                    .get("volume")
                    .map(ToString::to_string)
                    .unwrap_or_default();
                self.0
                    .lock()
                    .unwrap()
                    .push((path.to_owned(), volume.clone()));
                if volume == r#""refused""# {
                    zenoh_result::bail!("no such volume");
                }
                Ok(None)
            }
        }
        let asked_at_least = |asked: &Asked, count: usize| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while asked.lock().unwrap().len() < count && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            asked.lock().unwrap().len() >= count
        };

        let session = admin_peer("\"tcp/127.0.0.1:0\"", true, true);
        let zid = session.zid();
        let (asked, other): (Asked, Asked) = Default::default();
        session.start_plugin("volumes", Box::new(Volumes(asked.clone())));
        session.start_plugin("other", Box::new(Volumes(other.clone())));
        let held = || {
            session
                .0
                .config
                .lock()
                .get_json("plugins/volumes/volume")
                .ok()
        };

        session
            .put(
                format!("@/{zid}/peer/config/plugins/volumes/volume"),
                r#""mem""#,
            )
            .wait()
            .expect("puts");
        assert!(asked_at_least(&asked, 1), "the plugin is asked");
        assert_eq!(held().as_deref(), Some(r#""mem""#));
        session
            .put(
                format!("@/{zid}/peer/config/plugins/volumes/volume"),
                r#""refused""#,
            )
            .wait()
            .expect("puts");
        assert!(asked_at_least(&asked, 2), "the plugin is asked again");
        assert_eq!(
            held().as_deref(),
            Some(r#""mem""#),
            "a refused write does not land"
        );
        assert_eq!(
            *asked.lock().unwrap(),
            [
                ("volume".to_owned(), r#""mem""#.to_owned()),
                ("volume".to_owned(), r#""refused""#.to_owned()),
            ]
        );
        assert!(other.lock().unwrap().is_empty());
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

    /// A querier of one session is answered by the other's queryable, as a get of the session is,
    /// and its undeclaration ends a get of it that is still under way, long before the get's own
    /// timeout. Turned red by a querier the engine refuses, or an undeclaration that does not end
    /// the gets the querier owns.
    #[test]
    fn a_querier_asks_as_a_get_does_and_its_undeclaration_ends_its_gets() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        let _queryable = answering(&listener, "lab/coop/querier", "answer");
        // A queryable that keeps each query and answers none, so a get of it stays under way
        // until its timeout or its end. Declared before the answer below is sent, so the
        // dialler holds it once it has read that answer, which comes after it on the link.
        let (keep, held) = std::sync::mpsc::channel();
        let keep = std::sync::Mutex::new(keep);
        let _holding = listener
            .declare_queryable("lab/coop/held")
            .callback(move |query| {
                let _ = keep.lock().unwrap().send(query);
            })
            .wait()
            .expect("declares");
        let querier = dialler
            .declare_querier("lab/coop/querier")
            .timeout(Duration::from_secs(2))
            .wait()
            .expect("declares a querier");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got = Vec::new();
        while got.is_empty() && Instant::now() < deadline {
            got = querier
                .get()
                .wait()
                .expect("asks")
                .iter()
                .map(|reply| {
                    let sample = reply.result().expect("a sample");
                    String::from_utf8_lossy(&sample.payload().to_bytes()).into_owned()
                })
                .collect();
        }
        assert_eq!(got, ["answer"], "the get of the querier across the link");

        let querier = dialler
            .declare_querier("lab/coop/held")
            .timeout(Duration::from_secs(30))
            .wait()
            .expect("declares a querier");
        let replies = querier.get().wait().expect("asks");
        let _query = held
            .recv_timeout(Duration::from_secs(5))
            .expect("the get of the querier reached the holding queryable");
        assert!(
            matches!(replies.recv_timeout(Duration::from_millis(200)), Ok(None)),
            "the get of the querier is under way before its undeclaration"
        );
        querier.undeclare().wait().expect("undeclares");
        let ended = replies.recv_timeout(Duration::from_secs(5));
        assert!(
            ended.is_err(),
            "the get of an undeclared querier is under way: {ended:?}"
        );
    }

    /// A querier's matching listener is told when a peer's queryable on its key comes and when it
    /// goes, and its matching status reads the same, as a publisher's follow a peer's subscriber.
    /// Turned red by a querier the engine refuses, or a matching of queryables that does not count
    /// what the peers declared.
    #[test]
    fn a_queriers_matching_follows_a_peers_queryable() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        let key = "lab/coop/querier-matched";
        let querier = dialler
            .declare_querier(key)
            .wait()
            .expect("declares a querier");
        let matching = |querier: &crate::query::Querier<'_>| {
            querier
                .matching_status()
                .wait()
                .expect("a matching status")
                .matching()
        };
        assert!(!matching(&querier), "nothing answers yet");
        let (sender, told) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let _listening = querier
            .matching_listener()
            .callback(move |status: crate::matching::MatchingStatus| {
                let _ = sender.lock().unwrap().send(status.matching());
            })
            .wait()
            .expect("a matching listener");
        let queryable = answering(&listener, key, "answer");
        assert_eq!(told.recv_timeout(Duration::from_secs(5)).ok(), Some(true));
        assert!(matching(&querier), "a peer's queryable matches");
        queryable.undeclare().wait().expect("undeclares");
        assert_eq!(told.recv_timeout(Duration::from_secs(5)).ok(), Some(false));
        assert!(!matching(&querier), "the peer's queryable is gone");
    }

    /// A querier's matching status and its listener count a peer's queryable as the session's
    /// `querier-matching-includes` says: under zenoh's preset, which turns it on, only one whose
    /// key includes the querier's, and under a document that turns it off every one the querier's
    /// get reaches, which is sent alike under both. Turned red by an engine that counts the
    /// peers' queryables one way whatever the policy (`Peers::matching_declares`), or by a preset
    /// of zenoh's that leaves the policy off.
    #[cfg(feature = "open-policies")]
    #[test]
    fn a_queriers_matching_counts_a_peers_queryable_as_the_policy_says() {
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let including = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        assert!(
            including
                .resolved_policies()
                .policy
                .querier_matching_includes(),
            "zenoh's preset counts by inclusion"
        );
        let mut document = peer("", &endpoint);
        document
            .state_policy("querier-matching-includes", "off")
            .expect("a hosted build holds both values");
        let meeting = crate::open(document)
            .wait()
            .expect("the peer of the other rule opens");
        let (wide, part) = ("lab/coop/included/**", "lab/coop/included/part");
        let matching = |querier: &crate::query::Querier<'_>| {
            querier
                .matching_status()
                .wait()
                .expect("a matching status")
                .matching()
        };
        // A declaration crosses the link after the call that made it returns.
        let within = |querier: &crate::query::Querier<'_>| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !matching(querier) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            matching(querier)
        };
        let querier = including.declare_querier(wide).wait().expect("declares");
        let exact = including.declare_querier(part).wait().expect("declares");
        let control = meeting.declare_querier(wide).wait().expect("declares");
        let (sender, told) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let _listening = querier
            .matching_listener()
            .callback(move |status: crate::matching::MatchingStatus| {
                let _ = sender.lock().unwrap().send(status.matching());
            })
            .wait()
            .expect("a matching listener");
        let narrow = listener
            .declare_queryable(part)
            .callback(move |query| {
                query.reply(part, "part").wait().expect("replies");
            })
            .wait()
            .expect("declares");
        assert!(
            within(&exact),
            "the peer's queryable is declared to the session"
        );
        assert!(
            !matching(&querier),
            "a queryable on a part of the querier's key is counted"
        );
        assert!(
            within(&control),
            "CONTROL: with the policy off the same queryable is counted"
        );
        assert_eq!(
            answers_once(&including, wide, 1),
            ["part".to_owned()],
            "the get reaches the queryable its status does not count"
        );
        assert_eq!(
            told.recv_timeout(Duration::from_millis(200)).ok(),
            None,
            "the listener was told of a queryable its status does not count"
        );
        let whole = listener
            .declare_queryable(wide)
            .callback(|_| {})
            .wait()
            .expect("declares");
        assert_eq!(told.recv_timeout(Duration::from_secs(5)).ok(), Some(true));
        assert!(matching(&querier), "a queryable on the whole key matches");
        whole.undeclare().wait().expect("undeclares");
        assert_eq!(
            told.recv_timeout(Duration::from_secs(5)).ok(),
            Some(false),
            "the narrower queryable that stands is not counted"
        );
        assert!(!matching(&querier));
        narrow.undeclare().wait().expect("undeclares");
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

    /// A get asked while the session's one read is inside a callback that waits ends at its
    /// deadline with zenoh's timeout reply, as upstream times a query out apart from its receive
    /// (`zenoh/src/api/session.rs` @ `.spawn_with_rt(zenoh_runtime::ZRuntime::Net, {`): the turns
    /// of the keep-alives beside the read end it. The peer holds every query it is asked, so only
    /// the deadline ends a get. The CONTROL is the same get with the read free, which ends the same
    /// way. Turned red by a deadline only the read sweeps: the get stays open until the callback
    /// returns.
    #[test]
    fn a_get_ends_at_its_deadline_while_the_read_waits_in_a_callback() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{mpsc, Arc, Mutex};

        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let asker = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let holder = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        let held = Arc::new(Mutex::new(Vec::new()));
        let keep = Arc::clone(&held);
        let _queryable = holder
            .declare_queryable("lab/held/**")
            .callback(move |query| keep.lock().unwrap().push(query))
            .wait()
            .expect("declares");
        let ends_timed_out = |what: &str| {
            let replies = asker
                .get("lab/held/a")
                .timeout(Duration::from_millis(300))
                .wait()
                .expect("asks");
            let asked = Instant::now();
            let reply = match replies.recv_timeout(Duration::from_secs(5)) {
                Ok(Some(reply)) => reply,
                Ok(None) => panic!("{what}: no reply within 5 s"),
                Err(_) => panic!("{what}: the get ended with no reply"),
            };
            let took = asked.elapsed();
            match reply.result() {
                Ok(_) => panic!("{what}: a sample, where the peer answers nothing"),
                Err(error) => assert_eq!(
                    error.payload().try_to_string().ok().as_deref(),
                    Some("Timeout"),
                    "{what}"
                ),
            }
            assert!(
                took < Duration::from_secs(3),
                "{what}: ended after {took:?}"
            );
        };
        // The peer's queryable is heard once a get reaches it and it holds the query.
        let deadline = Instant::now() + Duration::from_secs(5);
        while held.lock().unwrap().is_empty() {
            assert!(Instant::now() < deadline, "no get reached the peer");
            let _ = asker
                .get("lab/held/a")
                .timeout(Duration::from_millis(100))
                .wait()
                .expect("asks");
            std::thread::sleep(Duration::from_millis(50));
        }
        ends_timed_out("CONTROL, the read free");

        let (entered_tx, entered) = mpsc::channel();
        let entered_tx = Mutex::new(entered_tx);
        let (release, released) = mpsc::channel::<()>();
        let released = Mutex::new(released);
        let first = AtomicBool::new(true);
        let _waits = asker
            .declare_subscriber("lab/wait")
            .callback(move |_| {
                if first.swap(false, Ordering::AcqRel) {
                    let _ = entered_tx.lock().unwrap().send(());
                    let _ = released
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(20));
                }
            })
            .wait()
            .expect("declares");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            holder.put("lab/wait", "go").wait().expect("puts");
            if entered.recv_timeout(Duration::from_millis(100)).is_ok() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the read never entered the callback"
            );
        }
        ends_timed_out("the read waiting in a callback");
        release.send(()).expect("the callback waits");
        held.lock().unwrap().clear();
    }

    /// An undeclaration from another thread returns while its subscriber's callback is blocked on
    /// the read, and waits for that callback only where it is asked to, as upstream's does
    /// (`zenoh/src/api/subscriber.rs` @ `if self.wait_callbacks {`, which is `false` unless
    /// `wait_callbacks` is called). The CONTROL undeclares a subscriber whose callback is blocked
    /// the same way with `wait_callbacks`, which returns only once the callback is released: the
    /// callback was blocked. Turned red by an undeclaration that joins the row's call
    /// (`SessionApi::undeclare_entity` in place of `undeclare_entity_detached`).
    #[test]
    fn an_undeclaration_returns_beside_its_blocked_callback_unless_it_waits_for_callbacks() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{mpsc, Mutex};

        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("the listening peer opens");
        let putter = crate::open(peer("", &endpoint))
            .wait()
            .expect("the dialling peer opens");
        // A subscriber on `key` whose first callback blocks the read until `release` is sent or
        // 20 s pass, entered once the put reached it.
        let blocked = |key: &'static str| {
            let (entered_tx, entered) = mpsc::channel();
            let entered_tx = Mutex::new(entered_tx);
            let (release, released) = mpsc::channel::<()>();
            let released = Mutex::new(released);
            let first = AtomicBool::new(true);
            let subscriber = listener
                .declare_subscriber(key)
                .callback(move |_| {
                    if first.swap(false, Ordering::AcqRel) {
                        let _ = entered_tx.lock().unwrap().send(());
                        let _ = released
                            .lock()
                            .unwrap()
                            .recv_timeout(Duration::from_secs(20));
                    }
                })
                .wait()
                .expect("declares");
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                putter.put(key, "go").wait().expect("puts");
                if entered.recv_timeout(Duration::from_millis(100)).is_ok() {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "the read never entered the callback of {key}"
                );
            }
            (subscriber, release)
        };

        #[cfg(any(feature = "internal", feature = "unstable"))]
        {
            let (subscriber, release) = blocked("lab/undeclare/waits");
            let (done_tx, done) = mpsc::channel();
            let undeclaring = std::thread::spawn(move || {
                let undeclared = subscriber.undeclare().wait_callbacks().wait();
                let _ = done_tx.send(());
                undeclared
            });
            assert!(
                done.recv_timeout(Duration::from_millis(500)).is_err(),
                "CONTROL: an undeclaration that waits for callbacks returned beside a blocked one"
            );
            release.send(()).expect("the callback waits");
            assert!(
                done.recv_timeout(Duration::from_secs(5)).is_ok(),
                "CONTROL: the undeclaration did not return once the callback was released"
            );
            undeclaring
                .join()
                .expect("the undeclaring thread ends")
                .expect("CONTROL: undeclares");
        }

        let (subscriber, release) = blocked("lab/undeclare/returns");
        let asked = Instant::now();
        subscriber.undeclare().wait().expect("undeclares");
        let took = asked.elapsed();
        // A callback that waited out its own bound has ended already, and holds no receiver.
        let _ = release.send(());
        assert!(
            took < Duration::from_secs(2),
            "an undeclaration beside a blocked callback took {took:?}"
        );
    }

    /// The answer to a call that stated what the policy `policy` governs: taken when the build's
    /// policy is on, and refused in the policy's own words when it is off.
    #[cfg(any(
        feature = "link-restriction",
        feature = "admission-retry",
        feature = "targeted-query",
        feature = "atomic-publish"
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
    /// build's `entity-link-restriction` is on and refused in the policy's words where it is off,
    /// as on the tokio engine. Turned red, where the policy is on, by an engine built without its
    /// link sets, which refuses every set; and where it is off, by a set that reaches the engine
    /// unjudged, which the engine refuses in its own words.
    #[cfg(feature = "link-restriction")]
    #[test]
    fn a_set_of_links_is_decided_by_the_policy_on_the_engine() {
        let on = wz_session_core::policy::SessionPolicy::from_build().entity_link_restriction();
        let decides = |what: &str, result: zenoh_result::ZResult<()>| {
            assert_policy_decides(on, "entity-link-restriction", what, result)
        };
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let session = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("a peer opens alone");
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
    /// `publisher-admission-retry` is on and refused in the policy's words where it is off, as on
    /// the tokio engine. Turned red, where the policy is on, by an engine built without its
    /// retry, which refuses every one; and where it is off, by a retry that reaches the engine
    /// unjudged, which the engine refuses in its own words.
    #[cfg(feature = "admission-retry")]
    #[test]
    fn a_retry_is_decided_by_the_policy_on_the_engine() {
        let on = wz_session_core::policy::SessionPolicy::from_build().publisher_admission_retry();
        let decides = |what: &str, result: zenoh_result::ZResult<()>| {
            assert_policy_decides(on, "publisher-admission-retry", what, result)
        };
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let session = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("a peer opens alone");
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
    /// `multi-route-atomic-tx` is on and refused in the policy's words where it is off, as on the
    /// tokio engine. Turned red, where the policy is on, by an engine built without its
    /// `atomic-tx`, which refuses the form; and where it is off, by a form that reaches the engine
    /// unjudged, which the engine refuses in its own words.
    #[cfg(feature = "atomic-publish")]
    #[test]
    fn the_all_or_none_form_is_decided_by_the_policy_on_the_engine() {
        let on = wz_session_core::policy::SessionPolicy::from_build().multi_route_atomic_tx();
        let decides = |what: &str, result: zenoh_result::ZResult<()>| {
            assert_policy_decides(on, "multi-route-atomic-tx", what, result)
        };
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let session = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("a peer opens alone");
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
    /// in the policy's words where it is off, as on the tokio engine. Turned red, where the policy
    /// is on, by an engine built without its gets to a peer, which refuses every one; and where it
    /// is off, by a node that reaches the engine unjudged, which the engine refuses in its own
    /// words.
    #[cfg(feature = "targeted-query")]
    #[test]
    fn a_named_node_is_decided_by_the_policy_on_the_engine() {
        let on = wz_session_core::policy::SessionPolicy::from_build().targeted_query();
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let session = crate::open(peer(&endpoint, ""))
            .wait()
            .expect("a peer opens alone");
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

    /// What a listener that holds no dictionary hears of a dialler's puts on `lab/rig/alpha`,
    /// `lab/rig/gamma` and `lab/mark`, in that order, when the dialler holds a dictionary that
    /// covers the first two and states `form` for the endpoint between them. Read once the last
    /// key is heard, which the link carries after the two put before it.
    #[cfg(feature = "shared-key-ids")]
    fn heard_under(form: &str) -> std::collections::BTreeSet<String> {
        const KEYS: [&str; 3] = ["lab/rig/alpha", "lab/rig/gamma", "lab/mark"];
        let endpoint = format!("tcp/127.0.0.1:{}", free_port());
        let quoted = format!(r#""{endpoint}""#);
        let listener = crate::open(peer(&quoted, ""))
            .wait()
            .expect("the listening peer opens");
        let heard = std::sync::Arc::new(std::sync::Mutex::new(std::collections::BTreeSet::new()));
        let (told, marked) = std::sync::mpsc::channel();
        let told = std::sync::Mutex::new(told);
        let keeping = heard.clone();
        let subscriber = listener
            .declare_subscriber("lab/**")
            .callback(move |sample| {
                let key = sample.key_expr().as_str().to_owned();
                let last = key == KEYS[2];
                keeping.lock().unwrap().insert(key);
                if last {
                    let _ = told.lock().unwrap().send(());
                }
            })
            .wait()
            .expect("declares");
        let mut config = peer("", &quoted);
        config
            .insert_json5(
                "zext/key-ids",
                &format!(
                    r#"{{ dictionary: [ {{ id: 40, key: "lab/rig" }}, {{ id: 41, key: "lab/rig/alpha" }} ],
                          links: [ {{ locator: "{endpoint}", form: "{form}" }} ] }}"#
                ),
            )
            .expect("the member takes an object");
        let dialler = crate::open(config).wait().expect("the dialling peer opens");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            for key in KEYS {
                dialler.put(key, "x").wait().expect("puts");
            }
            if marked.recv_timeout(Duration::from_millis(100)).is_ok() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "{} never heard under {form}",
                KEYS[2]
            );
        }
        subscriber.undeclare().wait().expect("undeclares");
        let heard = heard.lock().unwrap().clone();
        heard
    }

    /// Under `shared` the dialler names the two keys the dictionary covers by their ids, which the
    /// listener has no dictionary to read, and the uncovered one by its text: the listener hears
    /// that one alone. Turned red by an open that does not hand the engine the document's key ids,
    /// whose links then name every key by its declaration.
    #[cfg(feature = "shared-key-ids")]
    #[test]
    fn a_put_names_a_covered_key_by_its_id_on_a_shared_link() {
        assert_eq!(
            heard_under("shared"),
            std::collections::BTreeSet::from(["lab/mark".to_owned()]),
            "the covered keys went by their ids"
        );
    }

    /// CONTROL: under `literal` every key goes as its text and the listener hears all three, so
    /// the silence above is the form's and not a harness that delivers nothing.
    #[cfg(feature = "shared-key-ids")]
    #[test]
    fn a_put_names_every_key_by_its_text_on_a_literal_link() {
        assert_eq!(
            heard_under("literal"),
            ["lab/mark", "lab/rig/alpha", "lab/rig/gamma"]
                .map(str::to_owned)
                .into(),
        );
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

        /// Put `payload()` through `publisher` until `told` hears it, and what it heard
        /// (`put_until_told`).
        fn publish_until_told(
            publisher: &crate::api::publisher::Publisher<'_>,
            payload: impl Fn() -> ZBytes,
            told: &mpsc::Receiver<Told>,
        ) -> Told {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                publisher.put(payload()).wait().expect("puts");
                if let Ok(heard) = told.recv_timeout(Duration::from_millis(200)) {
                    return heard;
                }
                assert!(
                    Instant::now() < deadline,
                    "the publisher's put was never heard"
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

        /// A declared publisher's put of a buffer of shared memory reaches the other session's
        /// subscriber as one, and its large plain put, from the threshold the document states, is
        /// copied into shared memory as a put of the session is: a publisher's data goes by the
        /// put path's door. Turned red by a publisher's put sent as its bytes, or one the
        /// session's copy passes over.
        #[test]
        fn a_publishers_put_reaches_the_subscriber_in_shared_memory() {
            const BODY: &[u8] = b"a publisher's put in shared memory";
            let (listener, dialler) = linked(true, 1024);
            providers_ready([&listener, &dialler]);
            let provider = ShmProviderBuilder::default_backend(1usize << 16)
                .wait()
                .expect("a provider");
            let in_shm = || {
                let mut buffer = provider.alloc(BODY.len()).wait().expect("a buffer");
                buffer.copy_from_slice(BODY);
                ZBytes::from(buffer)
            };
            let large: Vec<u8> = (0..2048usize).map(|i| (i % 251) as u8).collect();
            for (what, key, payload, expected) in [
                (
                    "a buffer",
                    "lab/coop/shm/published/buffer",
                    &in_shm as &dyn Fn() -> ZBytes,
                    BODY.to_vec(),
                ),
                (
                    "a large plain put",
                    "lab/coop/shm/published/large",
                    &|| ZBytes::from(large.clone()),
                    large.clone(),
                ),
            ] {
                let (_subscriber, told) = telling_subscriber(&listener, key);
                let publisher = dialler.declare_publisher(key).wait().expect("declares");
                let heard = publish_until_told(&publisher, payload, &told);
                assert_eq!(heard, (expected, true), "{what} the publisher put");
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

    /// `qos/publication` on this engine: every case the surfaces of the key are held to (the C ABI
    /// and the tokio engine run the same ones), through what a put writes over its own QoS before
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
            let mut config = peer(r#""tcp/127.0.0.1:0""#, "");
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

    /// A put on a key a `qos/publication` rule names reaches the session's own subscriber with
    /// what the rule gives it, and one on a key no rule names with its own: the engine is handed
    /// the QoS the builder wrote. Turned red by a put the session gives nothing, or a delivery that
    /// drops the QoS the engine was handed.
    #[test]
    fn a_put_reaches_a_subscriber_with_the_qos_its_key_is_configured_with() {
        use crate::qos::{CongestionControl, Priority};

        let mut config = peer(r#""tcp/127.0.0.1:0""#, "");
        config
            .insert_json5(
                "qos/publication",
                r#"[{ key_exprs: ["lab/qos/**"], config: { congestion_control: "block", priority: "real_time", express: true } }]"#,
            )
            .expect("a key zenoh reads");
        let session = crate::open(config)
            .wait()
            .expect("a peer opens with the rule");
        let (sender, received) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let _subscriber = session
            .declare_subscriber("lab/**")
            .callback(move |sample: crate::sample::Sample| {
                let _ = sender.lock().unwrap().send((
                    sample.key_expr().to_string(),
                    sample.priority(),
                    sample.congestion_control(),
                    sample.express(),
                ));
            })
            .wait()
            .expect("declares");
        session.put("lab/qos/a", "ruled").wait().expect("puts");
        session.put("lab/free", "own").wait().expect("puts");
        // The session's own puts are delivered in the order they were put.
        let heard: Vec<_> = (0..2)
            .map(|_| {
                received
                    .recv_timeout(Duration::from_secs(2))
                    .expect("a sample")
            })
            .collect();
        assert_eq!(
            heard,
            [
                (
                    "lab/qos/a".to_owned(),
                    Priority::RealTime,
                    CongestionControl::Block,
                    true
                ),
                (
                    "lab/free".to_owned(),
                    Priority::DEFAULT,
                    CongestionControl::DEFAULT,
                    false
                ),
            ]
        );
    }

    /// A peer whose role stamps (`timestamping/enabled`), opened on this engine.
    fn stamping_peer() -> crate::Session {
        let mut config = peer(r#""tcp/127.0.0.1:0""#, "");
        config
            .insert_json5("timestamping/enabled", "{ peer: true }")
            .expect("a key zenoh reads");
        crate::open(config)
            .wait()
            .expect("a peer that stamps opens")
    }

    /// The node's clock of a session whose role stamps is lent as the session's (`Session::hlc`):
    /// its identity is the session's, each timestamp is above the one before and above one it was
    /// updated with, the session's own timestamps come from it, and one too far ahead is refused
    /// with the clock unchanged. A session whose role does not stamp lends none, as upstream's
    /// runtime holds none. Turned red by a session of this engine that lends no clock
    /// (`NodeHlc::over_coop`), or a lent clock that is not the one the engine stamps with.
    #[cfg(feature = "internal")]
    #[test]
    fn a_session_whose_role_stamps_lends_the_engines_clock() {
        let plain = crate::open(peer(r#""tcp/127.0.0.1:0""#, ""))
            .wait()
            .expect("a peer opens");
        assert!(
            plain.hlc().is_none(),
            "a peer whose role does not stamp lends no clock"
        );
        let session = stamping_peer();
        let hlc = session.hlc().expect("the session lends its node's clock");
        let id: uhlc::ID = session.zid().into();
        assert_eq!(*hlc.get_id(), id);
        let first = hlc.new_timestamp();
        let second = hlc.new_timestamp();
        assert!(second > first, "{second} after {first}");
        let own = session.new_timestamp();
        assert!(own > second, "the session's own {own} after {second}");
        assert_eq!(*own.get_id(), id);
        let delta = hlc.get_delta().as_u64();
        let other = uhlc::ID::try_from([7u8; 16].as_slice()).expect("an id");
        let ahead = uhlc::Timestamp::new(uhlc::NTP64(own.get_time().as_u64() + delta / 2), other);
        hlc.update_with_timestamp(&ahead)
            .expect("a time within the bound is taken");
        let after = hlc.new_timestamp();
        assert!(after > ahead, "{after} after the time taken, {ahead}");
        let far = uhlc::Timestamp::new(uhlc::NTP64(after.get_time().as_u64() + delta * 4), other);
        assert!(hlc.update_with_timestamp(&far).is_err());
        assert!(hlc.new_timestamp() < far, "a refused time moved the clock");
    }

    /// The clock a session's timestamp source reads (`Engine::node_clock`) is the engine's for a
    /// session whose role stamps, each read above the one before and carrying the session's id,
    /// and gives nothing for one whose role does not stamp. Turned red by a session of this engine
    /// whose source reads no clock.
    #[cfg(feature = "unstable")]
    #[test]
    fn the_clock_a_session_stamps_with_is_the_engines() {
        let plain = crate::open(peer(r#""tcp/127.0.0.1:0""#, ""))
            .wait()
            .expect("a peer opens");
        assert_eq!((plain.0.engine.node_clock())(), None);
        let session = stamping_peer();
        let clock = session.0.engine.node_clock();
        let first = clock().expect("a stamping node's clock reads");
        let second = clock().expect("a stamping node's clock reads");
        assert!(second > first, "{second} after {first}");
        let id: uhlc::ID = session.zid().into();
        assert_eq!(*second.get_id(), id);
    }

    /// The timestamp of the session's own put on `key` with `given` as its time, as the
    /// session's own subscriber is handed it.
    fn own_put_stamp(
        session: &crate::Session,
        key: &str,
        given: Option<uhlc::Timestamp>,
    ) -> Option<uhlc::Timestamp> {
        let (sender, received) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let _subscriber = session
            .declare_subscriber(key)
            .callback(move |sample: crate::sample::Sample| {
                let _ = sender.lock().unwrap().send(sample.timestamp().copied());
            })
            .wait()
            .expect("declares");
        session.put(key, "v").timestamp(given).wait().expect("puts");
        received
            .recv_timeout(Duration::from_secs(5))
            .expect("the session hears its own put")
    }

    /// A session whose role stamps gives each publication of its own that states no time the
    /// next time of the node's clock, under the session's id, as upstream's session gives a put
    /// its time before it routes it; a put that states its own time keeps it, and a session whose
    /// role does not stamp publishes none. Turned red by a publish of this engine that stamps
    /// nothing (`CoopSession::stamped`), or one that stamps over the time the program gave.
    #[test]
    fn a_session_whose_role_stamps_stamps_its_own_publications() {
        let session = stamping_peer();
        let id: uhlc::ID = session.zid().into();
        let first = own_put_stamp(&session, "lab/stamp/a", None).expect("stamped");
        assert_eq!(*first.get_id(), id, "with the session's id");
        let second = own_put_stamp(&session, "lab/stamp/b", None).expect("stamped");
        assert!(second > first, "{second} after {first}");
        let other = uhlc::ID::try_from([7u8; 16].as_slice()).expect("an id");
        let given = uhlc::Timestamp::new(uhlc::NTP64(42), other);
        assert_eq!(
            own_put_stamp(&session, "lab/stamp/c", Some(given)),
            Some(given),
            "a put that states its time keeps it"
        );
        let plain = crate::open(peer(r#""tcp/127.0.0.1:0""#, ""))
            .wait()
            .expect("a peer opens");
        assert_eq!(
            own_put_stamp(&plain, "lab/stamp/d", None),
            None,
            "CONTROL: a peer whose role does not stamp"
        );
    }

    /// Sessions opened for a driver of the program's (`program-driver`), each turned by
    /// `SessionDriver::drive` on the single-threaded runtime of a thread the test makes: a
    /// program that wants no thread beside its own.
    #[cfg(all(feature = "program-driver", unix))]
    mod driven {
        use std::sync::mpsc;

        use super::*;

        /// The name of the thread whose runtime runs a driver.
        const DRIVER_THREAD: &str = "the-programs-runtime";

        /// Run `driver` on the single-threaded runtime of a thread of its own: the receiver is
        /// told once the drive returned.
        fn drive_on_a_thread(driver: crate::session::SessionDriver) -> mpsc::Receiver<()> {
            let (ended, end) = mpsc::channel();
            std::thread::Builder::new()
                .name(DRIVER_THREAD.to_owned())
                .spawn(move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .expect("a runtime");
                    runtime.block_on(driver.drive());
                    let _ = ended.send(());
                })
                .expect("a thread");
            end
        }

        /// Close `session` and wait for its drive to end because the session did.
        fn close_and_end(session: &crate::Session, ended: &mpsc::Receiver<()>) {
            session.close().wait().expect("closes");
            assert_eq!(
                ended.recv_timeout(Duration::from_secs(5)),
                Ok(()),
                "the drive of a closed session ended"
            );
        }

        /// A peer that dials `connect`, looks for nobody and states a lease of one second.
        fn of_a_short_lease(connect: &str) -> Config {
            Config::from_json5(&format!(
                r#"{{ mode: "peer",
                      connect: {{ endpoints: [{connect}] }},
                      scouting: {{ multicast: {{ enabled: false }} }},
                      transport: {{ link: {{ tx: {{ lease: 1000 }} }} }} }}"#
            ))
            .expect("a configuration zenoh reads")
        }

        /// What a peer puts to a session opened for a driver is heard by no callback while no
        /// turn is made, and once the driver runs it is heard on the driver's thread; closing the
        /// session ends the drive. Turned red by an open for a driver that leaves a task of the
        /// library reading the session (the put is heard before the driver runs), by a turn whose
        /// delivery is queued to the receive runtime (heard on another thread), or by a close that
        /// does not end the run.
        #[test]
        fn a_session_opened_for_a_driver_is_read_by_its_driver_alone() {
            let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
            let other = crate::open(peer(&endpoint, ""))
                .wait()
                .expect("the listening peer opens");
            let (driven, driver) = crate::open(peer("", &endpoint))
                .for_driver()
                .wait()
                .expect("the dialling peer opens for a driver");
            let (told, heard) = mpsc::channel();
            let told = std::sync::Mutex::new(told);
            let subscriber = driven
                .declare_subscriber("lab/driven/put")
                .callback(move |_| {
                    let on = std::thread::current().name().map(str::to_owned);
                    let _ = told.lock().unwrap().send(on);
                })
                .wait()
                .expect("declares");
            let quiet = Instant::now() + Duration::from_millis(500);
            while Instant::now() < quiet {
                other.put("lab/driven/put", "early").wait().expect("puts");
                assert_eq!(
                    heard.recv_timeout(Duration::from_millis(50)).ok(),
                    None,
                    "a put was heard before the driver made a turn"
                );
            }
            let ended = drive_on_a_thread(driver);
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut on = None;
            while on.is_none() && Instant::now() < deadline {
                other.put("lab/driven/put", "late").wait().expect("puts");
                on = heard.recv_timeout(Duration::from_millis(100)).ok();
            }
            assert_eq!(
                on,
                Some(Some(DRIVER_THREAD.to_owned())),
                "the thread the callback of a driven session ran on"
            );
            subscriber.undeclare().wait().expect("undeclares");
            close_and_end(&driven, &ended);
        }

        /// D4 for a driven session: a wait for a get's replies inside a callback, which runs
        /// inside the turn that alone could bring them, is refused by name in each of its three
        /// forms, on a single-threaded runtime as well; the same get waited for on a thread that
        /// is not the driver's is answered through the driver's turns. Turned red by a turn whose
        /// delivery is queued to the receive runtime, where the wait is not refused and the
        /// callback is on another thread, or by a driver that does not read the replies.
        #[test]
        fn a_blocking_wait_inside_a_callback_of_a_driven_session_is_refused_by_name() {
            let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
            let other = crate::open(peer(&endpoint, ""))
                .wait()
                .expect("the listening peer opens");
            let (driven, driver) = crate::open(peer("", &endpoint))
                .for_driver()
                .wait()
                .expect("the dialling peer opens for a driver");
            let ended = drive_on_a_thread(driver);
            let _queryable = answering(&other, "lab/driven/ask", "answer");
            assert_eq!(
                answers_once(&driven, "lab/driven/ask", 1),
                ["answer"],
                "the get outside a callback"
            );
            let (told, heard) = mpsc::channel();
            let told = std::sync::Mutex::new(told);
            let asking = driven.clone();
            let subscriber = driven
                .declare_subscriber("lab/driven/d4")
                .callback(move |_| {
                    let ask = || asking.get("lab/driven/ask").wait().expect("asks");
                    let received = ask().recv().err().map(|error| error.to_string());
                    let replies = ask();
                    let iterated = panicked(|| replies.iter().count());
                    let owned = panicked(|| ask().into_iter().count());
                    let on = std::thread::current().name().map(str::to_owned);
                    let _ = told.lock().unwrap().send(([received, iterated, owned], on));
                })
                .wait()
                .expect("declares");
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut verdict = None;
            while verdict.is_none() && Instant::now() < deadline {
                other.put("lab/driven/d4", "go").wait().expect("puts");
                verdict = heard.recv_timeout(Duration::from_millis(100)).ok();
            }
            let Some((refusals, on)) = verdict else {
                panic!("the callback that waits returned no verdict before the deadline");
            };
            assert_eq!(on.as_deref(), Some(DRIVER_THREAD), "the callback's thread");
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
            close_and_end(&driven, &ended);
        }

        /// The keep-alives of a driven session are its driver's: of two sessions opened for a
        /// driver under a lease of one second, the one whose driver runs is still a peer of the
        /// node it dialled three leases later, and the one whose driver was let go without a turn
        /// is not. CONTROL: both are peers as their opens return. Turned red by a driver that
        /// leaves the keep-alives to a task the open did not start (the first is lost too), or
        /// by an open for a driver that starts such a task (the second is kept).
        #[test]
        fn a_driven_session_keeps_its_lease_by_its_driver_and_one_nobody_turns_loses_it() {
            let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
            let other = crate::open(peer(&endpoint, ""))
                .wait()
                .expect("the listening peer opens");
            let seen = || -> Vec<String> {
                other
                    .info()
                    .peers_zid()
                    .wait()
                    .map(|zid| zid.to_string())
                    .collect()
            };
            let (turned, driver) = crate::open(of_a_short_lease(&endpoint))
                .for_driver()
                .wait()
                .expect("the session to turn opens for a driver");
            let ended = drive_on_a_thread(driver);
            let (idle, never_run) = crate::open(of_a_short_lease(&endpoint))
                .for_driver()
                .wait()
                .expect("the session nobody turns opens for a driver");
            // Let go without a turn: the run ends, so the close below waits for nothing.
            drop(never_run);
            let (turned_id, idle_id) = (turned.zid().to_string(), idle.zid().to_string());
            let at_first = seen();
            assert!(
                at_first.contains(&turned_id) && at_first.contains(&idle_id),
                "CONTROL: both sessions are peers as their opens return: {at_first:?}"
            );
            std::thread::sleep(Duration::from_secs(3));
            let later = seen();
            assert!(
                later.contains(&turned_id),
                "the session its driver turns was lost: {later:?}"
            );
            assert!(
                !later.contains(&idle_id),
                "the session nobody turns was kept: {later:?}"
            );
            idle.close().wait().expect("closes");
            close_and_end(&turned, &ended);
        }
    }
}
