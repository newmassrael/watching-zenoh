// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! [`CoopEngine`]: one session the program steps, behind the C ABI's engine port.
//!
//! ## One lock, and callbacks outside it (decision D8)
//!
//! The session's state is the session shell's: a cooperative task set, `Rc` handles, `RefCell`
//! cells, none of it `Send`. It lives in [`Core`], and every access to it is made under ONE lock,
//! so the engine can be shared between the C session handle and every entity declared on it and
//! called from any thread, as zenoh-pico's multi-threaded arm allows.
//!
//! A C callback never runs under that lock. What the session delivers while it is stepped (a
//! sample for a subscriber, a change of a matching status) is queued as an owned value, or owed
//! in its row, and handed out after the lock is released, so a callback may call back into its
//! session: publish, declare, undeclare itself. zenoh-pico does the same, copying what it delivers
//! out of its session mutex before it calls (`vendor/zenoh-pico/src/session/subscription.c` @
//! `_z_trigger_subscriptions_impl`). The C program's `drop(context)` is reached the same way: an
//! undeclaration takes the callback out under the lock and drops it after.
//!
//! ## A session outlives its link
//!
//! The session is the C program's; a link is one connection of it to a router. When the link is
//! lost, whatever ended it, the session dials its endpoints again, at once and then every
//! [`CoopConfig::redial_ms`] while none answers, and declares over the new link what it holds
//! under the ids it holds it by, as zenoh-pico's client reopens its session
//! (`Z_FEATURE_AUTO_RECONNECT`). What the lost peer declared goes with the link. The dial is
//! stepped like everything else: a step moves the handshake on and returns, so a program that
//! steps its session, or its read task, is what brings the link back.

#[cfg(feature = "time-base")]
use alloc::sync::Arc;
use core::any::Any;
use core::num::NonZeroU32;
use core::ops::{Deref, DerefMut};
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{AtomicBool, Ordering};
// A 64-bit atomic where the target has one, and a critical section where it does not (a
// Cortex-M7 has 32-bit atomics only).
use portable_atomic::AtomicU64;

#[allow(unused_imports)]
use crate::prelude::*;

#[cfg(any(feature = "runtime-plan", test))]
use crate::arena::AllocatorMemory;
#[cfg(all(feature = "advanced-cache", not(wz_on_use)))]
use crate::arena::CacheSpan;
#[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
use crate::arena::HandedTable;
#[cfg(feature = "runtime-plan")]
use crate::arena::OpenPlan;
use crate::arena::{
    ArenaMemory, ArenaPlan, ArenaRefused, ArenaRegion, DroppedOn, EntityKind, EntityPlace,
    EntityPlaces, HandlePlace, HeldPlaces, OpenRegion, OpenRegions, OpenStorage, PlanFrom,
    PlanShape, RegionSet, ShapeRegion, TransportTables,
};
// The arena an open reserves and the tables its lender lends the state: none where the tables
// take their memory on use.
#[cfg(not(wz_on_use))]
use crate::arena::{SessionArena, SessionRows};
// The places the arena lends the ABI: none where each is an allocation of its own.
#[cfg(wz_on_use)]
use crate::arena::OwnHandle;
#[cfg(not(wz_on_use))]
use crate::arena::{ClaimedPlaces, PlaceTables};
use crate::form::{CoopForm, Latch};
use crate::form::{LinkCount, LockForm, SessionLock, SharedCount, StateLock};
use crate::image::{ImageState, Taken};
use crate::RowPolicy;
use wz_runtime_coop::kept::SharedClaim;
#[cfg(all(any(feature = "listen", feature = "group"), not(wz_on_use)))]
use wz_session_core::bounded::Arena;
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::KeyUnkept;
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::TableLender;
use wz_session_core::bounded::{KeyBacking, LendRefused};
use wz_session_core::caps;
use wz_session_core::face_table::FaceKind;
use wz_session_core::filter_verdicts::FilterVerdicts;
#[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
use wz_session_core::filter_verdicts::FilterWays;
#[cfg(not(wz_on_use))]
use wz_session_core::key_arena::{KeySpace, KeysLocked};
#[cfg(feature = "key-set-closed")]
use wz_session_core::key_catalogue::KeyCatalogue;
#[cfg(feature = "key-set-closed")]
use wz_session_core::key_gate::KeyGate;
#[cfg(any(not(wz_on_use), wz_state_planes))]
use wz_session_core::placed::Placed;
use wz_session_core::placed::PlacedRef;
use wz_session_core::reassembly_dispatch::ChainPeers;
#[cfg(feature = "group")]
use wz_session_core::reassembly_dispatch::FacePeers;
#[cfg(not(feature = "group"))]
use wz_session_core::reassembly_dispatch::OnePeer;
use wz_session_core::reply_acceptance::ReplyKeyDialect;
use wz_session_core::round::RowReleases;
use wz_session_core::row_callback::{Finish, RowCallback, RowLatch, ThreadForm};
use wz_session_core::session_state::{MatchingRead, SessionParts};
use wz_session_core::session_tables::{
    kind, DeclaredRow, DeclaredTable, EntityAsk, FilterInterest, InterestKind, InterestName,
    KeyexprHandle, KeyexprRef, MatchingListenerHandle, Plane, Refused, Retracting, Retraction,
    RowCallbacks, RowKey, SessionTables, Watching, WriteFilterHandle,
};
use wz_session_core::slot_map::Handle;
#[cfg(any(
    feature = "transport-qos",
    feature = "transport-lowlatency",
    feature = "transport-compression",
    feature = "transport-shm"
))]
use wz_session_core::transport_mode::SessionOffer;
#[cfg(any(feature = "transport-qos", feature = "transport-lowlatency"))]
use wz_session_core::transport_mode::{TransportMode, UnsupportedCapability};

use wz_capi_port::EntityRow;
use wz_capi_port::{
    BatchStep, CalledFromReadTask, Declared, EngineDeliveries, FanoutError, FilterId, FilterPlane,
    FilteredPut, FilteredWrite, HoldRefused, KeyAnchor, KeyHold, KeyView, MatchId, PeerIdentity,
    PlaceLender, ReadTaskStartRefused, SessionApi, SessionClosed, SessionDrive, StepRefused,
    TransmitHoldRefused, WireKey,
};
use wz_capi_port::{EngineCallbacks, PortSample};
use wz_capi_port::{HeldKey, KeyAsk, KeyNotHeld, SessionKeys};
use wz_platform::os::{self, Mutex, MutexGuard};
#[cfg(feature = "threads")]
use wz_platform::os::{JoinHandle, ThreadId};
use wz_session_core::callbacks::MatchingCallback;
// The port's refusal of a declaration, named apart from this crate's refusal of an endpoint.
use wz_capi_port::Refusal as Declined;
#[cfg(feature = "ticker")]
use wz_capi_port::{Tick, TickerId};
use wz_runtime_coop::faces::DialNamed;
use wz_runtime_coop::faces::OwingWaits;
use wz_runtime_core::error::SpawnRefusal;
// A face's link where the read steps the one link itself is a handle on the link's place, read
// through the trait alone; the session's own wire answers the same calls itself.
use wz_runtime_coop::faces::FaceWire;
use wz_runtime_coop::faces::{
    DialEndpoint, EndpointTexts, FacePlaces, FaceRecord, FaceSession, IdleWait, LendsSession, Link,
    LinkSupervisor, RowsLent, WaitRoom, WaitedFaces, DIAL_LOOK_MS,
};
// A link's gates and its actions lie in cells of the session's tables where the round holds the
// links back; the direct read places neither.
use wz_runtime_coop::link_cells::CellRef;
#[cfg(feature = "reassembly-router")]
use wz_runtime_coop::reassembly_rx::session_reassembly;
use wz_runtime_coop::reassembly_rx::ChainStore;
#[cfg(any(feature = "time-base", feature = "threads"))]
use wz_runtime_coop::session_drive::LinkWait;
#[cfg(any(feature = "time-base", feature = "threads"))]
use wz_runtime_coop::session_drive::SessionWake;
use wz_runtime_coop::session_drive::{
    DynLink, DynSink, OpenedLink, SessionDatagramLink, SessionLinks, SessionRole, SharedPump,
};
use wz_runtime_coop::session_drive::{LinkWaits, WaitOn};
use wz_runtime_coop::session_runtime::{SessionEntropy, SessionHandle};
use wz_runtime_coop::sync::Lend;
use wz_runtime_coop::sync::{HoldRank, RankHeld};
use wz_runtime_coop::transport::{LinkCalls, TransportFaces, TransportSession, WireMaking};
#[cfg(not(wz_on_use))]
use wz_runtime_coop::RuntimePlace;
use wz_runtime_coop::{ClockSource, CoopLocalSet, CoopRuntime, CoopTime, RuntimeRows};
#[cfg(all(feature = "advanced-cache", not(wz_on_use)))]
use wz_session_core::byte_cells::LentByteCells;
use wz_session_core::close_reason::CloseReason;
use wz_session_core::declare_form::{InterestAsk, InterestForm, RetractionKey};
use wz_session_core::driver_loop::{EventSink, IterationEvent};
use wz_session_core::entropy::EntropySource;
use wz_session_core::face_send::{
    self, after_probe, mark_of_place, AfterProbe, Behind, FaceSend, Holder, ProbeAnswer,
};
#[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
use wz_session_core::face_send::{place_of_mark, DropSet};
use wz_session_core::face_table::FaceUp as CoreFaceUp;
#[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
use wz_session_core::handed::HandedLimits;
use wz_session_core::interest_build::InterestKinds;
use wz_session_core::lent_push;
use wz_session_core::limits::SessionLimits;
#[cfg(feature = "link-admission")]
use wz_session_core::link_admission::{LinkAdmission, LinkBook, LinkRegistry};
#[cfg(feature = "connectivity")]
use wz_session_core::link_life::LinkInput;
pub use wz_session_core::link_life::OpenRetry;
pub use wz_session_core::link_life::PaceRule;
#[cfg(any(feature = "listen", feature = "group"))]
use wz_session_core::link_life::RetryPace;
use wz_session_core::link_life::{FaceLives, LinkRole, LinkTimes, UnicastLink};
use wz_session_core::locality::Locality;
use wz_session_core::transport_refusal::TransportRefusal;
pub use wz_session_core::transport_refusal::{EndpointAt, EndpointRefusal, Refusal};

use crate::open_source::{Counted, EndpointList, OpenInput, OpenSource};
use wz_runtime_coop::locator_text::parse_listen_locator;
#[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
use wz_session_core::admission_retry::{AdmissionRetry, Offered, RetryPasses};
use wz_session_core::link_restriction::{LinkRestriction, RowLinks};
use wz_session_core::metadata::PushMetadata;
use wz_session_core::named_key::NamedKey;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::policy::KeyWireForm;
use wz_session_core::policy::{
    DeclarationSyncPacing, SessionPolicy, SnResolution, WriteFilterScope,
};
use wz_session_core::policy_binding::OutsideDomain;
use wz_session_core::publish_options::{PlainPutParams, PublishError, PublishOptions};
use wz_session_core::push_build;
use wz_session_core::sample::{QosLevel, SampleKind};
use wz_session_core::send_wire_error::SendWireError;
use wz_session_core::session_actions::EgressAsk;
use wz_session_core::session_actions::Probed;
use wz_session_core::session_actions::SessionLinkActions;
use wz_session_core::session_init_params::{
    CookieKey, HeldDrop, KeepAliveConf, LinkRxConf, SessionInitParams, SessionZid, TxQueueConf,
    ZidError, ZID_MAX,
};
use wz_session_core::session_timeouts::SessionTimeouts;
#[cfg(feature = "shared-key-ids")]
use wz_session_core::shared_key_ids::{KeyIdsAtOpen, KeyIdsRefused, LinkKeyForms, SharedKeyIds};
// The round's sample delivery reads a row through it, as do the liveliness and queryable rows'
// deliveries in every build.
#[cfg(any(feature = "liveliness", feature = "queryable"))]
use wz_session_core::sink::RowAccess;
use wz_session_core::sink::SampleRef;
use wz_session_core::sn::sn_resolution_admitted;
#[cfg(feature = "reassembly-router")]
use wz_session_core::step_lend::LendCell;
use wz_session_core::timestamp_visibility::exposed_by;
#[cfg(feature = "reassembly-router")]
use wz_session_core::unicast_rx::RouterLend;
use wz_session_core::wire_id::{EntityId, ExprId};
use wz_session_core::WhatAmI;
#[cfg(feature = "queryable")]
use {
    query::{QueryPlane, QueryableRow},
    wz_session_core::query::QueryResponder,
    wz_session_core::query_sink::QueryRef,
    wz_session_core::query_sink::ReplyError,
    wz_session_core::reply_stage::ReplyParts,
    wz_session_core::session_tables::QueryableHandle,
};

#[cfg(feature = "queryable")]
mod query;
#[cfg(feature = "queryable")]
pub(crate) use query::QueryableCall;
// Read where a state lends the Finals and refusals their rows (`state_places`, `arena`): the
// forms a build lays out at the open. The on-use form counts them in its own tables.
#[cfg(all(feature = "queryable", not(wz_on_use)))]
pub(crate) use query::{FinalHold, KeptRow};

// The ring the advanced publishers' caches keep their samples in, as the session's form holds it.
#[cfg(feature = "advanced-cache")]
mod cache_ring;
#[cfg(feature = "advanced-cache")]
use cache_ring::CacheRing;

#[cfg(feature = "group")]
mod group;
#[cfg(feature = "group")]
use group::{GroupFace, GroupPut};

mod deliveries;
use deliveries::Deliveries;

mod hold;
#[cfg(any(feature = "engine-rows", test))]
pub use hold::EngineHandle;
pub use hold::EngineHold;
// The process's table of engines, in a build with a reader of it (`engine-rows`) and in the tests,
// which read it: without it the open claims no row and the engine keeps no reach of one.
#[cfg(any(feature = "engine-rows", test))]
mod reach;
#[cfg(any(feature = "engine-rows", test))]
use reach::ReachEngine;
#[cfg(any(feature = "engine-rows", test))]
pub use reach::{RowClaim, RowsRefused};

mod ledger;
use ledger::{Due, Ledger, Seen};

// A build without a read task, or whose read task reaches each value under a lock of its own
// (`build.rs`): the read steps each face's link session itself (`direct`).
mod direct;
// The judgement of what a face's peer sends by the session's ingress rules.
#[cfg(feature = "interceptors")]
mod ingress;
// The judgement of what each link sends by the session's egress rules.
#[cfg(feature = "interceptors")]
mod egress;
// The seat of the session's one reader, which holds the buffer its waits are gathered in.
mod seat;
// The one wait of a send that may not be dropped for its links' room, made with nothing held.
mod room_wait;
// The reads of several threads that lead and follow each other on that seat.
#[cfg(wz_leaders)]
mod leader_seat;
// An operation's sends decided under the session's lock and written after it.
#[cfg(wz_plans)]
mod plan;
// The delivery of a lent Push such a read makes, one subscriber at a time (`pinned`).
mod pinned;
#[cfg(feature = "query")]
mod replies;
// The delivery of a peer's query such a read makes, one queryable at a time (`queries`).
#[cfg(feature = "queryable")]
mod queries;

mod registry;
// Which faces an entity's set of links reaches, and the slot each face is numbered by.
mod link_sets;
// Which faces and groups a write or a get goes to, by its set of links and its write filter.
mod filter_scope;
#[cfg(not(wz_on_use))]
use crate::region::RegionField;
#[cfg(not(wz_on_use))]
use crate::region::StateRegion;
use filter_scope::{FilterMatch, Reach};
#[cfg(not(wz_on_use))]
pub(crate) use registry::placed::{app_row_bytes, RegistryRegion};
// The values the state owns and its tasks reach by handles, as fields of the region.
mod state_places;
#[cfg(wz_face_spans)]
pub(crate) use registry::set_peer_bytes;
#[cfg(all(feature = "group", wz_face_spans))]
use registry::FacePeerRows;
#[cfg(all(feature = "group", wz_face_spans))]
pub(crate) use registry::FACE_PEER_ROW_BYTES;
#[cfg(any(feature = "local-queryable", wz_own_snapshot))]
use registry::LOCAL_FACE;
// The face table's trait: how a dispatch, a get's legs and a link's tables reach each face's row.
use registry::FaceSets;
use registry::{App, AppHold, Dispatch, FaceId, FaceTable, HeldFace, Peers, DIAL_FACE};
#[cfg(wz_on_use)]
use state_places::OwnPlaced;
#[cfg(feature = "queryable")]
use state_places::PlacedTables;
#[cfg(any(not(wz_on_use), wz_state_planes))]
pub(crate) use state_places::StatePlaces;
// The one block an on-use open asks its memory for, whose size a refused open names.
#[cfg(wz_on_use)]
pub(crate) use state_places::OwnState;

/// The state the places of the session's own values and the store of its keys lie in where the
/// open lends neither from its arena: the region at the head of the arena's block where the build
/// fixes the session's shape, which holds the registry too, or a state of the session's own the
/// allocator gives where its tables take their memory on use.
#[cfg(not(wz_on_use))]
type StateLayout<Rec, Abi> = StateRegion<Rec, Abi>;
/// See the form of a build without `tables-on-use`.
#[cfg(wz_on_use)]
type StateLayout<Rec, Abi> = OwnState<Rec, Abi>;
/// What holds that state in the session's image and drops it in place after every owner written in
/// it, then gives back its count of the image's block (`crate::image`).
type StateHold<Rec, Abi> = ImageState<StateLayout<Rec, Abi>>;

/// How the session's state holds its application's half: by value where the open lent its tables
/// from the arena or where they take their memory at their first row, or by the handle of the field
/// of the session's region the build laid it out in (`crate::region`), which drops it in place.
#[cfg(wz_on_use)]
type AppStore<Abi> = AppHold<Abi>;
#[cfg(not(wz_on_use))]
type AppStore<Abi> = RegionField<AppHold<Abi>>;

/// The declaration watches of a build that has none: nothing is held, and a dispatch tells
/// nothing.
#[cfg(not(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
)))]
struct NoDeclWatches;

/// How the session's state holds its gets' part (`SessionParts::Gets`), by value in every form: the
/// read of its own queryables' replies where it answers its own gets, nothing otherwise. A get's
/// legs are a column of its row (`registry::GetColumn`), not a part of the state.
#[cfg(feature = "local-queryable")]
type GetsStore = registry::OwnReplies;
#[cfg(not(feature = "local-queryable"))]
type GetsStore = NoGets;

/// The gets' part of a session that asks nothing of its own queryables: every leg is its get's row.
#[cfg(not(feature = "local-queryable"))]
#[derive(Default)]
struct NoGets;

/// The store the rows of the session's tables keep their keys in, as the session's state holds it
/// (`SessionParts::Keys`): the session's key arena, where the tables take their memory at the open.
#[cfg(not(wz_on_use))]
type KeyStore = KeySpace;
/// See the form of a build without `tables-on-use`: the handle of the session's key budget, which
/// its own state holds, where the tables take their memory at their first row.
#[cfg(wz_on_use)]
type KeyStore = wz_session_core::on_use::BudgetKeys;

mod replay;
use replay::{Delta, Legs, Replay, SendTo, TurnEnd};
use wz_session_core::session_init_params::OutboundKeyGate;

#[cfg(feature = "listen")]
mod faces_added;
// A peer's gossip: the session's core under its lock, and what its answers are carried out by.
#[cfg(feature = "gossip")]
mod gossip;
// The router role: the router core's router over the session's faces, owned by the engine.
#[cfg(feature = "router")]
mod router_role;
// The router writes the legs of a face's records through the other faces' send places with
// nothing of the session held (section 2.4 of docs/design/t5-router-on-coop.md); the one-lock
// form keeps every place under the session's lock, which its read holds across a step. No
// feature takes that form beside `router` (`build.rs`): only a target without the faces' locks,
// or the environment withholding them, does.
#[cfg(all(feature = "router", wz_one_lock))]
compile_error!(
    "the `router` role needs the faces' own locks: a unix or windows host, with WZ_COOP_VALUE_LOCKS unset"
);

mod transport;
use transport::TransportState;

// The keep-alives of a session whose config sends them beside the read.
#[cfg(feature = "lease-beside-read")]
mod lease_turn;
#[cfg(feature = "lease-beside-read")]
pub use lease_turn::{LeaseTurn, LeaseTurnRefused};
// The thread an ABI runs those turns on, where the host has `std`'s threads.
#[cfg(all(feature = "lease-beside-read", feature = "std"))]
mod lease_task;
#[cfg(all(feature = "lease-beside-read", feature = "std"))]
pub use lease_task::LeaseTask;

/// The engine's hold of the place of the column that owns a periodic job ([`Tick::owner`]), kept in
/// the job's row and let go of with the row, after the job's last run: a build without columns
/// keeps none.
#[cfg(all(feature = "ticker", feature = "advanced"))]
type JobHold = Option<wz_capi_port::column::ColumnHold>;
/// A build without columns holds no place for a periodic job.
#[cfg(all(feature = "ticker", not(feature = "advanced")))]
#[derive(Default)]
struct JobHold;
/// How the session's periodic jobs count the changes of their dues: where the session's due is
/// read off the counts it follows (`Core::due_inputs`), and nowhere else.
#[cfg(all(
    feature = "ticker",
    feature = "threads",
    any(feature = "listen", feature = "group")
))]
type JobMoves = wz_session_core::periodic_jobs::MoveCount;
/// A session whose due is read at every wait counts nothing of its jobs.
#[cfg(all(
    feature = "ticker",
    not(all(feature = "threads", any(feature = "listen", feature = "group")))
))]
type JobMoves = wz_session_core::periodic_jobs::NoMoves;
/// The session's periodic jobs ([`wz_capi_port::Tickers::start_ticker`]), a relation of its state.
#[cfg(feature = "ticker")]
type Tickers = wz_session_core::periodic_jobs::PeriodicJobs<Tick, JobHold, JobMoves>;
use wz_session_core::replay_pacing::ReplayPacing;

#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
mod decl_watch;
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use {
    decl_watch::DeclWatches,
    wz_session_core::decl_watch::{DeclPlane, DeclWatchId, DeclWatchKey},
};

/// The watchers of the session's faces and the events queued for them, under the port's mutex
/// (`connectivity`).
#[cfg(feature = "connectivity")]
type FacePlane = wz_session_core::face_plane::FacePlane<CoopLocks>;

#[cfg(feature = "connectivity")]
mod told;
use wz_session_core::face::FaceRowSink;
#[cfg(feature = "connectivity")]
use wz_session_core::face::{
    EndNames, FaceEventKind, FaceEventSink, FaceLinkRow, FaceSnapshot, LinkSnapshot, LinkTexts,
    NumberedRow, RowTexts, SnapshotFacts,
};
#[cfg(feature = "connectivity")]
use wz_session_core::face_plane::FaceReports;
#[cfg(feature = "local-queryable")]
use wz_session_core::query_options::OwnQuery;

#[cfg(feature = "liveliness-get")]
use wz_session_core::query_options::DEFAULT_QUERY_TIMEOUT_MS;

#[cfg(feature = "liveliness")]
mod liveliness;
#[cfg(feature = "liveliness")]
pub(crate) use liveliness::{LivelinessCall, LivelinessRow};
#[cfg(feature = "liveliness")]
use {
    registry::HistoryCursor,
    wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind},
    wz_session_core::session_tables::LivelinessSubscriberHandle,
};

// Subscribers whose callbacks share one machine, held as a column of their row.
#[cfg(feature = "advanced")]
mod column;
#[cfg(feature = "query")]
mod get;
/// A get's row of the tables and the calls begun on it ([`get::ReplyRow`]). A build that asks no
/// query keeps no pending get, so it names none.
#[cfg(feature = "query")]
pub(crate) use get::{GetCall, GetShown, ReplyRow};
#[cfg(feature = "query")]
use {
    wz_capi_port::cancellation::{FanCanceller, FanKey, TokenRef},
    wz_capi_port::PortReply,
    wz_session_core::query_options::QueryOptionsOf,
    wz_session_core::registry_error::RegisterError,
    wz_session_core::reply_acceptance::ReplyAcceptance,
    wz_session_core::reply_sink::{DeadlineTold, ReplyRef},
    wz_session_core::session_tables::{GetEnd, GetKind, LegEnded, PendingGetAsk, PendingGetHandle},
    wz_session_core::slot_map::Removal,
};

/// How a session holds the endpoints it dials ([`CoopConfig::dial_set`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DialSet {
    /// They are alternatives: the dial role's face holds the first that answers, and a lost link
    /// dials them again in order. What a client holds, and a session that dials what a scout
    /// found, the locators of one node.
    #[default]
    FirstAnswering,
    /// Each is a peer of its own: the dial role's face holds the first that answers, and once it
    /// is up or held every other endpoint is dialled once as a face of its own beside it, within
    /// `max_faces`; one not reached is passed over. What a peer holds of the endpoints its config
    /// states (`listen`).
    #[cfg(feature = "listen")]
    Every,
}

/// How the open goes on past an endpoint it does not open at once, as zenoh-pico's config states
/// it (`vendor/zenoh-pico/src/net/session.c` @
/// `z_result_t _z_open_locators_peer(_z_session_rc_t *zn, _z_string_t *listen_locator,`): how long
/// it dials the endpoints and listens on the ports again, and whether it fails when one is not
/// opened by then. A session that listens and is not told to fail on its endpoints to dial opens
/// whether or not one answers, the dial role's face resting where none did, as pico's peer whose
/// listener opened leaves its connect locators to its background task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenPersistence {
    /// How long the endpoints to dial are dialled again while one has not answered, counted from
    /// the open (pico's `Z_CONFIG_CONNECT_TIMEOUT_KEY`).
    pub connect: OpenRetry,
    /// Whether the open fails when an endpoint to dial is not reached by then: the session
    /// that listens fails with [`OpenError::PartialConnectivity`], as does one whose endpoints
    /// dialled besides the dial role's (`DialSet::Every`) are not all reached (pico's
    /// `Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY`). A session that only dials fails with
    /// [`OpenError::Unreachable`] whatever this says.
    pub connect_required: bool,
    /// How long a port the network refuses is listened on again (pico's
    /// `Z_CONFIG_LISTEN_TIMEOUT_KEY`).
    pub listen: OpenRetry,
    /// Whether the open fails when a port is not listened on by then; otherwise it goes on
    /// without it, and fails only where it has nothing else to open (pico's
    /// `Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY`).
    pub listen_required: bool,
    /// How the waits between the dials of the endpoints grow while none has answered, and, with
    /// `retry-schedule`, the waits of a session that dials them again ([`CoopConfig::redial_ms`]).
    pub connect_pace: PaceRule,
    /// How the waits between the tries of a port the network refuses grow.
    pub listen_pace: PaceRule,
}

/// zenoh-pico's defaults for a peer: everything tried once, a port required and an endpoint to
/// dial not (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @
/// `#define Z_CONFIG_CONNECT_EXIT_ON_FAILURE_PEER_DEFAULT "false"`).
impl Default for OpenPersistence {
    fn default() -> Self {
        Self {
            connect: OpenRetry::Once,
            connect_required: false,
            listen: OpenRetry::Once,
            connect_pace: PaceRule::PICO,
            listen_pace: PaceRule::PICO,
            listen_required: true,
        }
    }
}

/// How a session is opened: what the ABI's config says, which the engine turns into the
/// session's parameters. Its lists of endpoints (`E`) hold their texts in the host's form, or only
/// how many there are in a source's ([`crate::open_source::Counted`]), which writes the texts into
/// the session's rows itself ([`crate::open_source::OpenSource`]).
pub struct CoopConfig<E = Vec<String>> {
    /// The endpoints to dial (`tcp/a.b.c.d:port` or `udp/a.b.c.d:port`), in order: the session
    /// is opened to the first that answers, as zenoh-pico's client opens to the first of its
    /// `connect` locators that does. At most the build's `MAX_STATIC_CONNECT`, each at most
    /// `MAX_LOCATOR_LEN` bytes: the open writes each into a row of the session's arena and keeps
    /// no copy of the list.
    pub endpoints: E,
    /// How the session holds the endpoints it dials: as alternatives, or each as a peer of its own
    /// ([`DialSet`]).
    pub dial_set: DialSet,
    /// How the open goes on past an endpoint it does not open at once ([`OpenPersistence`]).
    pub persistence: OpenPersistence,
    /// The role the session announces.
    pub whatami: WhatAmI,
    /// The session's zid as the config states it, which the session announces up to its last
    /// non-zero byte, as zenoh writes an id; `None` has the open make one as the session's
    /// policy says.
    pub zid: Option<SessionZid>,
    /// The node's own IPv4 address as the config states it (`zext/owned-address`), which heads a
    /// zid `zid-derivation = address-ports` derives in place of the address of a listener, so
    /// that a session that only dials derives one. `None` for a config that states none.
    pub owned_address: Option<[u8; 4]>,
    /// The batch size the session advertises.
    pub batch_size: u16,
    /// The lease the session advertises, in milliseconds.
    pub lease_ms: u64,
    /// How often the session's keepalive speaks on an idle link.
    pub keep_alive: KeepAliveConf,
    /// The width of the sequence numbers the session advertises at its handshake.
    pub sn_resolution: SnResolution,
    /// What the session rejoins from fragments: a chain a fragment would take past its
    /// `max_message_size` is dropped.
    pub link_rx: LinkRxConf,
    /// The transmit model of the ABI the session stands for.
    pub tx_queue: TxQueueConf,
    /// The handshake's deadlines.
    pub timeouts: SessionTimeouts,
    /// How long one endpoint is given to complete the handshake, in milliseconds.
    pub open_timeout_ms: u64,
    /// How long a session whose link was lost waits to dial its endpoints again after a round of
    /// them failed, in milliseconds; the first round is dialled as soon as the loss is seen.
    /// `None` for a session that ends with its link.
    pub redial_ms: Option<u64>,
    /// The longest a read waits for its link to have something to read before it steps the
    /// session, in milliseconds; a read returns as soon as something is there. The wait is made
    /// with nothing of the session held, on a link whose network stack lets its owner wait
    /// (`SessionDatagramLink::input_wait`); a link whose stack does not waits in its own loop.
    pub idle_wait_ms: u32,
    /// The endpoints to listen on (`tcp/a.b.c.d:port` or `udp/a.b.c.d:port`; port 0 has the stack
    /// choose one, read back with `CoopEngine::listening`), which the session takes inbound links
    /// from for as long as it lives, each as a face of its own. A session that lists none and
    /// dials at least one is the dial role alone; one that lists some and dials none is only a
    /// listener, and is open as soon as it is bound (`listen`). At most the build's
    /// `MAX_ADMIN_LOCATORS`, each at most `MAX_LOCATOR_LEN` bytes, written into rows as the
    /// endpoints are.
    pub listen: E,
    /// How many inbound links may be in their handshake at once; one that arrives past it waits on
    /// its port, untaken, until a handshake ends, as zenoh-pico's accept task takes one link at a
    /// time and leaves the next queued. At most the session's `MAX_ACCEPT_PENDING` (zenoh's
    /// `transport/unicast/accept_pending`), which [`crate::arena::admitted_handshakes`] gives;
    /// the open of a session that listens refuses more (`listen`). How long a handshake may take
    /// is `timeouts.accepting_inactivity_ms`.
    pub accept_pending: usize,
    /// How many faces the session holds besides the dial role's, one still in its handshake among
    /// them; an inbound link that arrives past it is closed unread. At most the session's
    /// `MAX_FACES` (zenoh's `transport/unicast/max_sessions`), which
    /// [`crate::arena::admitted_faces`] gives; the open refuses more. Each is lent a set of a
    /// face's tables when the session opens (`listen`).
    pub max_faces: usize,
    /// The multicast groups the session joins, each a face of its own, joined before anything is
    /// dialled: what each advertises and what the session tells it of its declarations is the
    /// ABI's (`wz_capi_port::group`). A session that dials nothing and joins a group is open once
    /// the group is joined (`group`; a build without it refuses a group with
    /// [`OpenError::Group`]). One group and no endpoint to dial or listen on, unless the build
    /// holds groups beside its links (`multicast-beside-unicast`): the open refuses any other.
    pub groups: Vec<wz_capi_port::group::GroupJoin>,
    /// What tells a read that the session's clock moved on, for a clock the program moves (a time
    /// base it supplies): the open has it wake a wake of the links' stack, which a read waits on
    /// beside its links and in place of a sleep to its next dial, so the program's word ends the
    /// wait. `None` for a clock that moves by itself, whose waits the wall bounds. Always `None`
    /// in a build without `time-base`, whose [`ClockMovesWord`] has no value.
    pub clock_moves: Option<ClockMovesWord>,
    /// Which roles of the node stamp with its node clock, and the runtime limits the clock runs
    /// under: the open builds the clock from the session's zid and policy and keeps it in the
    /// engine's place, where whatever stamps for the session borrows it (`CoopEngine::node_clock`).
    /// `None` for a session whose ABI stamps nothing. Always `None` in a build without
    /// `node-clock`, whose [`NodeClockAsk`] has no value.
    pub node_clock: Option<NodeClockAsk>,
    /// The session limits the ABI resolved for the session, which its tables are held to:
    /// `SessionLimits::defaults()` for an ABI that states none.
    pub limits: SessionLimits,
    /// Whether a link that comes up to a remote this session meets as the peer hat's two
    /// north-bound peers is ended, once the replay of the session's declarations has told it
    /// everything, with the `DeclareFinal` of the initial interest
    /// (`wz_session_core::extbound::sends_initial_interest_final`): what a zenoh peer's open
    /// waits for before it returns. The tokio engine's `OpenStance::initial_interest`, chosen by
    /// the calling ABI for both engines alike; any other pair is sent none either way. The Final
    /// is the answer to the Interest the peer hat acts as if the face had sent, which a build that
    /// listens sends whether or not it answers its peers' Interests (`interest-answer`), as
    /// zenoh-pico's peer ends its push to a new peer with it; a build that does neither, a client
    /// that only dials, sends it to no face whatever this says.
    pub initial_interest: bool,
    /// How the session reads which reply keys a query accepts, on its gets, its liveliness
    /// snapshots and its queryables' replies alike: the dialect of the API the session is opened
    /// through, which the ABI states and no configuration moves.
    pub reply_keys: ReplyKeyDialect,
    /// Whether the session's own tokens are told to its own liveliness subscribers, as they are
    /// declared and retracted and in a history, and answer its own liveliness gets, where a
    /// snapshot holds a leg on the session itself beside its legs to the peers, which hands it each
    /// token of the session's that its key meets. Upstream zenoh's session does both, its routing tables counting the
    /// session's own face among those whose tokens answer
    /// (`zenoh/src/net/routing/hat/broker/interests.rs` @
    /// `we don't exclude inbound tokens from the src face as the API includes`); zenoh-pico's asks
    /// its peers alone (`vendor/zenoh-pico/src/net/liveliness.c` @
    /// `_Z_INTEREST_FLAG_RESTRICTED | _Z_INTEREST_FLAG_CURRENT);`). The ABI states it, as it states
    /// the tokio engine's `SessionResources::liveliness_to_self`. `None` for a session that asks
    /// its peers alone, and always in a build without `liveliness-to-self`, whose
    /// [`LivelinessToSelf`] has no value, so neither the telling nor the leg is in the text.
    pub liveliness_to_self: Option<LivelinessToSelf>,
    /// The routing namespace of the session (zenoh's `namespace`), which each of its links
    /// carries from its making: what the session originates goes out under it and what a peer
    /// sends outside it is dropped, the keys the program reads and writes left bare, as
    /// upstream's `Namespace` and `ENamespace` decorate the session's face. `None` for a
    /// session with none. A session that joins a group is refused one
    /// ([`OpenError::GroupNamespace`]): a group's sends are not decorated. So is a session
    /// handed key ids every node shares (`OpenError::NamespaceKeyIds`): no declaration puts a
    /// dictionary's id under the namespace. Always `None` in a build without
    /// `routing-namespace`, whose [`SessionNamespace`] has no value.
    pub namespace: Option<SessionNamespace>,
    /// How the session gossips, as the ABI resolved its configuration's `scouting/gossip` keys
    /// (`GossipPolicy::resolve`): `None` for a session that does not, and for a client, which
    /// gossips with nobody whatever this says. Always `None` in a build without `gossip`,
    /// whose [`GossipAsk`] has no value.
    pub gossip: Option<GossipAsk>,
    /// The unicast transport every link of the session offers in its handshake, `None` for the
    /// universal one: the QoS transport (zenoh's `transport/unicast/qos/enabled`, a conduit for
    /// each priority) or the lean one (`transport/unicast/lowlatency`), one choice, as upstream
    /// refuses the two together. What a link runs is what both ends offered. A mode the build does
    /// not carry is refused at the open (`OpenError::TransportMode`). Always `None` in a build
    /// with neither `transport-qos` nor `transport-lowlatency`, whose [`SessionTransport`] has no
    /// value.
    pub transport_mode: Option<SessionTransport>,
    /// The compression every link of the session offers in its handshake, `None` for none
    /// (zenoh's `transport/unicast/compression/enabled`, off by default): a link whose peer
    /// offered it too writes each batch behind a header of one byte, its payload lz4-compressed
    /// where that is shorter, and inflates each batch it reads. A build that sends only from the
    /// slots its links lend (`tx-lend-only`) refuses it at the open
    /// (`OpenError::CompressionLendOnly`). Always `None` in a build without
    /// `transport-compression`, whose [`SessionCompression`] has no value.
    pub compression: Option<SessionCompression>,
    /// The user-password authentication of the session's links (zenoh's
    /// `transport/auth/usrpwd`), `None` for none: a dictionary makes each link the session takes
    /// admit only a peer that presents a user of it, and a user and a password are presented on
    /// each link the session dials to a peer that asks. The open takes it into the session's
    /// transport, so the config the engine keeps holds `None`. Always `None` in a build without
    /// `auth-usrpwd`, whose [`SessionUsrPwd`] has no value.
    pub usrpwd: Option<SessionUsrPwd>,
    /// Whether the keep-alives the session owes its peers are sent beside the read, by a turn of
    /// their own (`CoopEngine::lease_turn`, `lease-beside-read`) that a thread of the ABI's
    /// runs, as upstream zenoh's transmit task writes a link's KeepAlive apart from the task that
    /// hands its records to the callbacks: a callback that blocks past the lease then leaves the
    /// peers hearing the session.
    /// `None` is zenoh-pico's one executor, whose read sends them and whose blocked callback
    /// stops them. Always `None` in a build without `lease-beside-read`, whose
    /// [`LeaseBesideRead`] has no value.
    pub lease_beside_read: Option<LeaseBesideRead>,
    /// The public-key authentication of the session's links (zenoh's `transport/auth/pubkey`),
    /// `None` for none: each link the session dials presents the session's RSA identity and each
    /// it takes asks its peer's, and a peer whose key the session's set does not admit is refused.
    /// The open takes it into the session's transport, so the config the engine keeps holds
    /// `None`. Always `None` in a build without `auth-pubkey`, whose [`SessionPubKey`] has no
    /// value.
    pub pubkey: Option<SessionPubKey>,
    /// The most links the session holds to one peer when that is more than one (zenoh's
    /// `transport/unicast/max_links`), `None` for one, upstream's default: each link the session
    /// dials or takes then runs the multilink extension, presenting a key the open makes for the
    /// session and learning its peer's. A host that gives the open no entropy for the key refuses
    /// it (`OpenError::MultiLinkKey`), and a build with the router role refuses any
    /// (`OpenError::RouterMultiLink`). Always `None` in a build without `transport-multilink`,
    /// whose [`SessionMaxLinks`] has no value.
    pub max_links: Option<SessionMaxLinks>,
    /// The traffic policy of the session's faces (zenoh's `access_control`, `downsampling`,
    /// `low_pass_filter` and `qos/network`), `None` for none: each record a face's peer sends is judged by the
    /// policy's ingress rules before it is handed out, and one they refuse is handed nowhere; each
    /// message a link sends is judged by its egress rules before it leaves, and one they refuse is
    /// sent nowhere, the send answering as one that was. The open builds the session's ingress
    /// rules of it, each face its own rate limits when its link first hands it a record, and each
    /// link its own egress rules when it is made. Always `None` in a build without
    /// `interceptors`, whose [`SessionTrafficPolicy`] has no value.
    pub traffic_policy: Option<SessionTrafficPolicy>,
    /// The shared memory of the session's links (zenoh's `transport/shared_memory/enabled`),
    /// `None` for none: each link the session dials or takes offers it in its handshake and
    /// proves, through an auth segment the open makes for the session, that it reads this host's
    /// memory, and a face whose peer did the same reads a payload the peer names in shared memory
    /// through the reader this holds. A host on which the segment cannot be made refuses the open
    /// (`OpenError::ShmSegment`). Always `None` in a build without `transport-shm`, whose
    /// [`SessionShm`] has no value.
    pub shared_memory: Option<SessionShm>,
    /// The scouting group the session answers Scouts on (zenoh's `scouting/multicast/listen`),
    /// `None` for none: a Scout of the group that asks for the session's role is answered with a
    /// Hello naming its zid, its role and where its ports are reached, once the open returned. The
    /// open binds and joins the group, and a host that refuses it refuses the open
    /// (`OpenError::ScoutAnswer`). Always `None` in a build without `scout-answer`, whose
    /// [`ScoutAnswerAsk`] has no value.
    pub scout_answer: Option<ScoutAnswerAsk>,
}

impl CoopConfig {
    /// The config in a source's form, its lists counted, and the lists, the host's texts.
    pub(crate) fn counted(self) -> (CoopConfig<Counted>, Vec<String>, Vec<String>) {
        let Self {
            endpoints,
            dial_set,
            persistence,
            whatami,
            zid,
            owned_address,
            batch_size,
            lease_ms,
            keep_alive,
            sn_resolution,
            link_rx,
            tx_queue,
            timeouts,
            open_timeout_ms,
            redial_ms,
            idle_wait_ms,
            listen,
            accept_pending,
            max_faces,
            groups,
            clock_moves,
            node_clock,
            limits,
            initial_interest,
            reply_keys,
            liveliness_to_self,
            namespace,
            gossip,
            transport_mode,
            compression,
            usrpwd,
            lease_beside_read,
            pubkey,
            max_links,
            traffic_policy,
            shared_memory,
            scout_answer,
        } = self;
        let config = CoopConfig {
            endpoints: Counted::of(endpoints.iter().map(String::as_str)),
            dial_set,
            persistence,
            whatami,
            zid,
            owned_address,
            batch_size,
            lease_ms,
            keep_alive,
            sn_resolution,
            link_rx,
            tx_queue,
            timeouts,
            open_timeout_ms,
            redial_ms,
            idle_wait_ms,
            listen: Counted::of(listen.iter().map(String::as_str)),
            accept_pending,
            max_faces,
            groups,
            clock_moves,
            node_clock,
            limits,
            initial_interest,
            reply_keys,
            liveliness_to_self,
            namespace,
            gossip,
            transport_mode,
            compression,
            usrpwd,
            lease_beside_read,
            pubkey,
            max_links,
            traffic_policy,
            shared_memory,
            scout_answer,
        };
        (config, endpoints, listen)
    }

    /// The text of the endpoint `at` names in this config: what a refusal of a session opened
    /// from it reads its endpoint as ([`EndpointRefusal::reads_as`]). Empty for a refusal that
    /// names no endpoint, one named apart from the config (its text is the program's that named
    /// it), or a row past the last.
    pub fn endpoint_text(&self, at: EndpointAt) -> &str {
        let text = match at {
            EndpointAt::Dial(row) => self.endpoints.get(row),
            EndpointAt::Listen(row) => self.listen.get(row),
            EndpointAt::Group(row) => self.groups.get(row).map(|group| &group.endpoint),
            EndpointAt::Unnamed | EndpointAt::Named => None,
        };
        text.map_or("", String::as_str)
    }
}

/// What is due in a session other than input ([`Core::dues`]).
struct Dues {
    /// The earliest of it, in milliseconds of the session's clock; `None` for nothing.
    due_ms: Option<u64>,
    /// Whether a group's socket may hold a datagram not yet read: it is stepped again at once.
    #[cfg(feature = "group")]
    group_took: bool,
}

/// What a step the program made did and left ([`CoopEngine::step_reported`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepReport {
    /// How long the session can go unstepped, in milliseconds of its clock: 0 with input held for
    /// the next step, `u32::MAX` with nothing due. Where the links run as tasks, at most the
    /// session's idle wait, after which the round looks at its links again.
    pub next_due_ms: u32,
    /// How many links carry the session: each face whose link is up and each group it joined
    /// ([`CoopEngine::links_up`]).
    pub faces_up: usize,
    /// How many writes were refused for want of a link since the last report
    /// ([`CoopEngine::write_unlinked`]).
    pub writes_not_sent: u32,
}

/// What a judgment of whether the session goes on without a locator it could not open or let go
/// of is made without (`Core::goes_on_without`).
#[cfg(any(feature = "listen", feature = "group"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Without {
    /// A listen locator: a port, or a group, by its place where it holds one, which is not counted
    /// as something left.
    Listen(Option<usize>),
    /// The endpoints the dial role's face dials.
    Dial,
}

/// What a session opened with [`OpenUntil::DialBegun`] keeps of its writes made while no link is
/// up: that such a write is refused, and how many were since the program last asked.
struct UnlinkedWrites {
    refused: AtomicBool,
    not_sent: core::sync::atomic::AtomicU32,
}

impl UnlinkedWrites {
    const fn new() -> Self {
        Self {
            refused: AtomicBool::new(false),
            not_sent: core::sync::atomic::AtomicU32::new(0),
        }
    }
}

/// How far an open takes the first dial of its session before it returns
/// ([`CoopEngine::open_assembled_until`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenUntil {
    /// Until the dial's link is up, the session stepped on the opening thread meanwhile: the open
    /// of a session its read task or a program's steps drive from then on.
    LinkUp,
    /// Until the dial is begun: the handshake is completed by the steps that follow, made by the
    /// program on its own thread. For a session whose link calls are all made inside the
    /// program's calls, whose events the program may hand in only after the open has returned.
    DialBegun,
}

/// The program's word that a clock it moves has moved on, as a read of this engine waits on it
/// ([`CoopConfig::clock_moves`]).
#[cfg(feature = "time-base")]
pub trait ClockMoves: Send + Sync {
    /// Wake `waker` at each word from now on, for as long as this is held; a later watch takes
    /// the place of an earlier one. The open hands it the waker of its stack's wake.
    fn watch(&self, waker: core::task::Waker);
}

/// What [`CoopConfig::clock_moves`] holds: the program's word that a clock it moves has moved on
/// (`time-base`).
#[cfg(feature = "time-base")]
pub type ClockMovesWord = Arc<dyn ClockMoves>;

/// What [`CoopConfig::clock_moves`] holds in a build without `time-base`: no program moves the
/// clock, so the type has no value and the field is `None`. Uninhabited rather than left out, so a
/// config written for one build is written for the other and the wait the word would end, and the
/// drop of a word, are not in the text.
#[cfg(not(feature = "time-base"))]
pub enum ClockMovesWord {}

/// What [`CoopConfig::namespace`] holds: the prefix every key of the session goes out under
/// (`routing-namespace`).
#[cfg(feature = "routing-namespace")]
pub type SessionNamespace = wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr;

/// What [`CoopConfig::namespace`] holds in a build without `routing-namespace`: the session's
/// keys go out as they are named, so the type has no value and the field is `None`, as
/// [`ClockMovesWord`] is without `time-base`.
#[cfg(not(feature = "routing-namespace"))]
#[derive(Debug, Clone)]
pub enum SessionNamespace {}

/// What [`CoopConfig::node_clock`] holds: which roles of the node stamp, and the runtime limits
/// its clock runs under (`node-clock`).
#[cfg(feature = "node-clock")]
#[derive(Debug, Clone, Copy)]
pub struct NodeClockAsk {
    /// Which roles of the node stamp.
    pub enabled: wz_node_time::node_clock::TimestampingEnabled,
    /// What the clock reads of the runtime limits the session's ABI resolved, held by value: the
    /// clock reads them once, at the open.
    pub limits: wz_node_time::node_clock::NodeClockLimits,
    /// The bound of the clock the session's configuration states, in milliseconds, held to the
    /// build's domain of `CLOCK_MAX_FORWARD_STEP_MS`: `None` states none, and the bound is then
    /// `limits`' (upstream's 500 ms by default), which `UHLC_MAX_DELTA_MS` may move
    /// (`PlacedNodeHlc::for_node_configured_by`).
    pub max_delta_ms: Option<usize>,
}

/// What [`CoopConfig::node_clock`] holds in a build without `node-clock`: the session has no node
/// clock, so the type has no value and the field is `None`, as [`ClockMovesWord`] is without
/// `time-base`.
#[cfg(not(feature = "node-clock"))]
#[derive(Debug, Clone, Copy)]
pub enum NodeClockAsk {}

/// What [`CoopConfig::liveliness_to_self`] holds: the session's own tokens are told to its own
/// liveliness subscribers and answer its own liveliness gets (`liveliness-to-self`).
#[cfg(feature = "liveliness-to-self")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LivelinessToSelf;

/// What [`CoopConfig::liveliness_to_self`] holds in a build without `liveliness-to-self`: the
/// session's gets ask its peers alone, so the type has no value and the field is `None`, as
/// [`GossipAsk`] is without `gossip`.
#[cfg(not(feature = "liveliness-to-self"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LivelinessToSelf {}

/// What [`CoopConfig::gossip`] holds: the policy the session gossips under (`gossip`).
#[cfg(feature = "gossip")]
pub type GossipAsk = wz_router_core::gossip::GossipPolicy;

/// What [`CoopConfig::gossip`] holds in a build without `gossip`: the session gossips with
/// nobody, so the type has no value and the field is `None`, as [`NodeClockAsk`] is without
/// `node-clock`.
#[cfg(not(feature = "gossip"))]
#[derive(Debug, Clone, Copy)]
pub enum GossipAsk {}

/// What [`CoopConfig::transport_mode`] holds: the unicast transport the session's links offer
/// (`transport-qos`, `transport-lowlatency`).
#[cfg(any(feature = "transport-qos", feature = "transport-lowlatency"))]
pub type SessionTransport = wz_session_core::transport_mode::TransportMode;

/// What [`CoopConfig::transport_mode`] holds in a build with neither `transport-qos` nor
/// `transport-lowlatency`: the session's
/// links offer the universal transport, so the type has no value and the field is `None`, as
/// [`GossipAsk`] is without `gossip`. Uninhabited rather than left out, so a config written for
/// one build is written for the other, and the field takes no room and no drop of the config's.
#[cfg(not(any(feature = "transport-qos", feature = "transport-lowlatency")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionTransport {}

/// What [`CoopConfig::compression`] holds: the codec the session's links offer to compress their
/// batches with (`transport-compression`).
#[cfg(feature = "transport-compression")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionCompression {
    /// The LZ4 block, zenoh's one codec of a batch (`io/zenoh-transport/src/common/batch.rs`).
    Lz4,
}

/// What [`CoopConfig::compression`] holds in a build without `transport-compression`: the
/// session's links offer none, so the type has no value and the field is `None`, as
/// [`SessionTransport`] is without a transport mode, and takes no room.
#[cfg(not(feature = "transport-compression"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionCompression {}

/// What [`CoopConfig::usrpwd`] holds: the dictionary the session's links ask of the peers they
/// take and the user and password they present to the peers they dial (`auth-usrpwd`).
#[cfg(feature = "auth-usrpwd")]
pub type SessionUsrPwd = wz_runtime_coop::auth::UsrPwdAuth;

/// What [`CoopConfig::usrpwd`] holds in a build without `auth-usrpwd`: the session's links run no
/// authentication, so the type has no value and the field is `None`, as [`SessionCompression`]
/// is without compression, and takes no room.
#[cfg(not(feature = "auth-usrpwd"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionUsrPwd {}

/// What [`CoopConfig::lease_beside_read`] holds: the session's keep-alives go by
/// [`CoopEngine::lease_turn`], beside the read (`lease-beside-read`).
#[cfg(feature = "lease-beside-read")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaseBesideRead;

/// What [`CoopConfig::lease_beside_read`] holds in a build without `lease-beside-read`: the read
/// sends the keep-alives, so the type has no value and the field is `None`, as
/// [`SessionUsrPwd`] is without `auth-usrpwd`, and takes no room.
#[cfg(not(feature = "lease-beside-read"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseBesideRead {}

/// What [`CoopConfig::pubkey`] holds: the RSA identity the session's links present and ask, and
/// the peer keys they admit (`auth-pubkey`).
#[cfg(feature = "auth-pubkey")]
pub type SessionPubKey = wz_runtime_coop::auth::PubKeyAuth;

/// What [`CoopConfig::pubkey`] holds in a build without `auth-pubkey`: the session's links run no
/// public-key authentication, so the type has no value and the field is `None`, as
/// [`SessionUsrPwd`] is without user-password authentication, and takes no room.
#[cfg(not(feature = "auth-pubkey"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionPubKey {}

/// What [`CoopConfig::max_links`] holds: a count of links to one peer above one
/// (`transport-multilink`).
#[cfg(feature = "transport-multilink")]
pub type SessionMaxLinks = wz_runtime_coop::peer_links::MaxLinks;

/// What [`CoopConfig::max_links`] holds in a build without `transport-multilink`: the session
/// holds one link to a peer, so the type has no value and the field is `None`, as
/// [`SessionPubKey`] is without public-key authentication, and takes no room.
#[cfg(not(feature = "transport-multilink"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionMaxLinks {}

/// What [`CoopConfig::traffic_policy`] holds: the compiled rules of each kind the build runs
/// (`interceptors` the access control, `access-downsampling` the rate limits, `access-quota`
/// the size limits, `access-qos-overwrite` the QoS overwrite), which judge what each face's peer
/// sends and what each link sends.
#[cfg(feature = "interceptors")]
pub type SessionTrafficPolicy = wz_router_core::interceptor::InterceptorConfig;

/// What [`CoopConfig::traffic_policy`] holds in a build without `interceptors`: the session
/// judges nothing its faces' peers send, so the type has no value and the field is `None`, as
/// [`SessionMaxLinks`] is without the multilink extension, and takes no room.
#[cfg(not(feature = "interceptors"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionTrafficPolicy {}

/// What [`CoopConfig::shared_memory`] holds: the reader every face of the session reads a payload
/// its peer names in shared memory through (`transport-shm`).
#[cfg(feature = "transport-shm")]
#[derive(Clone)]
pub struct SessionShm {
    reader: alloc::sync::Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync>,
    /// The protocols the reader maps, which the session's auth segment lists for a peer's sender:
    /// a buffer of a protocol not listed is sent to the session as its bytes.
    protocols: wz_session_core::extshm::ShmProtocolList,
}

#[cfg(feature = "transport-shm")]
impl SessionShm {
    /// The process's reader, over the client storage every session of the process shares, which
    /// maps the POSIX segments upstream's sessions write (`ShmReaderResolver::global`), listing
    /// POSIX alone, as the tokio engine's session does.
    pub fn of_process() -> Self {
        Self {
            reader: alloc::sync::Arc::new(wz_shm_host::shm_reader::ShmReaderResolver::global()),
            protocols: wz_session_core::extshm::ShmProtocolList::POSIX_ONLY,
        }
    }

    /// The reader over `storage`, a client storage of the program's, listing exactly the
    /// protocols it maps, so a peer's sender is never told of one the session cannot read.
    /// `Err` for a storage of more protocols than an auth segment has slots for, which
    /// upstream's `AuthUnicast::new` refuses.
    pub fn over_clients(
        storage: alloc::sync::Arc<wz_shm_host::shm_reader::ShmClientStorage>,
    ) -> Result<Self, wz_session_core::extshm::TooManyShmProtocols> {
        let reader = wz_shm_host::shm_reader::ShmReaderResolver::new(storage);
        Ok(Self {
            protocols: wz_session_core::extshm::ShmProtocolList::new(&reader.protocols())?,
            reader: alloc::sync::Arc::new(reader),
        })
    }

    /// The protocols the session's auth segment lists.
    fn protocols(&self) -> wz_session_core::extshm::ShmProtocolList {
        self.protocols
    }

    /// The reader, one for every face of the session.
    fn reader(&self) -> alloc::sync::Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync> {
        alloc::sync::Arc::clone(&self.reader)
    }
}

#[cfg(feature = "transport-shm")]
impl core::fmt::Debug for SessionShm {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SessionShm").finish_non_exhaustive()
    }
}

/// What [`CoopConfig::shared_memory`] holds in a build without `transport-shm`: the session's
/// links offer no shared memory, so the type has no value and the field is `None`, as
/// [`SessionMaxLinks`] is without multilink, and takes no room.
#[cfg(not(feature = "transport-shm"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionShm {}

/// What [`CoopConfig::scout_answer`] holds: the scouting group a session answers Scouts on
/// (`scout-answer`).
#[cfg(feature = "scout-answer")]
pub use crate::scout_answer::ScoutAnswerAsk;

/// What [`CoopConfig::scout_answer`] holds in a build without `scout-answer`: the session
/// answers no Scout, so the type has no value and the field is `None`, as [`SessionShm`] is
/// without shared memory.
#[cfg(not(feature = "scout-answer"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScoutAnswerAsk {}

/// What a read of a session waits on beside its links, and the longest it then waits of `most`:
/// the session's wake (`wake`, `Core::wake`), which the program's word that the clock moved on
/// and a get that lowered the bookkeeping's due wake, for as long as the links' wait. Where the
/// clock is one the program moves (`moves`) and the stack could make no wake, a look, after
/// which the step reads the clock again; a clock that moves by itself and no wake leave the wait
/// as it was.
#[cfg(any(feature = "time-base", feature = "threads"))]
fn wake_beside(most: u32, moves: bool, wake: Option<WaitOn>) -> (u32, Option<LinkWait>) {
    match wake {
        Some(wake) => (most, Some(LinkWait::input(wake))),
        None if moves => (most.min(1), None),
        None => (most, None),
    }
}

/// The policies a session `CoopEngine::open` opens from `config` runs under: the one place that
/// open decides them. The build defaults: the config is what the ABI read from its own keys and
/// values, not a zenoh document with a `zext` member, and it has no field for a policy yet; the
/// ABI's door for one is a key of its own. Read by an open laid out from its config
/// (`runtime-plan`) and by the shape of a session that takes faces where the build keeps the round
/// (`arena::PlanShape::of`).
#[cfg(any(
    feature = "runtime-plan",
    test,
    all(wz_one_lock, any(feature = "listen", feature = "group"))
))]
pub(crate) fn resolve_policy<E>(_config: &CoopConfig<E>) -> SessionPolicy {
    SessionPolicy::defaults()
}

/// Whether a session may run the widths of sequence numbers `config` states, its own and each
/// group's: each is held to the build's `sn-resolution` domain
/// (`wz_session_core::sn::sn_resolution_admitted`), the first one refused is the open's refusal.
fn admit_sn_widths<E>(config: &CoopConfig<E>) -> Result<(), OpenError> {
    sn_resolution_admitted(config.sn_resolution).map_err(OpenError::SnResolution)?;
    config.groups.iter().try_for_each(|group| {
        sn_resolution_admitted(group.profile.seq_num_res).map_err(OpenError::SnResolution)
    })
}

/// Whether this build of the engine carries the transport `mode` names: the universal one in
/// every build, the QoS transport with `transport-qos` and the lean one with
/// `transport-lowlatency`.
#[cfg(any(feature = "transport-qos", feature = "transport-lowlatency"))]
fn admit_transport_mode(mode: Option<SessionTransport>) -> Result<(), OpenError> {
    #[cfg(not(all(feature = "transport-qos", feature = "transport-lowlatency")))]
    let unsupported = |capability, feature| {
        Err(OpenError::TransportMode(UnsupportedCapability {
            capability,
            feature,
        }))
    };
    match mode {
        None | Some(TransportMode::Universal) => Ok(()),
        #[cfg(feature = "transport-qos")]
        Some(TransportMode::Qos) => Ok(()),
        #[cfg(not(feature = "transport-qos"))]
        Some(TransportMode::Qos) => unsupported("TransportMode::Qos", "transport-qos"),
        #[cfg(feature = "transport-lowlatency")]
        Some(TransportMode::LowLatency) => Ok(()),
        #[cfg(not(feature = "transport-lowlatency"))]
        Some(TransportMode::LowLatency) => {
            unsupported("TransportMode::LowLatency", "transport-lowlatency")
        }
    }
}

/// What every link of a session opened from `config` offers in its handshake: the transport mode,
/// the compression and the shared memory the open admitted, the rest the universal transport's.
#[cfg(any(
    feature = "transport-qos",
    feature = "transport-lowlatency",
    feature = "transport-compression",
    feature = "transport-shm"
))]
fn session_offer<E>(config: &CoopConfig<E>) -> SessionOffer {
    SessionOffer {
        #[cfg(any(feature = "transport-qos", feature = "transport-lowlatency"))]
        mode: config.transport_mode.unwrap_or_default(),
        #[cfg(feature = "transport-compression")]
        compression: config.compression.is_some(),
        #[cfg(feature = "transport-shm")]
        shm: config.shared_memory.is_some(),
        #[cfg(feature = "transport-shm")]
        shm_protocols: config.shared_memory.as_ref().map_or(
            wz_session_core::extshm::ShmProtocolList::POSIX_ONLY,
            SessionShm::protocols,
        ),
        ..SessionOffer::universal()
    }
}

/// Whether the transport `config` states is one this build holds. Without
/// `multicast-beside-unicast` a session's transport is its unicast links or one group, as
/// zenoh-pico's session holds one transport (its `_z_transport_t` is a union of the kinds): a
/// second group is refused by its row, and a group beside an endpoint to dial or to listen on by
/// the group's, before anything is reserved, bound, joined or dialled.
#[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
fn admit_carrier(config: &CoopConfig<Counted>) -> Result<(), OpenError> {
    let refused = |row, why| OpenError::Group(EndpointRefusal::new(EndpointAt::Group(row), why));
    if config.groups.len() > 1 {
        return Err(refused(1, Refusal::SecondGroup));
    }
    if !config.groups.is_empty() && (config.endpoints.count > 0 || config.listen.count > 0) {
        return Err(refused(0, Refusal::GroupBesideLinks));
    }
    Ok(())
}

/// The session limits a session `CoopEngine::open` opens from `config` holds its tables to: the
/// snapshot the ABI resolved and states in the config ([`CoopConfig::limits`]), as it is, read
/// where the config holds it: only a value that owns limits of its own (a link's parameters, a
/// group's) takes a copy.
pub(crate) fn resolve_limits<E>(config: &CoopConfig<E>) -> &SessionLimits {
    &config.limits
}

/// Why no session was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// The configuration names no endpoint.
    NoEndpoint,
    /// An endpoint to listen on could not be listened on: it does not parse, the network opens no
    /// listener for its protocol, or the port is taken. The endpoint, by its row of the config
    /// ([`CoopConfig::endpoint_text`] reads its text), and the reason; a build without `listen`
    /// answers every listen endpoint this way.
    Listen(EndpointRefusal),
    /// A group to join could not be: the network joins no group for its endpoint, or the group's
    /// link did not open. The group, by its row of the config, and the reason; a build without
    /// `group` answers every group this way.
    Group(EndpointRefusal),
    /// No endpoint could be dialled: each was refused, unreachable or did not complete the
    /// handshake in time. The last endpoint, by its row of the config, and its reason.
    Unreachable(EndpointRefusal),
    /// The session was told to fail on an endpoint to dial it does not reach
    /// ([`OpenPersistence::connect_required`]) and opened something else but not every one of
    /// them: it listens and no endpoint answered its dial role, or one dialled besides the dial
    /// role's was not reached, as zenoh-pico's peer fails
    /// (`vendor/zenoh-pico/src/net/session.c` @ `return _Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY;`).
    PartialConnectivity,
    /// The platform gave no entropy for the session's zid or its cookie key.
    EntropyUnavailable,
    /// The configured zid is not one: it is not one to sixteen bytes, or its bytes are all zero.
    InvalidZid(ZidError),
    /// The session states no zid and its `zid-derivation` is `address-ports`, and neither its
    /// config (`zext/owned-address`) nor its `listen` endpoints give the node an address a zid can
    /// be built on.
    ZidDerivation(wz_session_core::zid_derivation::ZidDerivationError),
    /// The session's `key-wire-form` cannot be honoured: see [`KeyWireFormRefused`].
    KeyWireForm(KeyWireFormRefused),
    /// The key ids the open was handed are more entries than the session's `MAX_SHARED_KEY_IDS`
    /// admits (`shared-key-ids`).
    KeyIdsOverLimit {
        /// How many entries the dictionary has.
        stated: usize,
        /// How many the session's limit admits.
        limit: usize,
    },
    /// The session's arena could not be reserved (see [`ArenaRefused`]), so nothing was bound,
    /// joined or dialled.
    Arena(ArenaRefused),
    /// The session's runtime had no task for a link's session or a group's: its task cells are
    /// reserved when the session opens, one for each link and group the config admits and in all
    /// at most the build's `MAX_TASKS`, and every one was taken, or none fits the task. Nothing of
    /// the link or the group stays.
    NoTask(SpawnRefusal),
    /// A width of sequence numbers the config states, the session's or a group's, is one the
    /// build's `sn-resolution` domain leaves out: the build holds no word for its ring. Nothing
    /// was reserved, bound, joined or dialled.
    SnResolution(OutsideDomain<SnResolution>),
    /// No row of the process's table of engines was left for the session's engine (`RowClaim`, in
    /// a build that keeps the table, `engine-rows`): on the fixed storage policy every row (the
    /// build's `ENGINE_ROWS`) holds the engine of a session open now, on the heap policy the heap had
    /// no room for one more row, and on either the table is held to a count of sessions every one of
    /// which is open (`RowClaim::hold_to`). Nothing was reserved, bound, joined or dialled. A build
    /// without the table never answers it.
    NoEngineRow,
    /// The heap had no room for a link's shared handle. Nothing of the link stays.
    HeapRefused,
    /// The session's node clock could not be built: the bound its configuration or the
    /// environment states is one it does not honour (`CoopConfig::node_clock`). Nothing was
    /// bound, joined or dialled.
    #[cfg(feature = "node-clock")]
    ClockRefused(wz_node_time::node_clock::MaxDeltaRefused),
    /// What a link states apart from the session cannot open under the session's width: an
    /// origin that states no width of its own past the session's ring (`link-settings`). Nothing
    /// was reserved, bound, joined or dialled.
    #[cfg(feature = "link-settings")]
    LinkSettings(wz_session_core::link_settings::LinkSettingsRefused),
    /// A routing namespace on a session that joins a group ([`CoopConfig::namespace`]): the
    /// engine decorates what its links send and not what its groups send, so it opens no session
    /// whose group would carry its keys outside the namespace.
    #[cfg(feature = "routing-namespace")]
    GroupNamespace,
    /// A routing namespace on a session handed key ids every node of the deployment shares
    /// ([`OpenKeyIds`]). Upstream's decorator leaves a key named by an id as it is, since the
    /// declaration that defined the id went out under the namespace; a dictionary's id is defined
    /// by no declaration, so the session would send a key outside the namespace by its id and take
    /// a peer's id of the dictionary for a key inside it.
    #[cfg(all(feature = "routing-namespace", feature = "shared-key-ids"))]
    NamespaceKeyIds,
    /// The config's transport mode ([`CoopConfig::transport_mode`]) is one this build of the
    /// engine does not carry, named with the feature that would carry it.
    #[cfg(any(feature = "transport-qos", feature = "transport-lowlatency"))]
    TransportMode(UnsupportedCapability),
    /// The config asks for compression ([`CoopConfig::compression`]) of a build that sends only
    /// from the slots its links lend (`tx-lend-only`): a compressed batch is a copy built on the
    /// heap, which that build does not take, so every frame of a link that compresses would be
    /// refused.
    #[cfg(all(feature = "transport-compression", feature = "tx-lend-only"))]
    CompressionLendOnly,
    /// The config asks for more than one link to a peer ([`CoopConfig::max_links`]) and the host
    /// gave no entropy for the key the multilink extension presents.
    #[cfg(feature = "transport-multilink")]
    MultiLinkKey,
    /// The config asks for more than one link to a peer ([`CoopConfig::max_links`]) of a build
    /// with the router role, whose faces each hold one link: a second link joins its face under
    /// the session's one lock, which the router's writes of a face's legs are not made under.
    #[cfg(all(feature = "router", feature = "transport-multilink"))]
    RouterMultiLink,
    /// The config asks for shared memory ([`CoopConfig::shared_memory`]) and the host could not
    /// make the auth segment its links prove their reach through.
    #[cfg(feature = "transport-shm")]
    ShmSegment,
    /// The config asks the session to answer Scouts ([`CoopConfig::scout_answer`]) and the host
    /// refused the socket of its scouting group.
    #[cfg(feature = "scout-answer")]
    ScoutAnswer,
}

/// Why the `key-wire-form` a session was opened under cannot be honoured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyWireFormRefused {
    /// The form is not `declared`, and the build has no key ids every node shares to name a key
    /// by (the `shared-key-ids` feature).
    NotInBuild,
    /// The form is `shared`, for the session or for a link, and the open was given no
    /// dictionary.
    NoDictionary,
    /// The form of one endpoint is stated twice.
    LinkStatedTwice,
}

impl From<TransportRefusal> for OpenError {
    fn from(refused: TransportRefusal) -> Self {
        match refused {
            TransportRefusal::NoEndpoint => OpenError::NoEndpoint,
            TransportRefusal::Listen(why) => OpenError::Listen(why),
            TransportRefusal::Group(why) => OpenError::Group(why),
            TransportRefusal::Unreachable(why) => OpenError::Unreachable(why),
            TransportRefusal::EntropyUnavailable => OpenError::EntropyUnavailable,
            TransportRefusal::NoTask(why) => OpenError::NoTask(why),
        }
    }
}

/// The arena's refusal is the open's. Each step of the open that reserves memory refuses with the
/// arena's refusal, a value of a few words, and the `?` that returns it makes it the open's here,
/// in the place the open returns: an `OpenError` is several of the arena's refusal, so one made in
/// a step and moved out at each return would be a copy of its whole size at every step.
impl From<ArenaRefused> for OpenError {
    fn from(refused: ArenaRefused) -> Self {
        OpenError::Arena(refused)
    }
}

/// The refusal of an open that had no room left for `asked` bytes it would hold for the session
/// (the runtime's span, the waits a read gathers), as the arena refuses a lend past what it has.
#[inline(always)]
pub(crate) fn lend_exhausted(asked: usize) -> ArenaRefused {
    ArenaRefused::Lend(LendRefused::Exhausted {
        asked: Some(asked),
        left: 0,
    })
}

/// The refusal of an open whose heap had no room for `bytes` it takes there (the entropy's cell,
/// the admission's rows, the ports' book, and the engine's own allocation where the tables take
/// their memory on use).
#[inline(always)]
pub(crate) fn heap_refused(bytes: usize) -> ArenaRefused {
    ArenaRefused::NoMemory { bytes }
}

/// The key ids every node of a deployment shares that an open hands the session, and the
/// endpoints whose key-wire form is stated apart from the session's
/// (`CoopEngine::open_with_key_ids`). A build without `shared-key-ids` hands none, and an ABI
/// that opens in either build says so with [`Self::none`].
#[derive(Clone, Default)]
pub struct OpenKeyIds {
    #[cfg(feature = "shared-key-ids")]
    at_open: KeyIdsAtOpen,
}

impl OpenKeyIds {
    /// No dictionary and no endpoint stated apart: the session reads and names its keys as its
    /// key-wire form says, which may not be `shared`.
    pub fn none() -> Self {
        Self::default()
    }

    /// The dictionary `ids`, and no endpoint stated apart.
    #[cfg(feature = "shared-key-ids")]
    pub fn shared(ids: SharedKeyIds) -> Self {
        Self::new(KeyIdsAtOpen {
            ids: Some(ids),
            links: Vec::new(),
        })
    }

    /// What `at_open` states: the dictionary, when there is one, and the endpoints' own forms.
    #[cfg(feature = "shared-key-ids")]
    pub fn new(at_open: KeyIdsAtOpen) -> Self {
        Self { at_open }
    }

    /// The forms of the session's links under `policy`'s key-wire form: `shared`, for the
    /// session or an endpoint, needs a dictionary, and an endpoint is stated once. The dictionary
    /// is then held to the session's `MAX_SHARED_KEY_IDS` in `limits`.
    #[cfg(feature = "shared-key-ids")]
    fn admit(
        &self,
        policy: &SessionPolicy,
        limits: &SessionLimits,
    ) -> Result<LinkKeyForms, OpenError> {
        let forms = self
            .at_open
            .forms(policy.key_wire_form())
            .map_err(|refused| {
                OpenError::KeyWireForm(match refused {
                    KeyIdsRefused::DuplicateLink { .. } => KeyWireFormRefused::LinkStatedTwice,
                    _ => KeyWireFormRefused::NoDictionary,
                })
            })?;
        if let Err(KeyIdsRefused::TooMany { stated, limit }) = self.at_open.check_limits(limits) {
            return Err(OpenError::KeyIdsOverLimit { stated, limit });
        }
        Ok(forms)
    }

    /// Whether the open hands the session a dictionary, which every link of it reads a peer's ids
    /// in whatever the session's own key-wire form.
    #[cfg(all(feature = "shared-key-ids", feature = "routing-namespace"))]
    fn holds_dictionary(&self) -> bool {
        self.at_open.ids.is_some()
    }

    /// Whether a session may open under `policy`'s key-wire form: only `declared`, which names a
    /// key as upstream does, in a build that has no other. A comparison the open makes in line,
    /// and nothing at all where the build's domain of the policy is that one value.
    #[cfg(not(feature = "shared-key-ids"))]
    #[inline(always)]
    fn admit(&self, policy: &SessionPolicy) -> Result<(), OpenError> {
        match policy.key_wire_form() {
            KeyWireForm::Declared => Ok(()),
            _ => Err(OpenError::KeyWireForm(KeyWireFormRefused::NotInBuild)),
        }
    }
}

/// The ABI's one value the engine keeps for its life ([`wz_capi_port::SessionApi::keep_abi_value`]): the place
/// the open's plan laid out for it, and the drop the ABI handed with it when it kept it, run once
/// as the engine goes, after its fields before this one, the session's state among them, whose
/// watchers of the faces may borrow the value. One holder and no count.
struct AbiValue {
    place: Option<HandlePlace>,
    /// The allocation of the place where the tables take their memory on use, given back after the
    /// value's drop has run.
    #[cfg(wz_on_use)]
    _block: Option<OwnHandle>,
    /// The value's drop, once the ABI kept one.
    drop: wz_platform::sync::Lock<Option<AbiValueDrop>>,
}

/// The drop of the value an ABI keeps in the engine's place for it ([`AbiValue`]).
type AbiValueDrop = unsafe fn(NonNull<u8>);

impl AbiValue {
    /// The value's place in the session's arena, none kept yet.
    #[cfg(not(wz_on_use))]
    fn at(place: Option<HandlePlace>) -> Self {
        Self {
            place,
            drop: wz_platform::sync::Lock::new(None),
        }
    }

    /// The value's place in an allocation of its own, none kept yet.
    #[cfg(wz_on_use)]
    fn owned(block: Option<OwnHandle>) -> Self {
        Self {
            place: block.as_ref().map(OwnHandle::place),
            _block: block,
            drop: wz_platform::sync::Lock::new(None),
        }
    }

    /// Keep a value of `layout` dropped by `drop`: its place, once, and none for a value the place
    /// is too small or too little aligned for.
    fn keep(
        &self,
        layout: core::alloc::Layout,
        drop: unsafe fn(NonNull<u8>),
    ) -> Option<NonNull<u8>> {
        let place = self.place?;
        if layout.size() > place.bytes() || layout.align() > wz_session_core::bounded::ARENA_ALIGN {
            return None;
        }
        self.drop.with(|kept| {
            if kept.is_some() {
                return None;
            }
            *kept = Some(drop);
            Some(place.as_ptr())
        })
    }

    /// Where the value kept lies, none before it was kept.
    fn kept(&self) -> Option<NonNull<u8>> {
        let place = self.place?;
        self.drop
            .with(|kept| kept.is_some())
            .then(|| place.as_ptr())
    }
}

impl Drop for AbiValue {
    fn drop(&mut self) {
        let (Some(place), Some(drop)) = (self.place, self.drop.with(Option::take)) else {
            return;
        };
        // SAFETY: the ABI wrote a value at the place when it kept it (`keep_abi_value`'s
        // contract), and this drop is its one: nothing reaches the value once the engine goes.
        unsafe { drop(place.as_ptr()) };
    }
}

/// What the open lent that the engine's place does not keep as it was lent ([`lend_session`]): the
/// links' tables, which the links are lent once nothing of the open refuses, the counts the faces'
/// and the groups' rows and the link admission are made by, the places of the faces' rooms and of
/// the runtime, and the Router of the dial role's link where its row lies inline in the engine's
/// place. Everything else the lend made is written where the engine keeps it ([`OpenHold`]).
struct LentBeside {
    /// Where the links take their buffers (`SessionLinks::lend_buffers`).
    links: <crate::LinkCount as wz_runtime_coop::link_cells::CountKind>::Buffers,
    /// Where the receive buffers of the groups the session may join come from
    /// (`SessionLinks::lend_groups`).
    #[cfg(feature = "group")]
    groups: <crate::LinkCount as wz_runtime_coop::link_cells::CountKind>::Groups,
    /// The cells of the links' drivers, as the plan laid them out.
    #[cfg(not(wz_on_use))]
    cells: Option<wz_session_core::byte_cells::LentByteCells<crate::arena::LinkCellFlag>>,
    /// The Router of the dial role's link, which the read steps itself (`direct`), where its row
    /// lies inline in the engine's place.
    #[cfg(all(
        not(any(feature = "listen", feature = "group")),
        feature = "reassembly-router"
    ))]
    router: SessionReassembly,
    /// The rows of the faces' read slots and send places the plan laid out, the dial role's
    /// first (`ArenaPlan::lay_direct_faces`), which the open lends and makes.
    #[cfg(any(feature = "listen", feature = "group"))]
    face_rows: usize,
    /// The links the plan holds buffers for: the rows of the session's link admission, and the gates
    /// of its gate table where the tables take their memory on use.
    #[cfg(feature = "link-admission")]
    link_rows: usize,
    /// The places of the faces' rooms, a row for each set of face tables (`LinkRooms::init_at`).
    room_places: RoomPlaces,
    /// The span the session's runtime is placed in, and the count of the arena it is kept by,
    /// where the arena holds it: a session whose tables take their memory on use makes its runtime
    /// of the allocator.
    #[cfg(not(wz_on_use))]
    runtime: RuntimePlace,
}

/// The rows and slots of the session's udp ports, which the lend hands back apart from the lend the
/// open holds where it lies ([`lend_session`]): the links take them before the open's last refusal,
/// the heap's book of them, so the lend a refusal lets go of holds none.
#[cfg(feature = "udp-listen")]
type PortsLent = <crate::LinkCount as wz_runtime_coop::link_cells::CountKind>::Ports;

/// The open's hold of what [`lend_session`] wrote where the engine is kept, and of what it lent
/// beside it ([`LentBeside`]): the open's frame holds no table of the session, and each part is
/// written once, where it stays. A refusal of the open after the lend lets go of each part the lend
/// wrote, where it lies, and gives the engine's place back unwritten (`Drop`); once nothing of the
/// open refuses, the hold is given up ([`Self::let_go`]) and the open writes the rest of the
/// engine around the parts in place.
struct OpenHold<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> {
    /// Let go of first on a refusal, before the parts written in place: each is lent from the
    /// arena the place holds last.
    beside: core::mem::ManuallyDrop<LentBeside>,
    /// The engine's place: written in part, so let go of as a claim, which drops nothing of it.
    claim: SharedClaim<CoopEngine<L, C, Abi>>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    OpenHold<L, C, Abi>
{
    /// The engine's place, which the claim holds.
    fn engine_at(&self) -> *mut CoopEngine<L, C, Abi> {
        self.claim.value().as_ptr()
    }

    /// The place of the engine's state, beside its lock, which is not made yet.
    fn core_at(&self) -> *mut Core<L, C, Abi> {
        // SAFETY: the claim's place is valid for writes of an engine, aligned for it, so the place
        // of its lock lies inside it and is not null.
        unsafe {
            CoreLock::state_at(NonNull::new_unchecked(addr_of_mut!(
                (*self.engine_at()).core
            )))
        }
        .as_ptr()
    }

    /// The rows of the endpoints' texts, written where the transport keeps them.
    fn endpoints(&mut self) -> &mut EndpointTexts<crate::StatePolicy> {
        // SAFETY: the lend wrote the field whole (`lend_session`), and the hold, borrowed mutably,
        // is the one way to it.
        unsafe { &mut (*self.core_at()).engine.transport.endpoints }
    }

    /// The session's arena, written where the state keeps it, to lend from.
    #[cfg(not(wz_on_use))]
    fn arena(&mut self) -> &mut SessionArena {
        // SAFETY: as `Self::endpoints`.
        unsafe { &mut (*self.core_at()).arena }
    }

    /// The arena and the table of chain buffers the faces' Routers stage their chains in, to lend
    /// the faces' rows from and over.
    #[cfg(all(
        not(wz_on_use),
        any(
            feature = "group",
            all(feature = "listen", feature = "reassembly-router")
        )
    ))]
    fn arena_and_chains(&mut self) -> (&mut SessionArena, &ChainSource) {
        let core = self.core_at();
        // SAFETY: as `Self::endpoints`, for two fields apart.
        unsafe { (&mut (*core).arena, &(*core).engine.face_chains) }
    }

    /// The table of chain buffers the faces' Routers stage their chains in.
    #[cfg(all(
        wz_on_use,
        any(
            feature = "group",
            all(feature = "listen", feature = "reassembly-router")
        )
    ))]
    fn chains(&self) -> &ChainSource {
        // SAFETY: as `Self::endpoints`.
        unsafe { &(*self.core_at()).engine.face_chains }
    }

    /// The state the places of the session's own values lie in.
    #[cfg(feature = "connectivity")]
    fn state(&self) -> &StateHold<FaceRec<C, L, Abi>, Abi> {
        // SAFETY: as `Self::endpoints`.
        unsafe { &(*self.core_at())._state }
    }

    /// What the lend lent beside the engine's place, read before the hold is given up where the
    /// open makes a part of the engine of a count the lend handed back or of the runtime's place.
    #[cfg(any(
        not(wz_on_use),
        feature = "listen",
        feature = "group",
        feature = "link-admission"
    ))]
    fn beside(&mut self) -> &mut LentBeside {
        &mut self.beside
    }

    /// The hold given up, nothing of the open refusing from here: the engine's place, its parts the
    /// lend wrote there now the open's to finish, and what was lent beside it.
    fn let_go(self) -> (SharedClaim<CoopEngine<L, C, Abi>>, LentBeside) {
        let this = core::mem::ManuallyDrop::new(self);
        // SAFETY: `this` is never dropped, so each field is read out of it once, here.
        unsafe {
            (
                core::ptr::read(&this.claim),
                core::mem::ManuallyDrop::into_inner(core::ptr::read(&this.beside)),
            )
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Drop
    for OpenHold<L, C, Abi>
{
    fn drop(&mut self) {
        let engine = self.engine_at();
        let core = self.core_at();
        // SAFETY: the hold holds what the lend lent beside the place and each part it wrote at the
        // place (`lend_session`), each whole and dropped by nothing else; each is let go of once,
        // here, where it lies: what was lent beside the place first, the transport's parts before
        // the session's, the registry before the plane and the round, the region's state after
        // every table that keeps a key there, the arena last. The claim, a field dropped after this
        // body, gives the place back and drops nothing of it.
        unsafe {
            core::mem::ManuallyDrop::drop(&mut self.beside);
            let transport = addr_of_mut!((*core).engine.transport);
            let session = addr_of_mut!((*core).session);
            #[cfg(any(
                feature = "listen",
                feature = "group",
                not(feature = "reassembly-router")
            ))]
            core::ptr::drop_in_place(addr_of_mut!((*core).engine.face_chains));
            core::ptr::drop_in_place(addr_of_mut!((*transport).endpoints));
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            core::ptr::drop_in_place(addr_of_mut!((*engine).handed));
            core::ptr::drop_in_place(addr_of_mut!((*session).keys));
            core::ptr::drop_in_place(addr_of_mut!((*session).faces));
            core::ptr::drop_in_place(addr_of_mut!((*session).app));
            core::ptr::drop_in_place(addr_of_mut!((*session).departed));
            core::ptr::drop_in_place(addr_of_mut!((*session).decl_watches));
            core::ptr::drop_in_place(addr_of_mut!((*session).delivery));
            core::ptr::drop_in_place(addr_of_mut!((*session).gets));
            #[cfg(feature = "queryable")]
            core::ptr::drop_in_place(addr_of_mut!((*session).plane));
            core::ptr::drop_in_place(addr_of_mut!((*engine).handle_place));
            #[cfg(wz_on_use)]
            core::ptr::drop_in_place(addr_of_mut!((*core)._handle));
            core::ptr::drop_in_place(addr_of_mut!((*core).engine.places));
            core::ptr::drop_in_place(addr_of_mut!((*engine).abi_value));
            #[cfg(feature = "advanced-cache")]
            core::ptr::drop_in_place(addr_of_mut!((*engine).cache));
            core::ptr::drop_in_place(addr_of_mut!((*core)._state));
            #[cfg(not(wz_on_use))]
            core::ptr::drop_in_place(addr_of_mut!((*core).arena));
        }
    }
}

// The runtime's place is a span of the arena and the count the arena keeps for it, with nothing to
// drop: read out of what was lent beside the engine before the open's last refusal
// (`CoopEngine::assemble`), it leaves nothing a refusal's drop of the hold lets go of twice.
#[cfg(not(wz_on_use))]
const _: () = assert!(!core::mem::needs_drop::<RuntimePlace>());

/// The plain tables of a session's state, lent by an open's one lender
/// (`SessionRows::lent_from`): the ring of the advanced publishers' caches; the region holds the
/// rest (`StatePlaces::tables`). None where the tables take their memory on use, whose open lends
/// nothing.
#[cfg(not(wz_on_use))]
struct StateTables {
    #[cfg(all(feature = "advanced-cache", not(wz_on_use)))]
    cache: Option<LentByteCells>,
}

#[cfg(not(wz_on_use))]
impl SessionRows {
    /// The session's plain tables, lent by `lend` in the order the plan laid them out, each key
    /// at most `longest` bytes. A count past the address space is a table the lender refuses.
    fn lent_from(&self, lend: &mut TableLender<'_>) -> StateTables {
        // A build that asks and answers no query from the arena and caches no sample lends the
        // state no plain table: its lender is asked nothing.
        #[cfg(not(all(feature = "advanced-cache", not(wz_on_use))))]
        let _ = lend;
        StateTables {
            #[cfg(all(feature = "advanced-cache", not(wz_on_use)))]
            cache: (self.cache_bytes() != 0).then(|| lend.byte_cells(self.cache_bytes(), 1)),
        }
    }
}

/// Lay out the plan of the session opened with `config` under `policy` from `from`: a region's
/// plan read where the region keeps it, or the config's rows and after them those its holds name
/// (`lay_out_open`);
/// then reserve its arena in `memory` and lend from it every table of the session. One lender
/// lends each layer its plain tables from the rows the plan counts for it: the transport's links, cells, reassembly and
/// endpoints, the state's lane, declarations, keys and legs, and the ABI's places; it gives the
/// tables after a refusal no rows and is asked once, after them all. The round's tables and the application's, which their makers lend, ask their own. What
/// was lent before a refusal goes back with the arena. Out of line, one body for every source the open is made over. The plan is made and read here, so the
/// open's frame never holds or moves it: what the state is sized by is handed back with the tables.
/// What was lent is written where the engine keeps it, at the engine's place in the session's image,
/// field by field from the local each part was made in, and the parts the arena
/// lends their rows by their maker there (`PartsAt::init`), after the lend's last refusal: a refusal
/// leaves nothing written there. What the engine does not keep as it was lent is handed back beside
/// it ([`LentBeside`]), in the hold of the whole ([`OpenHold`]).
#[inline(never)]
fn lend_session<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    #[cfg(feature = "udp-listen")] ports_at: &mut core::mem::MaybeUninit<PortsLent>,
    from: &OpenFrom<'_>,
    memory: &'static dyn ArenaMemory,
    config: &CoopConfig<Counted>,
    #[cfg(all(
        not(any(feature = "listen", feature = "group")),
        feature = "reassembly-router"
    ))]
    policy: &SessionPolicy,
) -> Result<OpenHold<L, C, Abi>, ArenaRefused> {
    // A region's plan is read where the region keeps it; only an open laid out from its config
    // makes a plan, here.
    #[cfg(any(feature = "runtime-plan", test))]
    let laid_out;
    let plan = match from {
        OpenFrom::Region(region) => region.plan(),
        #[cfg(any(feature = "runtime-plan", test))]
        OpenFrom::Config(holds) => {
            #[cfg(feature = "runtime-plan")]
            let mut open = OpenPlan::blank();
            #[cfg(not(feature = "runtime-plan"))]
            let mut open = ArenaPlan::vacant();
            open.count(config, resolve_limits(config))?;
            lay_out_open(&mut open, holds)?;
            laid_out = open;
            &laid_out
        }
    };
    // The session's image, the one block the open takes, zeroed: its state (the region the build
    // lays out, which holds the registry and the key arena, or on use the state of the session's
    // own values and its key budget) and the place its engine is written in, and, where the build
    // fixes the session's shape, the rows its application's half's description sizes after it and
    // the arena of what the open sizes at run time after them. The state's
    // owner, the engine's claim and the arena each hold a count of the block, so a refusal below
    // gives it back once its last holder of them lets go, whichever order they go in.
    #[cfg(not(wz_on_use))]
    let (
        Taken {
            state,
            engine: claim,
        },
        app_rows,
        tail,
    ) = crate::image::take_with_arena::<StateLayout<FaceRec<C, L, Abi>, Abi>, CoopEngine<L, C, Abi>>(
        app_row_bytes::<Abi>(),
        plan.reserved_bytes().ok_or(ArenaRefused::TooLarge)?,
        memory,
    )?;
    #[cfg(not(wz_on_use))]
    let mut arena = SessionArena::over(tail);
    #[cfg(wz_on_use)]
    let Taken {
        state,
        engine: claim,
    } = crate::image::take::<StateLayout<FaceRec<C, L, Abi>, Abi>, CoopEngine<L, C, Abi>>(memory)?;
    #[cfg(not(wz_on_use))]
    let mut lend = arena.lender();
    // Held whole to the end, as the value handed back holds it; the state's tables, which the
    // open moves into what it makes one by one, are taken apart at once instead: a table held as
    // a field of a set partly moved out would need its own drop on each refusal below.
    #[cfg(not(wz_on_use))]
    let transport = plan.transport().lent_from(&mut lend);
    // The ports' rows and slots, lent apart from the transport's tables: handed back beside the
    // lend (`PortsLent`).
    #[cfg(all(feature = "udp-listen", not(wz_on_use)))]
    let ports = plan.transport().ports_from(&mut lend);
    #[cfg(wz_on_use)]
    let transport = plan.transport().counted()?;
    #[cfg(all(feature = "udp-listen", wz_on_use))]
    let ports = plan.transport().ports_sized();
    // The count of the outbound slots the links share lies in the state, which outlives every
    // link (`Core::_state`, after the transport and the tasks).
    #[cfg(all(wz_on_use, feature = "listen"))]
    let transport = TransportTables {
        // SAFETY: the state's flags are zero, so free; nothing else reaches them; and the state
        // stands until after the last link the source bounds is dropped.
        links: unsafe {
            plan.transport()
                .bound_links(transport.links, OwnState::tx_slots(state.as_ptr()))
        },
        ..transport
    };
    #[cfg(not(wz_on_use))]
    let StateTables {
        #[cfg(all(feature = "advanced-cache", not(wz_on_use)))]
        cache,
    } = plan.session().lent_from(&mut lend);
    #[cfg(not(wz_on_use))]
    let PlaceTables {
        handle,
        entities: places,
        abi_value,
    } = plan.places().lent_from(&mut lend, plan.entities());
    #[cfg(not(wz_on_use))]
    lend.finish().map_err(ArenaRefused::Lend)?;
    // SAFETY: the block is a zeroed state (`StateLayout`) this open alone reaches; it neither moves
    // nor goes back before the registry and every key of it are let go of, being held after them
    // by what this hands back and then by the session's state; the application's half's rows are
    // the image's, after its head, of the bytes its description lays out, which stand as long.
    #[cfg(not(wz_on_use))]
    let keys = unsafe { StateLayout::place(state.as_ptr(), resolve_limits(config), app_rows) };
    // SAFETY: as above.
    #[cfg(wz_on_use)]
    let keys = unsafe { StateLayout::place(state.as_ptr(), resolve_limits(config)) };
    // The plane, the round, the queryables' plane and the plain tables' rows lie
    // in the region where the build fixes the session's shape, each in a field of it no other owner
    // reaches; where its tables take their memory on use, the same values lie in the session's own
    // state, and the plain tables and the round's take their rows at their first row instead.
    // SAFETY: the state was placed above, and nothing reaches its places' fields but this open,
    // which writes each once; the block is held after every owner written in it (`Core`), and neither moves nor goes back before them.
    #[cfg(any(
        not(wz_on_use),
        feature = "queryable",
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    let region_places = unsafe { StateLayout::places_at(state.as_ptr()) };
    // SAFETY: as above, for the plain tables' fields: each table is held by the plane or the
    // state it is moved into, both dropped before the block.
    #[cfg(all(feature = "queryable", not(wz_on_use)))]
    let tables = unsafe { StatePlaces::tables(region_places, plan.session()) };
    // Where the tables take their memory on use, each plain table is counted as the plan counts
    // its rows and takes them at its first row, none of them in the state.
    #[cfg(all(feature = "queryable", wz_on_use))]
    let tables = PlacedTables::counted(plan.session());
    #[cfg(feature = "queryable")]
    let PlacedTables {
        #[cfg(feature = "queryable")]
        held_finals,
        #[cfg(feature = "queryable")]
        kept_answers,
    } = tables;
    // SAFETY: as above, for the rooms' places: the table is held by the rooms, which the session's
    // state drops before the block.
    #[cfg(not(wz_on_use))]
    let room_places = unsafe { StatePlaces::rooms(region_places, plan.peers().sets()) };
    // Where the tables take their memory on use, a row for each set the plan counts, each face's
    // place made at its first hold of a wait (`LinkRooms::hold`).
    #[cfg(wz_on_use)]
    let room_places = RoomPlaces::counted(plan.peers().sets())?;
    #[cfg(not(wz_on_use))]
    let claimed = plan.claim_handle(handle, abi_value)?;
    #[cfg(wz_on_use)]
    let handle_block = OwnHandle::taken(plan.handle_bytes())?;
    #[cfg(wz_on_use)]
    let handle_place = handle_block.as_ref().map(OwnHandle::place);
    // Where the tables take their memory on use the ABI's value takes a place of its own, as the
    // handle's does, held by the value until its drop has run.
    #[cfg(wz_on_use)]
    let abi_value = AbiValue::owned(OwnHandle::taken(plan.abi_value_bytes())?);
    #[cfg(all(feature = "advanced-cache", not(wz_on_use)))]
    let cache = CacheRing::claimed(
        cache
            .map(|cells| CacheSpan::claimed(cells, plan.session().cache_bytes()))
            .transpose()?,
    );
    // Where the tables take their memory on use the ring is laid out in no row: its bytes are
    // taken at the caches' first use.
    #[cfg(all(feature = "advanced-cache", wz_on_use))]
    let cache = CacheRing::counted(plan.session().cache_bytes());
    #[cfg(not(wz_on_use))]
    let ClaimedPlaces {
        handle: handle_place,
        abi_value,
    } = claimed;
    #[cfg(not(wz_on_use))]
    let abi_value = AbiValue::at(abi_value);
    #[cfg(all(
        not(any(feature = "listen", feature = "group")),
        feature = "reassembly-router"
    ))]
    let router = chain_router(policy, &transport.reassembly);
    // The queries the session's queryables are asked wait for their callbacks here, and the
    // Finals of them are held here, in rows the plan counts.
    #[cfg(feature = "queryable")]
    let final_holds = query::FinalHolds::keeping(held_finals, query::Kept::over(kept_answers));
    // SAFETY: as above, for the queryables' field.
    #[cfg(feature = "queryable")]
    let plane = unsafe { StatePlaces::queries(region_places, final_holds) };
    let delivery = RoundDelivery {
        abi: core::marker::PhantomData,
        // SAFETY: the delivery is dropped before the plane wherever both are held: in
        // the session's state, which holds the plane in a field after it.
        #[cfg(feature = "queryable")]
        plane: unsafe { plane.share() },
        #[cfg(test)]
        counts: registry::DispatchCounts::default(),
    };
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    let decl_watches = {
        let limits = resolve_limits(config);
        let rows = DeclWatches::<Abi::DeclWatch>::rows(limits).map_err(ArenaRefused::Lend)?;
        // SAFETY: as above, for the watches' field: the watches are held by their owner in the
        // session's state, and reached by the engine and the observers by handles they read only
        // while that state stands (`DeclWatches`).
        unsafe { StatePlaces::decl_watches(region_places, rows, limits.max_keyexpr_bytes()) }
    };
    #[cfg(not(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )))]
    let decl_watches = NoDeclWatches;
    // The runtime's place, lent before the state's parts: from it on nothing of the lend refuses,
    // so the parts, written where the lend keeps them, are let go of there by their maker alone
    // (`PartsAt::init`). Every span an arena lends starts on one alignment, so the order they are
    // lent in moves none of the bytes the plan counts.
    #[cfg(not(wz_on_use))]
    let runtime = arena
        .runtime_place(from.runtime_bytes())
        .map_err(ArenaRefused::Lend)?;
    // What makes each face's row where the tables take their memory on use: the table of faces is
    // written where the session keeps it below, each of its places an allocation of its own made at
    // its first face, the groups' members' rows taken at the first member.
    #[cfg(wz_on_use)]
    let sets = registry::Sets::counted(keys, &plan.peers(), resolve_limits(config));
    // A region whose faces come and go lends, after its head, the pools of what the peers write,
    // which each face's tables find through the key arena's directory, and a block for each place
    // of the face table, the place then the span its set is lent its rows from, so a face's bytes
    // lie in one run; written by nothing until a face first takes the place.
    #[cfg(wz_face_spans)]
    let sets = {
        wz_session_core::peer_tables::lend_peer_pools(arena.arena_mut(), keys, plan.peers().pools)
            .map_err(ArenaRefused::Lend)?;
        registry::Sets::reserved(
            arena.arena_mut(),
            keys,
            &plan.peers(),
            *resolve_limits(config),
            core::mem::size_of::<registry::FacePlace<FaceRec<C, L, Abi>>>(),
        )
        .map_err(ArenaRefused::Lend)?
    };
    // The rows of the groups' members, a span apart from the table of faces, which holds them by
    // its handle to it: written by nothing until a member takes a row.
    #[cfg(all(wz_face_spans, feature = "group"))]
    let members = {
        let mut lend = TableLender::new(arena.arena_mut());
        let members = FacePeerRows::lent(&mut lend, plan.face_peer_rows());
        lend.finish().map_err(ArenaRefused::Lend)?;
        members
    };
    // A region of the dial role's face alone builds its one set in the place the region keeps.
    #[cfg(not(any(wz_on_use, wz_face_spans)))]
    let sets = registry::Sets::region(keys, *resolve_limits(config));
    // SAFETY: the region was written and placed by `StateRegion::place` above, its places are
    // reached by the table alone, and the block is held after the table (`Core`).
    #[cfg(not(any(wz_on_use, wz_face_spans)))]
    let faces = unsafe { RegistryRegion::faces(StateRegion::registry_at(state.as_ptr()), sets) };
    // The application's tables are the region's, placed above (`RegistryRegion`).
    // SAFETY: the region was written and placed by `StateRegion::place` above and nothing reaches
    // its application's half yet; the block is held after the handle (`Core`).
    #[cfg(not(wz_on_use))]
    let app = unsafe {
        RegistryRegion::bind(
            StateRegion::registry_at(state.as_ptr()),
            resolve_limits(config),
            &plan.tables(),
        )
    };
    let engine_at = claim.value().as_ptr();
    // SAFETY: the claim's place is valid for writes of an engine and aligned for it, so the place
    // of its lock lies inside it and is not null.
    let core =
        unsafe { CoreLock::state_at(NonNull::new_unchecked(addr_of_mut!((*engine_at).core))) }
            .as_ptr();
    // The application's tables, counted where the session keeps them, from the rows the plan counts
    // for them, none taking a row before its first, their keys counted against the state's budget;
    // the session's one table set holds its tokens as rows, as above. Refused before anything is
    // written there, and nothing refuses after it.
    // SAFETY: the engine's place lies in the image `image::take` handed zero, this open's alone, so
    // the place of the session's application half inside it is valid for writes of one, aligned
    // for it, of all zero bytes, and reached by nothing else.
    #[cfg(wz_on_use)]
    unsafe {
        AppHold::count_at(
            NonNull::new_unchecked(addr_of_mut!((*core).session.app)),
            keys,
            plan.tables(),
            resolve_limits(config),
        )?;
    }
    let departed = registry::Departed::new();
    let TransportTables {
        links,
        #[cfg(feature = "group")]
        groups,
        #[cfg(not(wz_on_use))]
        cells,
        // The faces' rows are lent their Routers over the session's chain buffers, which the
        // engine keeps where those rows lie apart from its state (`face_chains`); elsewhere each
        // Router made above holds a handle of its own, and the session's is let go of with the
        // tables' rest at the end of this body.
        #[cfg(any(
            feature = "listen",
            feature = "group",
            not(feature = "reassembly-router")
        ))]
        reassembly,
        #[cfg(not(any(
            feature = "listen",
            feature = "group",
            not(feature = "reassembly-router")
        )))]
            reassembly: _,
        endpoints,
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        handed,
    } = transport;
    // SAFETY: `engine_at` is the engine's place the claim holds, valid for writes of an engine that
    // stays there, and `core` the place of its state beside its lock, inside it: nothing refuses
    // from here, each field below is written once, from the local it was made in or by the parts'
    // maker, and none is read before the open has written the engine whole. The hold handed back
    // lets go of each where it lies on a refusal of the open after this (`OpenHold`).
    unsafe {
        let transport = addr_of_mut!((*core).engine.transport);
        let session = addr_of_mut!((*core).session);
        #[cfg(any(
            feature = "listen",
            feature = "group",
            not(feature = "reassembly-router")
        ))]
        addr_of_mut!((*core).engine.face_chains).write(reassembly);
        addr_of_mut!((*transport).endpoints).write(endpoints);
        // A lock that holds the table, made where it stays; dropped whole, with the table, by a
        // refusal.
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        os::mutex_in(
            NonNull::new_unchecked(addr_of_mut!((*engine_at).handed)),
            |table| table.write(handed),
        );
        #[cfg(feature = "listen")]
        addr_of_mut!((*transport).tx_pool_short).write(plan.tx_pool_short());
        addr_of_mut!((*session).keys).write(keys);
        #[cfg(not(any(wz_face_spans, wz_on_use)))]
        addr_of_mut!((*session).faces).write(faces);
        // Where faces come and go, and where the tables take their memory on use, the table is
        // written where the session keeps it, never in this frame.
        #[cfg(wz_face_spans)]
        sets.write_face_table(
            NonNull::new_unchecked(addr_of_mut!((*session).faces)),
            #[cfg(feature = "group")]
            members,
        );
        #[cfg(wz_on_use)]
        sets.write_face_table(
            NonNull::new_unchecked(addr_of_mut!((*session).faces)),
            plan.peers().sets(),
            #[cfg(feature = "group")]
            plan.face_peer_rows(),
        );
        #[cfg(not(wz_on_use))]
        addr_of_mut!((*session).app).write(app);
        addr_of_mut!((*session).departed).write(departed);
        addr_of_mut!((*session).decl_watches).write(decl_watches);
        addr_of_mut!((*session).delivery).write(delivery);
        addr_of_mut!((*session).gets).write(GetsStore::default());
        #[cfg(feature = "queryable")]
        addr_of_mut!((*session).plane).write(plane);
        addr_of_mut!((*engine_at).handle_place).write(handle_place);
        #[cfg(wz_on_use)]
        addr_of_mut!((*core)._handle).write(handle_block);
        #[cfg(not(wz_on_use))]
        addr_of_mut!((*core).engine.places).write(places);
        // The ABI's places are laid out in no row: each is an allocation of its own, taken as it
        // is claimed or lent. Counted where the table lies, which the image's zero bytes hold
        // naming no place (`EntityPlaces: ZeroEmpty`).
        #[cfg(wz_on_use)]
        (*addr_of_mut!((*core).engine.places)).count_to(plan.places(), plan.entities());
        addr_of_mut!((*engine_at).abi_value).write(abi_value);
        // As the handed table's: a lock made where it stays around the ring.
        #[cfg(feature = "advanced-cache")]
        os::mutex_in(
            NonNull::new_unchecked(addr_of_mut!((*engine_at).cache)),
            |held| held.write(cache),
        );
        addr_of_mut!((*core)._state).write(state);
        #[cfg(not(wz_on_use))]
        addr_of_mut!((*core).arena).write(arena);
    }
    #[cfg(feature = "udp-listen")]
    ports_at.write(ports);
    Ok(OpenHold {
        beside: core::mem::ManuallyDrop::new(LentBeside {
            links,
            #[cfg(feature = "group")]
            groups,
            #[cfg(not(wz_on_use))]
            cells,
            #[cfg(all(
                not(any(feature = "listen", feature = "group")),
                feature = "reassembly-router"
            ))]
            router,
            #[cfg(any(feature = "listen", feature = "group"))]
            face_rows: plan.peers().sets(),
            #[cfg(feature = "link-admission")]
            link_rows: plan.links(),
            room_places,
            #[cfg(not(wz_on_use))]
            runtime,
        }),
        claim,
    })
}

/// The zid the session opened with `config` announces: the configured one, or one drawn from
/// `entropy`, or one derived from the node's own address the config states, the endpoints it
/// listens on (`endpoints`) and `entropy`, as `policy` says. Out of line and generic over
/// nothing, as [`lend_session`] is.
#[inline(never)]
fn session_zid(
    config: &CoopConfig<Counted>,
    policy: &SessionPolicy,
    endpoints: &EndpointTexts<crate::StatePolicy>,
    entropy: &mut SessionEntropy<SharedCount>,
) -> Result<SessionZid, OpenError> {
    match (&config.zid, policy.zid_derivation()) {
        (Some(zid), _) => Ok(wire_form(*zid)),
        (None, wz_session_core::policy::ZidDerivation::Random) => fresh_zid(entropy),
        (None, wz_session_core::policy::ZidDerivation::AddressPorts) => derived_zid(
            (0..endpoints.listens()).map(|at| endpoints.listen_text(at)),
            config.owned_address,
            entropy,
        ),
    }
}

/// The node clock of the session opened with `config`, whose zid is `zid`, under `policy`: the one
/// its config asks for, over the zid as the session's ABI reads it (`wz_capi_port::SessionApi::zid`), or a
/// disabled one where it asks for none. Refused where the clock's bound is one it does not honour,
/// as the tokio engine refuses its open.
#[cfg(feature = "node-clock")]
fn node_clock_of(
    config: &CoopConfig<Counted>,
    zid: &SessionZid,
    policy: &SessionPolicy,
) -> Result<wz_node_time::node_clock::PlacedNodeHlc, OpenError> {
    let Some(ask) = config.node_clock else {
        return Ok(wz_node_time::node_clock::PlacedNodeHlc::disabled());
    };
    let clock = wz_node_time::node_clock::PlacedNodeHlc::for_node_configured_by(
        &zid.to_padded(),
        config.whatami,
        ask.enabled,
        policy,
        ask.limits,
        ask.max_delta_ms,
    );
    match clock.clock_refused() {
        Some(refused) => Err(OpenError::ClockRefused(refused.clone())),
        None => Ok(clock),
    }
}

/// The zid `zid` spells, up to its last non-zero byte as zenoh writes an id, refused as
/// [`SessionZid::new`] refuses the bytes as given: when they are not one to sixteen or are all
/// zero. Out of line: the configured zid ([`wire_form`]), a drawn one and a derived one are each
/// put in their wire form by this one body, so the walk and the copy are not repeated in each
/// arm of the open's zid.
#[inline(never)]
pub(crate) fn wire_zid(zid: &[u8]) -> Result<SessionZid, OpenError> {
    let len = zid.len();
    if len > ZID_MAX {
        return Err(OpenError::InvalidZid(ZidError::LengthOutOfRange { len }));
    }
    // Bytes with no non-zero one are kept whole, so they are refused with their own length.
    let kept = zid
        .iter()
        .rposition(|byte| *byte != 0)
        .and_then(|last| zid.get(..=last))
        .unwrap_or(zid);
    SessionZid::new(kept).map_err(OpenError::InvalidZid)
}

/// `zid` up to its last non-zero byte, as zenoh writes an id ([`wire_zid`]). A zid is one to
/// sixteen bytes with a non-zero byte, so what is kept is a zid as well and the fallback to `zid`
/// itself is never taken.
pub(crate) fn wire_form(zid: SessionZid) -> SessionZid {
    wire_zid(&zid).unwrap_or(zid)
}

/// Sixteen random bytes in their wire form; sixteen zero bytes, an id that names nothing, are
/// the refusal of a source that gave none.
pub(crate) fn fresh_zid(entropy: &mut dyn EntropySource) -> Result<SessionZid, OpenError> {
    let mut zid = [0u8; ZID_MAX];
    entropy
        .try_fill_bytes(&mut zid)
        .map_err(|_| OpenError::EntropyUnavailable)?;
    wire_zid(&zid).map_err(|_| OpenError::EntropyUnavailable)
}

/// The zid `zid-derivation = address-ports` derives from `owned`, the node's own address the
/// config states, the `listen` endpoints and eight bytes of `entropy` (see
/// `wz_session_core::zid_derivation`), in its wire form: the stated address heads it, else the
/// first listener that binds an address of the node's.
pub(crate) fn derived_zid<T: AsRef<str>>(
    listen: impl IntoIterator<Item = T>,
    owned: Option<[u8; 4]>,
    entropy: &mut dyn EntropySource,
) -> Result<SessionZid, OpenError> {
    use wz_runtime_coop::session_drive::{LinkProto, Locator};
    use wz_session_core::zid_derivation::{ListenerFacts, ListenerTransport, RANDOM_BYTES};
    let mut random = [0u8; RANDOM_BYTES];
    entropy
        .try_fill_bytes(&mut random)
        .map_err(|_| OpenError::EntropyUnavailable)?;
    // The listeners are read with the engine's own locator reader, the one its listens bind
    // through, not the session core's full one: that reader parses every option a locator may
    // carry (TLS material, socket options, numbers in floating point), none of which names an
    // address or a port, and linking it put some thirty kilobytes into every cooperative build.
    let mut facts = ListenerFacts::new();
    for endpoint in listen {
        let Some(at) = parse_listen_locator(endpoint.as_ref())
            .ok()
            .and_then(Locator::as_ip)
        else {
            continue;
        };
        let transport = match at.proto {
            LinkProto::Tcp => ListenerTransport::Tcp,
            LinkProto::Udp => ListenerTransport::Udp,
            LinkProto::Tls => continue,
        };
        if let core::net::SocketAddr::V4(address) = at.at {
            if !address.ip().is_multicast() {
                facts.listener(transport, address.ip().octets(), address.port());
            }
        }
    }
    let zid = facts
        .derive(owned, random)
        .map_err(OpenError::ZidDerivation)?;
    wire_zid(&zid)
}

/// One session the program steps; see the module doc.
pub struct CoopEngine<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks = wz_capi_port::PortCallbacks,
> {
    /// The router over the session's faces and what drives it (`router`, `Self::route_faces`),
    /// empty until it is made. Before `direct`: each face the router holds is a handle on a row of
    /// `direct` (`router_role::CoopFace`), so the router, and every handle with it, is dropped
    /// before the rows; and before `core`, whose wait the role's waker of the reader names
    /// (`router_role::RouterRole`).
    #[cfg(feature = "router")]
    router: std::sync::OnceLock<router_role::RouterRole<L, C, Abi>>,
    /// The session's faces as the read steps them, apart from the session's state, so that a
    /// callback a link's records reach takes the state while the link lends them
    /// (`direct`). Before `core`: dropped first, as a link's session holds handles of the
    /// state's cells.
    direct: direct::DirectRows<L, C, Abi>,
    /// The reading of the session's clock, in microseconds, its millisecond clock counts from: what
    /// a row's due word, in the links' milliseconds, is read on (`direct`'s
    /// `DirectFace::word_due_us`).
    #[cfg(any(feature = "listen", feature = "group"))]
    epoch_us: u64,
    /// The session's timers over its face rows: the bound of the rows' dues a read waits for in
    /// their place (`direct`'s `RowsTimers`).
    #[cfg(any(feature = "listen", feature = "group"))]
    timers: direct::RowsTimers,
    /// The bound of the rows' link due words, lent with each word (`direct`'s `LinkTimers`).
    #[cfg(any(feature = "listen", feature = "group"))]
    link_timers: direct::LinkTimers,
    /// The word of the thread that keeps the faces' send places across its calls (`direct`'s
    /// `keep_transmit`), `0` while none does: claimed before a place is tried, so two takes
    /// never interleave.
    #[cfg(wz_transmit_hold)]
    transmit_holder: core::sync::atomic::AtomicUsize,
    /// The number of the last take of a publish that read which faces are up (`direct`'s
    /// `next_put`).
    #[cfg(wz_face_places)]
    put_takes: AtomicU64,
    /// How many times a send reached a group's send part through its row's send place
    /// (`direct`'s `FaceTx::tell_group`), which the tests count.
    #[cfg(all(
        test,
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    groups_told: core::sync::atomic::AtomicUsize,
    /// Whether the session's config names a group, each joined at the open or the open refused
    /// (`Core::join_groups`): a session that joined none writes a put on no group's row and
    /// steps no group at a read, so in a build with groups it costs what it costs in one without.
    #[cfg(feature = "group")]
    joins_groups: bool,
    /// Whether a group of the session is joined (`GroupRecord::joined`), as the last turn of a
    /// group's row that changed what the row reaches left it (`CoopEngine::group_turn`): what
    /// the session's transport is read by with no take of its lock (`Self::has_transport`).
    /// False until the open's first turn of the groups.
    #[cfg(feature = "group")]
    groups_joined: AtomicBool,
    /// Whether a read waited in a group's receive since the groups' inputs were last named to a
    /// wait over the session's links again (`CoopEngine::rest_groups_on_their_input`): what a
    /// read that waits over those links owes first.
    #[cfg(feature = "group")]
    groups_rest_owed: AtomicBool,
    /// Whether the program's batch window is open (`zp_batch_start` until `zp_batch_stop`): a
    /// link the read brings up while it is opens its own window first, as zenoh-pico's window is
    /// its transport's, through which every peer the transport takes later sends
    /// (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @ `uint8_t _batch_state;`).
    /// Apart from the session's lock, so that a step on a session no link of which is up takes
    /// it not once; written before the step reads which faces are up, under that lock, so a link
    /// either is among them or is brought up after the write and reads it.
    batching: AtomicBool,
    /// The session's one wake (`EngineHalf::wake`), the one its reader's seat waits on, held here
    /// off the session's lock: a thread that causes the session work off that lock (a group's send
    /// that left the group due, `CoopEngine::group_sent`) rings it once it wrote the due, and so
    /// does the stop of the read task. Declared before `core`, which owns the wake's handles, so
    /// this clone of its waker is let go of first (`SessionWake::waker`).
    #[cfg(feature = "threads")]
    reader_wake: Option<core::task::Waker>,
    core: CoreLock<L, C, Abi>,
    /// The waits for room of the faces that are up, asked by a publish that may be dropped while
    /// another holds the session ([`Self::live_to_publish`]), how long it waits
    /// (`congestion_control/drop/wait_before_drop`), and whether the queue profile has it ask at
    /// all (`TxQueueConf::held_drop`). A handle of the rooms `core` owns, dropped after it.
    rooms: PlacedRef<LinkRooms<L::Waits>>,
    wait_before_drop_us: u64,
    held_drop: HeldDrop,
    /// Whether the session's own put reaches its own subscribers, as the `local-subscriber` policy
    /// it opened under says: read with no take of its lock, so a put of a session whose policy is
    /// off, as upstream's, takes the lock no more often than in a build without the delivery.
    #[cfg(feature = "local-subscriber")]
    local_subscribers: bool,
    /// Whether the session's own get asks its own queryables, as the `local-queryable` policy it
    /// opened under says: read with no take of its lock, as `local_subscribers` is.
    #[cfg(feature = "local-queryable")]
    local_queryables: bool,
    /// Whether a link of the session answers its peer's Interest, as the `interest-answer` policy
    /// it opened under says: read with no take of its lock, so a link of a session whose policy is
    /// off drops an Interest with the session not taken, as a build without the answer does.
    #[cfg(feature = "interest-answer")]
    answers_link_interests: bool,
    /// The session's ingress rules (`CoopConfig::traffic_policy`), which judge each record a
    /// face's peer sends before it is handed out: built once by the open and read with no take of
    /// its lock, as `answers_link_interests` is. Empty for a session that states no policy, whose
    /// records are not judged.
    #[cfg(feature = "interceptors")]
    ingress: ingress::IngressRules,
    /// How the session reads which reply keys a query accepts ([`CoopConfig::reply_keys`]).
    #[cfg(any(feature = "query", feature = "queryable"))]
    reply_keys: ReplyKeyDialect,
    /// The mark of who holds the session ([`Holder::mark`]): the place of the face a publish
    /// holding it sends on now, or a holder that sends on no face ([`SendingOn`]): the face pico's profile drops a droppable publish on, as
    /// against the session's other faces, which it is still sent to, and a session held by a read
    /// step, a timer or the drive, which it waits for.
    sending_on: AtomicU64,
    /// The droppable publishes that found the session held and were dropped on the faces its
    /// holder waits on, owed to the session's other faces ([`HandedTable`]), in the order they
    /// were handed. A build of the dial face alone owes a dropped publish to no face, and keeps
    /// no queue; nor does one that sends a publish to each face on that face's own hold
    /// (`direct`), where a leg dropped is dropped on its own face and the next face's leg tries
    /// the session again.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    handed: Mutex<HandedTable>,
    /// Whether `handed` holds a leg, written under its lock: a publish that reads it clear takes
    /// no lock for the queue, which is otherwise two lock round trips on every put of a stream for
    /// what is almost always nothing. A publish that reads it stale leaves the leg to the next
    /// holder, as one that took the queue a moment before the leg was handed does, or to the next
    /// read, which looks at it as its pass ends ([`Self::send_handed_owed`]).
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    owed: AtomicBool,
    /// Whether a write is refused while no link is up, and how many were since the last take: the
    /// state of a session opened with [`OpenUntil::DialBegun`] ([`CoopEngine::write_unlinked`]).
    unlinked_writes: UnlinkedWrites,
    /// The seat of the session's one reader ([`seat`]): the read task's for its run, a program's
    /// read's for one read, the open's for its handshake's turns. A read that finds it taken reads
    /// nothing. Its mark lies in the session's state, under the session's lock (`EngineHalf::seat`).
    seat: seat::ReaderSeat<ReaderOwn>,
    /// The slots of the operations' plans, and the one wait object of the faces' writers
    /// ([`plan::PlanRoom`]), reserved at the open by the session's `PLAN_SLOTS`.
    #[cfg(wz_plans)]
    plans: plan::PlanRoom,
    /// The rows the reads that stepped them gave back since the reader that leads the session's
    /// reads last read them, where reads run beside each other (`leader_seat`).
    #[cfg(wz_leaders)]
    returned: leader_seat::ReturnedRows,
    /// A clone of the session's clock, which shares its source: what a read that leads while the
    /// dial role's row is lent reads its wait's end on with nothing of the session held
    /// (`leader_seat`), where no due of the session's holds a clock to read.
    #[cfg(all(wz_leaders, not(any(feature = "listen", feature = "group"))))]
    lead_clock: C,
    /// How many handed legs of each priority are held at most: as many as the session's queue
    /// holds batches of that priority (`TxQueueConf::sizes`), which is as many as a face whose
    /// queue were its own would take before a droppable message found no room on it.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    handed_limits: HandedLimits,
    /// The droppable publishes dropped before they reached a link: on the faces a held session
    /// waits on, for want of room or by the profile's drop at once ([`Self::live_to_publish`]),
    /// one each whatever the number of those faces. Charged to the transport's drops in
    /// [`Self::transport_stats`], where a link's session charges its own.
    #[cfg(feature = "transport-stats")]
    unsent_drops: AtomicU64,
    /// The messages dropped on receive because their first fragment found no buffer in the
    /// session's pool of chain buffers (a best-effort message, or a reliable one on a link that
    /// keeps no datagram to read on from): counted by the session and not by the face, so a drop
    /// is still read after the face that made it is gone. Charged to the transport's received
    /// drops in [`Self::transport_stats`].
    #[cfg(feature = "transport-stats")]
    reassembly_drops: AtomicU64,
    /// The rows taken out of their tables whose drop has not ended: each walk ends its own calls
    /// and lets their rows go itself, so no row is marked and only the drops under way are
    /// counted, for an undeclaration after the close (`Self::undeclare_row`).
    releases: RowReleases,
    /// The queries waiting for their callbacks and the Finals held for them (`query`).
    #[cfg(feature = "queryable")]
    plane: PlacedRef<QueryPlane<Abi>>,
    /// What the session's watchers of its faces are owed, and who they are (`connectivity`).
    #[cfg(feature = "connectivity")]
    faces: PlacedRef<FacePlane>,
    /// The program's watches of what the peers declare and what is owed to them, which the
    /// session's state owns and the registry's observers stage (`decl_watch`).
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    decl_watches: PlacedRef<DeclWatches<Abi::DeclWatch>>,
    zid: SessionZid,
    /// The session's node clock, built by the open from [`CoopConfig::node_clock`], a disabled one
    /// for a session that asked for none: in the engine's place, so the session's block counts it,
    /// and borrowed by whatever stamps for the session through its hold ([`Self::node_clock`]),
    /// which counts no holder of the clock.
    #[cfg(feature = "node-clock")]
    node_clock: wz_node_time::node_clock::PlacedNodeHlc,
    /// The longest key a row of the session holds, its `MAX_KEYEXPR_BYTES` as the open resolved
    /// it, kept apart from the state so a declaration refuses a longer key without the lock.
    longest_key: wz_session_core::limit_binding::Quota,
    closed: AtomicBool,
    /// Whether the program's close has begun: a declaration or a get made from then on is refused
    /// as one on a closed session, while the close may still wait for the read task to stop
    /// before it marks the session closed (`closed`), which ends what the session reads.
    closing: AtomicBool,
    /// Whether the dial role's face came to what the open waits for: its link brought up past its
    /// replay's first turn, or its life at rest with no link (`direct::LinkTurn::opens`). Written
    /// by the look that came to it, and read by the open after each of its reads.
    dial_opened: AtomicBool,
    /// The ids of what the session holds for the program and never names to a peer: its periodic
    /// jobs. A space of their own, so they are not refused when the entity ids are spent.
    #[cfg(feature = "ticker")]
    next_local: AtomicU64,
    #[cfg(feature = "threads")]
    reader: Mutex<Option<ReadTask>>,
    /// The run of read tasks, one past each stop: a read task steps the session while the run is
    /// the one it was started in, so a stop needs no word made for it (`ReaderBody`).
    #[cfg(feature = "threads")]
    reader_run: core::sync::atomic::AtomicUsize,
    /// Notified, under the reader's lock, when a read task of the program's thread is withdrawn or
    /// its run returns: what a stop of such a task waits on, as it joins the library's thread.
    #[cfg(feature = "threads")]
    reader_ended: os::Condvar,
    /// The threads handing deliveries out for this engine now, and the callbacks each runs
    /// ([`Deliveries`]): a callback that steps its session again from one of them queues what it
    /// delivers for the outer delivery, and the session's own put or get tells a callback it can
    /// call at once from one the asking thread is inside of.
    deliveries: Deliveries,
    /// The bytes the open reserved for the session's arena ([`Self::arena_bytes`]).
    #[cfg(not(wz_on_use))]
    arena_bytes: usize,
    /// The place the arena lent the ABI's handle of the session, when the open was asked for one
    /// ([`CoopDrive::handle_place`]).
    handle_place: Option<HandlePlace>,
    /// The ABI's one value the engine keeps for its life ([`wz_capi_port::SessionApi::keep_abi_value`]),
    /// after `core`, so its drop runs after the session's state, the watchers of its faces among
    /// it, has gone.
    abi_value: AbiValue,
    /// The ring the session's advanced publishers' caches keep their samples in, under a lock of
    /// its own, which nothing that holds the session's lock takes ([`wz_capi_port::CacheBytes`]).
    #[cfg(feature = "advanced-cache")]
    cache: Mutex<CacheRing>,
    /// The listener rows the session holds for the advanced subscribers' sample-miss listeners
    /// (`wz_capi_port::SessionApi::ext_listeners`): the rows of the engine's place alone, as many as the
    /// subscribers hold listeners, so a declaration past them is refused and none allocates.
    #[cfg(feature = "advanced")]
    ext_listeners: wz_session_core::ext_listeners::ExtListenerRows,
    /// The takes of the session's locks on a message's paths, which the tests count.
    #[cfg(test)]
    pub(crate) takes: Takes,
    /// The row of the process's table the engine is reached through without being held
    /// ([`EngineHandle`]), taken out at the session's close.
    #[cfg(any(feature = "engine-rows", test))]
    reach: ReachEngine<Self>,
}

/// What the session's one reader owns while it reads ([`seat::ReaderSeat`]): the buffer its waits
/// are gathered in, and, where the read steps each face itself, what its last pass left (`direct`).
type ReaderOwn = direct::ReaderOwn;

/// The bound of a read's wait for input that leaves the config's (`CoopConfig::idle_wait_ms`) the
/// only one: the read task's and `zp_read`'s, which the program bounds by no step of its own.
const NO_STEP_BOUND_MS: u32 = u32::MAX;

/// Named points of the engine's work a test runs its own code at, on the thread doing that work:
/// what no program the session talks to can reach at that point. None is built outside the
/// crate's own tests.
#[cfg(all(test, feature = "std", feature = "group"))]
pub(crate) mod seams {
    use core::cell::RefCell;
    use std::boxed::Box;

    /// A hook run with the config's row of a group.
    type GroupHook = Box<dyn FnMut(usize)>;

    std::thread_local! {
        static GROUP_JOIN_ANSWERED: RefCell<Option<GroupHook>> = const { RefCell::new(None) };
    }

    /// Run `hook` on this thread at [`group_join_answered`] until the returned guard drops.
    #[cfg(all(feature = "app-transport", feature = "listen"))]
    pub(crate) fn on_group_join_answered(hook: impl FnMut(usize) + 'static) -> Unhook {
        GROUP_JOIN_ANSWERED.with(|held| *held.borrow_mut() = Some(Box::new(hook)));
        Unhook
    }

    /// The session read the stack's answer that it joined the group in config row `row`, and
    /// has built nothing on the join yet (`Core::join_group`).
    pub(crate) fn group_join_answered(row: usize) {
        GROUP_JOIN_ANSWERED.with(|held| {
            if let Some(hook) = held.borrow_mut().as_mut() {
                hook(row);
            }
        });
    }

    /// Takes the hook of `on_group_join_answered` off this thread as it drops, the test's end by
    /// a panic included.
    #[cfg(all(feature = "app-transport", feature = "listen"))]
    pub(crate) struct Unhook;

    #[cfg(all(feature = "app-transport", feature = "listen"))]
    impl Drop for Unhook {
        fn drop(&mut self) {
            GROUP_JOIN_ANSWERED.with(|held| *held.borrow_mut() = None);
        }
    }
}

/// How often the session's lock ([`CoopEngine::live`], and a droppable publish's try of it) and its
/// queue of handed legs were taken: what a test of the cost of one message counts.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Takes {
    pub(crate) core: core::sync::atomic::AtomicUsize,
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    pub(crate) handed: core::sync::atomic::AtomicUsize,
    /// The turns a droppable publish spun on a held session before it tried the session again.
    pub(crate) spins: core::sync::atomic::AtomicUsize,
    /// The next reads that count a reach of the faces as they gather their wait, which changes
    /// nothing: a test stands it for a change of the links a read's own hold makes between the
    /// look the read is bounded by and its wait (`direct`).
    pub(crate) moves_at_waits: core::sync::atomic::AtomicUsize,
    /// The reads whose wait was a wait on the input of the session's links and ports, which
    /// the step's read follows.
    pub(crate) polls: core::sync::atomic::AtomicUsize,
    /// The sends on a face marked as the session's holder's while they were made (`SendingOn`):
    /// read by the host's tests alone (`tests::plain_put`, `std`).
    #[cfg(feature = "std")]
    pub(crate) face_marks: core::sync::atomic::AtomicUsize,
    /// The faces' send places a publish's walk of the faces tried or held for a leg (`direct`).
    #[cfg(wz_face_places)]
    pub(crate) place_tries: core::sync::atomic::AtomicUsize,
    /// The waits between the passes of a publish that states an admission retry, each followed by
    /// a write of what every link owes (`CoopEngine::retry_on_faces`).
    #[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
    pub(crate) retry_pauses: core::sync::atomic::AtomicUsize,
    /// The groups' rows whose send place a publish's leg to the group held as it sent (`direct`).
    #[cfg(feature = "group")]
    pub(crate) group_places_held: core::sync::atomic::AtomicUsize,
    /// Set by a test: a get's issue hands the ended gets out after each hold that may end the get
    /// and before its return, as another thread's step may in that window
    /// (`CoopEngine::hand_out_mid_issue`).
    #[cfg(feature = "query")]
    pub(crate) hands_out_mid_issue: core::sync::atomic::AtomicBool,
    /// Set by a test: what a get's issue runs once, at the first of its steps that hands the ended
    /// gets out (`CoopEngine::hand_out_mid_issue`), with no lock held, as another thread may
    /// between two of the issue's holds.
    #[cfg(all(feature = "query", feature = "std"))]
    pub(crate) mid_issue: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// The steps of a group's session that owe its beacon, each of which waited for the group's
    /// row's send place for its own sends before it took the session (`direct`).
    #[cfg(feature = "group")]
    pub(crate) group_step_waits: core::sync::atomic::AtomicUsize,
    /// The Finals a walk took out of their queries' rows to send again, each under its face's
    /// send place, which the walk waits for (`direct`).
    #[cfg(wz_finals_kept)]
    pub(crate) unsent_final_sends: core::sync::atomic::AtomicUsize,
    /// The leaves of a group's session, each of which waited for the group's row's send place for
    /// its stop's own sends before it took the session (`direct`).
    #[cfg(feature = "group")]
    pub(crate) group_leave_waits: core::sync::atomic::AtomicUsize,
    /// The JOINs asked of a group, each of which waited for the group's row's send place, and took
    /// nothing of the session (`direct`).
    #[cfg(feature = "group")]
    pub(crate) group_join_waits: core::sync::atomic::AtomicUsize,
    /// The ends of a group's session a read took the group's row's send place for, before the
    /// session, to let the session's link go and read the end (`direct`).
    #[cfg(feature = "group")]
    pub(crate) group_end_waits: core::sync::atomic::AtomicUsize,
    /// The sends on a face of a plain put written from the head its publisher's plain way made.
    pub(crate) planned: core::sync::atomic::AtomicUsize,
    /// The plain puts of a write filter's own way written from its plan, with nothing asked again.
    pub(crate) plans: core::sync::atomic::AtomicUsize,
    /// The keys the session's tables named for a plain put through a write filter.
    pub(crate) namings: core::sync::atomic::AtomicUsize,
    /// The takes of input by the pump of the one link the read steps itself that read a unit
    /// (`direct`).
    pub(crate) pump_reads: core::sync::atomic::AtomicUsize,
    /// The received samples a walk handed to its subscribers one row at a time (`pinned`), each
    /// counted once however many rows it reached.
    pub(crate) pinned_samples: core::sync::atomic::AtomicUsize,
    /// Of the samples handed one row at a time, those read where their frame lies.
    pub(crate) pinned_lent: core::sync::atomic::AtomicUsize,
    /// The callbacks the subscribers' one hand-out (`pinned`) handed a sample, one for each
    /// callback, whatever the sample's source.
    pub(crate) pinned_calls: core::sync::atomic::AtomicUsize,
    /// The reads that found the one link holding input it had already taken from its stack, and
    /// so worked out no wait (`direct`).
    pub(crate) held_input_reads: core::sync::atomic::AtomicUsize,
    /// The turns of a face a read or the open made, each a look at the face's life where it is due
    /// and a step of its pump (`direct`).
    pub(crate) face_turns: core::sync::atomic::AtomicUsize,
    /// The turns of a group's row a read or the open made through the one turn of a row, each a
    /// look at the group and a step of its session where it runs (`direct`).
    #[cfg(feature = "group")]
    pub(crate) group_row_turns: core::sync::atomic::AtomicUsize,
    /// The units the walks of a group's steps took, each a datagram of a member the face's walk
    /// read through the group's reads (`direct`).
    #[cfg(feature = "group")]
    pub(crate) group_walk_units: core::sync::atomic::AtomicUsize,
    /// The looks at a face's life a turn made after its step, each where the step moved the link
    /// (its session established, its pump ended) or the life's time came (`direct`).
    pub(crate) walk_looks: core::sync::atomic::AtomicUsize,
    /// The steps of a group's session made at a reading of the clock of their own, no read's
    /// reading handed to them (`direct`).
    #[cfg(feature = "group")]
    pub(crate) group_steps_own_clock: core::sync::atomic::AtomicUsize,
    /// The groups' rows whose input a read named to its wait over the session's links again after
    /// a read waited in a group's receive (`direct`).
    #[cfg(feature = "group")]
    pub(crate) group_inputs_rested: core::sync::atomic::AtomicUsize,
    /// The events of a group's step handed with the lock the step is made under let go of: those
    /// a plane reads (`direct`). A step holds that lock only where other threads reach the session.
    #[cfg(all(feature = "group", feature = "threads"))]
    pub(crate) group_events_let_go: core::sync::atomic::AtomicUsize,
    /// The records of a group's step handed with the lock the step is made under let go of and
    /// taken again for the record's own hand: every kind but a Push (`direct`).
    #[cfg(all(feature = "group", feature = "threads"))]
    pub(crate) group_records_let_go: core::sync::atomic::AtomicUsize,
    /// The tries of a face's read slot a read made (`direct`): before its wait, and to turn the
    /// face, or once for both where the read holds the slot across its wait.
    pub(crate) read_slot_takes: core::sync::atomic::AtomicUsize,
    /// The turns of a face whose look made a turn of its replay (`direct`).
    pub(crate) replay_holds: core::sync::atomic::AtomicUsize,
    /// The first legs of plans written to a face, in the order written, each the face's place and
    /// the ticket the decision took of it (`direct`'s `CoopEngine::write_leg_on`), in words of
    /// their own, so the record takes no memory of the heap that a test of an answer counts.
    #[cfg(wz_plans)]
    pub(crate) legs_written: [core::sync::atomic::AtomicU64; 32],
    /// How many legs were written (`Self::legs_written`).
    #[cfg(wz_plans)]
    pub(crate) legs_counted: core::sync::atomic::AtomicUsize,
    /// The writers of a plan that waited for a face's send place another sender held
    /// (`direct`'s `CoopEngine::write_leg`, waiting), counted as each began its wait.
    #[cfg(wz_plans)]
    pub(crate) plan_place_waits: core::sync::atomic::AtomicUsize,
    /// The legs of a plan found at their write on a link the face holds no more, or on no link,
    /// and so written to no link: the face's next link is told by its replay.
    #[cfg(wz_plans)]
    pub(crate) legs_off_link: core::sync::atomic::AtomicUsize,
    /// The place, counted from one, of the face whose link a test has refuse the operation's own
    /// message at a plan's write, the face keeping its link (`CoopEngine::write_leg_on`); zero for
    /// none.
    #[cfg(wz_plans)]
    pub(crate) refuse_own_at: core::sync::atomic::AtomicUsize,
    /// The records the read handed, by kind (`RecordKind`, at its place among the kinds), each
    /// through its kind's one entry (`direct`).
    pub(crate) record_hands: [core::sync::atomic::AtomicUsize; direct::RECORD_KINDS],
    /// The most takes of the session's lock one record's hand made, by kind as
    /// [`Self::record_hands`] counts them, what the read hands out after the record apart
    /// (`direct`).
    pub(crate) record_holds: [core::sync::atomic::AtomicUsize; direct::RECORD_KINDS],
    /// The records handed to the face's tables by the entry of their kind the one dispatch matched
    /// them to, by kind as [`Self::record_hands`] counts them (`direct`): a Declare's and an
    /// Interest's, the kinds whose planes the session core reads.
    pub(crate) record_entries: [core::sync::atomic::AtomicUsize; direct::RECORD_KINDS],
    /// Set by a test so that every read finds the one link holding input, whatever the link holds
    /// (`direct`): a stream that never lets the read wait, made without a peer that sends one.
    pub(crate) input_held: core::sync::atomic::AtomicBool,
    /// The peers' replies the read handed to the get each answers itself (`replies`).
    #[cfg(feature = "query")]
    pub(crate) pinned_replies: core::sync::atomic::AtomicUsize,
    /// The peers' queries the read handed to a queryable itself (`queries`), one for each
    /// queryable a query reached.
    #[cfg(feature = "queryable")]
    pub(crate) pinned_queries: core::sync::atomic::AtomicUsize,
    /// The turns of an answer that held their link's replies and let them go after the Final: from
    /// the first reply (`CoopEngine::answer`), or across the callbacks of a query the read hands
    /// out itself (`queries`).
    #[cfg(feature = "queryable")]
    pub(crate) held_answers: core::sync::atomic::AtomicUsize,
    /// The holds of key expression declarations the session handed out (declared or retained)
    /// less those given back, counted whether the session is open or closed: a hold given back to
    /// a closed session is still one given back, and one never given back stays counted.
    pub(crate) holds: core::sync::atomic::AtomicIsize,
    /// The publishes that began to wait for their links' room with nothing held
    /// (`CoopEngine::until_room`): what waits now is these less [`Self::slot_waits_ended`].
    #[cfg(feature = "listen")]
    pub(crate) slot_waits_begun: core::sync::atomic::AtomicUsize,
    /// The publishes that stopped waiting for an outbound slot, counted once each has sent or
    /// given up.
    #[cfg(feature = "listen")]
    pub(crate) slot_waits_ended: core::sync::atomic::AtomicUsize,
    /// The waits for an outbound slot made, each counted once what it waits on is noted in
    /// [`Self::slot_wait_on`] and [`Self::slot_wait_bound_ms`].
    #[cfg(feature = "listen")]
    pub(crate) slot_waits_made: core::sync::atomic::AtomicUsize,
    /// How many links the last wait for an outbound slot waited on.
    #[cfg(feature = "listen")]
    pub(crate) slot_wait_on: core::sync::atomic::AtomicUsize,
    /// The bound, in milliseconds, of the last wait for an outbound slot.
    #[cfg(feature = "listen")]
    pub(crate) slot_wait_bound_ms: core::sync::atomic::AtomicUsize,
    /// The waits of the read task's quiet passes it began (every face it turns that does not rest
    /// found quiet by its last look), each counted once its bound is noted in
    /// [`Self::quiet_wait_bound_ms`] (`direct`): the read task waits in one now while these
    /// are more than [`Self::quiet_waits_ended`].
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    pub(crate) quiet_waits_begun: core::sync::atomic::AtomicUsize,
    /// The waits of a quiet pass that came back, whatever ended them.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    pub(crate) quiet_waits_ended: core::sync::atomic::AtomicUsize,
    /// The bound, in milliseconds, of the last wait a quiet pass began.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    pub(crate) quiet_wait_bound_ms: core::sync::atomic::AtomicUsize,
    /// The waits a quiet pass began bounded at nothing: a look the whole read makes again, which
    /// a read task between two batches makes only where it spins (`direct`'s `kept_wait_ms`).
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    pub(crate) quiet_zero_waits: core::sync::atomic::AtomicUsize,
    /// The rows whose faces a read steps now, a bit for each of the first 64, where reads lead
    /// and follow each other (`direct`'s `step_lent`).
    #[cfg(wz_leaders)]
    pub(crate) rows_stepping: core::sync::atomic::AtomicU64,
    /// The steps of a face begun while another thread stepped it.
    #[cfg(wz_leaders)]
    pub(crate) rows_stepped_twice: core::sync::atomic::AtomicUsize,
    /// The faces stepped now, on every thread.
    #[cfg(wz_leaders)]
    pub(crate) steps_inside: core::sync::atomic::AtomicUsize,
    /// The most faces [`Self::steps_inside`] ever counted at once.
    #[cfg(wz_leaders)]
    pub(crate) steps_most: core::sync::atomic::AtomicUsize,
    /// The readers inside a pass of the session's rows now (`direct`'s `pump`), which the reader's
    /// seat holds to one.
    #[cfg(feature = "threads")]
    pub(crate) readers_inside: core::sync::atomic::AtomicUsize,
    /// The most readers [`Self::readers_inside`] ever counted at once.
    #[cfg(feature = "threads")]
    pub(crate) readers_most: core::sync::atomic::AtomicUsize,
    /// The reads that found the reader's seat taken for their whole bound and read nothing
    /// (`direct`): where reads lead and follow each other, a follower whose bound ended first.
    #[cfg(feature = "threads")]
    pub(crate) seat_refusals: core::sync::atomic::AtomicUsize,
    /// The waits of a quiet pass that found an entry ready.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    pub(crate) quiet_ends_ready: core::sync::atomic::AtomicUsize,
    /// The waits of a quiet pass that ended at their bound, finding nothing ready.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    pub(crate) quiet_ends_at_deadline: core::sync::atomic::AtomicUsize,
    /// The reads of the read task that ended where a wait on the kept set spent the session's
    /// wait bound with nothing found and nothing due by then (`direct`,
    /// `CoopEngine::pass_on_kept`).
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    pub(crate) bound_ends: core::sync::atomic::AtomicUsize,
    /// The session's clock, in microseconds, at the last service of its bookkeeping by its own
    /// entry (`direct`, `CoopEngine::serve_session`).
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    pub(crate) served_at_us: core::sync::atomic::AtomicU64,
    /// The faces a read stepped with no look (`direct`, `CoopEngine::row_turn`).
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    pub(crate) quiet_steps: core::sync::atomic::AtomicUsize,
    /// The passes of the read task the kept set served with no walk of the rows (`direct`,
    /// `CoopEngine::kept_turn`).
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    pub(crate) kept_turns: core::sync::atomic::AtomicUsize,
    /// The rows a pass of the pump walked to turn (`direct`, `CoopEngine::face_pass`).
    #[cfg(any(not(wz_leaders), feature = "listen", feature = "group"))]
    pub(crate) face_passes: core::sync::atomic::AtomicUsize,
    /// The waits the read task made on its kept set, with nothing gathered under the session's
    /// lock (`direct`, `CoopEngine::pass_on_kept`).
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    pub(crate) kept_waits: core::sync::atomic::AtomicUsize,
    /// The waits a pass of the pump gathered under the session's lock (`direct`,
    /// `CoopEngine::pump_wait`).
    pub(crate) pass_gathers: core::sync::atomic::AtomicUsize,
    /// The readings of the faces' dues a pass of the pump made for its wait (`direct`,
    /// `CoopEngine::pass_wait_due`).
    pub(crate) pass_wait_dues: core::sync::atomic::AtomicUsize,
    /// The KeepAlives the faces' links sent, each when its timer found a tick the line was silent
    /// in (`direct`).
    pub(crate) keep_alives: core::sync::atomic::AtomicUsize,
    /// What a test runs once, on the read's thread, after a look that brought the one link up and
    /// before the replay's first lap: where an operation of another thread falls once the look
    /// lets go of the session's lock (`direct`).
    #[cfg(feature = "std")]
    pub(crate) after_bring_up: AfterBringUp,
    /// The handshakes a placement owed its made link, its try having found the face's send place
    /// held by a send (`direct`).
    #[cfg(feature = "threads")]
    pub(crate) handshakes_owed: core::sync::atomic::AtomicUsize,
    /// Of the handshakes owed, those a look begun under the place it took first (`direct`).
    #[cfg(feature = "threads")]
    pub(crate) owed_handshakes_begun: core::sync::atomic::AtomicUsize,
    /// What a test runs once, on the read's thread, before it takes a face's send place for a
    /// placing (a look's that its last look owed, or a taken link's), a take that waits for a send
    /// holding the place: where a test that holds the place learns, with no clock, that the read
    /// reached that wait (`direct`).
    #[cfg(all(feature = "std", feature = "threads"))]
    pub(crate) before_placing_wait: AfterBringUp,
    /// Why a face's link session ended, as each read saw it: a verdict of its lease that was not
    /// `WithinLease`, an outcome of its loop other than a side effect, a pump whose bookkeeping
    /// ended it. What a test that loses a link names in its failure, the first few kept.
    #[cfg(all(
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) link_ends: std::sync::Mutex<LinkEnds>,
}

/// A publish waiting for an outbound slot, counted from its first try that found none until it
/// returns ([`Takes::slot_waits_begun`], [`Takes::slot_waits_ended`]).
#[cfg(all(test, feature = "listen"))]
struct SlotWaiting<'a>(&'a Takes);

#[cfg(all(test, feature = "listen"))]
impl<'a> SlotWaiting<'a> {
    fn begin(takes: &'a Takes) -> Self {
        takes.slot_waits_begun.fetch_add(1, Ordering::Relaxed);
        Self(takes)
    }
}

#[cfg(all(test, feature = "listen"))]
impl Drop for SlotWaiting<'_> {
    fn drop(&mut self) {
        self.0.slot_waits_ended.fetch_add(1, Ordering::Relaxed);
    }
}

/// How many reasons a link session ended for a test keeps (`Takes::link_ends`).
#[cfg(all(
    test,
    feature = "std",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
const LINK_ENDS_KEPT: usize = 16;

/// The bytes of one reason a test keeps (`Takes::link_ends`): a longer one is cut there.
#[cfg(all(
    test,
    feature = "std",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
const LINK_END_BYTES: usize = 160;

/// The reasons a face's link session ended, kept in rows the engine holds from its build: noting
/// one writes its text into the next row, so a face lost takes no memory of the heap in a test
/// that counts what its reads allocate (`tests::redial_heap`).
#[cfg(all(
    test,
    feature = "std",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
pub(crate) struct LinkEnds {
    rows: [[u8; LINK_END_BYTES]; LINK_ENDS_KEPT],
    lens: [usize; LINK_ENDS_KEPT],
    kept: usize,
}

#[cfg(all(
    test,
    feature = "std",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
impl Default for LinkEnds {
    fn default() -> Self {
        Self {
            rows: [[0; LINK_END_BYTES]; LINK_ENDS_KEPT],
            lens: [0; LINK_ENDS_KEPT],
            kept: 0,
        }
    }
}

#[cfg(all(
    test,
    feature = "std",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
impl LinkEnds {
    /// Write `why` into the next row, cut at its bytes; nothing once every row is kept.
    fn note(&mut self, why: core::fmt::Arguments<'_>) {
        let Some(row) = self.rows.get_mut(self.kept) else {
            return;
        };
        let mut cut = CutRow { row, len: 0 };
        let _ = core::fmt::write(&mut cut, why);
        self.lens[self.kept] = cut.len;
        self.kept += 1;
    }

    /// The reasons kept, in the order they came.
    fn texts(&self) -> std::vec::Vec<std::string::String> {
        self.rows
            .iter()
            .zip(self.lens)
            .take(self.kept)
            .map(|(row, len)| std::string::String::from_utf8_lossy(&row[..len]).into_owned())
            .collect()
    }
}

/// A row being written, which takes what fits and drops the rest.
#[cfg(all(
    test,
    feature = "std",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
struct CutRow<'a> {
    row: &'a mut [u8; LINK_END_BYTES],
    len: usize,
}

#[cfg(all(
    test,
    feature = "std",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
impl core::fmt::Write for CutRow<'_> {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let take = text.len().min(LINK_END_BYTES - self.len);
        self.row[self.len..self.len + take].copy_from_slice(&text.as_bytes()[..take]);
        self.len += take;
        Ok(())
    }
}

#[cfg(all(
    test,
    feature = "std",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
mod link_ends_tests {
    use super::{LinkEnds, LINK_ENDS_KEPT, LINK_END_BYTES};

    /// A reason noted is written into its row with no memory of the heap, cut at the row's bytes,
    /// and the reasons past the rows kept are dropped. Turned red by a note that formats into a
    /// string of its own or keeps its reasons in a list that grows (`LinkEnds::note`).
    #[test]
    fn a_reason_is_kept_in_its_row_with_nothing_allocated() {
        let mut ends = LinkEnds::default();
        let long = "x".repeat(LINK_END_BYTES + 8);
        let allocations = crate::tests::redial_heap::counted(|| {
            ends.note(format_args!("Lease({})", 7));
            ends.note(format_args!("{long}"));
        });
        assert_eq!(allocations, 0, "a note takes no memory of the heap");
        for _ in 2..LINK_ENDS_KEPT + 2 {
            ends.note(format_args!("later"));
        }
        let texts = ends.texts();
        assert_eq!(texts.len(), LINK_ENDS_KEPT, "the rows kept, and no more");
        assert_eq!(texts[0], "Lease(7)");
        assert_eq!(
            texts[1].len(),
            LINK_END_BYTES,
            "a long reason is cut at its row"
        );
    }
}

/// A test's operation run between a link brought up and its first lap (`Takes::brought_up`).
#[cfg(all(test, feature = "std"))]
pub(crate) type AfterBringUp = std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>;

#[cfg(test)]
impl Takes {
    /// Note why a face's link session ended (`link_ends`), the first [`LINK_ENDS_KEPT`] kept.
    #[cfg(all(
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn note_link_end(&self, why: core::fmt::Arguments<'_>) {
        self.link_ends
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .note(why);
    }

    /// What [`Self::note_link_end`] kept, in the order it came: read by the listener tests that
    /// run on threads of their own (`tests::listen_host`), so built where they are.
    #[cfg(all(
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn link_ends(&self) -> std::vec::Vec<std::string::String> {
        self.link_ends
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .texts()
    }

    /// Run, once, what a test set to run after a look that brought the one link up
    /// (`after_bring_up`); the hook is taken out before it runs, so nothing is held while it does.
    #[cfg(feature = "std")]
    fn brought_up(&self) {
        let hook = self
            .after_bring_up
            .lock()
            .ok()
            .and_then(|mut hook| hook.take());
        if let Some(hook) = hook {
            hook();
        }
    }

    /// Run, once, what a test set to run before a look takes a face's send place for an owed
    /// placing (`before_placing_wait`), taken out before it runs, as [`Self::brought_up`] does.
    #[cfg(all(feature = "std", feature = "threads"))]
    fn before_placing_wait(&self) {
        let hook = self
            .before_placing_wait
            .lock()
            .ok()
            .and_then(|mut hook| hook.take());
        if let Some(hook) = hook {
            hook();
        }
    }

    /// Note the wait for an outbound slot a publish is about to make, on `links` links for at
    /// most `ms` milliseconds.
    #[cfg(feature = "listen")]
    fn slot_wait(&self, links: usize, ms: u32) {
        self.slot_wait_on.store(links, Ordering::Relaxed);
        self.slot_wait_bound_ms
            .store(usize::try_from(ms).unwrap_or(usize::MAX), Ordering::Relaxed);
        // Released after the two notes, so a reader that acquires the count reads them.
        self.slot_waits_made.fetch_add(1, Ordering::Release);
    }

    /// Note the wait a quiet pass is about to make as `wait`: its bound noted and the wait counted
    /// as begun. Always `true`, so a read notes its end (`Self::quiet_waited`).
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn quiet_wait_of(&self, wait: &IdleWait) -> bool {
        let ms = match wait {
            IdleWait::Input { ms, .. } | IdleWait::Sleep(ms) => *ms,
            IdleWait::None => 0,
        };
        self.quiet_wait_bound(ms);
        true
    }

    /// Note the wait a quiet pass is about to make, for at most `ms` milliseconds.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn quiet_wait_bound(&self, ms: u32) {
        if ms == 0 {
            self.quiet_zero_waits.fetch_add(1, Ordering::Relaxed);
        }
        self.quiet_wait_bound_ms
            .store(usize::try_from(ms).unwrap_or(usize::MAX), Ordering::Relaxed);
        // Released after the note, so a reader that acquires the count reads it.
        self.quiet_waits_begun.fetch_add(1, Ordering::Release);
    }

    /// Note how a quiet pass's wait, begun by [`Self::quiet_wait_of`], came back: at an entry it
    /// found ready, or at its bound.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn quiet_waited(&self, wait: &IdleWait) {
        self.quiet_wait_ended(!wait.found().is_empty());
    }

    /// Note that a quiet pass's wait came back, at an entry it `found` ready or at its bound.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn quiet_wait_ended(&self, found: bool) {
        let ended = if found {
            &self.quiet_ends_ready
        } else {
            &self.quiet_ends_at_deadline
        };
        ended.fetch_add(1, Ordering::Relaxed);
        self.quiet_waits_ended.fetch_add(1, Ordering::Release);
    }

    /// Count the wait a read is about to make.
    fn wait(&self, wait: &IdleWait) {
        let counter = match wait {
            IdleWait::Input { .. } => &self.polls,
            IdleWait::None | IdleWait::Sleep(_) => return,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// The session state no other thread may touch while one does; see the module doc.
struct Confined<T>(T);

/// The session's lock where other threads take it: the monitor's (`os::monitor`), whose release,
/// with a take asleep waiting for it, hands the lock to that take. A thread that lets the session go
/// and takes it again at once (a loop of puts, each a hold of the session, or the read task between
/// its steps) so waits behind the take its hold kept waiting: under a lock whose release lets it go
/// to the first thread to take it, the releaser, still running, took it back every time, and a read
/// waited for as long as the loop ran, its peer's keep-alives unread until its lease ran out.
#[cfg(feature = "threads")]
type SessionMutex<T> = os::monitor::Mutex<T>;
/// The session's lock where every call runs on one thread: the form's flag.
#[cfg(not(feature = "threads"))]
type SessionMutex<T> = StateLock<T>;

/// A hold of a [`SessionMutex`].
#[cfg(feature = "threads")]
type SessionGuard<'a, T> = os::monitor::MutexGuard<'a, T>;
/// A hold of a [`SessionMutex`].
#[cfg(not(feature = "threads"))]
type SessionGuard<'a, T> = crate::form::StateGuard<'a, T>;

/// The session's state behind its one lock. Every hold of it goes through here, and tells the
/// session's key arena, or its key budget, that the lock is held for as long as it is
/// ([`KeySpace::guard_by_owner_lock`](wz_session_core::key_arena::KeySpace::guard_by_owner_lock)):
/// the counts of the session's keys are touched only under this lock, so a key let go of after the
/// lock (a row taken out of a table and dropped outside it) fails a debug build at once instead of
/// racing a reader that holds the lock.
/// The state lies beside the lock and not in its cell, at a place its type alone fixes
/// ([`Self::state_at`]): the open writes it there, part by part, before the lock is made, and an
/// open refused meanwhile lets go of the parts it wrote with no lock to end.
/// Beside the lock, the verdict of each of the session's write filters, and where a dropped put is
/// handed to the next holder each filter's plain way, which every hold that moved what they are
/// read off writes as it lets go (`Core::publish_verdicts`) and a put that finds the session held
/// reads with nothing of it held (`CoopEngine::dropped_filter`). Where a read task reads the
/// faces on the kept set of its waits, the session's own due (`direct::SessionDue`): one word as a
/// face row's due is, which every hold writes as it lets go and the read task reads with nothing
/// of the session held.
struct CoreLock<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    /// Reached through a hold of `lock` ([`CoreGuard`]), or through the only reference there is
    /// ([`Self::dropping`]).
    state: StateCell<Confined<Core<L, C, Abi>>>,
    lock: SessionMutex<()>,
    /// The condition paired with the session's lock: a reader that must read waits on it for the
    /// reader's seat (`seat::SeatMonitor`), and the hold that frees the seat, or ends what the
    /// reader waits for, tells it before the lock is let go.
    #[cfg(feature = "threads")]
    changed: os::monitor::Condvar,
    verdicts: FilterVerdicts,
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    ways: FilterWays,
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    due: direct::SessionDue<L, C, Abi>,
}

/// A value reached through a hold of the lock beside it ([`CoreLock`]).
struct StateCell<T>(core::cell::UnsafeCell<T>);

// SAFETY: a `&StateCell` shared between threads reaches the value at two places alone, both in this
// module: `CoreGuard`'s `Deref`/`DerefMut`, and `CoreLock::dropping`. (1) A `CoreGuard` is made
// only by `CoreGuard::taken`, from a guard of the lock beside this cell that `CoreLock::hold`,
// `CoreLock::try_lock` or a wait on the lock's condition (`CoreGuard::wait`) hands it, which it
// keeps until its own drop or wait: so a reference the guard hands out lives no longer than a hold
// of that lock, the lock lets one thread hold it at a time, and its release happens before the
// next take (the lock's own ordering), so every access to the value by one hold happens before
// every access by the next. (2) `dropping` takes `&mut CoreLock`, so no guard and no other
// reference is live. No other code names the field. So sharing the cell is handing the value from
// one thread to the next, which needs `T: Send` and nothing else, as a lock around the value does
// (`Mutex<T>: Sync` where `T: Send`).
unsafe impl<T: Send> Sync for StateCell<T> {}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> CoreLock<L, C, Abi> {
    /// The place of the state of the lock at `at`, where the open writes a whole `Core` part by
    /// part before the lock is made ([`Self::init_lock_at`]). Nothing is read or written here.
    ///
    /// # Safety
    /// `at` is the place of a `Self`, aligned for it; none of it need be written.
    unsafe fn state_at(at: NonNull<Self>) -> NonNull<Core<L, C, Abi>> {
        // SAFETY: the caller's: the field's place lies inside `at`, so it is not null, and no
        // reference to the unwritten state is made.
        unsafe {
            let cell = core::cell::UnsafeCell::raw_get(core::ptr::addr_of!((*at.as_ptr()).state.0));
            NonNull::new_unchecked(addr_of_mut!((*cell).0))
        }
    }

    /// The lock made in `at` beside the state the open wrote there ([`Self::state_at`]), nobody
    /// holding it; the state's key arena is then guarded by the lock ([`Self::guard_keys`]).
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, a whole `Core` is written at
    /// [`Self::state_at`] and nothing else of `at` is; the lock is not moved from `at` until it is
    /// dropped there.
    unsafe fn init_lock_at(
        at: NonNull<Self>,
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        due: direct::SessionDue<L, C, Abi>,
    ) {
        // SAFETY: the caller's contract, for each field but the state, each written once; the lock
        // holds no value (`()`), so the place it hands back needs no write.
        unsafe {
            #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
            addr_of_mut!((*at.as_ptr()).due).write(due);
            addr_of_mut!((*at.as_ptr()).verdicts).write(FilterVerdicts::new());
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            addr_of_mut!((*at.as_ptr()).ways).write(FilterWays::new());
            #[cfg(feature = "threads")]
            os::monitor::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).changed)));
            <SessionMutex<()>>::init_lock_at(NonNull::new_unchecked(addr_of_mut!(
                (*at.as_ptr()).lock
            )));
        }
    }

    /// The key arena of `core`, the state written in the lock that lies at `at`, guarded by that
    /// lock from now on: named by the address each hold marks its thread with (`Self::lock`).
    fn guard_keys(at: NonNull<Self>, core: &Core<L, C, Abi>) {
        core.session
            .keys
            .guard_by_owner_lock(at.as_ptr().cast_const().cast(), session_held_here);
    }

    /// The session's lock, its hold made in line: for the paths a message takes (a program's call
    /// through [`CoopEngine::live`], a read's steps and its deliveries). Where threads take the
    /// lock its take is a call of the lock's one body; on one thread it is the flag's, in line.
    fn lock(&self) -> CoreGuard<'_, L, C, Abi> {
        self.hold(|lock| lock.lock())
    }

    /// [`Self::lock`] as one call at the site, for a site off the paths a message takes (an open,
    /// a close, an undeclaration's wait).
    ///
    /// Out of line where threads take the lock: inlined, each site held the hold's mark, rank and
    /// guard as well as the take. On one thread the flag's take is smaller than a call.
    #[cfg_attr(feature = "threads", inline(never))]
    fn lock_called(&self) -> CoreGuard<'_, L, C, Abi> {
        self.hold(|lock| lock.lock())
    }

    /// The hold of the lock `take` takes, the thread marked as taking it before the take, so a
    /// take on the thread that holds the lock already fails a debug build instead of waiting on
    /// itself.
    #[inline(always)]
    fn hold<'a>(
        &'a self,
        take: impl FnOnce(&'a SessionMutex<()>) -> SessionGuard<'a, ()>,
    ) -> CoreGuard<'a, L, C, Abi> {
        let held = wz_platform::sync::SessionHeld::enter(core::ptr::from_ref(self).cast());
        let rank = crate::form::rank_waited(HoldRank::Session).naming(self);
        CoreGuard::taken(take(&self.lock), self, held, rank)
    }

    fn try_lock(&self) -> Option<CoreGuard<'_, L, C, Abi>> {
        // A word handed to a take that waits is refused as a held one: the try never passes it.
        let guard = self.lock.try_lock()?;
        let held = wz_platform::sync::SessionHeld::enter(core::ptr::from_ref(self).cast());
        Some(CoreGuard::taken(
            guard,
            self,
            held,
            crate::form::rank_tried(HoldRank::Session).naming(self),
        ))
    }

    /// What a hold writes of the filters as it lets go, beside the lock.
    fn published(&self) -> Published<'_> {
        Published {
            verdicts: &self.verdicts,
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            ways: &self.ways,
        }
    }

    /// The state with no lock, the engine being let go of: the key arena is its owner's alone for
    /// the rest of the engine's drop, which drops every row that keeps a key on whichever thread
    /// let go of the engine last. The only reference to the lock keeps every other thread out as
    /// a hold of it does, so the state handed back names the lock held, as a take of it names it,
    /// to the lockset check of the values taken through it.
    fn dropping(&mut self) -> Dropping<'_, L, C, Abi> {
        let rank = crate::form::rank_tried(HoldRank::Session).naming(&*self);
        // Exclusive with no lock: `&mut self` excludes every guard, each of which borrows the lock.
        let core = &mut self.state.0.get_mut().0;
        core.session.keys.owner_alone();
        Dropping { core, _rank: rank }
    }
}

/// The session's state reached through the only reference to its lock ([`CoreLock::dropping`]),
/// the lock marked held on the calling thread for as long as it is kept.
struct Dropping<'a, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    core: &'a mut Core<L, C, Abi>,
    _rank: RankHeld,
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Deref
    for Dropping<'_, L, C, Abi>
{
    type Target = Core<L, C, Abi>;

    fn deref(&self) -> &Core<L, C, Abi> {
        self.core
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> DerefMut
    for Dropping<'_, L, C, Abi>
{
    fn deref_mut(&mut self) -> &mut Core<L, C, Abi> {
        self.core
    }
}

/// Whether the calling thread holds the session lock that lies at `lock`, as the key arena's check
/// asks it ([`KeySpace::guard_by_owner_lock`](wz_session_core::key_arena::KeySpace::guard_by_owner_lock)):
/// by the marks each hold leaves on its thread, and
/// `true` where they cannot tell, which leaves the arena's own mark to answer.
fn session_held_here(lock: *const ()) -> bool {
    wz_platform::sync::SessionHeld::held_on_this_thread(lock).unwrap_or(true)
}

/// What a hold of [`CoreLock`] writes of the session's write filters as it lets go, beside the
/// lock: their verdicts, and where a dropped put is handed to the next holder, their plain ways.
#[derive(Clone, Copy)]
struct Published<'a> {
    verdicts: &'a FilterVerdicts,
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    ways: &'a FilterWays,
}

/// The session's lock as the reader's seat takes it: its mark is a field of the session's state,
/// and a wait for it is a wait on the condition paired with the lock.
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> seat::SeatMonitor
    for CoreLock<L, C, Abi>
{
    type Held<'a>
        = SeatHeld<'a, L, C, Abi>
    where
        Self: 'a;

    fn hold(&self) -> SeatHeld<'_, L, C, Abi> {
        SeatHeld(self.lock_called())
    }

    #[cfg(feature = "threads")]
    fn wait<'a>(&'a self, held: SeatHeld<'a, L, C, Abi>) -> SeatHeld<'a, L, C, Abi> {
        SeatHeld(held.0.wait(&self.changed))
    }

    #[cfg(feature = "threads")]
    fn tell(&self, _held: &SeatHeld<'_, L, C, Abi>) {
        self.changed.notify_all();
    }
}

/// A hold of [`CoreLock`] as the reader's seat takes it, which reaches the seat's mark.
struct SeatHeld<'a, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    CoreGuard<'a, L, C, Abi>,
);

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Deref
    for SeatHeld<'_, L, C, Abi>
{
    type Target = seat::SeatMark;

    fn deref(&self) -> &seat::SeatMark {
        &self.0 .0.engine.seat
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> DerefMut
    for SeatHeld<'_, L, C, Abi>
{
    fn deref_mut(&mut self) -> &mut seat::SeatMark {
        &mut self.0 .0.engine.seat
    }
}

/// A hold of [`CoreLock`]: the key arena is marked held from its taking to its drop.
struct CoreGuard<'a, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    /// The hold of the lock, let go of in this guard's own drop, so the release of the lock is in
    /// that one body.
    guard: core::mem::ManuallyDrop<SessionGuard<'a, ()>>,
    /// The lock held: the state the hold reaches, and the session's due it writes as it lets go.
    lock: &'a CoreLock<L, C, Abi>,
    // The thread's mark of the hold, which a debug build reads: a second take of this lock on
    // this thread, or a C ABI's place given back under it, fails there instead of waiting.
    _held: wz_platform::sync::SessionHeld,
    // The last of the session's locks (`HoldRank::Session`): a read waits for it inside its face's
    // slot and its lend of the face's place, so under it a face's slot and place are only tried,
    // never waited on, and the mark fails a debug build on such a wait.
    _rank: RankHeld,
}

impl<'a, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    CoreGuard<'a, L, C, Abi>
{
    /// What a hold does before the lock is let go of, by its drop or by a wait: the filters'
    /// verdicts published, the session's due written, and the key arena marked let go.
    #[inline(always)]
    fn letting_go(&mut self) {
        // Before the lock is let go of, so a put that finds the session held by a later holder
        // reads at least what this hold left.
        let lock = self.lock;
        self.0.publish_verdicts(lock.published());
        // Written by every hold, whatever it changed: a word only some holds wrote would be stale
        // after the others, and a stale word skips a due. Written before the lock is let go of, so
        // a read of the word after a hold reads at least what that hold left.
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        lock.due.leave(&self.0);
        self.0.session.keys.owner_lock_released();
    }

    /// Let the lock go, wait on `changed` until told, and hold the lock again: the hold made
    /// again as a take makes it, its thread's marks kept across the wait.
    #[cfg(feature = "threads")]
    fn wait(self, changed: &os::monitor::Condvar) -> Self {
        let mut this = core::mem::ManuallyDrop::new(self);
        this.letting_go();
        let lock = this.lock;
        // SAFETY: `this` is never dropped, so each field is read out of it once and owned here
        // alone; the guard goes to the wait, which hands it back holding the lock again.
        let (guard, held, rank) = unsafe {
            (
                core::mem::ManuallyDrop::into_inner(core::ptr::read(&this.guard)),
                core::ptr::read(&this._held),
                core::ptr::read(&this._rank),
            )
        };
        Self::taken(changed.wait(guard), lock, held, rank)
    }

    /// The proof that this hold holds the lock that guards the session's key arena, for as long as
    /// the hold is borrowed: what a key an object of the C ABI holds apart is shared and let go of
    /// through, and nothing else makes one.
    #[cfg(not(wz_on_use))]
    fn keys_locked(&self) -> KeysLocked<'_> {
        // SAFETY: this guard holds the session's lock from its taking to its drop, the lock that
        // guards the arena (`CoreLock::guard_keys`), and the proof borrows the guard.
        unsafe { KeysLocked::vouched(&self.0.session.keys) }
    }

    fn taken(
        guard: SessionGuard<'a, ()>,
        lock: &'a CoreLock<L, C, Abi>,
        held: wz_platform::sync::SessionHeld,
        rank: RankHeld,
    ) -> Self {
        let this = Self {
            guard: core::mem::ManuallyDrop::new(guard),
            lock,
            _held: held,
            _rank: rank,
        };
        this.0.session.keys.owner_lock_taken();
        this
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Deref
    for CoreGuard<'_, L, C, Abi>
{
    type Target = Confined<Core<L, C, Abi>>;

    fn deref(&self) -> &Confined<Core<L, C, Abi>> {
        // SAFETY: the state was written whole before the lock was made (`CoreLock::init_lock_at`).
        // This guard keeps a hold of the lock beside the state from its making to its drop, and the
        // reference borrows the guard: while it lives no other hold exists, so no other guard hands
        // out a reference to the state, and `CoreLock::dropping`, the one other way to it, needs a
        // `&mut CoreLock` that this guard's `&CoreLock` excludes (`StateCell`'s `Sync`).
        unsafe { &*self.lock.state.0.get() }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> DerefMut
    for CoreGuard<'_, L, C, Abi>
{
    fn deref_mut(&mut self) -> &mut Confined<Core<L, C, Abi>> {
        // SAFETY: exclusive: the hold this guard keeps is the only one (as `Deref`'s), so every
        // reference to the state now borrows this guard; the guard is borrowed mutably here, so
        // none of those is live while this one is, and this one ends before the guard drops and
        // lets the lock go.
        unsafe { &mut *self.lock.state.0.get() }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Drop
    for CoreGuard<'_, L, C, Abi>
{
    // Out of line: every hold of the session is let go through it, and each writes the filters'
    // verdicts when what they are read off moved.
    #[inline(never)]
    fn drop(&mut self) {
        // Before the lock is let go of, just below.
        self.letting_go();
        // SAFETY: the guard is let go of once, here, and nothing reads it after.
        unsafe { core::mem::ManuallyDrop::drop(&mut self.guard) };
    }
}

/// The waits of the session's stack (`W`, [`SessionLinks::waits`]), and what each face that is
/// up names for a wait for its room, kept outside [`Core`] so that a publish that finds the
/// session held asks them with nothing of it held, and a read waits with them with nothing of it
/// held. A face's handle is a value, held from the face's coming up until its link is lost or the
/// face goes; one asked after its link went is a hint, as every answer is. A face's handle lies at
/// the face's place, the one its tables and its link keep, so a publish dropped on a face names it
/// by that place ([`DroppedOn`]) and nothing looks a face up by its id.
pub(crate) struct LinkRooms<W> {
    waits: W,
    rooms: Mutex<RoomTable>,
}

/// What the faces that are up name for a wait for their room, each at its face's place, and the
/// mark of the last face that took a place: a set of places read at one mark names no face that
/// took its place after it.
struct RoomTable {
    places: RoomPlaces,
    mark: u64,
}

impl RoomTable {
    /// The table over `places`, every place free: each one written now where the open laid the
    /// places out, none until its face's first hold where each is made on use.
    #[cfg(not(wz_on_use))]
    fn over(mut places: RoomPlaces) -> Self {
        while places.push(None).is_ok() {}
        Self { places, mark: 0 }
    }

    /// See the form whose places the open laid out.
    #[cfg(wz_on_use)]
    fn over(places: RoomPlaces) -> Self {
        Self { places, mark: 0 }
    }

    /// The place `at`, for a face that holds a wait there: made at the place's first such face
    /// where the places are made on use, and kept for every face of the place after. `None` past
    /// the table, or where the allocator has no room for the place: the face then names no wait,
    /// as a face whose link gives none, and the table answers for it as for one.
    fn taken(&mut self, at: usize) -> Option<&mut Option<RoomPlace>> {
        #[cfg(not(wz_on_use))]
        {
            self.places.get_mut(at)
        }
        #[cfg(wz_on_use)]
        {
            self.places.made_mut(at, || None)
        }
    }

    /// The place `at` as its face's going frees it: `None` past the table and, where the places
    /// are made on use, at a place no face made, which holds nothing to free.
    fn held(&mut self, at: usize) -> Option<&mut Option<RoomPlace>> {
        #[cfg(not(wz_on_use))]
        {
            self.places.get_mut(at)
        }
        #[cfg(wz_on_use)]
        {
            self.places.row_mut(at).flatten()
        }
    }

    /// The place `at` as it stands: `None` past the table, and a free place, or one no face made
    /// yet, as `Some(None)`.
    #[cfg(any(
        feature = "tx-held-wait",
        all(wz_one_lock, any(feature = "listen", feature = "group")),
        wz_behind_waiters
    ))]
    fn place(&mut self, at: usize) -> Option<Option<RoomPlace>> {
        #[cfg(not(wz_on_use))]
        {
            self.places.get(at).copied()
        }
        #[cfg(wz_on_use)]
        {
            self.places
                .row_mut(at)
                .map(|place| place.copied().flatten())
        }
    }

    /// Each place of `set` a face holds now. The walk is over the table's own places, as many as
    /// its storage holds, so it is one body whatever the build's bound of faces, where a walk of
    /// the bound's places was compiled to the bound.
    #[cfg(any(feature = "tx-held-wait", wz_behind_waiters))]
    fn held_of<'t>(
        &'t mut self,
        set: &'t DroppedOn,
    ) -> impl Iterator<Item = &'t mut RoomPlace> + 't {
        #[cfg(not(wz_on_use))]
        let places = self.places.iter_mut().map(Option::as_mut);
        #[cfg(wz_on_use)]
        let places = self
            .places
            .rows_mut()
            .map(|place| place.and_then(Option::as_mut));
        places
            .enumerate()
            .filter(move |(at, _)| set.contains(*at))
            .filter_map(|(_, place)| place)
    }

    /// Free every place, a place made on use kept for its next face.
    fn free_all(&mut self) {
        #[cfg(not(wz_on_use))]
        self.places.fill(None);
        #[cfg(wz_on_use)]
        for place in self.places.iter_mut() {
            *place = None;
        }
    }
}

/// The places of the table of rooms, one for each set of face tables, laid in the session's region
/// (`StatePlaces::rooms`) and of the lent policy whichever policy the registry's rows are of.
#[cfg(not(wz_on_use))]
pub(crate) type RoomPlaces = wz_session_core::bounded::BoundedVec<
    Option<RoomPlace>,
    { crate::arena::MAX_FACE_SETS },
    wz_session_core::bounded::Lent,
>;

/// The places of the table of rooms where the tables take their memory on use: a row for each set
/// of face tables the plan counts, taken at the open, and each face's place made at its first
/// hold of a wait (`LinkRooms::hold`) in an allocation of its own, kept for the session's life
/// and the next face of its place, as the place's set of tables is. A session holds as many
/// places as faces it ever held at once, not the build's bound of them.
#[cfg(wz_on_use)]
pub(crate) type RoomPlaces =
    wz_runtime_coop::once_rows::OnceRows<Option<RoomPlace>, { crate::arena::MAX_FACE_SETS }>;

/// The bytes of the rooms of a session over links of `L`, which the open places in the session's
/// arena (`ArenaPlan::holding_rooms`): how large they are is the stack's waits'. A session whose
/// tables take their memory on use places them in an allocation of their own, and lays out none.
#[cfg(not(wz_on_use))]
pub(crate) const fn link_rooms_bytes<L: CoopLinks>() -> usize {
    core::mem::size_of::<LinkRooms<L::Waits>>()
}

/// What the face at a place of the table of rooms names.
#[derive(Clone, Copy)]
pub(crate) struct RoomPlace {
    /// What a wait for the face's room waits on, which the held-conduit wait asks, and the handle
    /// a blocking send's look waits on for the face (`CoopEngine::look_for_room`).
    #[cfg(any(feature = "tx-held-wait", wz_behind_waiters))]
    on: WaitOn,
    /// The table's mark when the face took the place.
    #[cfg(any(
        all(wz_one_lock, any(feature = "listen", feature = "group")),
        wz_behind_waiters
    ))]
    since: u64,
    /// How many blocking sends wait for the face's room with nothing of the session held
    /// (`LinkRooms::waiting_on`).
    #[cfg(wz_behind_waiters)]
    waiting: u16,
}

/// What a droppable publish that found the session held is told of the faces it would be sent
/// to, the faces that took no bytes named by their places in the table of rooms: what the face's
/// send value reads into what the publish does ([`face_send::Room::behind`]).
pub(crate) type Room = face_send::Room<DroppedOn>;

/// A blocking send's wait for the room of the faces of a set with nothing held
/// (`LinkRooms::waiting_on`), each face of it unmarked as it ends.
#[cfg(wz_behind_waiters)]
pub(crate) struct WaitingOnSet<'r, W: LinkWaits> {
    rooms: &'r LinkRooms<W>,
    set: DroppedOn,
    /// The table's mark when the faces were marked: a place whose face came later is no mark's.
    mark: u64,
}

#[cfg(wz_behind_waiters)]
impl<W: LinkWaits> Drop for WaitingOnSet<'_, W> {
    fn drop(&mut self) {
        let mut rooms = lock(&self.rooms.rooms);
        for place in rooms.held_of(&self.set) {
            if place.since <= self.mark {
                place.waiting = place.waiting.saturating_sub(1);
            }
        }
    }
}

/// What a droppable send meets of the faces a blocking publish waits on for their room with
/// nothing of the session held (`LinkRooms::waiting_on`): each such face is answered as behind a
/// send that holds it (`LinkRooms::for_held`). Pico's profile drops the send on it at once and
/// tells the caller, as pico's put fails when the transmit lock a blocking put holds drops it;
/// zenoh's asks that face for room within the send's `wait_before_drop`, spent once whatever the
/// number of faces, and drops it there when none comes, as zenoh's queue drops a droppable message
/// it held behind a blocking one. The other faces are sent it as ever.
#[cfg(wz_behind_waiters)]
struct BehindWaiters {
    droppable: bool,
    left_us: u64,
    dropped: bool,
    told: bool,
}

#[cfg(wz_behind_waiters)]
impl BehindWaiters {
    /// What a send that may be dropped when `droppable`, out of `wait_us` in all, meets.
    const fn new(droppable: bool, wait_us: u64) -> Self {
        Self {
            droppable,
            left_us: wait_us,
            dropped: false,
            told: false,
        }
    }

    /// Whether the send is dropped on the face at place `at`, as `held_drop` answers it there.
    fn drops<W: LinkWaits>(
        &mut self,
        rooms: &LinkRooms<W>,
        held_drop: HeldDrop,
        at: usize,
    ) -> bool {
        if !self.droppable || !rooms.waited(at) {
            return false;
        }
        let holder = Holder::Sending(mark_of_place(at));
        let dropped = match rooms.for_held(held_drop, holder, self.left_us, Some(at)) {
            Room::Held(_) => {
                self.told = true;
                true
            }
            Room::Congested(_) => {
                self.left_us = 0;
                true
            }
            Room::Free | Room::Stepping | Room::Unasked => false,
        };
        self.dropped |= dropped;
        dropped
    }

    /// Whether the send was dropped on a face, and then whether its caller is told.
    const fn dropped(&self) -> Option<bool> {
        if self.dropped {
            Some(self.told)
        } else {
            None
        }
    }
}

/// A send on a face, or a publish holding the session ([`Holder::Publish`]), marked for as long as
/// this lives ([`CoopEngine`]'s `sending_on`): what tells a droppable publish that finds the session
/// held which face a send holds, as pico's transmit lock is held by a send, or that a publish holds
/// it between its sends, or that something that is not a publish holds the session (a read step, a
/// timer, the drive), which lets go once its step is done: the transport's [`Holder`], written
/// as its mark ([`Holder::mark`]). Only the holder of the session sends,
/// so one mark is in force at a time; a send ends with the mark it found, so a publish is marked
/// as one between its sends.
///
/// The mark has one writer at a time: every mark is made and let go under the session's lock
/// (`CoreLock`), and the holder puts back what it found before it lets go of the lock. So the
/// mark is read and then stored, with no read-modify-write: what the load reads is this thread's
/// own last store or the previous holder's, which the lock's acquire orders before it, and no
/// other thread stores between the two. Its one reader, a droppable publish whose try of the lock
/// just failed (`CoopEngine::holder`), acts on the value alone and reads what it then needs (the
/// table of rooms, the session) under those values' own locks. A sequentially consistent order
/// would matter only if that reader's choice rested on the order of this mark against another
/// atomic, which it does not, and no ordering makes the store seen sooner: a reader that reads a
/// stale mark does what it did before. A release store and an acquire load are enough, and on a
/// host each is a plain move where the swap and the store were each a locked exchange.
struct SendingOn<'a> {
    mark: &'a AtomicU64,
    was: u64,
}

impl<'a> SendingOn<'a> {
    fn enter(mark: &'a AtomicU64, holder: Holder) -> Self {
        let was = mark.load(Ordering::Relaxed);
        mark.store(holder.mark(), Ordering::Release);
        Self { mark, was }
    }
}

impl Drop for SendingOn<'_> {
    fn drop(&mut self) {
        self.mark.store(self.was, Ordering::Release);
    }
}

impl<W: LinkWaits> LinkRooms<W> {
    /// The rooms of a session over a stack whose waits are `waits`, a place for each row of
    /// `places`, each free, made in `at` with their lock: none grows after.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The rooms are not moved from `at` until they are dropped there.
    pub(crate) unsafe fn init_at(at: NonNull<Self>, waits: W, places: RoomPlaces) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            core::ptr::addr_of_mut!((*at).waits).write(waits);
            os::mutex_in(
                NonNull::new_unchecked(core::ptr::addr_of_mut!((*at).rooms)),
                |rooms| rooms.write(RoomTable::over(places)),
            );
        }
    }

    /// The waits of the session's stack.
    pub(crate) fn waits(&self) -> &W {
        &self.waits
    }

    /// How many places of the table are made, each at its face's first hold of a wait where the
    /// tables take their memory on use, and how many rows the table counts.
    #[cfg(all(test, feature = "std", wz_on_use))]
    pub(crate) fn places_made(&self) -> (usize, usize) {
        let rooms = lock(&self.rooms);
        // Counted into locals, so no temporary of the tail borrows the guard past its drop.
        let made = rooms.places.iter().count();
        let rows = rooms.places.rows().len();
        (made, rows)
    }

    /// Hold `on`, what a wait for room on the face at place `at` waits on, in place of what the
    /// face named before (a group joined again keeps the mark it took the place at), or as the
    /// face that takes the place now.
    pub(crate) fn hold(&self, at: usize, on: WaitOn) {
        let mut guard = lock(&self.rooms);
        let rooms = &mut *guard;
        let mark = rooms.mark.wrapping_add(1);
        let Some(place) = rooms.taken(at) else {
            return;
        };
        #[cfg(not(any(feature = "tx-held-wait", wz_behind_waiters)))]
        let _ = on;
        if place.is_some() {
            #[cfg(any(feature = "tx-held-wait", wz_behind_waiters))]
            if let Some(held) = place.as_mut() {
                held.on = on;
            }
            return;
        }
        *place = Some(RoomPlace {
            #[cfg(any(feature = "tx-held-wait", wz_behind_waiters))]
            on,
            #[cfg(any(
                all(wz_one_lock, any(feature = "listen", feature = "group")),
                wz_behind_waiters
            ))]
            since: mark,
            #[cfg(wz_behind_waiters)]
            waiting: 0,
        });
        rooms.mark = mark;
    }

    /// Let go of what the face at place `at` named: its link is lost, or the face has gone. Its
    /// place is free.
    pub(crate) fn forget(&self, at: usize) {
        if let Some(place) = lock(&self.rooms).held(at) {
            *place = None;
        }
    }

    /// Let go of what every face named: the faces' links are ended.
    pub(crate) fn forget_all(&self) {
        lock(&self.rooms).free_all();
    }

    /// Mark each face of `set` as waited on for its room by a blocking send with nothing of the
    /// session or of any face held, until the marks are dropped:
    /// where the faces' sends are made from other threads with no session's lock between them, a
    /// droppable send on such a face would take each slot its link frees before the waiting send
    /// looks again. The marks are let go of on the faces that held their places when they were
    /// made: a face that took a place since was not marked.
    #[cfg(wz_behind_waiters)]
    pub(crate) fn waiting_on(&self, set: &DroppedOn) -> WaitingOnSet<'_, W> {
        let mut rooms = lock(&self.rooms);
        let mark = rooms.mark;
        for place in rooms.held_of(set) {
            place.waiting = place.waiting.saturating_add(1);
        }
        WaitingOnSet {
            rooms: self,
            set: *set,
            mark,
        }
    }

    /// What the first face of `set` that holds its place names to wait on, which a blocking send
    /// with nothing to wait on of its links looks at (`CoopEngine::look_for_room`).
    #[cfg(any(feature = "tx-held-wait", wz_behind_waiters))]
    pub(crate) fn wait_of_first(&self, set: &DroppedOn) -> Option<WaitOn> {
        lock(&self.rooms).held_of(set).next().map(|place| place.on)
    }

    /// Whether a blocking publish waits for the room of the face at place `at` with nothing of
    /// the session held (`Self::waiting_on`).
    #[cfg(wz_behind_waiters)]
    pub(crate) fn waited(&self, at: usize) -> bool {
        lock(&self.rooms)
            .place(at)
            .flatten()
            .is_some_and(|place| place.waiting > 0)
    }

    /// The set of place `at` alone, as the table stands now: every face when no face holds the
    /// place, since a publish dropped on a face no place names is dropped on all.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    pub(crate) fn dropped_on(&self, at: usize) -> DroppedOn {
        let mut rooms = lock(&self.rooms);
        let mut set = DroppedOn::none(rooms.mark);
        if matches!(rooms.place(at), Some(Some(_))) {
            set.insert(at);
        } else {
            set.insert(usize::MAX);
        }
        set
    }

    /// Whether a publish dropped on `set` passes over the face at place `at`: one of the set, or
    /// one that took its place after the set was read, as a transport that opened after a publish
    /// is not sent it ([`DroppedOn::owes`]). A place that names no wait for its room is sent it:
    /// when its face came is not known, and a droppable publish sent to a face that came after it
    /// costs that face one message it could have missed, where passing it over could lose one the
    /// face was owed.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    pub(crate) fn skips(&self, set: &DroppedOn, at: usize) -> bool {
        lock(&self.rooms)
            .place(at)
            .flatten()
            .is_some_and(|place| !set.owes(at, place.since))
    }

    /// What a droppable publish that found the session held is told, by the queue profile's
    /// `held_drop`: zenoh's asks the faces for room within `wait_us` (`Self::within`). Pico's
    /// asks nothing: on the face a send holds it is dropped at once ([`Room::Held`]), as pico's
    /// try-lock fails on a transmit lock another send holds; behind a publish between its sends it
    /// tries the session again ([`Room::Free`]); and behind a holder that is not a publish it waits
    /// for the session ([`Room::Stepping`]). Behind a read working out its wait both profiles try
    /// the session again, asking nothing.
    ///
    /// A leg that holds the send place of its one face, at place `leg`, answers for that face
    /// alone, as each of zenoh's transports drops on its own queue: zenoh's profile asks that
    /// face for room (`Self::within_face`), and pico's is dropped only behind a send on that
    /// face: a send on another face holds nothing of the leg's, and lets go of the session once
    /// that send is done, so the session is tried again, as behind a publish between its sends.
    ///
    /// A build without the held-conduit wait (`tx-held-wait`) answers every profile as pico's,
    /// and asks no face for room.
    pub(crate) fn for_held(
        &self,
        held_drop: HeldDrop,
        holder: Holder,
        wait_us: u64,
        leg: Option<usize>,
    ) -> Room {
        // Under either profile a read working out its wait waits on no face and lets go in a
        // moment, so no link is asked for room and nothing blocks on the session's lock.
        #[cfg(feature = "tx-held-wait")]
        if holder.asks_room(held_drop) {
            return match leg {
                Some(at) => self.within_face(at, wait_us),
                None => self.within(wait_us),
            };
        }
        #[cfg(not(feature = "tx-held-wait"))]
        let _ = (held_drop, wait_us);
        holder.room(leg)
    }

    /// What a droppable publish is told on the face at place `at`, whose send place another
    /// holder has while the publish holds nothing of the session: the place is held as a send on
    /// that face holds it, so the profile answers as behind such a send for a leg on that face
    /// alone ([`Self::for_held`]). Pico's is dropped on the face at once ([`Room::Held`]), as
    /// pico's try of that transport's transmit lock finds it taken; zenoh's asks that face alone
    /// for room within `wait_us`; and a build without the held-conduit wait (`tx-held-wait`)
    /// answers either profile as pico's, with no face asked. Asked where a face's send place is
    /// held apart from the session's lock: a build whose faces share that lock as their one place
    /// (`wz_one_send_place`) finds none held, and the one-lock form (`wz_one_lock`) sends under
    /// the session's lock.
    #[cfg(not(any(wz_one_send_place, wz_one_lock)))]
    pub(crate) fn for_held_place(&self, held_drop: HeldDrop, at: usize, wait_us: u64) -> Room {
        self.for_held(
            held_drop,
            Holder::Sending(mark_of_place(at)),
            wait_us,
            Some(at),
        )
    }

    /// The place `at` of the table, read under the lock, which goes before the caller waits on
    /// what it names: `None` past the table, and a free place as `Some(None)`.
    #[cfg(feature = "tx-held-wait")]
    fn room_at(&self, at: usize) -> Option<Option<RoomPlace>> {
        lock(&self.rooms).place(at)
    }

    /// The table's mark now.
    #[cfg(feature = "tx-held-wait")]
    fn mark(&self) -> u64 {
        lock(&self.rooms).mark
    }

    /// Ask each face that is up for room, within `wait_us` in all: the first face that takes none
    /// spends the wait, and the faces after it are asked without one, so the publish spends one
    /// deadline whatever the number of faces. Each face's handle is read under the lock and the
    /// lock let go before its wait: a wait blocks, and a face coming up must not wait behind it.
    /// A face that comes up or goes meanwhile may be asked or passed over, a hint as every answer
    /// is; nothing is copied out of the lock but one handle at a time, and the faces that took no
    /// bytes are named by their places, with nothing of the heap.
    #[cfg(feature = "tx-held-wait")]
    pub(crate) fn within(&self, wait_us: u64) -> Room {
        let mut left_us = wait_us;
        let mut congested = DroppedOn::none(self.mark());
        let mut asked = false;
        let mut any = false;
        let mut at = 0usize;
        while let Some(place) = self.room_at(at) {
            let here = at;
            at = at.wrapping_add(1);
            let Some(RoomPlace { on, .. }) = place else {
                continue;
            };
            asked = true;
            if !self.waits.wait_room(on, left_us) {
                congested.insert(here);
                any = true;
                left_us = 0;
            }
        }
        match (asked, any) {
            (false, _) => Room::Unasked,
            (true, false) => Room::Free,
            (true, true) => Room::Congested(congested),
        }
    }

    /// Ask the face at place `at` alone for room within `wait_us`, with nothing of the session
    /// held: what a droppable leg asks of the one face it is sent on, where each face's place is
    /// taken on its own, behind another send of that place or behind the session's holder
    /// ([`Self::for_held`]). The face's place alone is named when it took none, and `Unasked`
    /// answered when the place names no wait.
    #[cfg(feature = "tx-held-wait")]
    pub(crate) fn within_face(&self, at: usize, wait_us: u64) -> Room {
        let Some(Some(RoomPlace { on, .. })) = self.room_at(at) else {
            return Room::Unasked;
        };
        if self.waits.wait_room(on, wait_us) {
            return Room::Free;
        }
        let mut congested = DroppedOn::none(self.mark());
        congested.insert(at);
        Room::Congested(congested)
    }
}

/// The longest a message that may not be dropped waits for a link's room with nothing held:
/// its `wait_before_close`, and never past the session's lease, by the end of which a link whose
/// peer reads nothing is ended anyway.
const fn blocking_wait_us(wait_before_close_us: u64, lease_ms: u64) -> u64 {
    let lease_us = lease_ms.saturating_mul(1_000);
    if wait_before_close_us < lease_us {
        wait_before_close_us
    } else {
        lease_us
    }
}

/// The longest a blocking send waits with nothing held between two looks of its own at its links
/// (`CoopEngine::look_for_room`): a millisecond, a tick of the clocks the waits count in.
#[cfg(wz_behind_waiters)]
pub(crate) const ROOM_LOOK_MS: u64 = 1;

#[cfg(test)]
mod room_wait_tests {
    /// A blocking message waits for room its `wait_before_close`, and never past the session's
    /// lease. Turned red by a wait read off one of the two alone, or a lease read as
    /// microseconds.
    #[test]
    fn a_blocking_wait_ends_at_its_wait_or_the_lease_whichever_is_first() {
        use super::blocking_wait_us;
        assert_eq!(blocking_wait_us(5_000_000, 10_000), 5_000_000);
        assert_eq!(blocking_wait_us(5_000_000, 2_000), 2_000_000);
        assert_eq!(blocking_wait_us(0, 2_000), 0);
        assert_eq!(blocking_wait_us(u64::MAX, u64::MAX), u64::MAX);
    }
}

/// One publish as its leg to the links sends it (`CoopEngine::fan_out`): what each link is sent
/// and how it rides, read from the put's options or from its plain way (`CoopEngine::put_leg`).
struct Publication<'a> {
    keyexpr: &'a str,
    wire: &'a WireKey,
    payload: &'a [u8],
    kind: SampleKind,
    meta: &'a PushMetadata<'a>,
    send: wz_session_core::session_actions::SendAs,
    /// The Put's head the plain way of the publisher's write filter wrote at its declare, read with
    /// the filter's answer (`CoopEngine::decide_put`): a plain put is written from it on each link
    /// that names the key by the head's declaration, and no leg looks the filter's row up again
    /// for it. `None` for a publish no publisher made, or a way that keeps no head.
    head: Option<lent_push::PutHead>,
    /// The buffer the payload lies in ([`PutOn::shm`]).
    shm: InShm<'a>,
    /// The faces and groups the publish is sent to (`filter_scope`): those of its set of links,
    /// and under `write-filter-scope = link` those its write filter sends it to. Where each face's
    /// leg is sent apart, the take that decides a put marks those faces
    /// (`CoopEngine::put_on_faces`), and no publication carries it.
    #[cfg(not(wz_face_places))]
    reach: Reach<'a>,
}

/// What a put is sent by (`CoopEngine::put_on_links`).
#[derive(Clone, Copy)]
enum PutBy<'a> {
    /// The options its caller gave, which say before the session is taken whether the put may be
    /// dropped and on which priority it waits for room.
    Options(&'a PublishOptions<'a>),
    /// A plain Put, which brings nothing of its own: sent from the facts its caller gave
    /// (`given`), or, for `None`, from the way its write filter's row keeps, which is read under
    /// the session's lock. How it rides (`rides`) is its caller's statement of those facts, read
    /// before anything is taken: whether it may be dropped decides how its leg takes what it sends
    /// through, as a put by options is judged by its options.
    Plain {
        given: Option<PlainPutParams>,
        rides: wz_capi_port::BareWrite,
    },
}

impl PutBy<'_> {
    /// Whether the put may be dropped on a link with no room: zenoh's `is_droppable`
    /// (`face_send::droppable`), judged before anything is taken, by its options or by how its
    /// caller says a plain one rides. A message with no QoS of its own is sent with the default's,
    /// as the send reads it.
    fn droppable(&self) -> bool {
        match *self {
            Self::Options(opts) => face_send::droppable(
                opts.reliable_bool(),
                opts.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
            ),
            Self::Plain { rides, .. } => face_send::droppable(rides.reliable, rides.congestion),
        }
    }
}

/// How a put's key is named (`PutOn`): by its caller, or by its write filter's row.
#[derive(Clone, Copy)]
enum PutNamed<'a> {
    /// A publish no publisher made (`wz_capi_port::SessionApi::publish_on_wire_all`): its key, and how its
    /// sender names it, the declaration each link names it by where it can.
    Given { keyexpr: &'a str, wire: &'a WireKey },
    /// A write of the entity whose write filter this is: the filter's row keeps the entity's key
    /// and the declaration its wire names, read under the take that reads the row
    /// (`CoopEngine::key_of`).
    Row(FilterId),
}

/// A put's key as a take resolved it (`CoopEngine::key_of`): its text and its wire form, the
/// caller's or the one the filter's row names.
struct PutKey<'p> {
    keyexpr: &'p str,
    wire: PutWire<'p>,
    /// What the put's write filter counts on the key, under `write-filter-scope = link`
    /// (`filter_scope`): the faces and groups it is sent to are those whose peers declared it.
    /// `None` for a put no filter names, and under the other scopes.
    matching: Option<FilterMatch<'p>>,
    /// The links its publisher is limited to, as the filter's row keeps them
    /// (`wz_capi_port::SessionApi::limit_write_filter_links`), which a put that states no set of its own goes
    /// by (`link_sets::of_put`): every link for a put no filter names.
    links: RowLinks,
    /// The one node its publisher is addressed to, as the filter's row keeps it
    /// (`wz_capi_port::SessionApi::address_write_filter`), which a put that names no node of its own goes to
    /// alone (`Reach::of_row`): `None` for every node, and for a put no filter names.
    node: Option<SessionZid>,
}

/// A put's wire form: the caller's, or made of the declaration its filter's row holds.
enum PutWire<'p> {
    Given(&'p WireKey),
    Row(WireKey),
}

impl PutWire<'_> {
    /// The wire form, whichever owns it.
    fn get(&self) -> &WireKey {
        match self {
            Self::Given(wire) => wire,
            Self::Row(wire) => wire,
        }
    }
}

/// The buffer of shared memory a put's payload or a query's value lies in, which a link whose peer
/// reads its protocol is sent as its descriptor and any other link as its bytes (`transport-shm`):
/// `None` for one of bytes.
#[cfg(feature = "transport-shm")]
type InShm<'a> = Option<&'a wz_session_core::extshm::ShmSendHandle>;

/// What a payload lies in beside its bytes in a build without `transport-shm`: nothing, in no
/// byte.
#[cfg(not(feature = "transport-shm"))]
type InShm<'a> = core::marker::PhantomData<&'a ()>;

/// One put of the session as its sender hands it (`CoopEngine::put_on_links`).
#[derive(Clone, Copy)]
struct PutOn<'a> {
    /// How its key is named, and by which write filter, if any.
    named: PutNamed<'a>,
    payload: &'a [u8],
    by: PutBy<'a>,
    /// The buffer the payload lies in, which each link whose peer reads it is sent the descriptor
    /// of.
    shm: InShm<'a>,
}

impl<'a> PutOn<'a> {
    /// The write filter of the publisher whose put this is; `None` for a publish no publisher
    /// made, which no filter holds back.
    fn filter(&self) -> Option<FilterId> {
        match self.named {
            PutNamed::Given { .. } => None,
            PutNamed::Row(filter) => Some(filter),
        }
    }

    /// The links the put may be sent on: the set its options state, every link for a plain put,
    /// which states none.
    fn links(&self) -> RowLinks {
        match self.by {
            PutBy::Options(opts) => link_sets::of_set(link_sets::of_publish(opts)),
            PutBy::Plain { .. } => RowLinks::ANY,
        }
    }

    /// The faces and groups the put goes to, `links`, `matching` and `node`, its filter's row's
    /// node, as its caller read them: of a put addressed to one node, by its options or by its
    /// filter's row, that node's face alone.
    fn reach<'k>(
        &self,
        links: RowLinks,
        matching: Option<FilterMatch<'k>>,
        node: Option<SessionZid>,
    ) -> Reach<'k>
    where
        'a: 'k,
    {
        let reach = Reach::new(links, matching).of_row(node);
        match self.by {
            PutBy::Options(opts) => reach.of_publish(opts),
            PutBy::Plain { .. } => reach,
        }
    }
}

/// What the first leg of a put that held the session answered of it ([`Asked`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer<'p> {
    /// Sent, on this key, as that take read it (its caller's, or its write filter's row's): the
    /// legs after it send it too, and ask nothing again, and the session's own subscribers are
    /// handed it on that key.
    Through(&'p str),
    /// Held back by its write filter (`FilteredPut::Suppressed`): nothing is sent.
    HeldBack,
    /// Not plain on this node (`FilteredPut::NotPlain`): nothing is sent, and the caller takes
    /// the general publish.
    NotPlain,
    /// Dropped before any take could ask its filter or name its key (`CoopEngine::dropped_answer`):
    /// answered as its drop, and handed to none of the session's own subscribers.
    Dropped,
}

/// What a put's first leg that held the session answered (`CoopEngine::decide_put`): its write
/// filter's answer, and for a plain put whether it is plain on this node, read once, so the legs
/// after it send as that one was answered and none takes the session for an answer of its own, as
/// zenoh-pico's put reads its filter once before it writes (`vendor/zenoh-pico/src/api/api.c` @
/// `!_z_write_filter_active(&pub->_filter)`). Where each face's leg is sent apart, the one take
/// of the faces decides a put whole and hands its answer back (`CoopEngine::put_on_faces`), so no
/// leg asks.
#[cfg(not(wz_face_places))]
struct Asked<'p> {
    answer: core::cell::Cell<Option<Answer<'p>>>,
}

#[cfg(not(wz_face_places))]
impl<'p> Asked<'p> {
    /// A put no leg answered yet.
    fn new() -> Self {
        Self {
            answer: core::cell::Cell::new(None),
        }
    }

    /// Whether no leg answered yet: the one that holds the session now decides.
    fn first(&self) -> bool {
        self.answer.get().is_none()
    }

    /// Whether an earlier leg answered that nothing is sent: this leg sends nothing, and takes
    /// nothing to learn it.
    fn stops(&self) -> bool {
        matches!(
            self.answer.get(),
            Some(Answer::HeldBack | Answer::NotPlain | Answer::Dropped)
        )
    }

    /// Answer the put, when no leg did before: a later leg that finds otherwise (its filter's row
    /// gone meanwhile) changes nothing of what the faces before it were sent.
    fn answer_first(&self, answer: Answer<'p>) {
        if self.first() {
            self.answer.set(Some(answer));
        }
    }

    /// The put's answer: an earlier leg's, or else `decide`'s, which answers it from here on.
    fn answer_or(&self, decide: impl FnOnce() -> Answer<'p>) -> Answer<'p> {
        if let Some(answer) = self.answer.get() {
            return answer;
        }
        let answer = decide();
        self.answer_first(answer);
        answer
    }
}

/// How the leg of a put that holds the session sends it (`CoopEngine::decide_put`).
// A value of one put's decision, made and read on the sender's stack: the sent variant carries
// the put's facts and its key, the other an answer, and clippy weighs that as a large difference.
// Boxing the sent variant would take the heap once per put, which the engine's sends never do.
#[allow(clippy::large_enum_variant)]
enum PutGoes<'r> {
    /// Sent, as [`SentPut`] says: the leg makes its metadata and its send of them once, whichever
    /// way the put rides and whatever names its key.
    Sent(SentPut<'r>),
    /// Not sent, and answered so; a plain put whose destination admits no peer is answered as
    /// sent, to none.
    Unsent(Answer<'r>),
}

/// A put the leg that holds the session sends (`PutGoes::Sent`).
struct SentPut<'r> {
    /// The facts of a plain Put, its plan's or its filter's way's or its caller's; `None` for a
    /// publish sent from its options.
    plain: Option<PlainPutParams>,
    /// The Put's head its plan or its filter's plain way wrote, if any, which a link writes it
    /// from where it names the key by the head's declaration and the put is a plain Put
    /// (`PushParts::takes_head`).
    head: Option<lent_push::PutHead>,
    /// For the first leg of a bare put of its filter's way not planned, the send epoch its plan
    /// was looked for at, which the put plans the way at once it is sent
    /// (`CoopEngine::keep_plan`).
    plan_at: Option<u64>,
    /// The key it rides on.
    key: LegKey<'r>,
}

/// The key a put the leg sends rides on (`SentPut`): its plan's, nothing asked again, or named
/// in the session's tables from its text and wire form.
enum LegKey<'r> {
    /// The key the plan's row keeps, as the plan names it, and the key as the take resolved it,
    /// which a put that waits for a face's room sends again by after the wait.
    Planned(NamedKey<'r>, PutKey<'r>),
    /// The key's text and wire form, which the leg names in the session's tables.
    Named(PutKey<'r>),
}

impl<'r> LegKey<'r> {
    /// The key's text: what the put is answered with as it goes (`Answer::Through`).
    fn keyexpr(&self) -> &'r str {
        match self {
            Self::Planned(_, key) | Self::Named(key) => key.keyexpr,
        }
    }

    /// What the put's write filter counts on the key (`PutKey::matching`): none for a planned
    /// put, whose plan names its key with no filter's count.
    #[cfg(wz_face_places)]
    fn matching(&self) -> Option<FilterMatch<'r>> {
        match self {
            Self::Planned(..) => None,
            Self::Named(key) => key.matching,
        }
    }

    /// The links the put's publisher is limited to (`PutKey::links`): every link for a planned
    /// put, which no write filter names.
    #[cfg(wz_face_places)]
    fn links(&self) -> RowLinks {
        match self {
            Self::Planned(..) => RowLinks::ANY,
            Self::Named(key) => key.links,
        }
    }

    /// The one node the put's write filter addresses (`PutKey::node`): none for a planned put,
    /// as a filter addressed to a node keeps no plan (`CoopEngine::decide_put`).
    #[cfg(wz_face_places)]
    fn node(&self) -> Option<SessionZid> {
        match self {
            Self::Planned(..) => None,
            Self::Named(key) => key.node,
        }
    }
}

/// One put as each of the session's links is sent it ([`CoopEngine::send_on_links`]): the key as
/// the session's tables name it, and how it rides.
struct LinkLeg<'a> {
    named: NamedKey<'a>,
    payload: &'a [u8],
    kind: SampleKind,
    meta: &'a PushMetadata<'a>,
    send: wz_session_core::session_actions::SendAs,
    /// The Put's head its publisher's plain way wrote at its declare, which a link that names the
    /// key by that declaration is sent it from: a plain put through a write filter's alone.
    head: Option<wz_session_core::lent_push::PutHead>,
    /// Whether every link names the key as `named` does, by the head's declaration alone, which
    /// a put's plan found at the session's send epoch (`CoopEngine::put_leg`): no link is
    /// asked how it names the key, and each is sent the head.
    planned: bool,
    /// The buffer the payload lies in ([`PutOn::shm`]).
    shm: InShm<'a>,
    /// The faces and groups the put goes to (`filter_scope`): a face or a group it does not reach
    /// is not sent it. Where each face's leg is sent apart, the take that decides a put marks the
    /// faces it reaches (`CoopEngine::put_on_faces`), and no leg carries it.
    #[cfg(not(wz_face_places))]
    reach: Reach<'a>,
}

/// A message whose payload or value is the descriptor of a buffer of shared memory, beside the
/// reference that descriptor carries for its peer, which the message's send keeps once its link
/// took it (`LinkLeg::shm_push`).
#[cfg(feature = "transport-shm")]
struct ShmMessage {
    msg: NetworkMessage,
    reservation: Box<dyn wz_session_core::extshm::ShmReservation>,
}

/// What one link's send of a put came to ([`LinkLeg::send_to`]).
struct LegSent {
    /// What the send means for the publish ([`leg_outcome`]).
    outcome: Result<usize, FanoutError>,
    /// The link had no room for a send that may not wait, which its pass then waits for
    /// (`CoopEngine::until_room`).
    stop: bool,
    /// Whether the link was sent the head its publisher's plan wrote.
    #[cfg(test)]
    planned: bool,
}

impl LegSent {
    /// A send that does not wait, ended before the head was asked for.
    fn of(outcome: Result<usize, FanoutError>, stop: bool) -> Self {
        Self {
            outcome,
            stop,
            #[cfg(test)]
            planned: false,
        }
    }
}

/// Which of the session's faces a fan-out of a put sends to, and how
/// ([`CoopEngine::send_on_links`]).
#[cfg(not(wz_face_places))]
struct Fan<'s> {
    /// How each face sent to is sent the put: as the caller's own send, or, on a pass of a put
    /// that may not be dropped (`CoopEngine::fan_out_unheld`), by one that waits for no room
    /// ([`FaceSend::Probe`]) or one whose wait was spent ([`FaceSend::Spent`]).
    how: FaceSend,
    /// Whether the put may be dropped: in the one-lock form it is then dropped on a face a
    /// blocking send waits on for its room with the session let go of (`BehindWaiters`).
    droppable: bool,
    /// The faces a publish handed to the session was dropped on, passed over
    /// (`LinkRooms::skips`).
    skip: Option<&'s DroppedOn>,
    /// The faces the pass before found no room on, the only ones sent to; `None` on a put's
    /// first pass.
    again: Option<&'s DroppedOn>,
    /// Where each face this pass finds no room on is put, which the pass's wait is for.
    no_room: Option<&'s mut DroppedOn>,
}

#[cfg(not(wz_face_places))]
impl Fan<'_> {
    /// Every face, each by the caller's own send of a put that may be dropped when `droppable`.
    const fn every(droppable: bool) -> Self {
        Self {
            how: FaceSend::Send,
            droppable,
            skip: None,
            again: None,
            no_room: None,
        }
    }
}

impl LinkLeg<'_> {
    /// The key the link of `actions` names the put by and the parts its Push is written from.
    /// Each link names the key as its own key-wire form says; a planned put's key was named on
    /// every link when it was planned. Which form the link writes the Push in (from the head, as a
    /// plain Put, as a publication with its fields) is its session's to read from the parts, into
    /// the slot its link lends, unless the session or the build leaves it to the owned send.
    fn push_on<'k, C: ClockSource + 'static, D: ?Sized + DynSink>(
        &'k self,
        actions: &LinkActions<C, D>,
    ) -> (
        NamedKey<'k>,
        wz_session_core::session_actions::PushParts<'k>,
    ) {
        let key = if self.planned {
            self.named
        } else {
            key_on_link(actions, self.named)
        };
        let parts = wz_session_core::session_actions::PushParts {
            kind: self.kind,
            value: self.payload,
            meta: self.meta,
            head: self.head,
        };
        (key, parts)
    }

    /// Offer the put to the link of `actions` without waiting for room of any kind
    /// (`SessionLinkActions::offer_push_qos`), a pass of a put that states an admission retry
    /// (`CoopEngine::retry_on_faces`): what the send means for the publish ([`leg_outcome`]) and
    /// what the link made of the offer, `None` for a link that failed or refused it. A put the
    /// link does not take from its parts is offered as the owned message the put's own send would
    /// send ([`Self::offer_owned`]). A chain of fragments longer than the link's queue, which no
    /// send that may not wait begins, is refused on the link ([`FanoutError::RetriedChain`]):
    /// sending it as the put's own send would wait for room, the wait the retry replaces. The
    /// link's egress gate is asked as `ask` says: whether the put leaves on its first pass, and
    /// on a later one, which offers it only to a link that admitted it and had no room, its QoS
    /// alone.
    #[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
    fn offer_to<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        ask: EgressAsk,
    ) -> (Result<usize, FanoutError>, Option<Offered>) {
        #[cfg(feature = "transport-shm")]
        if let Some(offered) = self
            .shm
            .and_then(|buffer| self.offer_shm(actions, buffer, ask))
        {
            return offered;
        }
        let (key, parts) = self.push_on(actions);
        match actions.offer_push_qos(key, parts, self.send, ask) {
            Some(Ok(Probed::Sent)) => (Ok(0), Some(Offered::Took)),
            Some(Ok(Probed::NoRoom)) => (Ok(0), Some(Offered::NoRoom)),
            Some(Ok(Probed::Chain)) => (Err(FanoutError::RetriedChain), None),
            Some(Err(error)) => (leg_outcome(Err(error)), None),
            None => self.offer_owned(actions, key, ask),
        }
    }

    /// [`Self::offer_to`] for a put its link does not take from its parts (a kind or metadata a
    /// build without the lent publication writes only as the owned message, a session that
    /// rewrites the keys it originates): the owned message offered without waiting
    /// (`SessionLinkActions::try_send_network_message_qos`), each pass building it again: the
    /// message is not kept past an offer the link had no room for.
    #[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
    fn offer_owned<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        key: NamedKey<'_>,
        ask: EgressAsk,
    ) -> (Result<usize, FanoutError>, Option<Offered>) {
        use wz_session_core::session_actions::Unsent;
        let msg = match self.owned_push(actions, key) {
            Ok(msg) => msg,
            Err(refused) => return (Err(refused), None),
        };
        let wz_session_core::session_actions::SendAs {
            reliable,
            express,
            priority,
        } = self.send;
        match actions.try_send_network_message_asked(&msg, reliable, express, priority, ask) {
            Ok(()) => (Ok(0), Some(Offered::Took)),
            Err(Unsent::NoRoom) => (Ok(0), Some(Offered::NoRoom)),
            Err(Unsent::Chain) => (Err(FanoutError::RetriedChain), None),
            Err(Unsent::Failed(error)) => (leg_outcome(Err(error)), None),
        }
    }

    /// The owned Push of the put on `key`, the message the link of `actions` is sent where it
    /// does not take the put from its parts, under the session's routing namespace, which the
    /// owned send does not apply (`SessionLinkActions::namespace_egress`). A build none of whose
    /// sends declines the parts links no owned builder, and answers the refusal of a put no face
    /// could carry.
    fn owned_push<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        key: NamedKey<'_>,
    ) -> Result<NetworkMessage, FanoutError> {
        if !lent_push::LENT_PUBLICATION_MAY_DECLINE {
            return Err(FanoutError::ExceedsCapacity);
        }
        let LinkLeg {
            payload,
            kind,
            meta,
            ..
        } = *self;
        let suffix = key.wire().suffix();
        let push = match (kind, key.wire().id()) {
            (SampleKind::Put, 0) => {
                push_build::build_push_literal_with_meta(key.text(), payload, meta)
            }
            (SampleKind::Del, 0) => push_build::build_push_del_literal_with_meta(key.text(), meta),
            (SampleKind::Put, mapping_id) => {
                push_build::build_push_aliased_with_meta(mapping_id, suffix, payload, meta)
            }
            (SampleKind::Del, mapping_id) => {
                push_build::build_push_del_aliased_with_meta(mapping_id, suffix, meta)
            }
        };
        let msg = push
            .map(|push| NetworkMessage::Push(Box::new(push)))
            .map_err(|_| FanoutError::ExceedsCapacity)?;
        // A key the namespace would take past the protocol's bound is a put no face could carry.
        #[cfg(feature = "routing-namespace")]
        let msg = {
            let mut msg = msg;
            actions
                .namespace_egress(&mut msg)
                .map_err(|_| FanoutError::ExceedsCapacity)?;
            msg
        };
        #[cfg(not(feature = "routing-namespace"))]
        let _ = actions;
        Ok(msg)
    }

    /// The owned Push of the put on the link of `actions` as the descriptor of `buffer`, the buffer
    /// its payload lies in, beside the reference the descriptor carries for the peer: `None` for a
    /// deletion and a link whose peer does not read the buffer's protocol, which are sent the
    /// bytes; refused for a Push that does not build. The reference is taken before the Push is
    /// built and is the link's to keep (`ShmReservation::commit`) only once the link took the
    /// Push: a reservation dropped any other way gives it back. The owned send carries it, inside
    /// the link's shared-memory transaction, which the lent forms of a Push do not open, as
    /// upstream maps every Push its transport schedules
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @
    /// `crate::common::shm::interop::map_zmsg_to_partner(`).
    #[cfg(feature = "transport-shm")]
    fn shm_push<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        buffer: &wz_session_core::extshm::ShmSendHandle,
    ) -> Option<Result<ShmMessage, FanoutError>> {
        if self.kind != SampleKind::Put || !actions.shm_admits(buffer.protocol()) {
            return None;
        }
        let key = if self.planned {
            self.named
        } else {
            key_on_link(actions, self.named)
        };
        let reservation = buffer.reserve_for_receiver();
        let descriptor = reservation.descriptor();
        let push = match key.wire().id() {
            0 => push_build::build_push_shm_literal(key.text(), &descriptor, self.meta),
            mapping_id => push_build::build_push_shm_aliased(
                mapping_id,
                key.wire().suffix(),
                &descriptor,
                self.meta,
            ),
        };
        let Ok(push) = push else {
            return Some(Err(FanoutError::ExceedsCapacity));
        };
        let msg = NetworkMessage::Push(Box::new(push));
        // A key the namespace would take past the protocol's bound is a put no face could carry.
        #[cfg(feature = "routing-namespace")]
        let msg = {
            let mut msg = msg;
            if actions.namespace_egress(&mut msg).is_err() {
                return Some(Err(FanoutError::ExceedsCapacity));
            }
            msg
        };
        Some(Ok(ShmMessage { msg, reservation }))
    }

    /// The put sent over the link of `actions` as the descriptor of `buffer` (`Self::shm_push`),
    /// as `how` says it is sent: `None` where the link is sent the bytes.
    #[cfg(feature = "transport-shm")]
    fn send_shm_to<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        how: FaceSend,
        buffer: &wz_session_core::extshm::ShmSendHandle,
    ) -> Option<LegSent> {
        use wz_session_core::session_actions::Unsent;
        let ShmMessage { msg, reservation } = match self.shm_push(actions, buffer)? {
            Ok(message) => message,
            Err(refused) => return Some(LegSent::of(Err(refused), false)),
        };
        let wz_session_core::session_actions::SendAs {
            reliable,
            express,
            priority,
        } = self.send;
        // A send that may not wait passes a link with no room by, as the bytes' probe does, and
        // sends a chain of fragments as the caller's own send. The link's egress gate is asked
        // whether the put leaves once: by the probe, or by the send of a put no probe offered.
        let sent = if how == FaceSend::Probe {
            match actions.try_send_network_message_qos(&msg, reliable, express, priority) {
                Ok(()) => Ok(()),
                Err(Unsent::NoRoom) => return Some(LegSent::of(Ok(0), true)),
                Err(Unsent::Chain) => actions.send_network_message_asked(
                    msg,
                    reliable,
                    express,
                    priority,
                    EgressAsk::Qos,
                ),
                Err(Unsent::Failed(error)) => Err(error),
            }
        } else {
            actions.send_network_message_asked(msg, reliable, express, priority, asked_by(how))
        };
        if sent.is_ok() {
            reservation.commit();
        }
        Some(LegSent::of(leg_outcome(sent), false))
    }

    /// [`Self::offer_to`] of the put as the descriptor of `buffer` (`Self::shm_push`), offered
    /// without waiting for room as the bytes are: `None` where the link is offered the bytes. A
    /// retried put is mapped as any other Push its transport schedules: upstream maps the
    /// message, not the way it waits for room.
    #[cfg(all(
        feature = "transport-shm",
        feature = "admission-retry",
        wz_face_places,
        feature = "listen"
    ))]
    fn offer_shm<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        buffer: &wz_session_core::extshm::ShmSendHandle,
        ask: EgressAsk,
    ) -> Option<(Result<usize, FanoutError>, Option<Offered>)> {
        use wz_session_core::session_actions::Unsent;
        let ShmMessage { msg, reservation } = match self.shm_push(actions, buffer)? {
            Ok(message) => message,
            Err(refused) => return Some((Err(refused), None)),
        };
        let wz_session_core::session_actions::SendAs {
            reliable,
            express,
            priority,
        } = self.send;
        Some(
            match actions.try_send_network_message_asked(&msg, reliable, express, priority, ask) {
                Ok(()) => {
                    reservation.commit();
                    (Ok(0), Some(Offered::Took))
                }
                Err(Unsent::NoRoom) => (Ok(0), Some(Offered::NoRoom)),
                Err(Unsent::Chain) => (Err(FanoutError::RetriedChain), None),
                Err(Unsent::Failed(error)) => (leg_outcome(Err(error)), None),
            },
        )
    }

    /// Send the put over the link of `actions`, as `how` says it is sent
    /// ([`CoopEngine::send_on_links`]). A link that does not take the plain form (one that
    /// rewrites the keys the session originates) is sent the owned message in its place.
    fn send_to<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        how: FaceSend,
    ) -> LegSent {
        let LinkLeg {
            named: _,
            payload: _,
            kind: _,
            meta: _,
            send,
            head: _,
            planned: _,
            shm,
            #[cfg(not(wz_face_places))]
                reach: _,
        } = *self;
        #[cfg(feature = "transport-shm")]
        if let Some(sent) = shm.and_then(|buffer| self.send_shm_to(actions, how, buffer)) {
            return sent;
        }
        #[cfg(not(feature = "transport-shm"))]
        let _ = shm;
        let mut outcome = Ok(0);
        let (key, parts) = self.push_on(actions);
        let mut ask = asked_by(how);
        // A send that may not wait is told apart from one whose link has room: one with none
        // passes the face by, which its pass then waits for, and a chain of fragments, which such
        // a send does not begin, is sent as the caller's own send.
        if how == FaceSend::Probe {
            // The link is asked for room and for a slot without any wait: a link's room is known at
            // once, and a send that found none waits for it with nothing of the session held.
            let probed = actions.probe_push_qos(key, parts, send);
            let answer = match probed {
                Some(Ok(Probed::NoRoom)) => ProbeAnswer::NoRoom,
                Some(Ok(Probed::Sent)) => ProbeAnswer::Sent,
                Some(Err(error)) => {
                    let sent = leg_outcome(Err(error));
                    if sent.is_err() {
                        outcome = sent;
                    }
                    ProbeAnswer::Failed
                }
                // The probe asked the link's egress gate whether the put leaves, so the send
                // that follows it does not.
                Some(Ok(Probed::Chain)) => {
                    ask = EgressAsk::Qos;
                    ProbeAnswer::Chain
                }
                None => ProbeAnswer::Chain,
            };
            match after_probe(answer) {
                AfterProbe::WaitForRoom => return LegSent::of(outcome, true),
                AfterProbe::Next => return LegSent::of(outcome, false),
                AfterProbe::SendAsOwn => {}
            }
        }
        // A send whose wait for room was spent with the session let go waits for none again.
        let lent = if how == FaceSend::Spent {
            actions.spent_push_qos(key, parts, send)
        } else {
            actions.send_push_qos(key, parts, send, ask)
        };
        let sent = if let Some(lent) = lent {
            leg_outcome(lent)
        } else {
            let wz_session_core::session_actions::SendAs {
                reliable,
                express,
                priority,
            } = send;
            self.owned_push(actions, key).and_then(|push| {
                leg_outcome(
                    actions.send_network_message_asked(push, reliable, express, priority, ask),
                )
            })
        };
        if sent.is_err() {
            outcome = sent;
        }
        LegSent {
            outcome,
            stop: false,
            #[cfg(test)]
            planned: parts.takes_head(key),
        }
    }
}

/// Send `leg` to the peer of the face whose record holds `wire`, as `how` says: through the
/// held face's wire in `tx` where `wire` lies in the face whose place the caller holds, taken
/// before the session's lock (`CoopEngine::on_faces`), and by a
/// try of the face's place otherwise ([`publish_on`]). `None` while the face's place holds no
/// wire, or is not lent. A build that sends each face's leg alone sends no put under the session.
#[cfg(not(wz_face_places))]
#[inline(always)]
fn publish_through<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    wire: &direct::DirectWire<'_, L, C, Abi>,
    tx: LinkTxOf<'_, C, L>,
    leg: &LinkLeg<'_>,
    how: FaceSend,
) -> Option<LegSent> {
    match tx.held_wire(wire) {
        Some(held) => held.map(|held| leg.send_to(&held.actions, how)),
        None => publish_on(wire, leg, how),
    }
}

/// Send `leg` over the link `wire` holds as `how` says, the link's session lent as [`send_on`]
/// lends it. `None` while the link is not lent.
#[cfg(not(wz_face_places))]
fn publish_on<C: ClockSource + 'static, D: ?Sized + DynSink>(
    wire: &impl LendsSession<Session = LinkSession<C, D>>,
    leg: &LinkLeg<'_>,
    how: FaceSend,
) -> Option<LegSent> {
    let lent = wire.try_session(|session| leg.send_to(&session.actions, how));
    found_held(&lent);
    match lent {
        Lend::Lent(sent) => Some(sent),
        Lend::Held | Lend::Empty => None,
    }
}

/// What a publish's leg to the links finds of the session ([`CoopEngine::live_to_publish`]).
enum ToPublish<'a, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    /// The session, held for the publish.
    Live(LiveCore<'a, L, C, Abi>),
    /// The session is closed.
    Closed,
    /// The publish may be dropped, and found the session held by a send that waits on `faces`:
    /// it is dropped on them, and the caller is told when `told` (the pico profile). A build of
    /// the dial face alone names no face: the one it holds is the one the publish is dropped on.
    DroppedOn {
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        faces: DroppedOn,
        told: bool,
    },
}

// SAFETY: a `Confined` is reached only through the lock that holds it in `CoopEngine`
// (`StateLock`), so one thread at a time uses it. Its `Rc` handles and `RefCell` cells are all owned by the `Core`
// inside it: no clone of any of them is ever handed out of the lock (deliveries leave as bytes
// of the delivery lane and `bool`s, see `CoopEngine::samples`), so every handle of each `Rc`
// moves with the `Core` when another thread takes the lock, and none is used by two threads at
// once. A key of the session's key arena handed out of it to an object of the program
// (`HeldKey`, `SessionKeys`) is shared and let go of only under this lock, and read outside it
// only for its text, which nothing writes while the key is held.
unsafe impl<T> Send for Confined<T> {}

/// What a lend of a link's parts or of its session takes in from the thread that lends them: the
/// engine and the session's own values, which no lend lets out. Made only to be moved into the
/// closure of such a lend, which runs on the lending thread and returns before the lend does.
struct OnThisThread<T>(T);

// SAFETY: a carrier is moved only into a closure run by the making of a link's parts
// (`FaceHeld::gather`), a lend of them (`FaceHeld::lend`) or of its session
// (`LendsSession::try_session`, the lend of `lend_on` among them), each of which runs its closure on
// the calling thread and returns before it returns: what is carried in or out never reaches
// another thread. A handle on a cell of the link made in such a lend is kept in the parts, as the
// parts' contract asks (`direct::DirectParts`), and what is carried in keeps none of the session's
// handles it is lent: what leaves a lend in a carrier is the session's own values and the link's
// waits.
unsafe impl<T> Send for OnThisThread<T> {}

impl<T> OnThisThread<T> {
    /// The value carried, taken whole, so a lend's closure captures the carrier and not a part.
    fn get(self) -> T {
        self.0
    }
}

/// The network stacks an engine opens its links over: those that serve sessions whose handles are
/// counted as the engine's `SessionLock` counts a link's parts ([`LinkCount`]), so the form's
/// choice of lock reaches every stack the engine is built over. A group's transmit state owns its
/// driver and sends through no link of the stack (`group::GroupCore`).
pub trait CoopLinks: FormLinks {}

impl<L: FormLinks + ?Sized> CoopLinks for L {}

/// The stacks the engine's form opens its links over: each link held by one owner, the link's
/// sink, and read by references that count nothing. Where the read steps each link in its face's
/// row, the row lets it go in one known order (`direct::DirectParts`); where each link runs as a
/// task, the link's end owns it and ends the task first (`RoundEnd`).
pub trait FormLinks: SessionLinks<LinkCount> {}

impl<L: SessionLinks<LinkCount> + ?Sized> FormLinks for L {}

/// The type the actions of a link of the stack `L` send through the link as: the stack's own type
/// where its set of links is closed, the driver's trait where it is open (`SharedPump::Sink`).
pub(crate) type SinkOf<L> = <<L as SessionLinks<LinkCount>>::Pump as SharedPump<LinkCount>>::Sink;

/// The transport of a group the stack `L` joins (`SessionLinks::Group`): the stack's own type,
/// which the group's face holds by value and calls with no table between.
#[cfg(feature = "group")]
pub(crate) type GroupOf<L> = <L as SessionLinks<LinkCount>>::Group;

/// The runtime a link's session runs on, read under [`SessionLock`], sending through its link as
/// `D`.
type LinkRuntime<C, D> = CoopRuntime<C, D, SessionLock>;

/// The actions of one link's session.
type LinkActions<C, D> = SessionLinkActions<LinkRuntime<C, D>, CoopTime<C>>;

/// The handle on the actions of one link's session.
type LinkHandle<C, D> = SessionHandle<C, D, SessionLock>;

/// What a link's session is lent its values in, where one thread steps the session: the value
/// alone, with no lock of its own. Named so that a runtime of another lock type fails the build
/// here; its leading `_` keeps it out of the dead-code lint.
#[cfg(not(feature = "threads"))]
fn _a_link_session_lends_its_values_unlocked<C: ClockSource>(
    held: <SessionLock as wz_runtime_coop::sync::LockKind>::Mutex<u8>,
    _runtime: core::marker::PhantomData<LinkRuntime<C, dyn wz_session_core::link::BoxedLinkDriver>>,
) -> wz_runtime_coop::sync::OwnerHeld<u8, crate::form::UnderCoreLock> {
    held
}

/// What the rows of the session's one table set hold of a program: the engine's whole record of
/// each of its subscribers and queryables. The engine's kinds move onto the tables one at a time
/// (`docs/c-abi-l3-tables.md`, section 6), and a kind not moved yet, or one the build has not, is
/// lent no rows of them.
pub(crate) struct CoopRows<Abi>(core::marker::PhantomData<fn() -> Abi>);

impl<Abi: EngineCallbacks> RowCallbacks for CoopRows<Abi> {
    type Subscriber = SubscriberRow<Abi>;
    #[cfg(feature = "queryable")]
    type Queryable = QueryableRow<Abi>;
    // A row of the one table of entities is no queryable's: the kind takes no room and no arm of
    // it is compiled.
    #[cfg(not(feature = "queryable"))]
    type Queryable = core::convert::Infallible;
    #[cfg(feature = "liveliness")]
    type LivelinessSubscriber = LivelinessRow<Abi>;
    // A row of the subscribers' one table is a subscriber's alone: the other kind takes no room
    // and no arm of it is compiled.
    #[cfg(not(feature = "liveliness"))]
    type LivelinessSubscriber = core::convert::Infallible;
    type Matching = ListenerRow<Abi::Matching>;
    #[cfg(feature = "query")]
    type Reply = ReplyRow<Abi>;
    #[cfg(not(feature = "query"))]
    type Reply = ();
    // A session that answers no query keeps no table of queryables.
    #[cfg(feature = "queryable")]
    type QueryablePresence = wz_session_core::session_tables::Present;
    #[cfg(not(feature = "queryable"))]
    type QueryablePresence = wz_session_core::session_tables::Absent;
    // A session without liveliness keeps neither tokens nor liveliness subscribers.
    #[cfg(feature = "liveliness")]
    type LivelinessPresence = wz_session_core::session_tables::Present;
    #[cfg(not(feature = "liveliness"))]
    type LivelinessPresence = wz_session_core::session_tables::Absent;
    // The write filters, the matching listeners and the Interests they hold are rows of the
    // tables, and so is each pending get of a session that asks queries.
    type FilterPresence = wz_session_core::session_tables::Present;
    #[cfg(feature = "query")]
    type GetPresence = wz_session_core::session_tables::Present;
    #[cfg(not(feature = "query"))]
    type GetPresence = wz_session_core::session_tables::Absent;
    // A get's legs are a column of its row: a bit for each place of the face table.
    type GetLegs = registry::GetColumn;
}

/// A matching listener's callback as its row of the one table of entities holds it: called where
/// the row lies, on its latch, as every entity's callback is. A change of the listener's status is
/// found under the session's lock and owed in the row; the delivery after the lock begins a call
/// of the callback while none runs (`PinReach::Verdict`), and the last call of a
/// row undeclared meanwhile lets it go (`CoopEngine::entity_call_ended`).
pub(crate) type ListenerRow<M> = LatchedRow<M, (), ()>;

/// What the tables answer a matching listener's declaration: the row and the Interest it opened,
/// or the refusal, which hands its callback back.
type MatchingDeclared<M> = Result<Watching<kind::MatchingListener>, Refused<ListenerRow<M>>>;

/// The row `id` names, as its handle's word (`Handle::to_word`) or [`row_id_of`] made it;
/// `None` for an id no handle is made of. The handle's generation tells the id of an undeclared
/// row from the row that took its slot since.
fn row_of<K>(id: impl Into<u64>) -> Option<Handle<K>> {
    Handle::from_bits(NonZeroU32::new(u32::try_from(id.into()).ok()?)?)
}

/// The row the port names an entity of the session's tables of declarations by: the row's word,
/// its table and its handle, generation and all ([`DeclaredRow::to_bits`]).
fn entity_row(row: DeclaredRow) -> EntityRow {
    EntityRow::from_bits(row.to_bits())
}

/// The bits of the handle of the row `row` names, as `Handle::to_word` makes them, where
/// [`DeclaredRow::to_bits`] puts them: the id a write filter is named by, which fits the 32 bits
/// of a [`FilterId`]. Read off a row whose table the caller knows, so its kind's handle is
/// [`row_of`] the id; `0`, which names no row, for a word of no row.
fn row_id_of(row: EntityRow) -> FilterId {
    DeclaredRow::from_bits(row.bits()).map_or(0, |row| row.row.get())
}

/// What the links and the groups are told when the entity `id` of a row of `table` is undeclared,
/// from the facts its row handed as it went (`facts`): its kind's retraction, naming its key as
/// the facts say, a liveliness subscriber's being its Interest's Final, which ends its ask of the
/// groups too. Nothing for a table that keeps no entity.
fn retraction_of<K: KeyBacking>(
    table: DeclaredTable,
    id: EntityId,
    facts: Option<&Retracting<K>>,
) -> Option<Delta<'_>> {
    if table == DeclaredTable::LivelinessSubscribers {
        return Some(Delta::InterestEnds {
            id: u64::from(id),
            #[cfg(feature = "group")]
            links: true,
            #[cfg(feature = "group")]
            groups: Some(group::Asked::Liveliness),
        });
    }
    replay::entity_kind(table).map(|kind| Delta::EntityGone {
        kind,
        id,
        names: facts.and_then(Retracting::names),
        #[cfg(feature = "group")]
        groups: facts.map(group::Gone::of),
        #[cfg(feature = "interest-answer")]
        key: facts.map(Retracting::key),
    })
}

/// What the program hands a declaration of an entity besides its key: its kind, its key as the
/// wire names it, and what the kind's row keeps ([`CoopEngine::declare_row`]). An
/// entity's row keeps what its key keeps alive; a write filter's key stays the program's.
enum RowOrder<'w, Abi: EngineCallbacks> {
    /// A subscriber taking what `origin` admits.
    Subscriber {
        wire: WireKey,
        origin: Locality,
        sink: Abi::Sample,
    },
    /// A queryable answering what `origin` admits, `complete` or not, a history cache's with
    /// `history`.
    #[cfg(feature = "queryable")]
    Queryable {
        wire: WireKey,
        origin: Locality,
        complete: bool,
        history: bool,
        sink: Abi::Queryable,
    },
    /// A liveliness token.
    #[cfg(feature = "liveliness")]
    Token { wire: WireKey },
    /// A liveliness subscriber, handed the tokens alive now with `history`.
    #[cfg(feature = "liveliness")]
    LivelinessSubscriber {
        wire: WireKey,
        history: bool,
        sink: Abi::Liveliness,
    },
    /// The write filter of a publisher or a querier on `plane`, its Interest named as `ask`
    /// says, or none, the session's own entities counted as `count_local` asks
    /// ([`counts_own`]).
    WriteFilter {
        wire: &'w WireKey,
        plane: FilterPlane,
        ask: Option<InterestAsk<'w>>,
        count_local: bool,
        /// The schema of the encoding its entity is declared with, which its row keeps.
        schema: Option<&'w [u8]>,
    },
}

impl<Abi: EngineCallbacks> RowOrder<'_, Abi> {
    /// The table the row of the entity is kept in.
    fn table(&self) -> DeclaredTable {
        match self {
            Self::Subscriber { .. } => DeclaredTable::Subscribers,
            #[cfg(feature = "queryable")]
            Self::Queryable { .. } => DeclaredTable::Queryables,
            #[cfg(feature = "liveliness")]
            Self::Token { .. } => DeclaredTable::Tokens,
            #[cfg(feature = "liveliness")]
            Self::LivelinessSubscriber { .. } => DeclaredTable::LivelinessSubscribers,
            Self::WriteFilter { .. } => DeclaredTable::Interests,
        }
    }

    /// The key as the wire names it.
    fn wire(&self) -> &WireKey {
        match self {
            Self::Subscriber { wire, .. } => wire,
            #[cfg(feature = "queryable")]
            Self::Queryable { wire, .. } => wire,
            #[cfg(feature = "liveliness")]
            Self::Token { wire } | Self::LivelinessSubscriber { wire, .. } => wire,
            Self::WriteFilter { wire, .. } => wire,
        }
    }
}

/// What a write filter or a matching listener on `plane` counts, as the session's tables name it.
fn plane_of(plane: FilterPlane) -> Plane {
    match plane {
        FilterPlane::Subscribers => Plane::Subscribers,
        FilterPlane::Queryables { complete_required } => Plane::Queryables { complete_required },
    }
}

/// The port's plane of the tables' `plane`: what a group is asked again by for a write filter
/// (`Core::ask_filters_of`), whose row keeps the tables' plane.
#[cfg(feature = "group")]
fn filter_plane_of(plane: Plane) -> FilterPlane {
    match plane {
        Plane::Subscribers => FilterPlane::Subscribers,
        Plane::Queryables { complete_required } => FilterPlane::Queryables { complete_required },
    }
}

/// The session's one table set, its rows lent from the session's arena: the application's tables
/// (`AppHold`), read through [`tables`].
pub(crate) type CoopTables<Abi> = SessionTables<CoopRows<Abi>, RowPolicy>;

/// A get's row of the session's tables, as its retirement hands it back.
#[cfg(feature = "query")]
pub(crate) type CoopGet<Abi> =
    wz_session_core::session_tables::PendingGet<CoopRows<Abi>, RowPolicy>;

/// `reply`, read under the session's lock, held past the borrow of the registry that read it, for
/// as long as the read lends `_frame`: what the admission of the reply to its get and the call or
/// the round's record of it read, the registry written in between.
///
/// # Safety
///
/// Nothing the reply borrows is written or let go of while the result is held.
#[cfg(feature = "query")]
unsafe fn reply_past_the_read<'r, 'f>(
    reply: wz_session_core::reply::LentReply<'_, 'f>,
    _frame: &'r wz_session_core::driver_loop::InPlaceRecord<'_, 'f>,
) -> wz_session_core::reply::LentReply<'r, 'f> {
    // SAFETY: the two types differ in one lifetime alone, so they are laid out alike; what the
    // result borrows is the caller's to keep where it lies.
    unsafe {
        core::mem::transmute::<
            wz_session_core::reply::LentReply<'_, 'f>,
            wz_session_core::reply::LentReply<'r, 'f>,
        >(reply)
    }
}

/// End the next get at or after `cursor` that `picks` names in `hand`'s tables, standing or ended,
/// as its asker's cancellation or the session's close ends it, its callback told which (`end`):
/// marked cancelled, so no call of it hands anything from here (`get::GetShown`), retired, what it
/// held back and its legs' column gone with it. Its handle and how its row left: taken, its key let
/// go of here under the session's lock and its callback handed back to drop with no lock held, or kept until
/// the call that runs ends. `None` once the walk is through: the cursor moves past every get it
/// reads, so a walk the caller carries across its holds of the session ends.
/// The latch an undeclaration said it waits on, before the row was retired, read where the row lies
/// until that undeclaration lets the row go ([`RowCallback::join`]).
#[cfg(feature = "threads")]
#[derive(Clone, Copy)]
struct Joined(NonNull<wz_session_core::row_callback::CallLatch>);

#[cfg(feature = "threads")]
impl Joined {
    /// Whether a call of the joined row runs.
    fn running(self) -> bool {
        // SAFETY: a joined row keeps its slot, and its latch where it lies, until the undeclaration
        // that joined it lets it go, which reads this first (`CoopEngine::let_go_when_joined`).
        unsafe { self.0.as_ref() }.running()
    }
}

/// Where every call runs on the undeclarer's own thread no undeclaration waits, so none joins.
#[cfg(not(feature = "threads"))]
#[derive(Clone, Copy)]
enum Joined {}

/// The latch a join answered ([`RowCallback::join`]), kept as the undeclaration waits on it.
#[inline(always)]
fn join_latch(latch: Option<&wz_session_core::row_callback::CallLatch>) -> Option<Joined> {
    #[cfg(feature = "threads")]
    {
        latch.map(|latch| Joined(NonNull::from(latch)))
    }
    #[cfg(not(feature = "threads"))]
    {
        let _ = latch;
        None
    }
}

/// End the next get at or after `cursor` that `picks` names in `hand`'s tables, standing or ended,
/// as its asker's cancellation or the session's close ends it, its callback told which (`end`):
/// marked cancelled, so no call of it hands anything from here (`get::GetShown`), retired, what it
/// held back and its legs' column gone with it. Its handle, how its row left, and, when `joins`,
/// the latch its canceller waits on while a call of it runs ([`RowCallback::join`]): taken, its
/// key let go of here under the session's lock and its callback handed back to drop with no lock
/// held, or kept until the call that runs ends. `None` once the walk is through: the cursor moves
/// past every get it reads, so a walk the caller carries across its holds of the session ends.
#[cfg(feature = "query")]
fn cancel_next_get<Rec: 'static, Abi: EngineCallbacks>(
    hand: Dispatch<'_, Rec, Abi>,
    cursor: &mut usize,
    picks: impl Fn(&ReplyRow<Abi>) -> bool,
    end: wz_capi_port::GetOutcome,
    joins: bool,
) -> Option<(PendingGetHandle, Removal<ReplyRow<Abi>>, Option<Joined>)> {
    let joined = core::cell::Cell::new(None);
    let (handle, retired) = tables_mut(&mut hand.state.app).retire_next_get_of(
        cursor,
        picks,
        |row: &ReplyRow<Abi>| {
            if joins {
                joined.set(join_latch(row.join()));
            }
            row.cancel_as(end);
        },
    )?;
    Some((
        handle,
        retired.map(CoopGet::<Abi>::into_callback),
        joined.get(),
    ))
}

/// Who ends a walk of the session's gets (`CoopEngine::retire_gets_by`), which says the gets it
/// picks, the end each is told and the hold the walk is made under.
#[cfg(feature = "query")]
#[derive(Clone, Copy)]
enum GetsEnder {
    /// The cancellation of the gets one owner asked: each told it was cancelled, on a session that
    /// stands or one a step ended, and none once the close let go of the session, which ended them.
    Owner(wz_capi_port::GetsOwner),
    /// The session's close, after it let go of the session: every get, each told it was closed.
    Close,
    /// The cancellation of one get, as its token's: told it was cancelled, on a session that stands
    /// or one a step ended, and none once the close let go of the session.
    One(PendingGetHandle),
}

/// End the get `get` names under the hold `hand` is, as [`cancel_next_get`] ends each it reads:
/// marked cancelled and retired, its legs' column with its row. How its row left and the latch a
/// canceller that `joins` waits on, or `None` for a handle that names no live get.
#[cfg(feature = "query")]
fn cancel_get_in<Rec: 'static, Abi: EngineCallbacks>(
    hand: Dispatch<'_, Rec, Abi>,
    get: PendingGetHandle,
    joins: bool,
) -> Option<(Removal<ReplyRow<Abi>>, Option<Joined>)> {
    let mut joined = None;
    let retired = tables_mut(&mut hand.state.app).cancel_get(get, |row: &ReplyRow<Abi>| {
        if joins {
            joined = join_latch(row.join());
        }
        row.cancel_as(wz_capi_port::GetOutcome::Cancelled);
    })?;
    Some((retired.map(CoopGet::<Abi>::into_callback), joined))
}

/// The session's one table set, read where the application's half keeps it: the application's
/// tables are the session's tables, so a declaration and the dispatch that reads it hold one
/// record.
fn tables<Abi: EngineCallbacks>(app: &App<Abi>) -> &CoopTables<Abi> {
    &app.tables
}

/// [`tables`], to write.
fn tables_mut<Abi: EngineCallbacks>(app: &mut App<Abi>) -> &mut CoopTables<Abi> {
    &mut app.tables
}

/// The row of the subscriber the port names by `row`, while it stands: what a column is attached
/// to and walked through. `None` for a row of another table or kind, and for one that went.
// Out of line: a column's attach and each of its walks read the row by this one body.
#[cfg(feature = "advanced")]
#[inline(never)]
fn column_row<Abi: EngineCallbacks>(
    tables: &CoopTables<Abi>,
    row: EntityRow,
) -> Option<&SubscriberRow<Abi>> {
    let handle = DeclaredRow::from_bits(row.bits())?.handle::<kind::Subscriber>()?;
    tables.subscriber(handle)?.callback().samples()
}

/// One more hold of the column that lies at `owner`, where a get's own callback is called
/// (`ReplyCallback::owned_context`) or a job's owner, taken from the subscriber row that holds
/// it; none when no row of the session holds a column there.
// Out of line: a get's first leg and a job's start find the column by this one walk.
#[cfg(all(feature = "advanced", any(feature = "ticker", feature = "query")))]
#[inline(never)]
fn column_hold_of<Abi: EngineCallbacks>(
    app: &App<Abi>,
    owner: *const core::ffi::c_void,
) -> Option<wz_capi_port::column::ColumnHold> {
    tables(app)
        .entity_rows()
        .find_map(|(_, entity)| entity.callback().samples()?.hold_owned_by(owner))
}

#[cfg(feature = "group")]
type RouterPeers = FacePeers;
#[cfg(not(feature = "group"))]
type RouterPeers = OnePeer;

// A Router each face holds alone keys its chains by peer exactly where a face may be a group's,
// whose members are its peers.
#[cfg(feature = "group")]
const _: () = assert!(<RouterPeers as ChainPeers>::KEYED);
#[cfg(not(feature = "group"))]
const _: () = assert!(!<RouterPeers as ChainPeers>::KEYED);
// And it is one link's alone wherever its face is a link's: the link's receive reads no zid for a
// chain, and a lost link's chains are those of the empty key (`DirectIo::lose`).
const _: () = assert!(!<RouterPeers as ChainPeers>::LINK_KEYED);

/// A reassembly Router of the session, holding the chains of the peers `RouterPeers` says, staged
/// as the storage of the session's tables stages them (`ChainStore`).
#[cfg(feature = "reassembly-router")]
pub(crate) type SessionReassembly = wz_runtime_coop::reassembly_rx::SessionReassembly<
    RouterPeers,
    <crate::StatePolicy as ChainStore>::Chains,
>;

/// What the session holds for its life to make each of its reassembly Routers' staging of: the
/// table of chain buffers its open lent, or, where its tables take their memory on use, the
/// length of the buffer each chain takes of the allocator at its first fragment. Either names the
/// most chains one Router holds open at once.
pub(crate) type ChainSource = <crate::StatePolicy as ChainStore>::Source;

/// A reassembly Router of the session under `policy`, its chains staged as `chains` says.
#[cfg(feature = "reassembly-router")]
fn chain_router(policy: &SessionPolicy, chains: &ChainSource) -> SessionReassembly {
    session_reassembly(policy, <crate::StatePolicy as ChainStore>::chains(chains))
}

/// The handle on the cell a face's row lends its reassembly Router in to its link's receive for
/// each step of the link's pump (`direct`).
#[cfg(feature = "reassembly-router")]
type RouterPlace = PlacedRef<LendCell<SessionReassembly>>;

/// What the receive of a face's link stages its fragments in (`TransportFaces::LinkStage`): the
/// face's Router, lent through the face's own cell for each step of the link's pump.
#[cfg(feature = "reassembly-router")]
type LinkStage = RouterLend<SessionReassembly, RouterPlace>;

/// What the receive of a face's link stages its fragments in (`TransportFaces::LinkStage`): the
/// link's own buffers, one for each reliability, claimed of the session's chain buffers, as
/// zenoh-pico rejoins a peer's messages in a buffer for each reliability.
#[cfg(not(feature = "reassembly-router"))]
type LinkStage =
    wz_runtime_coop::reassembly_rx::SessionFaceRejoin<<crate::StatePolicy as ChainStore>::Chains>;

/// The session's state, held: what [`CoopEngine::live`] hands a caller that may act on it.
struct LiveCore<'a, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    /// Let go in the hold's own drop, out of line, so that no caller holds a copy of the lock's
    /// release beside the call to it.
    core: core::mem::ManuallyDrop<CoreGuard<'a, L, C, Abi>>,
}

impl<'a, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    LiveCore<'a, L, C, Abi>
{
    /// The hold `core`, a take of the session's lock its maker made itself, as an operation's
    /// hold: a step made under the session's lock (a group's, and a link's in the one-lock form)
    /// hands the hold it is made under to a Push.
    #[cfg(feature = "threads")]
    fn of(core: CoreGuard<'a, L, C, Abi>) -> Self {
        Self {
            core: core::mem::ManuallyDrop::new(core),
        }
    }

    /// The proof of the hold this is ([`CoreGuard::keys_locked`]).
    #[cfg(not(wz_on_use))]
    fn keys_locked(&self) -> KeysLocked<'_> {
        self.core.keys_locked()
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Deref
    for LiveCore<'_, L, C, Abi>
{
    type Target = Confined<Core<L, C, Abi>>;

    fn deref(&self) -> &Confined<Core<L, C, Abi>> {
        &self.core
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> DerefMut
    for LiveCore<'_, L, C, Abi>
{
    fn deref_mut(&mut self) -> &mut Confined<Core<L, C, Abi>> {
        &mut self.core
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Drop
    for LiveCore<'_, L, C, Abi>
{
    // Out of line, as `CoopEngine::live` is: every operation lets the session go through it, the
    // lock let go in this one body.
    #[inline(never)]
    fn drop(&mut self) {
        // SAFETY: this is the hold's drop, so `core` is let go once and nothing reads it after.
        unsafe { core::mem::ManuallyDrop::drop(&mut self.core) };
    }
}

/// The read task: a thread that steps the session until it is told to stop, the library's own or
/// one the program made ([`CoopEngine::arm_program_reader`]).
#[cfg(feature = "threads")]
enum ReadTask {
    /// A thread the library made, joined by a stop.
    Own { thread: JoinHandle, id: ThreadId },
    /// The program's to run on a thread it makes, in the run of read tasks current when it was
    /// armed: a stop waits until it is withdrawn or its run returns.
    Armed { run: usize },
    /// Running on the program's thread `id`.
    Running { run: usize, id: ThreadId },
}

#[cfg(feature = "threads")]
impl ReadTask {
    /// The thread the task steps the session on, once there is one.
    fn thread_id(&self) -> Option<ThreadId> {
        match self {
            Self::Own { id, .. } | Self::Running { id, .. } => Some(*id),
            Self::Armed { .. } => None,
        }
    }

    /// The run of a task of the program's.
    fn program_run(&self) -> Option<usize> {
        match self {
            Self::Armed { run } | Self::Running { run, .. } => Some(*run),
            Self::Own { .. } => None,
        }
    }
}

/// Why the share of the rows kept for history caches a session states was refused
/// ([`CoopEngine::share_history_queryables`]).
#[cfg(feature = "queryable")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryShareRefused {
    /// Past the rows the session's open kept for the caches, the most a share may be.
    PastKept {
        /// The rows the open kept.
        reserved: usize,
    },
    /// The session is closed.
    Closed,
}

/// Why a door of the read task run on the program's thread refused
/// (`CoopEngine::arm_program_reader`, `CoopEngine::run_program_reader`,
/// `CoopEngine::cancel_program_reader`).
#[cfg(feature = "threads")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramTaskRefused {
    /// A read task already serves the session: the library's, or one armed already.
    TaskRuns,
    /// The session is closed.
    Closed,
    /// No task is armed for the program to run or withdraw (none, or the library's), or its run
    /// has begun already.
    NotArmed,
    /// The armed task's run has begun, so it is no longer withdrawn: a stop ends it.
    Begun,
    /// The task was stopped, or the session ended, before its run began: it ran nothing.
    Stopped,
}

/// What the read task's thread runs, handed to whatever makes the thread: a hold of the engine,
/// stepped until the engine's run of read tasks is no longer this one's (`reader_run`). A value
/// of a type that can be named, so the start boxes nothing and makes no word for the stop.
#[cfg(feature = "threads")]
pub(crate) struct ReaderBody<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks = wz_capi_port::PortCallbacks,
> {
    engine: EngineHold<CoopEngine<L, C, Abi>>,
    run: usize,
}

#[cfg(feature = "threads")]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    ReaderBody<L, C, Abi>
{
    /// Step the session until the task is told to stop or the session ends.
    pub(crate) fn run(self) {
        // Where the read steps each face itself, the task sits in the reader's seat for its whole
        // run, once a program's read in it stood up: a read of the program's beside it reads
        // nothing (`direct`). Where reads lead and follow each other, the task is one of them,
        // sitting for each pass it leads and stepping what it claimed after it stood up. The wait
        // for the seat is given up once the run is over: the stop tells it
        // (`CoopEngine::stop_reader`).
        let running = || self.engine.reader_run.load(Ordering::Acquire) == self.run;
        #[cfg(not(wz_leaders))]
        let Some(mut seat) = self.engine.seat.sit_while(&self.engine.core, running) else {
            return;
        };
        // Each step blocks in the read of the session's links, so the loop waits there and spins
        // nowhere; it ends once the engine starts another run or the session's read fails.
        while running() {
            #[cfg(wz_leaders)]
            let read = self.engine.read_on_task();
            #[cfg(not(wz_leaders))]
            let read = self.engine.read_on_task(&mut seat);
            if read.is_err() {
                break;
            }
        }
    }
}

/// What the write filters' verdicts are read off, as one hold leaves it (`Core::publish_verdicts`):
/// the count of the faces' writes, which moves at every change of what a peer declared and as a
/// face comes or goes; the count of the session's own declarations, which moves at every entity
/// and every filter declared or undeclared; and whether the session holds a group the filters do
/// not ask. The policy that scopes them is fixed at the open. Equal at two holds, the verdicts
/// published at the first are the verdicts at the second.
#[derive(Clone, Copy, PartialEq, Eq)]
struct VerdictInputs {
    written: u64,
    declared: u64,
    unasked: bool,
}

/// What the session's own due (`Core::quiet_due_ms`) is read off, as one hold leaves it: for each
/// part that changes, a count that moves at every change of it (the ledger's, the faces' table's,
/// the faces' declaration tables', the periodic jobs', the lost tokens' retractions'), and where
/// the part is read as cheaply as a count would be, the part itself (whether a port is to be
/// asked, when the router's next tick is due). The rest of what the due is read off (the session's wake, a clock the program moves,
/// the epoch) is fixed at the open. Equal at two holds, the due read at the first is the due at the
/// second (`Core::left_due_ms`).
#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
#[derive(Clone, Copy, PartialEq, Eq)]
struct DueInputs {
    ledger: u32,
    links: u32,
    written: u64,
    ports: bool,
    #[cfg(feature = "ticker")]
    tickers: u32,
    #[cfg(feature = "liveliness")]
    retractions: u32,
    #[cfg(feature = "router")]
    router_tick_us: u64,
}

/// The session's own due as a hold leaves it (`Core::left_dues`): the word every hold writes as
/// it lets go (`direct::SessionDue`), in the links' milliseconds, and its timers' part, when a
/// periodic job or a port refused after the open is next due, in microseconds of the session's
/// clock (`u64::MAX` for neither), which a read's wait is bounded by as well (`Core::dues`).
#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
#[derive(Clone, Copy)]
struct LeftDue {
    word_ms: u64,
    timers_us: u64,
}

/// The engine's half of the session's state under its one lock ([`Core::engine`]): everything of
/// the engine that is not the session, so a look at a face borrows the two apart. What the
/// session's links run on (their tasks and clock, what they carry, their waits for room, the draws
/// of their handshakes, the bookkeeping their moves owe), the config and the policies the session
/// opened with, the program's periodic jobs and the ABI's places. Its fields are dropped in the
/// order they are declared, and laid out in it (`repr(C)`): the small fields every turn reads
/// first, then the tables. The order is measured, not cosmetic: with the compiler's own order the
/// pico library's code was 160 B larger, the turn's reads of these fields taking longer offsets.
#[repr(C)]
struct EngineHalf<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    clock: C,
    /// The time the session measures on: each link's actions and task are given it, so what one
    /// link sets a deadline by and another reads it by (the Router's chains among them) are on one
    /// epoch, whenever each link came up.
    session_time: CoopTime<C>,
    /// When the step's bookkeeping is owed next ([`Self::owes_bookkeeping`]).
    ledger: Ledger,
    /// Why a look at a face's life ended the session, where one did: the reason the last endpoint
    /// came to no link, which the open answers (`CoopEngine::open_links`).
    ended_by: Option<OpenError>,
    /// The config the session opened with, which counts its endpoints: their texts are the
    /// session's rows (`endpoints`).
    config: CoopConfig<Counted>,
    /// The policies the session runs under, as its open was handed them: every link's session
    /// is given them, and the replay and the admission of a second link follow them.
    policy: SessionPolicy,
    /// The catalogue of the session's closed key set, which the ABI hands before the open
    /// ([`CoopEngine::hold_key_set`]); written once, so a gate that borrows it never sees it move.
    #[cfg(feature = "key-set-closed")]
    key_set: Option<KeyCatalogue<'static>>,
    /// Whether the close let go of what the session holds: its row, its links, its tables' rows.
    /// Apart from the session's being closed, which a step that loses the dial role's link says
    /// too, so the close that follows such a step still lets them go, and once.
    released: bool,
    /// What the write filters' verdicts were last published at ([`Self::publish_verdicts`]),
    /// `None` before the first and after a filter's plain way was kept: a hold that moved none
    /// of it publishes nothing.
    verdicts_at: core::cell::Cell<Option<VerdictInputs>>,
    /// Where the endpoints the session dials besides its dial role's settled one stand
    /// ([`DialSet::Every`]).
    #[cfg(feature = "listen")]
    besides: faces_added::Besides,
    /// Whether a reader sits in the session's reader's seat, and how many wait for it
    /// ([`seat::SeatMark`]): the seat's one mark, under the session's lock.
    seat: seat::SeatMark,
    /// The session's own due as the last hold that read it left it, with what it was read off
    /// (`Core::left_dues`): a hold that changed none of that leaves the same due unread again.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    due_left: core::cell::Cell<Option<(DueInputs, LeftDue)>>,
    /// How often the session's own due was read (`Core::quiet_due_ms`), which the tests count.
    #[cfg(all(
        test,
        all(feature = "threads", any(feature = "listen", feature = "group"))
    ))]
    due_readings: core::cell::Cell<usize>,
    /// How often the step's bookkeeping ran (`CoopEngine::service`), which the tests count.
    #[cfg(test)]
    services: core::cell::Cell<usize>,
    /// How often a read's wait and its step read the session's clock ([`Self::now_us`]), which the
    /// tests count.
    #[cfg(test)]
    clock_reads: core::cell::Cell<usize>,
    /// How often the links were moved on, which the tests count: each look at the life of a link
    /// the read steps (`direct`).
    #[cfg(test)]
    link_polls: core::cell::Cell<usize>,
    /// How often the session's links were let go of ([`Self::end_links`]), which the tests count:
    /// once by the close, whatever calls it and from where.
    #[cfg(test)]
    links_let_go: core::cell::Cell<usize>,
    /// How often a put looked its write filter's row up (`CoopEngine::filter_row`), which the
    /// tests count.
    #[cfg(test)]
    filter_rows: core::cell::Cell<usize>,
    /// How often the session's send epoch was read (`Core::send_epoch`), which the tests count.
    #[cfg(test)]
    epoch_reads: core::cell::Cell<usize>,
    /// How many links a put's plan asked how they name its key (`CoopEngine::keep_plan`), which
    /// the tests count.
    #[cfg(all(test, feature = "std"))]
    plan_links: core::cell::Cell<usize>,
    /// How many places for a group's session the rows of the read slots' table made
    /// (`CoopEngine::group_look`), which a test of a group of one thread joined again counts.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        not(feature = "threads")
    ))]
    group_places_made: usize,
    /// The session's wake, made by the links' stack at the open, which every read waits on beside
    /// its links: a get asked from another thread that lowered the bookkeeping's due wakes it
    /// (`Ledger::owe_leg_due`, in a build with `threads` and `query`), and so does the program's
    /// word that the clock moved on (`CoopConfig::clock_moves`). None on a stack that makes no
    /// wake, and in a build with neither where the clock moves by itself. Held for the session: a
    /// wait names it by value. It owns the stack's handles, which its waker names by number with
    /// no count, so it is declared after `ledger` and `config`, which hold clones of that waker,
    /// and closes the handles after both let go of them (`SessionWake::waker`).
    #[cfg(any(feature = "time-base", feature = "threads"))]
    wake: Option<<L::Waits as LinkWaits>::Wake>,
    /// The session's tasks, and the runtime their cells and timers lie in, which the set holds.
    local: CoopLocalSet<C>,
    /// The session's table of groups, a row for each group the config states (`group`): what a
    /// group alone has (its join, its member table), whose row the place of the group's face
    /// names (`group::group_place`). Dropped before `transport`, so each join lets go of its
    /// driver while the cells it was placed in and the stack its transport came from stand.
    #[cfg(feature = "group")]
    groups: group::GroupTable<SinkOf<L>, C, GroupOf<L>, Abi>,
    /// What the session's links carry: the links, their cells and reassembly, and what each
    /// handshake announces. Dropped before `session`, so a link is let go of before the tables
    /// and keys its declarations name.
    transport: TransportState<L, C, Abi>,
    /// Where each link that comes up leaves its wait for room, for the publishes that find the
    /// session held ([`CoopEngine::live_to_publish`]). They lie in the arena, owned here, before
    /// the arena, and are reached by the engine through a handle that counts nothing.
    #[cfg(not(wz_on_use))]
    rooms: Placed<LinkRooms<L::Waits>>,
    /// See the form of a build without `tables-on-use`: where the tables take their memory on use,
    /// the rooms lie in an allocation of their own, which their owner gives back after it drops
    /// them where they lie.
    #[cfg(wz_on_use)]
    rooms: OwnPlaced<LinkRooms<L::Waits>>,
    /// The pool of the links' receive buffers, which a Push read where its frame lies is found in,
    /// so a subscriber that keeps its payload takes a share of the buffer (`Core::payload_cell`).
    /// None where the links take their buffers on use. Held only by the form that hands a lent
    /// Push to its subscribers one at a time (`pinned`), the one that names the buffer.
    #[cfg(not(wz_on_use))]
    rx_shares: Option<wz_session_core::byte_cells::CountedByteCells<crate::arena::LinkCellFlag>>,
    /// The session's one entropy source, which every draw of the session goes through: its zid,
    /// the cookie key of each dial and, through each link's handshake binding (a handle on it,
    /// cloned per link), the cookie nonce and challenges of each handshake it accepts.
    entropy: SessionEntropy<SharedCount>,
    /// What the joins of the groups had received when they were replaced by a join again or let go
    /// of at the close (`resource-snapshot`), so the session's reading never falls when one ends.
    #[cfg(all(feature = "resource-snapshot", feature = "group"))]
    retired_groups: wz_session_core::resource_snapshot::BuildReceiveLedger,
    /// The pace every join of a group waits with (its tasks, its clock, its stack's waits), made
    /// once at the open and lying here for the session's life: each join holds a handle on it
    /// (`group::PaceRef`), which counts nothing. Declared after `groups`, so every join, and the
    /// driver each placed, goes before it.
    #[cfg(feature = "group")]
    group_pace: group::GroupPace<C, L::Waits>,
    /// The periodic jobs the program started on the session ([`wz_capi_port::Tickers::start_ticker`]).
    #[cfg(feature = "ticker")]
    tickers: Tickers,
    /// The places the ABI keeps its objects of the session's entities in, lent from the arena at
    /// the open ([`HeldPlaces`]), or each taken of the allocator as it is claimed where the tables
    /// take their memory on use, and to the ABI under this lock ([`PlaceLender::claim_place`]).
    places: EntityPlaces,
    /// What the Routers of the faces past the dial role's stage their chains as: a face's read slot
    /// is made at its place's first face or its group's join (`direct`'s `make_face_row`), its
    /// Router over this, as the open made the dial role's. Where a link's fragments rejoin in the
    /// link's own buffers (`reassembly-router` off), what every link's receive claims them of.
    #[cfg(any(
        feature = "listen",
        feature = "group",
        not(feature = "reassembly-router")
    ))]
    face_chains: ChainSource,
    /// The session's gossip (`gossip::SessionGossip`), told of each face as it comes up and goes
    /// and of each OAM a face reads, and what it answered, carried out by the session's turn:
    /// `None` for a session that does not gossip.
    #[cfg(feature = "gossip")]
    gossip: Option<gossip::SessionGossip>,
    /// When the engine's router next ticks, on the session's clock in microseconds: a due of the
    /// session's own entry (`Core::quiet_dues`), `u64::MAX` until a router is made, zero once it
    /// is, and moved a period on by the bookkeeping that takes each tick
    /// (`CoopEngine::router_turn`).
    #[cfg(feature = "router")]
    router_tick_us: u64,
    /// The sockets the session answers Scouts by (`scout_answer`), read by the session's read
    /// beside its links: `None` for a session that answers none.
    #[cfg(feature = "scout-answer")]
    scout_answer: Option<crate::scout_answer::ScoutAnswer>,
}

/// The session's state under its one lock, in two owners: the engine's half ([`EngineHalf`]: the
/// links and what they run on, the config, the policies, the places) and the session's
/// ([`SessionState`]: what the session declared and asked), each borrowed apart, then what is
/// held only to be dropped in its order after both, the arena last. Laid out as declared
/// (`repr(C)`), the engine's half first, which its small fields lead (see [`EngineHalf`]).
#[repr(C)]
struct Core<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    /// Everything of the engine that is not the session ([`EngineHalf`]): first, so a link is let
    /// go of before the tables and keys its declarations name.
    engine: EngineHalf<L, C, Abi>,
    /// What the session declared and asked, and the round its deliveries go through.
    session: SessionState<FaceRec<C, L, Abi>, Abi>,
    /// The allocation of the place of the ABI's handle where the tables take their memory on use:
    /// it stands while the engine does, as the arena's place does. Held for its drop alone.
    #[cfg(wz_on_use)]
    _handle: Option<OwnHandle>,
    /// The admission the session's links ask while their handshakes run, which each link's lease
    /// and the transport reach by handles that count nothing: after the transport, the state and
    /// the tasks, which hold every lease, and before the arena it lies in. Held for its owner's
    /// drop alone.
    #[cfg(all(feature = "link-admission", not(wz_on_use)))]
    _admission: Placed<Admission<C>>,
    /// See the form of a build without `tables-on-use`: where the tables take their memory on use,
    /// the admission lies in an allocation of its own, which its owner gives back after it drops
    /// the admission where it lies.
    #[cfg(all(feature = "link-admission", wz_on_use))]
    _admission: OwnPlaced<Admission<C>>,
    /// The state the places of the session's own values and its keys lie in (`StateHold`): the
    /// region, which holds its registry too (`crate::region`), or the session's own state where
    /// its tables take their memory on use. After the session's state, whose handle of the registry
    /// drops it in place, and every table that keeps a key in it. Held for its owner's drop alone:
    /// the session reaches the state through those handles.
    _state: StateHold<FaceRec<C, L, Abi>, Abi>,
    /// The memory the open reserved for what the session's limits size (`crate::arena`). Last,
    /// so every table lent from it is dropped before it gives its memory back. None where the
    /// tables take their memory on use.
    #[cfg(not(wz_on_use))]
    arena: SessionArena,
}

/// The session's part of [`Core`]: the tables of what it declared and asked, over every link, in
/// the parts this engine keeps ([`CoopSession`]).
type SessionState<Rec, Abi> = wz_session_core::session_state::SessionState<CoopSession<Rec, Abi>>;

/// The engine's record of each face as the face's place of the session's table of faces holds it
/// beside the face's row (`SessionParts::Faces`): the face's link and its dial's row, or none
/// while the place holds a row and no face.
type FaceRec<C, L, Abi> =
    wz_runtime_coop::faces::TablePlace<Face<C, L, Abi>, <L as SessionLinks<LinkCount>>::Dial>;

/// Each face's node, read off what its link said of its peer as it came up (`Face::facts`): what
/// a write filter addressed to one node counts the faces by (`Core::peers`).
#[cfg(feature = "publish-target")]
impl<C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks> registry::FaceNodes
    for FaceTable<FaceRec<C, L, Abi>>
{
    fn names(&self, face: FaceId, node: &[u8]) -> bool {
        self.placed().any(|(_, place)| {
            place.row.id == face
                && place
                    .face
                    .facts(place.row)
                    .and_then(|facts| facts.peer.as_ref())
                    .is_some_and(|zid| wz_session_core::peer_target::names_node(node, zid))
        })
    }
}

/// The node at the far end of face `face`'s link, as the link's handshake named it: what a
/// message the face carried states as its link's peer (`wz_session_core::link_peer`). None for a
/// face the table holds no more and for one whose peer said nothing of itself, a group's face
/// among them, which no one node is at the far end of.
#[cfg(feature = "link-peer")]
fn link_peer_of<C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks>(
    faces: &FaceTable<FaceRec<C, L, Abi>>,
    face: registry::HeldFace,
) -> Option<SessionZid> {
    let place = faces.place(face.at())?;
    if place.row.id != face.id() {
        return None;
    }
    place.face.facts(place.row)?.peer
}

/// The parts of the coop engine's session state, each `()` where the build leaves it out, the
/// table of faces holding the engine's record `Rec` of each face: named by type alone, never made.
struct CoopSession<Rec, Abi>(
    core::convert::Infallible,
    core::marker::PhantomData<fn() -> (Rec, Abi)>,
);

impl<Rec: 'static, Abi: EngineCallbacks> SessionParts for CoopSession<Rec, Abi> {
    type App = AppStore<Abi>;
    type Faces = FaceTable<Rec>;
    type Departed = registry::Departed;
    type Callbacks = CoopRows<Abi>;
    type Storage = RowPolicy;
    type Keys = KeyStore;
    /// Where a face coming up or going down is reported (`connectivity`).
    #[cfg(feature = "connectivity")]
    type Watchers = Placed<FacePlane>;
    #[cfg(not(feature = "connectivity"))]
    type Watchers = ();
    /// The program's watches of what the peers declare: the owner of the watches placed in the
    /// session's state where the build has them, nothing where it has not.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    type DeclWatches = Placed<DeclWatches<Abi::DeclWatch>>;
    #[cfg(not(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )))]
    type DeclWatches = NoDeclWatches;
    type Delivery = RoundDelivery<Abi>;
    /// The tables hold each plane's write filters to its own bound: nothing is kept apart.
    type Entities = ();
    #[cfg(feature = "queryable")]
    type Queryables = Placed<QueryPlane<Abi>>;
    #[cfg(not(feature = "queryable"))]
    type Queryables = ();
    /// A get is a row of the session's tables; the legs it is asked by on each face are kept apart.
    type Gets = GetsStore;
    /// The read hands each record out as it is read, so no lane of deliveries is placed.
    type Lane = ();
    #[cfg(feature = "shared-key-ids")]
    type KeyIds = Option<SharedKeyIds>;
    #[cfg(not(feature = "shared-key-ids"))]
    type KeyIds = ();
    /// The session's own gets carry their rows' request ids (`LegRid::OfGet`): no counter apart.
    type LocalRequests = ();

    fn tables(app: &AppStore<Abi>) -> &CoopTables<Abi> {
        tables(app)
    }

    fn tables_mut(app: &mut AppStore<Abi>) -> &mut CoopTables<Abi> {
        tables_mut(app)
    }
}

/// One face of the session as its link machine keeps it: the link it holds and where the telling of
/// the session's declarations to that link's peer stands (`replay`). Its row of the session core
/// lies in the session's table of faces at the same place (`registry::FaceTable`).
struct Face<C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks> {
    link: Link<FacePlaced<C, L, Abi>, L::Dial>,
    /// The callbacks of the engine the face is a record of, whose query plane a group's records
    /// reach (`TransportFaces::Group`).
    abi: core::marker::PhantomData<fn() -> Abi>,
    /// What the face's life and its telling keep of the face beside its link (`FaceUp`).
    up: FaceUp,
    /// The link the face's last dial made until its handshake is begun, with what the dial named
    /// of the endpoint it reached beside its life's row: nothing in a build without `listen`,
    /// whose endpoint is the life's row alone. Let go of with the face's links
    /// (`Core::end_links`) or with the record.
    opened: Option<(OpenedLink<L::Pump, LinkCount>, DialNamed)>,
    /// Whether the link in `opened` is owed its handshake: its placing found the face's send place
    /// held by a send, and the read's next look, which takes the place before the session's lock,
    /// begins it (`CoopEngine::look_input`).
    #[cfg(feature = "threads")]
    handshake_owed: bool,
}

/// What a face's record keeps of the face beside its link: the telling of the session's
/// declarations to the link's peer and what the link said of its peer, under the session's lock.
/// None of it is the link's send place or its dial; what the face's life left of its link is the
/// place's (`wz_session_core::face_table::FaceUp`).
struct FaceUp {
    replay: Replay,
    /// What the link said of its peer when it came up, while it is up (`bring_up`).
    facts: Option<UpFacts>,
    /// The rate limits of the session's ingress rules as this face's link runs them, each rule's
    /// last admitted instant its own (`ingress::IngressRules::rate_admits`): made when the link
    /// hands its first record and let go of with the link, as upstream makes a downsampler for
    /// each transport.
    #[cfg(feature = "access-downsampling")]
    ingress_rate: Option<wz_router_core::interceptor::InterceptorChain>,
}

impl FaceUp {
    /// What a face keeps beside a link nothing has told yet.
    fn new() -> Self {
        Self {
            replay: Replay::idle(),
            facts: None,
            #[cfg(feature = "access-downsampling")]
            ingress_rate: None,
        }
    }
}

impl<C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks> Face<C, L, Abi> {
    /// Build the record of a face that holds `link` in `place`, which is overwritten without
    /// dropping what it held, and lend it: nothing told of its link yet. The face's row is made
    /// apart, at the same place of the session's table of faces (`registry::make_place`).
    ///
    /// # Safety
    /// Nothing else reaches `place`.
    unsafe fn build_in(
        place: &mut core::mem::MaybeUninit<Self>,
        link: Link<FacePlaced<C, L, Abi>, L::Dial>,
    ) -> &mut Self {
        let at = place.as_mut_ptr();
        // A field added to the face and not written below would be read uninitialised. This names
        // every field with no `..`, so adding one without naming it here (and so without writing
        // it below) does not compile.
        let _every_field_is_written = |face: &Self| {
            let Self {
                link: _,
                abi: _,
                up: _,
                opened: _,
                #[cfg(feature = "threads")]
                    handshake_owed: _,
            } = face;
        };
        // SAFETY: `at` is valid for writes of a `Self`, and each field is written once through a
        // pointer to it. The list above names every field, so the face is whole when it is lent,
        // for as long as `place` is.
        unsafe {
            core::ptr::addr_of_mut!((*at).link).write(link);
            core::ptr::addr_of_mut!((*at).abi).write(core::marker::PhantomData);
            core::ptr::addr_of_mut!((*at).up).write(FaceUp::new());
            core::ptr::addr_of_mut!((*at).opened).write(None);
            #[cfg(feature = "threads")]
            core::ptr::addr_of_mut!((*at).handshake_owed).write(false);
            &mut *at
        }
    }

    /// Let go of the link the face's last dial made, with any handshake owed it.
    fn let_go_opened(&mut self) {
        self.opened = None;
        #[cfg(feature = "threads")]
        {
            self.handshake_owed = false;
        }
    }

    /// What the face's link said of its peer when it came up, while the link is up and its
    /// session stands: what is read of a face that stands. The read that steps the one link
    /// itself marks a session it saw end as it looks (`Core::end_closed_facts`), as the session
    /// lies in a place that read may hold.
    fn facts(&self, row: &registry::RowHold) -> Option<&UpFacts> {
        self.up
            .facts
            .as_ref()
            .filter(|_| self.up(row).is_some())
            .and_then(UpFacts::standing)
    }
}

/// What a face's link said of its peer when it came up, copied into the face's record by the one
/// holder of the link then (`bring_up`): none of it changes while the link lives, and a read of
/// it under the session's lock must not lend the link, which the face's own read may hold. Kept
/// until the link is lost, so the loss is told by it, and read as standing while the link's
/// session is (`Face::facts`).
struct UpFacts {
    /// The zid the link's peer announced.
    peer: Option<SessionZid>,
    /// The role the link's peer announced, as the wire numbers it.
    whatami: Option<u8>,
    /// The region bound the link's peer announced on its Open, which places it for the gossip of
    /// the session (`gossip`) and in the region the admin space reports it in (`admin-space`).
    #[cfg(any(feature = "gossip", feature = "admin-space"))]
    remote_bound: Option<wz_session_core::extbound::Bound>,
    /// Whether the link's peer and this session meet as the peer hat's two north-bound peers
    /// (`SessionLinkActions::meets_remote_as_peer_hat`), `None` for a peer whose role never
    /// arrived: what decides whether the link's replay is ended with the `DeclareFinal` of the
    /// initial interest, which a build that listens or answers Interests sends, and whether the
    /// peer's own initial declarations end with one (`wz_capi_port::LinkFacts::synced`).
    #[cfg(any(wz_initial_final, feature = "link-facts"))]
    peer_hat: Option<bool>,
    /// Whether the link's establishment had this session answer the InitSyn
    /// (`SessionLinkActions::link_accepted`): a session that takes no link off a port dials all.
    #[cfg(all(feature = "link-facts", feature = "listen"))]
    accepted: bool,
    /// The link's generation, which the queries it carries are answered under: how an answer
    /// finds its link without a lend of it.
    #[cfg(feature = "queryable")]
    generation: u64,
    /// Whether a step of the link was seen to end its session: the face no longer stands.
    ended: bool,
    /// The face's first row as its watchers are told it (`FaceLinkRow::first_of_actions`): a
    /// face of this engine holds one link, so it is the face's one row.
    #[cfg(feature = "connectivity")]
    row: Option<FaceLinkRow>,
    /// The names of the link's ends the row names, as they were read with it: the face's record
    /// takes them as it keeps these facts (`Core::bring_up_with`), the one holder of them after.
    #[cfg(feature = "connectivity")]
    names: EndNames,
}

impl UpFacts {
    /// What `actions`, a link's whose handshake completed, say of its peer, through whichever
    /// handle on them the caller holds; the link's generation is the caller's to add
    /// (`Self::under`).
    fn of_actions<C: ClockSource + 'static, D: ?Sized + DynSink>(
        actions: &LinkActions<C, D>,
    ) -> Self {
        // With the face's row the peer's facts are read several times over (the row reads them
        // again): every one in one hold of the session's facts, which each read below shares.
        #[cfg(feature = "connectivity")]
        let peer = actions.peer_facts();
        // Without it two or three are read, each by its own door, the one body the session's
        // other readers share: a hold that copies every fact would be a body of its own, larger
        // than the holds it saves.
        #[cfg(not(feature = "connectivity"))]
        let peer = wz_session_core::session_actions::PeerFacts {
            zid: actions.peer_session_zid(),
            whatami: actions.peer_whatami_wire(),
            #[cfg(any(feature = "gossip", wz_initial_final))]
            remote_bound: actions.peer_remote_bound(),
            ..Default::default()
        };
        #[cfg(feature = "connectivity")]
        let mut names = EndNames::default();
        #[cfg(feature = "connectivity")]
        let row = FaceLinkRow::first_of_actions(actions, &peer, &mut names);
        Self {
            peer: peer.zid,
            whatami: peer.whatami,
            #[cfg(any(feature = "gossip", feature = "admin-space"))]
            remote_bound: peer.remote_bound,
            #[cfg(any(wz_initial_final, feature = "link-facts"))]
            peer_hat: actions.meets_as_peer_hat(&peer),
            #[cfg(all(feature = "link-facts", feature = "listen"))]
            accepted: actions.link_accepted(),
            #[cfg(feature = "queryable")]
            generation: 0,
            ended: false,
            #[cfg(feature = "connectivity")]
            row,
            #[cfg(feature = "connectivity")]
            names,
        }
    }

    /// These facts, of a link whose queries are answered under `generation`.
    #[cfg(feature = "queryable")]
    fn under(self, generation: u64) -> Self {
        Self { generation, ..self }
    }

    /// These facts, the names of the link's ends they were read with handed into `names`, the
    /// face's table of texts, which holds them from here on.
    #[cfg(feature = "connectivity")]
    fn names_into(mut self, names: &mut EndNames) -> Self {
        *names = core::mem::take(&mut self.names);
        self
    }

    /// Which end opened the link: the establishment it ran says, where the session listens.
    #[cfg(feature = "link-facts")]
    fn role(&self) -> wz_capi_port::LinkRole {
        #[cfg(feature = "listen")]
        if self.accepted {
            return wz_capi_port::LinkRole::Accepted;
        }
        wz_capi_port::LinkRole::Dialled
    }

    /// These facts, while the session they were read off stands.
    fn standing(&self) -> Option<&Self> {
        (!self.ended).then_some(self)
    }

    /// The face's row among the faces that stand: one whose link names its ends.
    #[cfg(feature = "connectivity")]
    fn standing_row(&self) -> Option<&FaceLinkRow> {
        self.row.as_ref().filter(|row| row.links != 0)
    }

    /// The face's snapshot, as `FaceSnapshot::of_actions` reads it off the link: its row, its
    /// texts read from `texts`, and what `link`, read off the link as the snapshot is made, says
    /// beyond it.
    #[cfg(feature = "connectivity")]
    fn snapshot<T: RowTexts + ?Sized>(
        &self,
        link: &SnapshotFacts,
        texts: &T,
    ) -> Option<FaceSnapshot> {
        let row = self.row.as_ref()?;
        let mut face = FaceSnapshot::of_face_row(row);
        face.links
            .extend(LinkSnapshot::of_row_with(row, texts, link));
        Some(face)
    }
}

impl<C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks> FaceRecord<LinkCount>
    for Face<C, L, Abi>
{
    type Placed = FacePlaced<C, L, Abi>;
    type Pump = L::Pump;
    type Dial = L::Dial;
    type Row = registry::RowHold;
    type Told = registry::Told;

    fn id(&self, row: &registry::RowHold) -> Option<FaceId> {
        Some(row.id)
    }

    fn link(&self) -> &Link<FacePlaced<C, L, Abi>, L::Dial> {
        &self.link
    }

    fn link_mut(&mut self) -> &mut Link<FacePlaced<C, L, Abi>, L::Dial> {
        &mut self.link
    }

    fn life<'a>(&'a self, row: &'a registry::RowHold) -> Option<&'a UnicastLink> {
        Some(&row.life)
    }

    fn life_mut<'a>(&'a mut self, row: &'a mut registry::RowHold) -> Option<&'a mut UnicastLink> {
        Some(&mut row.life)
    }

    /// A departure is held only where the session's watchers of its faces are told them.
    #[cfg(feature = "connectivity")]
    fn owes_departure(&self, told: &registry::Told) -> bool {
        told.owes_departure()
    }
}

/// The key of the row of the table of groups the group whose face lies at place `at` of `faces`
/// holds: the place's kind says it is a group's, and the place names its row
/// (`group::GroupTable::key_at`). No face record is read: a group's place holds none.
#[cfg(feature = "group")]
fn group_key_at<C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks>(
    faces: &FaceTable<FaceRec<C, L, Abi>>,
    groups: &group::GroupTable<SinkOf<L>, C, GroupOf<L>, Abi>,
    at: usize,
) -> Option<group::GroupKey> {
    (faces.kind(at)? == FaceKind::Group)
        .then(|| groups.key_at(at))
        .flatten()
}

/// The group whose face lies at place `at` of `faces`, read in `groups` by the row its place names
/// (`group_key_at`): borrowed as `groups` is, so the face table is free again once it is found
/// (`group`).
#[cfg(feature = "group")]
fn group_at<'g, C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks>(
    faces: &FaceTable<FaceRec<C, L, Abi>>,
    groups: &'g group::GroupTable<SinkOf<L>, C, GroupOf<L>, Abi>,
    at: usize,
) -> Option<&'g GroupFace<SinkOf<L>, C, GroupOf<L>, Abi>> {
    groups.group(group_key_at(faces, groups, at)?)
}

/// [`group_at`], to change the group (`group`).
#[cfg(feature = "group")]
fn group_at_mut<'g, C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks>(
    faces: &FaceTable<FaceRec<C, L, Abi>>,
    groups: &'g mut group::GroupTable<SinkOf<L>, C, GroupOf<L>, Abi>,
    at: usize,
) -> Option<&'g mut GroupFace<SinkOf<L>, C, GroupOf<L>, Abi>> {
    let key = group_key_at(faces, groups, at)?;
    groups.group_mut(key)
}

// Its one caller adds a face taken beside the dial role's (`faces_added`).
#[cfg(feature = "listen")]
impl<C: ClockSource + 'static, L: CoopLinks, Abi: EngineCallbacks> Face<C, L, Abi> {
    /// Build the record of the face that holds `link` in `place`, the free place of the faces'
    /// table it keeps ([`VacantPlace::fill`]), and lend it, as `Self::build_in` builds a face.
    ///
    /// # Safety
    /// As [`Self::build_in`]'s.
    ///
    /// [`VacantPlace::fill`]: wz_runtime_coop::faces::VacantPlace::fill
    unsafe fn make_in(
        place: &mut core::mem::MaybeUninit<Self>,
        link: Link<FacePlaced<C, L, Abi>, L::Dial>,
    ) -> &mut Self {
        // SAFETY: the caller's contract.
        unsafe { Self::build_in(place, link) }
    }
}

/// The times the life of each link of a session opened with `config` is counted in: a dial and
/// its handshake by the open's timeout, an accepted link's handshake by the acceptor's.
fn link_times<E>(config: &CoopConfig<E>) -> LinkTimes {
    LinkTimes {
        open_timeout_ms: config.open_timeout_ms,
        redial_ms: config.redial_ms,
        dial_look_ms: DIAL_LOOK_MS,
        accept_timeout_ms: config.timeouts.accepting_inactivity_ms,
        open_retry: config.persistence.connect,
        pace: config.persistence.connect_pace,
    }
}

/// One link's half of the session: the actions that send over it. The task that runs the link,
/// the link itself and its owner's waits for it are the driver's (`Wire`).
struct LinkSession<C: ClockSource + 'static, D: ?Sized + DynSink> {
    actions: LinkHandle<C, D>,
}

impl<C: ClockSource + 'static, D: ?Sized + DynSink> FaceSession for LinkSession<C, D> {
    fn established(&self) -> bool {
        self.actions.handshake_completed()
    }

    /// The zid the link's peer announced, or the one its admission was asked about when the link
    /// was refused before it took the Init that carried it
    /// (`SessionLinkActions::link_admission_node`). A session that does not listen keeps no face
    /// for a node apart from its dial, and asks none.
    fn node(&self) -> Option<SessionZid> {
        #[cfg(feature = "listen")]
        {
            self.actions
                .peer_session_zid()
                .or_else(|| self.actions.link_admission_node())
        }
        #[cfg(not(feature = "listen"))]
        {
            None
        }
    }

    // The side the link's establishment says this node took (`SessionLinkActions::link_accepted`).
    #[cfg(feature = "listen")]
    fn dialled(&self) -> bool {
        !self.actions.link_accepted()
    }

    #[cfg(all(feature = "listen", feature = "transport-multilink"))]
    fn joins(&self) -> bool {
        self.actions.multilink_negotiated()
    }

    fn end(&self) {
        self.actions.send_close_with_reason(CloseReason::Generic);
    }

    fn close_reason(&self) -> Option<CloseReason> {
        self.actions.close_reason()
    }

    fn end_cause(&self) -> wz_session_core::link::LinkCause {
        self.actions.end_cause()
    }

    #[cfg(feature = "resource-snapshot")]
    fn message_reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        self.actions.message_reading()
    }

    // The face's one link: no build of this engine aggregates links.
    #[cfg(feature = "link-facts")]
    fn lost_frames(&self) -> Option<u64> {
        self.actions.link_lost_frames_at(0)
    }
}

impl<C: ClockSource + 'static, D: ?Sized + DynSink> TransportSession<C, SessionLock, D>
    for LinkSession<C, D>
{
    fn actions(&self) -> &LinkHandle<C, D> {
        &self.actions
    }
}

/// One link of the session: its session half ([`LinkSession`]) and what the driver holds of it,
/// the link's facts read through a reference on the link.
type Wire<C, D> = wz_runtime_coop::faces::Wire<LinkSession<C, D>, FaceEnd, LinkCount>;

/// [`Wire`] of a link of the stack `L`.
type WireOf<C, L> = Wire<C, SinkOf<L>>;

/// [`LinkTx`] of the links of the stack `L`.
type LinkTxOf<'a, C, L> = LinkTx<'a, C, SinkOf<L>>;

/// Hand `tell` the send part of `group` as `tx`, what an operation holds of the faces' places,
/// reaches it where the read steps each face itself: through the group's row's send place
/// (`direct::FaceTx::tell_group`), behind the hold's table of the faces it keeps, which names no
/// stack's type.
#[cfg(feature = "group")]
fn through_group<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    group: &GroupFace<SinkOf<L>, C, GroupOf<L>, Abi>,
    tx: LinkTxOf<'_, C, L>,
    tell: impl FnOnce(&dyn group::GroupPush),
) {
    tx.tell_group(group.at(), tell);
}

/// What an operation that holds a face's send place sends through under the session's lock,
/// taken inside that place (`CoopEngine::live_on_link`): the face held and its wire, while the
/// place holds one; every other face is reached by a try of its own place.
type LinkTx<'a, C, D> = direct::FaceTx<'a, C, D>;

/// The link of a face of a session over `L`, for an engine of callbacks `Abi`, as a read of the
/// session reaches it: a view of the face's row, which lies apart from the session's state where
/// the read steps the one link itself (`direct`). Every send of the session on a face lends the
/// link's session through it (`send_on`).
type FaceLink<'w, C, L, Abi> = direct::DirectWire<'w, L, C, Abi>;

/// What the session's record of a face keeps of the link placed in the face's row
/// (`direct::DirectPlaced`).
type FacePlaced<C, L, Abi> = direct::DirectPlaced<L, C, Abi>;

/// A lend of a face's link that found it held. Never so where the caller holds what an operation
/// holds and the build writes no plan (`CoopEngine::live_on_link`): the dial role's place where it
/// is the only face, or, on the one thread of a build that takes more faces, the session's lock
/// alone, under which it tries each face's place as it sends to it, whether the faces share that
/// lock as their one place (`wz_one_send_place`) or each keeps its own, and that thread holds none
/// of them while it holds the session. A debug build fails on it; a release build owes the send's
/// debt, as any other form does. The take that decides a publish holds no face's
/// place, so a publish's leg or an operation that waits for the lock may hold the one it tries: it
/// reads a held place as a link not lent ([`send_through`]). A question that take asks of the
/// faces' links is no send and may find one held as well (`ask_through`).
#[inline(always)]
fn found_held<U>(lent: &Lend<U>) {
    debug_assert!(
        !matches!(lent, Lend::Held),
        "a send on a face's link found it held"
    );
}

/// Send `send` over the link `wire` holds, where each face's record holds its link: the link's
/// session is lent to it in place, under the session's lock with the caller
/// ([`LendsSession::try_session`]). `send` reads the session's state it was made under, its
/// tables among them, on the calling thread the lend runs it on, and keeps no handle on a cell of
/// the link or of the session, so it is carried into the lend as that thread's own
/// (`OnThisThread`). `Some` with whether the link took it; `None` while the link holds no
/// session. A step of the link that answers yes or no (a batch's, or how the link names a key) is
/// lent through it too.
#[inline(always)]
fn send_on<C: ClockSource + 'static, D: ?Sized + DynSink>(
    wire: &impl LendsSession<Session = LinkSession<C, D>>,
    send: &dyn SendTo<C, D>,
) -> Option<bool> {
    let lent = lend_on(wire, send);
    found_held(&lent);
    lent_took(lent)
}

/// Whether the link a try lent took the send; `None` where the try lent no link.
#[inline(always)]
fn lent_took(lent: Lend<bool>) -> Option<bool> {
    match lent {
        Lend::Lent(took) => Some(took),
        Lend::Held | Lend::Empty => None,
    }
}

/// The lend of the session of the link `wire` holds to `send`, by a try that waits for nothing
/// ([`LendsSession::try_session`]): what `send_on` and `ask_through` read their answer from.
// Out of line and over `dyn`: one body lends a link for every send of the session.
#[inline(never)]
fn lend_on<C: ClockSource + 'static, D: ?Sized + DynSink>(
    wire: &impl LendsSession<Session = LinkSession<C, D>>,
    send: &dyn SendTo<C, D>,
) -> Lend<bool> {
    let send = OnThisThread(send);
    wire.try_session(move |session| send.get().send_to(&session.actions))
}

/// How the session of a face's link ends where the read steps the one link itself: as the read's
/// last step of it said (`direct`). A link that runs as a task ends with it (`RoundEnd`).
type FaceEnd = direct::DirectEnd;

/// Sleep `ms` milliseconds: what a read's wait with nothing to wait on does
/// ([`IdleWait::wait`]).
fn sleep_ms(ms: u32) {
    os::sleep_ms(ms.into());
}

/// One of the session's own entities whose callback the program registered, as a row of the
/// session's tables holds it: the tables' row keeps the entity's id, its key, the declaration its
/// key is named by and what its retraction names, and this everything else the session knows of
/// it, its callback among it. The entity is that one row (`docs/c-abi-architecture.md`, P1), and so
/// is its callback's life (P11): a call is begun on the row's latch with the session held and made
/// after it, and an undeclared row is let go of by whoever sees its last call end. One record for
/// every kind, which is the callback it keeps (`S`) and what that callback is shown beside what it
/// is handed (`A`): a subscriber's ([`SubscriberRow`]), a queryable's, a liveliness subscriber's,
/// a get's. What it keeps of the ABI's key (`K`) is a [`KeyAnchor`] for a declared entity and
/// nothing for a get, which the program names by no key of its own.
pub(crate) struct LatchedRow<S, A = (), K = KeyAnchor> {
    /// What the ABI's key kept alive (an object of the ABI's), let go of with the row, with no
    /// lock of the session held: the declarations the key and the retraction name are the tables'
    /// row's to hold.
    _anchor: K,
    /// The program's callback, called where the row lies: the tables lend their rows from the
    /// session's arena and never move one.
    sink: S,
    /// What the callback is shown beside what it is handed: for a subscriber's, whether it sees
    /// each sample's timestamp (`entity-timestamp-opt-in`); for a get's, that and how it ended
    /// (`get::GetShown`); nothing for the other kinds. A field of the row and not of the
    /// callback's, so the row is laid out as one record.
    shown: A,
    /// How many calls of the callback run, and whether the entity was undeclared.
    latch: Latch,
}

/// What a queryable's or a liveliness subscriber's callback is shown, made with no state of its
/// own: nothing, or what ties a liveliness subscriber to a column ([`LivelinessShown`]).
#[cfg(any(feature = "queryable", feature = "liveliness"))]
pub(crate) trait PlainShown: Default {}

#[cfg(any(feature = "queryable", feature = "liveliness"))]
impl PlainShown for () {}

/// A build without columns, or one that walks a side row's changes by its route where it hands the
/// call, shows a liveliness subscriber's callback nothing.
#[cfg(feature = "liveliness")]
pub(crate) type LivelinessShown = ();

#[cfg(any(feature = "queryable", feature = "liveliness"))]
impl<S, A: PlainShown> LatchedRow<S, A> {
    /// An entity keeping `anchor`, calling `sink`: a queryable's or a liveliness subscriber's.
    #[cfg(any(feature = "queryable", feature = "liveliness"))]
    pub(crate) fn new(anchor: KeyAnchor, sink: S) -> Self {
        Self {
            _anchor: anchor,
            sink,
            shown: A::default(),
            latch: Latch::new(),
        }
    }
}

// What a subscriber's callback is shown beside what it is handed: whether it sees each sample's
// timestamp, and, where the build holds columns, the machine its callbacks share.
#[cfg(feature = "advanced")]
use column::SubscriberShown;
/// Whether a subscriber's callback sees each sample's timestamp.
#[cfg(not(feature = "advanced"))]
type SubscriberShown = bool;

/// One of the session's own subscribers: its callback, and what the callback is shown.
pub(crate) type SubscriberRow<Abi> =
    LatchedRow<<Abi as wz_session_core::callbacks::AbiCallbacks>::Sample, SubscriberShown>;

impl<S: PortSample> LatchedRow<S, SubscriberShown> {
    /// A subscriber keeping `anchor`, handing what it hears to `sink`, the timestamp shown when
    /// `expose`.
    // Out of line: measured smaller apart from the declaration that builds the row.
    #[inline(never)]
    pub(crate) fn new(anchor: KeyAnchor, sink: S, expose: bool) -> Self {
        #[cfg(feature = "advanced")]
        let shown = SubscriberShown::new(expose);
        #[cfg(not(feature = "advanced"))]
        let shown = expose;
        Self {
            _anchor: anchor,
            sink,
            shown,
            latch: Latch::new(),
        }
    }

    /// Whether the callback sees each sample's timestamp.
    fn exposes(&self) -> bool {
        #[cfg(feature = "advanced")]
        {
            self.shown.exposes()
        }
        #[cfg(not(feature = "advanced"))]
        {
            self.shown
        }
    }

    /// Hand `sample` to the callback: the one place a sample is handed to a subscriber's
    /// callback. The sample is lent as it lies to every subscriber; the sink leaves out a timestamp
    /// its callback is not to see. Whether a call begun before an undeclaration still hands it is
    /// the call's to say (`SubscriberCall`).
    fn hand(&self, sample: &SampleRef<'_>) {
        // A row whose callbacks share a machine is handed its samples by the machine's walk alone
        // (`CoopEngine::walk_kept`), never by its callback.
        #[cfg(feature = "advanced")]
        if self.column().is_some() {
            return;
        }
        self.sink.hand(sample, self.exposes());
    }
}

// A call reads its row where it lies, so the rows lie apart from the tables, where no table moves
// them and the dispatch reads them only through a shared borrow.
const _: () = assert!(
    <RowPolicy as wz_session_core::bounded::Storage>::ROWS_STAY_APART,
    "the session's tables keep their rows apart from themselves and never move one"
);

// A delivery ends a call with no lock of the session held; a target whose latch is ended only with
// the tables held has no atomic read-modify-write of a word, and so no `Arc` this engine is built on.
const _: () = assert!(
    !Latch::ENDS_HELD,
    "a call of a subscriber's callback ends with no lock held"
);

/// A call of an entity's callback, begun on its row's latch: where the row lies.
pub(crate) struct RowCall<S, A = (), K = KeyAnchor>(NonNull<LatchedRow<S, A, K>>);

/// How the end of a call left its row ([`RowCall::finish`]), for its ender to act on with no lock
/// held.
#[must_use = "the last call of a retired row lets it go or wakes the undeclaration that waits"]
pub(crate) enum CallEnd {
    /// The row stands, or another call of it still runs.
    Running,
    /// The last call of a row retired with no undeclaration waiting for it: the ender lets the
    /// row go, found by where it lies (`SessionTables::release_entity_over` and its kin).
    LetGo(NonNull<u8>),
    /// The last call of a row an undeclaration waits for: the ender wakes it, and the row is that
    /// undeclaration's to let go of.
    Joined,
}

impl<S, A, K> RowCall<S, A, K> {
    /// End the call, as its row's latch tells the end ([`Finish`]).
    ///
    /// # Safety
    ///
    /// The row lies where the call began (the tables never move a row) and keeps its slot until
    /// its last call ended, which this one is not yet; a call ends with no lock held.
    #[inline]
    unsafe fn finish(self) -> CallEnd {
        // SAFETY: the caller's.
        match unsafe { self.0.as_ref() }.latch.finish() {
            Finish::Running => CallEnd::Running,
            // The row is retired and keeps its slot until its ender gives it back by this place.
            Finish::Last => CallEnd::LetGo(self.0.cast()),
            Finish::Joined => CallEnd::Joined,
        }
    }
}

impl<M: MatchingCallback> ListenerRow<M> {
    /// A matching listener calling `sink`: its row keeps nothing of a key, as it has none.
    fn listening(sink: M) -> Self {
        Self {
            _anchor: (),
            sink,
            shown: (),
            latch: Latch::new(),
        }
    }
}

impl<M: MatchingCallback> RowCall<M, (), ()> {
    /// Tell the listener's callback `matching`; its caller ends the call, by the one end every
    /// kind's call shares in the hand-out.
    fn tell(&self, matching: bool) {
        // SAFETY: the row lies where the call began until its last call ended, and this one has
        // not; nothing writes a row's sink after it is declared.
        MatchingCallback::tell(&unsafe { self.0.as_ref() }.sink, matching);
    }
}

/// What a row's callback is shown, told as the row is retired, where it still lies: the tables
/// move a retired row out of its slot to let it go, so what the shown part is listed by where it
/// lies is taken off that list here (a get's token link, `get::GetShown`). Nothing, for the rest.
pub(crate) trait RowShown {
    /// The row is retired where it lies, under the session's lock, and leaves its slot after.
    #[inline]
    fn retired(&self) {}
}

impl RowShown for () {}

#[cfg(not(feature = "advanced"))]
impl RowShown for bool {}

impl<S, A: RowShown, K> RowCallback for LatchedRow<S, A, K> {
    type Call = RowCall<S, A, K>;

    const READS_ROW_IN_PLACE: bool = true;

    #[inline]
    fn begin(&self) -> Option<RowCall<S, A, K>> {
        self.latch.begin().then(|| RowCall(NonNull::from(self)))
    }

    #[inline]
    unsafe fn end(call: RowCall<S, A, K>) -> bool {
        // SAFETY: the caller's: the row has not moved since the call began and is still in its
        // table, which keeps it until its last call ended.
        unsafe { call.0.as_ref() }.latch.end()
    }

    #[inline]
    fn retire(&self) -> bool {
        self.shown.retired();
        self.latch.retire()
    }

    #[inline]
    fn drained(&self) -> bool {
        self.latch.drained()
    }

    #[inline]
    fn join(&self) -> Option<&wz_session_core::row_callback::CallLatch> {
        RowLatch::join(&self.latch)
    }

    #[inline]
    fn running(&self) -> bool {
        RowLatch::running(&self.latch)
    }
}

/// A call of a subscriber's callback the session began under its lock and a delivery makes after
/// it: where its row lies, and nothing else, since the row whose last call it ends is found by
/// where it lies and not by a handle. Neither copied nor dropped unended: each is ended once
/// ([`Self::end`]), or its row would keep its slot for good.
#[must_use = "a call is ended, or its row is never let go of"]
pub(crate) struct SubscriberCall<S> {
    call: RowCall<S, SubscriberShown>,
}

impl<S: PortSample> SubscriberCall<S> {
    /// `call`, begun on a subscriber's row.
    pub(crate) fn new(call: RowCall<S, SubscriberShown>) -> Self {
        Self { call }
    }

    /// Hand `sample` to the row's callback, unless the subscriber was undeclared since the call
    /// was begun: a call the round or a plane owes is made at a time of its own after the lock that
    /// began it, so an undeclaration made meanwhile says the program wants nothing more of it.
    #[cfg(feature = "queryable")]
    #[inline]
    pub(crate) fn hand(&self, sample: &SampleRef<'_>) {
        // SAFETY: the row lies where the call began until its last call ended, and this one has
        // not; nothing writes a row's sink or its timestamp choice after it is declared.
        let row = unsafe { self.call.0.as_ref() };
        if !row.latch.retired() {
            row.hand(sample);
        }
    }

    /// Hand `sample` to the row's callback, whether or not the subscriber was undeclared since the
    /// call was begun: a call pinned in the one hold of the session that read or put the sample,
    /// beside every row that hold found, each of which is handed it as zenoh-pico calls each
    /// subscription of the list it took under its lock
    /// (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_trigger_subscriptions_impl`). So a
    /// row an earlier callback of the same sample undeclared is still handed it, and the count of
    /// rows a delivery reached is the count of callbacks it called. The read that hands each record
    /// out pins its rows in the hold that reads the record (`pinned`); a build that keeps the round
    /// pins a put's own in the hold whose loopback captures their calls
    /// (`CoopEngine::publish_to_subscribers`).
    #[inline]
    pub(crate) fn hand_pinned(&self, sample: &SampleRef<'_>) {
        // SAFETY: the row lies where the call began until its last call ended, and this one has
        // not; nothing writes a row's sink or its timestamp choice after it is declared.
        unsafe { self.call.0.as_ref() }.hand(sample);
    }

    /// The row the call was begun on, which stands until the call ends: a pinned call of a row
    /// whose callbacks share a machine is walked through the row's column, not handed the sample.
    #[cfg(feature = "advanced")]
    pub(crate) fn row(&self) -> &LatchedRow<S, SubscriberShown> {
        // SAFETY: the row lies where the call began until its last call ended, and this one has
        // not.
        unsafe { self.call.0.as_ref() }
    }

    /// End the call: what its ender does of the row, the last call of an undeclared subscriber
    /// letting it go or waking its undeclaration ([`CallEnd`]).
    #[inline]
    pub(crate) fn end(self) -> CallEnd {
        // SAFETY: the row lies where the call began (the tables never move a row, asserted above)
        // and keeps its slot until its last call ended, which this one is not yet; a call ends with
        // no lock held (asserted above).
        unsafe { self.call.finish() }
    }
}

/// What the session's dispatch hands what a row of its tables matched to: a sample, the round of
/// deliveries, which holds a call begun on a subscriber's row until a delivery makes it with no
/// lock held; a query, the queryables' plane, which holds a call begun on a queryable's row until
/// the query is handed to its callback. The session's state holds it and each dispatch borrows
/// it, so no row keeps a reference to either.
/// The round is held only where a plane tells it through the delivery: where the read runs beside
/// the program's calls, a subscriber's sample, a token, a query and a declaration watch's event.
/// The read that hands each record out as it is read hands each of them out itself, so its delivery
/// holds the queryables' plane alone, for the session's own get, or nothing.
pub(crate) struct RoundDelivery<Abi: EngineCallbacks> {
    /// The callbacks of the engine the plane's queries are handed to.
    abi: core::marker::PhantomData<fn() -> Abi>,
    #[cfg(feature = "queryable")]
    plane: PlacedRef<QueryPlane<Abi>>,
    /// What the tests count of the dispatches that borrow the delivery.
    #[cfg(test)]
    counts: registry::DispatchCounts,
}

impl<Abi: EngineCallbacks> RoundDelivery<Abi> {}

/// A read that steps its one link itself hands each peer token to the liveliness subscribers it
/// reaches itself, one row at a time with the session let go of (`TakenAhead::tokens`), so no
/// plane tells a row a token: the observer's sinks name a delivery all the same.
#[cfg(feature = "liveliness")]
impl<Abi: EngineCallbacks>
    wz_session_core::declare::liveliness_subscriber::LivelinessDelivered<
        RoundDelivery<Abi>,
        LivelinessSubscriberHandle,
    > for LivelinessRow<Abi>
{
    fn tell(
        _cx: &mut RoundDelivery<Abi>,
        _id: LivelinessSubscriberHandle,
        _row: RowAccess<'_, LivelinessRow<Abi>>,
        _sample: LivelinessSample<'_>,
    ) {
    }
}

#[cfg(feature = "queryable")]
impl<Abi: EngineCallbacks>
    wz_session_core::query::QueryDelivered<RoundDelivery<Abi>, QueryableHandle>
    for QueryableRow<Abi>
{
    fn ask(
        cx: &mut RoundDelivery<Abi>,
        _id: QueryableHandle,
        row: RowAccess<'_, QueryableRow<Abi>>,
        query: &QueryRef<'_>,
        _responder: &mut QueryResponder<'_>,
    ) {
        // A read that steps its one link itself hands each query of the link to the queryables
        // (`queries`), so only the session's own get is asked here, which hands the calls its
        // queryables begin its own view.
        cx.plane
            .arrive_own(|| QueryableCall::begin(row.row()), query);
    }
}

/// What the ABI's key `wire` names of `keyexpr`: the whole key under id 0 for a literal, else
/// the declaration and the rest of the key past it. Read before a link is lent, as the ABI's key
/// is not shared with the thread a link may be lent on.
#[cfg(feature = "query")]
fn abi_names<'a>(wire: &'a WireKey, keyexpr: &'a str) -> (ExprId, Option<&'a str>) {
    if wire.is_literal() {
        (0, Some(keyexpr))
    } else {
        wire.names_in(keyexpr)
    }
}

/// `f` on the key `keyexpr` of a get as the link of `actions` names it: by the link's key-wire
/// form, and as the ABI made it, `abi` ([`abi_names`]), for a link of the declared form.
#[cfg(all(feature = "shared-key-ids", feature = "query"))]
fn get_key_on_link<C: ClockSource + 'static, D: ?Sized + DynSink, U>(
    actions: &LinkActions<C, D>,
    keyexpr: &str,
    abi: (ExprId, Option<&str>),
    f: impl FnOnce(ExprId, Option<&str>) -> U,
) -> U {
    let (mapping_id, suffix) = get_names_on_link(actions, keyexpr, abi);
    f(mapping_id, suffix)
}

/// The id and the rest a get's key `keyexpr` goes by on the link of `actions`, `abi` for a link
/// of the declared form. Out of line, as each key-wire choice is: the gets that name a key on a
/// link call this one body, not each a copy of the choice.
#[cfg(all(feature = "shared-key-ids", feature = "query"))]
#[inline(never)]
fn get_names_on_link<'k, C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    keyexpr: &'k str,
    abi: (ExprId, Option<&'k str>),
) -> (ExprId, Option<&'k str>) {
    use wz_session_core::shared_key_ids::KeyWire;
    // Read from the choice itself, not from the wire key `wz_capi_port::wire_on_link` makes of
    // it, whose names borrow that key: the rest the choice gives is the tail of `keyexpr` the
    // wire key would cut, and a rest of none is the entry naming the whole key.
    match actions.key_wire_on_link(keyexpr) {
        KeyWire::Declared => abi,
        KeyWire::Literal | KeyWire::Shared { id: 0, .. } => (0, Some(keyexpr)),
        KeyWire::Shared { id, suffix } => (id, suffix.filter(|rest| !rest.is_empty())),
    }
}

/// A build without the shared key ids names a get's key on every link as the ABI made it.
#[cfg(all(not(feature = "shared-key-ids"), feature = "query"))]
#[inline(always)]
fn get_key_on_link<C: ClockSource + 'static, D: ?Sized + DynSink, U>(
    _actions: &LinkActions<C, D>,
    _keyexpr: &str,
    abi: (ExprId, Option<&str>),
    f: impl FnOnce(ExprId, Option<&str>) -> U,
) -> U {
    f(abi.0, abi.1)
}

/// Send `send` to the peer of the face whose record holds `wire`: through the held face's wire
/// in `tx` where `wire` lies in the face whose place the caller holds, taken before the
/// session's lock (`CoopEngine::live_on_link`), and by a try of the face's place otherwise
/// ([`send_on`]). Whether the link took it; `None` while the face's place holds no wire, or is
/// not lent. The send through the held place neither waits nor is owed. Under the take that
/// decides a publish, which holds no face's place (`FaceTx::deciding`), another holder may have
/// the place tried: the take may not wait for it under the session's lock, so the link is not
/// lent, and the caller answers for a face it could not reach.
fn send_through<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    wire: &direct::DirectWire<'_, L, C, Abi>,
    tx: LinkTxOf<'_, C, L>,
    send: &dyn SendTo<C, SinkOf<L>>,
) -> Option<bool> {
    match tx.held_wire(wire) {
        Some(held) => held.map(|held| send.send_to(&held.actions)),
        #[cfg(wz_face_places)]
        None if tx.holds_no_place() => lent_took(lend_on(wire, send)),
        None => send_on(wire, send),
    }
}

/// Whether the hold `tx` says, before any send, that no send through it reaches a link
/// ([`direct::FaceTx::lends_no_link`]): a transfer's turn reads it once and then sends nothing.
/// Where only the send itself finds it out, `false`, and each send answers `None`
/// ([`send_through`]).
#[inline(always)]
fn lends_no_link<C: ClockSource + 'static, D: ?Sized + DynSink>(tx: LinkTx<'_, C, D>) -> bool {
    tx.lends_no_link()
}

/// Ask `ask` of the link of the face whose record holds `wire` where the caller may hold none of
/// the faces' places: the take that decides a publish (`CoopEngine::put_on_faces`) asks every
/// face's link how it names the put's key while a leg of another put may hold that face's place,
/// sending on it. Through the held face's wire in `tx` where the caller holds that face's place,
/// else by a try of the place (`lend_on`). `None` while the face's place holds no wire or
/// another holds it: the question goes unanswered, and nothing may be decided on it.
#[cfg(feature = "shared-key-ids")]
fn ask_through<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    wire: &direct::DirectWire<'_, L, C, Abi>,
    tx: LinkTxOf<'_, C, L>,
    ask: &dyn SendTo<C, SinkOf<L>>,
) -> Option<bool> {
    match tx.held_wire(wire) {
        Some(held) => held.map(|held| ask.send_to(&held.actions)),
        None => match lend_on(wire, ask) {
            Lend::Lent(answer) => Some(answer),
            Lend::Held | Lend::Empty => None,
        },
    }
}

/// `f` on the actions of the link `wire` holds, lent by a try of its session that waits for
/// nothing ([`LendsSession::try_session`]): what a send reads of the link before it is made (an
/// id the link allocates). `None` while the link is not lent.
#[cfg(any(feature = "transport-stats", all(test, feature = "std")))]
fn lend_actions<C: ClockSource + 'static, D: ?Sized + DynSink, U: Send>(
    wire: &impl LendsSession<Session = LinkSession<C, D>>,
    f: impl FnOnce(&LinkActions<C, D>) -> U + Send,
) -> Option<U> {
    let lent = wire.try_session(|session| f(&session.actions));
    found_held(&lent);
    match lent {
        Lend::Lent(answer) => Some(answer),
        Lend::Held | Lend::Empty => None,
    }
}

/// `wire` as the link of `actions` names the key `keyexpr`: the link's key-wire form decides,
/// and the declared form keeps `wire` as the ABI made it (`shared-key-ids`). Only a liveliness
/// subscriber's Interest names its key by the ABI's form still, beside a get
/// (`get_key_on_link`).
#[cfg(all(feature = "shared-key-ids", feature = "liveliness"))]
#[inline(never)]
fn on_link<'w, C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    keyexpr: &str,
    wire: &'w WireKey,
) -> wz_capi_port::LinkKey<'w> {
    match wz_capi_port::wire_on_link(actions.key_wire_on_link(keyexpr)) {
        Some(linked) => wz_capi_port::LinkKey::Made(linked),
        None => wz_capi_port::LinkKey::Lent(wire),
    }
}

/// `key` as the link of `actions` names it: the link's key-wire form decides, and the declared
/// form keeps `key` as the session names it (`shared-key-ids`).
#[cfg(feature = "shared-key-ids")]
#[inline(never)]
fn key_on_link<'k, C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    key: NamedKey<'k>,
) -> NamedKey<'k> {
    actions.named_on_link(key)
}

/// A build without the shared key ids names every key on every link as the session names it.
#[cfg(not(feature = "shared-key-ids"))]
#[inline(always)]
fn key_on_link<'k, C: ClockSource + 'static, D: ?Sized + DynSink>(
    _actions: &LinkActions<C, D>,
    key: NamedKey<'k>,
) -> NamedKey<'k> {
    key
}

/// A build without the shared key ids names every key on every link as the ABI made it.
#[cfg(all(not(feature = "shared-key-ids"), feature = "liveliness"))]
#[inline(always)]
fn on_link<'w, C: ClockSource + 'static, D: ?Sized + DynSink>(
    _actions: &LinkActions<C, D>,
    _keyexpr: &str,
    wire: &'w WireKey,
) -> wz_capi_port::LinkKey<'w> {
    wz_capi_port::LinkKey::Lent(wire)
}

/// How the link of `actions` names the key `keyexpr` of an Interest that asks aggregated as
/// `aggregate` says: by the link's key-wire form, as `on_link` names the key of a put or a
/// declaration; `None` for a link of the declared form, which names it as the Interest's row does
/// (`shared-key-ids`).
#[cfg(feature = "shared-key-ids")]
#[inline(never)]
fn interest_on_link<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    keyexpr: &str,
    aggregate: bool,
) -> Option<InterestForm> {
    // The link's form reads only whether the Interest aggregates; the rest is the link's own.
    let asked = InterestForm {
        mapping_id: 0,
        suffix: None,
        aggregate,
    };
    wz_capi_port::interest_on_link(actions.key_wire_on_link(keyexpr), keyexpr, &asked)
}

/// A build without the shared key ids names the key of every Interest as its row does.
#[cfg(not(feature = "shared-key-ids"))]
#[inline(always)]
fn interest_on_link<C: ClockSource + 'static, D: ?Sized + DynSink>(
    _actions: &LinkActions<C, D>,
    _keyexpr: &str,
    _aggregate: bool,
) -> Option<InterestForm> {
    None
}

/// Send `interest` open over `actions`, for what is declared now and what is declared later,
/// naming its key as the link's key-wire form says: whether the link took it.
fn send_interest<C: ClockSource + 'static, D: ?Sized + DynSink>(
    interest: FilterInterest<'_>,
    actions: &LinkActions<C, D>,
) -> bool {
    let linked = interest_on_link(actions, interest.key, interest.aggregate);
    let (mapping_id, suffix) = match &linked {
        Some(form) => (form.mapping_id, form.suffix.as_deref()),
        None => (interest.mapping_id, interest.suffix),
    };
    actions
        .send_interest_kinds(
            u64::from(interest.id),
            wz_session_core::session_actions::InterestAsk {
                kinds: kinds(interest.kind),
                current: true,
                future: true,
                aggregate: interest.aggregate,
            },
            mapping_id,
            suffix,
        )
        .is_ok()
}

/// Where the write filter `handle` names lies among the Interests the replay tells, in the
/// filters' slot order, whether it holds an Interest or not: read while it stands, for its place
/// once it is let go of. `None` when it names none. A build that reaches no pace reads no place
/// (`replay`), so only whether it stands.
fn filter_rank<Abi: EngineCallbacks>(
    tables: &CoopTables<Abi>,
    handle: WriteFilterHandle,
) -> Option<usize> {
    let filters = tables.write_filters();
    if !ReplayPacing::REACHABLE {
        return filters.get(handle).map(|_| 0);
    }
    filters.rank_of(handle)
}

/// The write filter the matching listener `row` names owns, declared on a key with it, which goes
/// with it: read while the listener stands. `None` for a listener on an entity's filter and for
/// a row of any other kind.
#[cfg(feature = "key-matching-listener")]
fn owned_filter<Abi: EngineCallbacks>(
    tables: &CoopTables<Abi>,
    row: DeclaredRow,
) -> Option<WriteFilterHandle> {
    let listener = tables.kept_matching_listener(row.handle()?)?;
    listener.owns_filter().then(|| listener.filter())
}

/// The session's tables whose rows hold a program's callback, which its close lets go of. The one
/// table of entities holds every kind of them, so one walk of its slots lets go of each.
const CALLED_TABLES: &[DeclaredTable] = &[DeclaredTable::Subscribers];

/// Whether the session's own entities of `plane`'s kind count for a write filter or a matching
/// listener: only for one that asked them to, and where the session delivers to them locally:
/// its subscribers and its queryables in a build carrying each while `policy` turns
/// `local-subscriber` and `local-queryable` on.
fn counts_own(plane: FilterPlane, count_local: bool, policy: &SessionPolicy) -> bool {
    let delivers_locally = match plane {
        FilterPlane::Subscribers => cfg!(feature = "local-subscriber") && policy.local_subscriber(),
        FilterPlane::Queryables { .. } => {
            cfg!(feature = "local-queryable") && policy.local_queryable()
        }
    };
    delivers_locally && count_local
}

/// Whether the batch window of the link of `actions` took `step`. Out of line, so the walk over
/// the links that asks each is one loop: with the step's match inlined in it, the compiler writes
/// the walk out once per step.
#[inline(never)]
fn batch_link<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    step: BatchStep,
) -> bool {
    match step {
        BatchStep::Start => actions.batch_start(),
        BatchStep::Flush => actions.batch_flush(),
        BatchStep::Stop => actions.batch_stop(),
    }
    .is_ok()
}

/// What `step` leaves the program's batch window as: open after a start, closed after a stop,
/// and as it stood after a flush (`None`).
fn window_open(step: BatchStep) -> Option<bool> {
    match step {
        BatchStep::Start => Some(true),
        BatchStep::Flush => None,
        BatchStep::Stop => Some(false),
    }
}

/// What a get answers when its session closes while its legs are issued: the legs issued so far,
/// which the close has ended, or the close itself when it came before the first.
#[cfg(any(feature = "query", feature = "liveliness-get"))]
fn issued_so_far(issued: usize) -> Result<usize, Declined> {
    if issued == 0 {
        Err(Declined::Closed)
    } else {
        Ok(issued)
    }
}

/// What a get comes to once its legs are issued: the count of those that went out; when none
/// did, a refusal for the legs no pending table held (`unheld`), else the refusal of a leg whose
/// request no link took (`unsent`), else `0`, a get that reached nobody and is over at once.
#[cfg(feature = "query")]
pub(crate) fn get_outcome(
    issued: usize,
    unheld: usize,
    unsent: Option<Declined>,
) -> Result<usize, Declined> {
    if issued > 0 {
        return Ok(issued);
    }
    if unheld > 0 {
        return Err(Declined::TableFull);
    }
    unsent.map_or(Ok(0), Err)
}

/// The refusal of a get's leg whose request the link did not take, by the send's error: a request
/// past what the session's codec or reassembly carries is the request's own, and any other the
/// link's, which is down or did not take it now (`None`: the face's place held no link). zenoh-pico
/// answers a get whose send failed with that send's error
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_Z_CLEAN_RETURN_IF_ERR(ret, _z_unregister_pending_query(zn, qid));`).
#[cfg(feature = "query")]
pub(crate) fn unsent_refusal(why: Option<SendWireError>) -> Declined {
    match why.map(PublishError::from) {
        Some(PublishError::ExceedsCapacity) => Declined::ExceedsCapacity,
        _ => Declined::Unavailable,
    }
}

/// The deadline of a leg asked at `now_us` that waits `timeout_ms`, in milliseconds on the
/// session's clock, rounded up so a sweep that reads whole milliseconds never ends the leg before
/// its timeout. A clock of microseconds read in milliseconds leaves room past it for any timeout a
/// `u32` states, so the sum does not saturate.
#[cfg(any(feature = "query", feature = "liveliness-get"))]
fn leg_deadline_ms(now_us: u64, timeout_ms: u32) -> u64 {
    now_us.div_ceil(1000).saturating_add(u64::from(timeout_ms))
}

/// What every leg of one get is held pending with (`CoopEngine::hold_leg`): the key it was asked
/// under, the consolidation and the replies' keys its parameters state, read once for every leg,
/// whether its callback shows a reply's timestamp, its deadline, the get's one callback until its
/// row holds it, and the get's row in the tables, begun at its first leg, whose one callback every
/// leg hands its replies to.
#[cfg(feature = "query")]
struct LegAsk<'a, Abi: EngineCallbacks> {
    /// Which kind of get the legs are of, which picks the relation each is held in.
    kind: GetKind,
    keyexpr: &'a str,
    consolidation: wz_session_core::query_mode::ConsolidationMode,
    accept: wz_session_core::reply_acceptance::ReplyKeyExpr,
    expose: bool,
    /// The get's one deadline, in milliseconds on the session's clock, read under the hold of its
    /// first leg, which every leg is held with, so its legs time out in one sweep; `None` for a get
    /// that waits with no timeout.
    deadline_ms: Option<u64>,
    /// How the get's caller is told that its deadline ended it, which its row keeps.
    told: DeadlineTold,
    /// The get's one callback, which the caller handed the engine, moved into the get's row when
    /// it is begun; a get that reached nobody drops it with its ask, with no lock held.
    callback: Option<Abi::Reply>,
    /// The token the get is asked under, which the link in the get's row is registered on as the
    /// row is begun, in the hold that begins it, before any leg is asked: from there the token's
    /// cancel ends the get through this engine, whenever it comes (`CoopEngine::cancel_get`).
    token: Option<TokenRef>,
    /// The token was cancelling as the row was begun: the get was cancelled in that hold and is
    /// refused (`Declined::Cancelled`), nothing asked.
    cancelled: bool,
    /// The get's row, begun at its first leg with one leg of its own, the asker's: the get's last
    /// leg takes it where the hold that holds it knows it is the last (`CoopEngine::hold_leg`), or
    /// it ends in the hold that finds no leg left to issue, or in the hold a way out of the walk
    /// is decided in (`CoopEngine::end_asker_in`), naming none after either. A handle, not a place: a
    /// cancel may end the get between two holds of the issue, and each hold looks at whether the
    /// row still stands before it holds a leg on it.
    get: &'a mut Option<PendingGetHandle>,
}

/// What one get asks of the faces it reaches, read once before its walk (`CoopEngine::ask_legs`):
/// a query, by its options, or a liveliness snapshot, which states none, by its timeout and how
/// its end is told. Both kinds are issued by the one walk, the kind read off this as data.
#[cfg(feature = "query")]
#[derive(Clone, Copy)]
struct GetAsked<'a, 'o> {
    /// A query's options; none for a snapshot.
    opts: Option<&'a QueryOptionsOf<'o>>,
    /// How long the get stands, in milliseconds; `0` for a query that waits with no timeout.
    timeout_ms: u32,
    /// How the get's caller is told that its deadline ended it.
    told: DeadlineTold,
    /// The links the get is asked on (`link_sets`): a query's, its options' set; a snapshot's,
    /// the set its caller states.
    links: RowLinks,
    /// What the write filter of the querier asking counts, under `write-filter-scope = link`
    /// (`filter_scope`): its get, on its filter's key, is asked only of the faces and groups
    /// whose peers declared it. `None` for any other get.
    filtered: Option<Plane>,
    /// The buffer of shared memory a query's value lies in (`SessionApi::get_shm_on_wire`);
    /// `None` for a value of bytes and for a snapshot.
    #[cfg(feature = "transport-shm")]
    shm: InShm<'a>,
}

#[cfg(feature = "query")]
impl<'a, 'o> GetAsked<'a, 'o> {
    /// A query asked with `opts`, on the links they state.
    fn query(opts: &'a QueryOptionsOf<'o>) -> Self {
        Self {
            opts: Some(opts),
            timeout_ms: opts.effective_timeout_ms(),
            told: opts.deadline_told(),
            links: link_sets::of_set(opts.links),
            filtered: None,
            #[cfg(feature = "transport-shm")]
            shm: InShm::default(),
        }
    }

    /// A liveliness snapshot that waits `timeout_ms`: `0` is the platform default and never no
    /// deadline, as pico's `z_liveliness_get` rewrites it
    /// (`vendor/zenoh-pico/src/api/liveliness.c` @
    /// `if (opt.timeout_ms == 0) {`); rounded up as a query's deadline is.
    /// It is asked on the links of `links`.
    #[cfg(feature = "liveliness-get")]
    fn snapshot(timeout_ms: u32, told: DeadlineTold, links: RowLinks) -> Self {
        Self {
            opts: None,
            timeout_ms: match timeout_ms {
                0 => DEFAULT_QUERY_TIMEOUT_MS,
                set => set,
            },
            told,
            links,
            filtered: None,
            #[cfg(feature = "transport-shm")]
            shm: InShm::default(),
        }
    }

    /// The kind of the get's row.
    fn kind(&self) -> GetKind {
        if self.opts.is_some() {
            GetKind::Query
        } else {
            GetKind::Snapshot
        }
    }
}

/// Where one leg of a get is held pending (`CoopEngine::hold_leg`): on `face` (a link's, a group's,
/// or the session's own queryables, `LOCAL_FACE`), its place set in the get's column, under the id
/// `rid` names, owing what `owes` says. `last` is whether it is the get's last leg, which the hold
/// that holds it knows, and which takes the asker's own leg.
#[cfg(feature = "query")]
struct LegEntry {
    face: FaceId,
    rid: LegRid,
    owes: wz_session_core::get_legs::LegOwes,
    last: bool,
}

/// The id a leg's request carries (`CoopEngine::hold_leg`), each read off the get's handle, so a
/// peer's answer names the get's row in the tables, as zenoh-pico keeps one id a pending query in
/// the session, and no face or group keeps a counter of its own for it.
#[cfg(feature = "query")]
#[derive(Clone, Copy)]
enum LegRid {
    /// A query's request id (`session_tables::request_of`), which every leg of it carries, the
    /// session's own included.
    OfGet,
    /// A liveliness snapshot's Interest id (`session_tables::snapshot_interest_of`), in the range
    /// no other Interest of the session takes.
    #[cfg(feature = "liveliness-get")]
    Snapshot,
}

#[cfg(feature = "query")]
impl LegRid {
    /// The id of a leg of the get `get` names.
    fn of(self, get: PendingGetHandle) -> wz_session_core::wire_id::RequestId {
        match self {
            Self::OfGet => wz_session_core::session_tables::request_of(get),
            #[cfg(feature = "liveliness-get")]
            Self::Snapshot => wz_session_core::session_tables::snapshot_interest_of(get),
        }
    }
}

/// A get's request as each face its legs reach is told it (`Legs::own`): sent now or by the plan's
/// write, the key resolved against the key ids that face's link declared and the id fixed at the
/// decision (`LegRid`). Each face's outcome is noted in a column of its own (`Self::told`), which
/// the issue reads after the write to take back each leg no link took.
#[cfg(feature = "query")]
struct GetSend<'a> {
    keyexpr: &'a str,
    abi: (ExprId, Option<&'a str>),
    /// A query's parts; none for a snapshot, whose Interest names the key alone.
    request: Option<wz_session_core::query_parts::QueryParts<'a>>,
    /// The id every leg carries, written by the decision once the get's row is begun.
    rid: core::cell::Cell<wz_session_core::wire_id::RequestId>,
    /// Why the last link that did not take the request refused it.
    refused: core::cell::Cell<Option<SendWireError>>,
    /// The places of the faces whose link took the request: a column noted in place, never
    /// copied out and back for a bit (`Self::told`).
    took: core::cell::RefCell<registry::GetColumn>,
    /// Whether the session passes over a face whose link ended under the send
    /// (`Core::passes_ended_links`), read by the decision under the session's lock.
    passes_ended: core::cell::Cell<bool>,
    /// Whether the link of the face sent to last ended under its send, which the session passes
    /// over (`face_took`), or before a plan's write reached the face (`Self::told_no_link`):
    /// what that face's `Self::told` notes.
    ended_now: core::cell::Cell<bool>,
    /// The places of the faces whose link ended under the send and which the session passes over:
    /// no refusal of theirs is the get's.
    ended: core::cell::RefCell<registry::GetColumn>,
    /// Whether the egress gate of the link sent to last refused the request
    /// (`SendWireError::EgressRefused`): what that face's `Self::told` notes.
    #[cfg(feature = "interceptors")]
    answered_now: core::cell::Cell<bool>,
    /// The places of the faces whose link's egress gate refused the request: each leg is held as
    /// one its link took and answered at once, as upstream answers a refused request with its
    /// Final and rejects a refused current Interest
    /// (`zenoh/src/net/primitives/mux.rs` @ `face.reject_interest(interest_id);`), so the get
    /// does not wait for it.
    #[cfg(feature = "interceptors")]
    answered: core::cell::RefCell<registry::GetColumn>,
    /// The buffer the query's value lies in, which each link whose peer reads it is sent the
    /// descriptor of.
    #[cfg(feature = "transport-shm")]
    shm: InShm<'a>,
}

#[cfg(feature = "query")]
impl<C: ClockSource + 'static, D: ?Sized + DynSink> SendTo<C, D> for GetSend<'_> {
    fn send_to(&self, actions: &LinkActions<C, D>) -> bool {
        let took = face_took(
            self.passes_ended.get(),
            || !actions.sends_open(),
            || self.send_now(actions),
        );
        self.ended_now.set(took == FaceTook::Ended);
        took == FaceTook::Sent
    }

    fn told(&self, at: usize, took: bool) {
        use wz_session_core::get_legs::LegColumn;
        let ended = self.ended_now.replace(false);
        #[cfg(feature = "interceptors")]
        if self.answered_now.replace(false) && took {
            if let Ok(mut answered) = self.answered.try_borrow_mut() {
                let _ = answered.owe(at, wz_session_core::get_legs::LegOwes::Final);
            }
        }
        let column = if took {
            &self.took
        } else if ended {
            &self.ended
        } else {
            return;
        };
        // No other borrow of a column runs while a face is told, so the note is never lost.
        if let Ok(mut noted) = column.try_borrow_mut() {
            let _ = noted.owe(at, wz_session_core::get_legs::LegOwes::Final);
        }
    }

    // A leg the plan's write found on no link was decided on a link that ended before the write:
    // passed over where the session passes over a link that ends under its send, and the link's
    // refusal otherwise, as `face_took` reads a link that ends under the send itself.
    #[cfg(wz_plans)]
    fn told_no_link(&self, at: usize) {
        self.ended_now.set(self.passes_ended.get());
        <Self as SendTo<C, D>>::told(self, at, false);
    }
}

/// The owned request of `parts` whose value is the descriptor of `buffer`, the buffer the value
/// lies in, under the encoding the parts state, beside the reference the descriptor carries for
/// its receiver, taken before the request is built and given back unless the send that takes the
/// request commits it. The value rides as the list of slices after the marker
/// (`request_build::attach_query_value_shm`), so the parts' own value slot is left empty.
#[cfg(all(feature = "query", feature = "transport-shm"))]
fn shm_request(
    parts: wz_session_core::query_parts::GetParts<'_>,
    buffer: &wz_session_core::extshm::ShmSendHandle,
) -> Result<
    (
        wz_session_core::wire::RequestOwned,
        Box<dyn wz_session_core::extshm::ShmReservation>,
    ),
    sce_forge_runtime::codec::CodecError,
> {
    let encoding = parts
        .query
        .value
        .map(|(encoding, _)| wz_session_core::sample::EncodingHint {
            packed_id: encoding.packed_id,
            schema: encoding.schema.map(<[u8]>::to_vec),
        })
        .unwrap_or_default();
    let parts = wz_session_core::query_parts::GetParts {
        query: wz_session_core::query_parts::QueryParts {
            value: None,
            ..parts.query
        },
        ..parts
    };
    let mut request = parts.owned_request()?;
    // The owned builder makes a Query of every get's parts: a body of another kind is a request
    // whose value has no slot to ride in.
    let wz_session_core::wire::RequestOwnedVariant::CodecZenohQuery(query) = &mut request.body
    else {
        return Err(sce_forge_runtime::codec::CodecError::PresentIfMismatch);
    };
    let reservation = buffer.reserve_for_receiver();
    wz_session_core::request_build::attach_query_value_shm(
        query,
        &encoding,
        &reservation.descriptor(),
    )?;
    Ok((request, reservation))
}

#[cfg(feature = "query")]
impl GetSend<'_> {
    /// The request of `parts` sent to the link of `actions` with its value the descriptor of
    /// `buffer`, the buffer the value lies in: `None` for a link whose peer does not read the
    /// buffer's protocol, which is sent the bytes. Upstream maps the value of every Query its
    /// transport schedules, as it maps a Push's payload
    /// (`io/zenoh-transport/src/common/shm/interop.rs` @ `impl MapShm for Query {`). The
    /// reference the descriptor carries for the peer is taken before the request is built and
    /// kept only once the link took it, and the request is sent owned, inside the link's
    /// shared-memory transaction, as a Push of a buffer is (`LinkLeg::shm_push`).
    #[cfg(feature = "transport-shm")]
    fn send_shm<C: ClockSource + 'static, D: ?Sized + DynSink>(
        actions: &LinkActions<C, D>,
        parts: wz_session_core::query_parts::GetParts<'_>,
        buffer: &wz_session_core::extshm::ShmSendHandle,
    ) -> Option<Result<(), SendWireError>> {
        if !actions.shm_admits(buffer.protocol()) {
            return None;
        }
        Some(
            Self::shm_message(actions, parts, buffer).and_then(|message| {
                let ShmMessage { msg, reservation } = message;
                let qos = parts.query.qos;
                // Reliable, as every query is (`SessionLinkActions::send_get_parts`).
                actions.send_network_message_qos(msg, true, qos.is_express(), qos.priority())?;
                reservation.commit();
                Ok(())
            }),
        )
    }

    /// [`shm_request`] as the link of `actions` is sent it, decorated by the session's namespace
    /// as the lent send decorates a query ([`Self::send_shm`]).
    #[cfg(feature = "transport-shm")]
    fn shm_message<C: ClockSource + 'static, D: ?Sized + DynSink>(
        actions: &LinkActions<C, D>,
        parts: wz_session_core::query_parts::GetParts<'_>,
        buffer: &wz_session_core::extshm::ShmSendHandle,
    ) -> Result<ShmMessage, SendWireError> {
        let (request, reservation) = shm_request(parts, buffer).map_err(SendWireError::Codec)?;
        let msg = NetworkMessage::Request(Box::new(request));
        #[cfg(feature = "routing-namespace")]
        let msg = {
            let mut msg = msg;
            actions
                .namespace_egress(&mut msg)
                .map_err(SendWireError::Codec)?;
            msg
        };
        #[cfg(not(feature = "routing-namespace"))]
        let _ = actions;
        Ok(ShmMessage { msg, reservation })
    }

    /// Whether a link whose send of the request answered `sent` took it: one that sent it, and
    /// one whose egress gate refused it, whose leg is answered at once (`Self::answered`). Why
    /// any other refused it is kept for the get's refusal.
    fn took(&self, sent: Result<(), SendWireError>) -> bool {
        match sent {
            Ok(()) => true,
            #[cfg(feature = "interceptors")]
            Err(SendWireError::EgressRefused) => {
                self.answered_now.set(true);
                true
            }
            Err(why) => {
                self.refused.set(Some(why));
                false
            }
        }
    }

    /// Send the request to the link of `actions`: whether it took it.
    fn send_now<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
    ) -> bool {
        let rid = self.rid.get();
        get_key_on_link(
            actions,
            self.keyexpr,
            self.abi,
            |mapping_id, suffix| match self.request {
                Some(query) => wz_session_core::wire_key::WireKey::from_parts(mapping_id, suffix)
                    .is_some_and(|key| {
                        let parts = wz_session_core::query_parts::GetParts { rid, key, query };
                        #[cfg(feature = "transport-shm")]
                        if let Some(sent) = self
                            .shm
                            .and_then(|buffer| Self::send_shm(actions, parts, buffer))
                        {
                            return self.took(sent);
                        }
                        self.took(actions.send_get_parts(parts))
                    }),
                #[cfg(feature = "liveliness-get")]
                None => self.took(actions.send_interest_liveliness_get(
                    u64::from(rid),
                    mapping_id,
                    suffix,
                )),
                #[cfg(not(feature = "liveliness-get"))]
                None => false,
            },
        )
    }
}

/// A get's message notes the faces whose links took it, and those alone, whichever way the faces
/// were told (sent now, or by a plan's write): the column the issue reads to take back each leg no
/// link took. Turned red by a `told` that notes a face its link refused, or forgets one it took.
#[cfg(all(test, feature = "query", feature = "std"))]
#[test]
fn a_gets_message_notes_only_the_faces_whose_link_took_it() {
    use wz_session_core::get_legs::LegColumn;
    let send = GetSend {
        keyexpr: "demo/a",
        abi: (0, Some("demo/a")),
        request: None,
        rid: core::cell::Cell::new(7),
        refused: core::cell::Cell::new(None),
        took: core::cell::RefCell::new(registry::GetColumn::NONE),
        passes_ended: core::cell::Cell::new(false),
        ended_now: core::cell::Cell::new(false),
        ended: core::cell::RefCell::new(registry::GetColumn::NONE),
        #[cfg(feature = "interceptors")]
        answered_now: core::cell::Cell::new(false),
        #[cfg(feature = "interceptors")]
        answered: core::cell::RefCell::new(registry::GetColumn::NONE),
        #[cfg(feature = "transport-shm")]
        shm: InShm::default(),
    };
    let told = |at, took| {
        <GetSend<'_> as SendTo<wz_runtime_posix::PosixClock, SinkOf<crate::tests::PosixLinks>>>::told(
            &send, at, took,
        )
    };
    told(1, true);
    told(2, false);
    told(3, true);
    let took = send.took.borrow();
    assert!(
        took.owes(1) && took.owes(3),
        "the faces whose links took it"
    );
    assert!(!took.owes(2), "a face whose link refused it is not noted");
    assert!(!took.owes(0), "CONTROL: a face never told is not noted");
}

/// A get's leg the plan's write found on no link, its link having ended before the write, is noted
/// as a face whose link ended where the session passes over such a face (a peer's), and is left
/// the link's refusal where it does not (a client's), as a link that ends under the send itself
/// is (`face_took`). Turned red by a `told_no_link` that leaves a peer's face unnoted, which
/// refuses the get for a link the face no longer holds, or that notes a client's face, which
/// answers its get as one that reached nobody.
#[cfg(all(test, feature = "query", feature = "std", wz_plans))]
#[test]
fn a_gets_leg_written_on_no_link_is_passed_over_by_a_peer_alone() {
    use crate::tests::PosixLinks;
    use wz_runtime_posix::PosixClock;
    use wz_session_core::get_legs::LegColumn;
    for passes_ended in [true, false] {
        let send = GetSend {
            keyexpr: "demo/a",
            abi: (0, Some("demo/a")),
            request: None,
            rid: core::cell::Cell::new(7),
            refused: core::cell::Cell::new(None),
            took: core::cell::RefCell::new(registry::GetColumn::NONE),
            passes_ended: core::cell::Cell::new(passes_ended),
            ended_now: core::cell::Cell::new(false),
            ended: core::cell::RefCell::new(registry::GetColumn::NONE),
            #[cfg(feature = "interceptors")]
            answered_now: core::cell::Cell::new(false),
            #[cfg(feature = "interceptors")]
            answered: core::cell::RefCell::new(registry::GetColumn::NONE),
            #[cfg(feature = "transport-shm")]
            shm: InShm::default(),
        };
        <GetSend<'_> as SendTo<PosixClock, SinkOf<PosixLinks>>>::told_no_link(&send, 2);
        assert_eq!(
            send.ended.borrow().owes(2),
            passes_ended,
            "passes over ended links: {passes_ended}"
        );
        assert!(!send.took.borrow().owes(2), "no link took it");
        assert!(!send.ended_now.get(), "the note is that face's alone");
    }
}

/// Whether a get the call answers `outcome` for is refused: an error other than its token's cancel,
/// which ended it cancelled, as zenoh-pico's get answers the error of its send or registration
/// with its pending query unregistered (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_Z_CLEAN_RETURN_IF_ERR(ret, _z_unregister_pending_query(zn, qid));`).
#[cfg(feature = "query")]
fn refuses(outcome: &Result<usize, Declined>) -> bool {
    matches!(outcome, Err(why) if *why != Declined::Cancelled)
}

/// Refuse the get `get` names under the hold of the session whose application half is `app`:
/// the call that asked it answers an error, so its callback hands nothing and is told it was
/// refused, whatever end a delivery that retires its row notes after (`get::ReplyRow::refuse`).
/// Called in the hold that decides the error, before any delivery can retire the row.
#[cfg(feature = "query")]
fn refuse_get_in<Abi: EngineCallbacks>(app: &App<Abi>, get: PendingGetHandle) {
    if let Some((_, row)) =
        tables(app).pending_get(wz_session_core::session_tables::request_of(get))
    {
        row.callback().refuse();
    }
}

/// What came of holding a leg of a get pending (`CoopEngine::hold_leg`).
#[cfg(feature = "query")]
enum LegHeld<Abi: EngineCallbacks> {
    /// Held under `rid`, owed its Finals, a leg of the get `get` names at place `at` of its
    /// column: its request may go out, under that id.
    Held {
        rid: wz_session_core::wire_id::RequestId,
        get: PendingGetHandle,
        at: usize,
    },
    /// The table is no longer the session's, or the get's asker ended: the leg is asked of nobody.
    Gone,
    /// The get's row no longer stands: a cancel or its deadline ended it since an earlier hold of
    /// the issue, and no leg of it is asked from here.
    Ended,
    /// A group past the groups the get's row counts the members' Finals of
    /// (`arena::GROUP_FACES`): the leg is asked of nobody, and the get is told so when no other
    /// leg goes out (`Declined::GroupsPastBound`).
    PastGroups,
    /// No row of the table, or of the plane's callbacks or ends, was free: nothing was minted or
    /// held for the leg.
    NoRoom,
    /// The tables refused to begin the get, `table_full` when for want of a row: no leg is held,
    /// and the get's row, its callback in it, is handed back to drop with no lock held.
    Refused {
        table_full: bool,
        row: ReplyRow<Abi>,
    },
}

/// The engine's mutex, held until the guard drops; one poisoned by a panic is recovered, since
/// every critical section here leaves its value consistent ([`os::Mutex::lock`]).
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock()
}

/// The port's mutex, as the lock the session core's planes keep their state under and the queues
/// the deliveries drain sit behind: the planes' of the engine's calls (`PlaneCalls::Queues`, every
/// build that names them, `crate::calls`) and the faces' watchers (`connectivity`).
#[cfg(any(feature = "queryable", feature = "connectivity"))]
pub(crate) enum CoopLocks {}

#[cfg(any(feature = "queryable", feature = "connectivity"))]
impl wz_session_core::plane_lock::LockFamily for CoopLocks {
    type Lock<T> = Mutex<T>;

    unsafe fn init_at<T>(
        place: NonNull<Mutex<T>>,
        make: impl FnOnce(&mut core::mem::MaybeUninit<T>) -> &mut T,
    ) {
        // SAFETY: the caller's contract is `mutex_in`'s.
        unsafe { os::mutex_in(place, make) }
    }

    // A called take: the planes' locks are taken at a connectivity event, a get's final or a queue
    // found holding something, never per sample, so each site carries a call and not the take.
    fn with<T, R>(lock: &Mutex<T>, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut lock.lock_called())
    }
}

#[cfg(all(
    test,
    feature = "std",
    any(feature = "queryable", feature = "connectivity")
))]
mod plane_lock_tests {
    use super::{CoopLocks, Mutex};
    use core::mem::MaybeUninit;
    use core::ptr::NonNull;
    use wz_session_core::plane_lock::LockFamily;

    /// A plane's lock made in a place holds there the value its maker wrote, and is dropped there
    /// once. Where the host's lock takes the value is the host lock's own (`wz-host-sync`: in place
    /// where `std`'s would box, moved once into `std`'s otherwise). Turned red by a family that
    /// writes the lock anywhere but the place it is handed, or loses the value made.
    #[test]
    fn a_planes_lock_made_in_a_place_holds_what_its_maker_wrote() {
        let mut place = MaybeUninit::<Mutex<[u8; 64]>>::uninit();
        // SAFETY: the place is valid for writes of a lock of `[u8; 64]`, the type written, and
        // the lock is dropped there below.
        unsafe {
            CoopLocks::init_at(
                NonNull::from(&mut place).cast::<Mutex<[u8; 64]>>(),
                |value: &mut MaybeUninit<[u8; 64]>| value.write([7; 64]),
            );
        }
        // SAFETY: the lock was made in the place above.
        let lock = unsafe { place.assume_init_ref() };
        assert_eq!(CoopLocks::with(lock, |value| (value[0], value[63])), (7, 7));
        // SAFETY: the lock was made in the place and is dropped once, there.
        unsafe { place.assume_init_drop() };
    }

    /// A plane's `with` hands `f` the value under the lock and lets the lock go as it returns: what
    /// `f` wrote is there for the next take, and a try finds the lock free between the two. Turned
    /// red by a `with` whose guard outlives `f`, or that hands `f` a copy of the value.
    #[test]
    fn a_planes_with_lets_the_lock_go_when_it_returns() {
        let lock = Mutex::new(0u32);
        let written = CoopLocks::with(&lock, |value| {
            *value += 1;
            *value
        });
        assert_eq!(written, 1);
        assert!(lock.try_lock().is_some(), "free once `with` returned");
        assert_eq!(CoopLocks::with(&lock, |value| *value), 1, "what `f` wrote");
    }
}

/// Whether this build holds what a matching listener or a write filter of `plane` counts: the
/// subscribers a peer declares in every build, and the queryables with a querier or a queryable
/// (`query`, `queryable`). One of a plane the build does not hold is refused before anything is
/// asked, as one the session has no row for is: there is no table to count it with.
const fn counts(plane: FilterPlane) -> bool {
    match plane {
        FilterPlane::Subscribers => true,
        FilterPlane::Queryables { .. } => cfg!(any(feature = "query", feature = "queryable")),
    }
}

/// What an Interest of `kind` asks the peer about, an Interest held per kind and key.
fn kinds(kind: InterestKind) -> InterestKinds {
    match kind {
        InterestKind::Subscribers => InterestKinds::SUBSCRIBERS,
        InterestKind::Queryables => InterestKinds::QUERYABLES,
    }
}

/// Whether a face that `stands` ends as its link's session is read `established` or not: a face
/// that stands no longer does once its session is not established, and one that does not stand
/// has nothing to end.
fn face_ended(stands: bool, established: bool) -> bool {
    stands && !established
}

/// How a send made as `how` says asks a link's egress gate of the put it sends: its QoS alone
/// where a probe already asked whether it leaves (`FaceSend::Spent`), and whole otherwise.
fn asked_by(how: FaceSend) -> EgressAsk {
    if how == FaceSend::Spent {
        EgressAsk::Qos
    } else {
        EgressAsk::Admission
    }
}

/// What one send's failure means for a publish: a link that is down skips it, a link that is up
/// but took nothing within the deadline fails it, and anything else is a message no link could
/// have carried.
fn leg_outcome(result: Result<(), SendWireError>) -> Result<usize, FanoutError> {
    // A link that lent no slot for the frame refused it before a byte left. Read as a link that is
    // down, as its publish error reads it, a blocking put would be answered as sent and never
    // reach the peer; it is a send that failed, as the refusal of a declaration is.
    #[cfg(feature = "tx-lend-only")]
    if let Err(SendWireError::LinkRefused(wz_session_core::link::LinkDropCause::NoTxSlot)) = result
    {
        return Err(FanoutError::ExceedsCapacity);
    }
    match result.map_err(PublishError::from) {
        Ok(()) => Ok(0),
        Err(PublishError::TransportUnavailable | PublishError::RequiresUnicast) => Ok(0),
        // The link's queue profile dropped the put behind a held conduit and says so: the other
        // links are still sent it, and the publish is answered as dropped.
        Err(PublishError::HeldConduit) => Err(FanoutError::HeldConduit),
        // The policy kept the session through the expiry and the message is dropped: read as a
        // link that is down, the put would be answered as sent and never reach the peer.
        Err(PublishError::Expired) => Err(FanoutError::Expired),
        Err(_) => Err(FanoutError::ExceedsCapacity),
    }
}

/// The bytes of each link's driver's cell a session lays out: the one part of a link a cell
/// holds, whatever the clock and the sink. The link is its own gate (`LinkCalls::gate`), placed in
/// no cell, and its actions lie in the face's row (`direct::RowRoom`).
#[cfg(not(wz_on_use))]
pub(crate) fn link_cells<L: CoopLinks>(links: &L) -> usize {
    links.link_cell_bytes()
}

/// What an open lays out after the rows its limits size ([`lay_out_open`]), which the session's
/// config does not count: what its links and its runtime are made of, and the places the ABI holds.
pub(crate) struct OpenHolds<'h> {
    /// The bytes of each link's driver's cell, where the arena holds them: a session whose tables
    /// take their memory on use makes each link's parts on the heap, and its plan lays out no cell.
    #[cfg(not(wz_on_use))]
    pub(crate) cells: usize,
    /// The bytes of the faces' rooms, where the arena holds them: a session whose tables take their
    /// memory on use holds them in an allocation of their own, and its plan lays out no place.
    #[cfg(not(wz_on_use))]
    pub(crate) rooms: usize,
    /// The ABI's places.
    pub(crate) held: &'h HeldPlaces,
    /// The span the session's runtime is placed in, where the arena holds it: a session whose
    /// tables take their memory on use makes its runtime of the allocator.
    #[cfg(not(wz_on_use))]
    pub(crate) runtime: usize,
    /// The place of the admission the links of a session that listens ask ([`Admission`]),
    /// where the arena holds it: a session whose tables take their memory on use holds it in an
    /// allocation of its own.
    #[cfg(all(feature = "link-admission", not(wz_on_use)))]
    pub(crate) admission: usize,
    /// The read slot and send place of one face (`direct`), a row of the faces' table where the
    /// arena holds it: a session whose tables take their memory on use makes each face's at its
    /// place's first face.
    #[cfg(not(wz_on_use))]
    pub(crate) direct_face: usize,
    /// The row of one group the session joins (`group`), a row of the table of groups where the
    /// arena holds it: a session whose tables take their memory on use takes the table of the
    /// allocator at its open.
    #[cfg(all(feature = "group", not(wz_on_use)))]
    pub(crate) group_row: usize,
    /// The place of one face of the session's table of faces, the face's row, its told column and
    /// the engine's record of it, a row of the table where the arena lends it
    /// (`ArenaPlan::lay_face_rows`): a session of its dial role's face alone keeps its one place in
    /// its region, and one whose tables take their memory on use takes each of the allocator.
    #[cfg(wz_face_spans)]
    pub(crate) face_row: usize,
}

/// What an open lays its plan out from (`lend_session`): a region whose every row was laid out
/// with it, which the open takes whole, or (`runtime-plan`) the config's rows and after them the
/// places the open's holds name.
enum OpenFrom<'h> {
    /// A region whose admission of the config the open asked as it chose it.
    Region(&'h ShapeRegion),
    #[cfg(any(feature = "runtime-plan", test))]
    Config(OpenHolds<'h>),
}

impl OpenFrom<'_> {
    /// The bytes of the runtime's span the plan lays out.
    #[cfg(not(wz_on_use))]
    fn runtime_bytes(&self) -> usize {
        match self {
            Self::Region(region) => region.runtime_bytes(),
            #[cfg(any(feature = "runtime-plan", test))]
            Self::Config(holds) => holds.runtime,
        }
    }
}

/// The admission the links of a session over the clock `C` ask while their handshakes run: owned
/// by the session's state where its arena lent it, and reached by each link's lease through a
/// handle that counts nothing. A build without `link-admission` holds none: each link that ends
/// its handshake is a face of its own, as each link is a peer of zenoh-pico's own
/// (`vendor/zenoh-pico/src/transport/peer.c` @ `z_result_t _z_transport_peer_unicast_add(`).
#[cfg(feature = "link-admission")]
pub(crate) type Admission<C> = LinkRegistry<CoopRuntime<C>>;

/// The admission as its links' leases ask it.
#[cfg(feature = "link-admission")]
fn as_link_admission<C: ClockSource + 'static>(
    admission: &Admission<C>,
) -> &(dyn LinkAdmission + 'static) {
    admission
}

/// Lay out on `plan`, the rows an open's limits size ([`ArenaPlan::count`]), the cells
/// `holds.cells` sizes for each link, the faces' rooms, the ABI's places and then the span the
/// session's runtime is placed in and the places of its planes,
/// after every other row: the one plan an open reserves by. Laid
/// out where the plan lies, which `lend_session` reads in its own frame: a plan handed back by
/// value would be moved again, twice, by the open that reads it. A `const fn`, so a region laid
/// out when the build is compiled holds these rows too (`OpenRegion`), and an open by it lays out
/// none of them.
pub(crate) const fn lay_out_open<const ROWS: usize>(
    plan: &mut ArenaPlan<ROWS>,
    holds: &OpenHolds<'_>,
) -> Result<(), ArenaRefused> {
    #[cfg(not(wz_on_use))]
    plan.lay_cells(holds.cells);
    // The rooms of a session whose tables take their memory on use lie in an allocation of their
    // own (`state_places::RoomsPlace`) and take no place of the arena.
    #[cfg(not(wz_on_use))]
    plan.lay_rooms(holds.rooms);
    if let Err(refused) = plan.lay_held(holds.held) {
        return Err(refused);
    }
    #[cfg(not(wz_on_use))]
    plan.lay_runtime(holds.runtime);
    // The admission and the faces' read slots of a session whose tables take their memory on use
    // lie in allocations of their own and take no place of the arena.
    #[cfg(all(feature = "link-admission", not(wz_on_use)))]
    plan.lay_admission(holds.admission);
    #[cfg(not(wz_on_use))]
    plan.lay_direct_faces(holds.direct_face);
    #[cfg(all(feature = "group", not(wz_on_use)))]
    plan.lay_group_rows(holds.group_row);
    #[cfg(wz_face_spans)]
    plan.lay_face_rows(holds.face_row);
    // Each hold keeps its refusal in the plan, the first one kept, so the plan is asked once,
    // after them all, and answers what the first refused hold would have.
    plan.settled()
}

/// The waits a read of a session `config` opens makes at once, reserved at its open so that none
/// grows after it: the link of each face the session may hold (the dial role's and each one
/// `max_faces` admits beside its groups, accepted or attached after the open), each port, each
/// group it joins, and the session's wake waited on beside them (`Core::wake`).
pub(crate) fn read_wait_room(config: &CoopConfig<impl EndpointList>) -> usize {
    let groups = config.groups.len();
    crate::arena::faces_beside(config.max_faces, groups)
        .saturating_add(2)
        .saturating_add(config.listen.count())
        .saturating_add(crate::arena::group_rows(groups))
        .saturating_add(usize::from(config.scout_answer.is_some()))
}

/// The deadlines a session's runtime holds at once: the entries of its timer table, which only a
/// task that sleeps or times out on the runtime (`CoopTime`'s `sleep` and `timeout`) places a
/// deadline in. A session keeps its own deadlines (the lease, the keep-alive, the next dial, the idle
/// wait) in places of its own and reads them off the clock at each step, so the table is the
/// build's `MAX_TIMERS` entries only in a build with a feature whose task sleeps on the runtime,
/// and none otherwise, with no making of a table linked.
pub(crate) const RUNTIME_TIMERS: usize = if TASKS_SLEEP { caps::MAX_TIMERS } else { 0 };

/// Whether a feature of the build spawns a task that sleeps or times out on the session's runtime.
/// The `cfg` names every such feature, and no feature of this engine is one: a feature that
/// spawns such a task names itself here.
const TASKS_SLEEP: bool = cfg!(any());

/// What a session's runtime reserves when the session opens (`Self::runtime`). Its read steps
/// every face and every group itself (`direct`), whether it dials, listens, joins groups or reads
/// on a thread beside the program's calls, so no link and no group runs as a task: the runtime
/// holds no cell (`CoopRuntime::placed`), which links no pass over a cell at all, and only its
/// `RUNTIME_TIMERS` deadlines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RuntimeTables;

impl RuntimeTables {
    /// The rows the runtime is made with: no task, and the timers stated as the constant they
    /// are, so the making of the timer table is that of the build's count alone.
    const ROWS: RuntimeRows = RuntimeRows {
        tasks: 0,
        task_bytes: 0,
        timers: RUNTIME_TIMERS,
    };

    /// The runtime these tables are reserved for, placed in `place`, the span of the session's
    /// arena the open lent it ([`Self::placed_bytes`]), with the session's local set: nothing of
    /// them is of the heap. `None` for a span short of it.
    #[cfg(not(wz_on_use))]
    pub(crate) fn runtime<C: ClockSource>(
        self,
        clock: C,
        place: RuntimePlace,
    ) -> Option<(CoopRuntime<C>, CoopLocalSet<C>)> {
        CoopRuntime::placed(clock, Self::ROWS, place)
    }

    /// The runtime of a session whose tables take their memory on use, and its local set, of the
    /// allocator, in the form the other forms place in a span of their arena (`Self::runtime`):
    /// the arena lays out no span for it. `None` when the allocator has no room for them.
    #[cfg(wz_on_use)]
    pub(crate) fn made<C: ClockSource>(
        self,
        clock: C,
    ) -> Option<(CoopRuntime<C>, CoopLocalSet<C>)> {
        CoopRuntime::try_unplaced(clock, Self::ROWS)
    }

    /// The bytes of the span of the session's arena [`Self::runtime`] places the runtime in;
    /// `None` past the address space.
    #[cfg(not(wz_on_use))]
    pub(crate) const fn placed_bytes<C: ClockSource>(self) -> Option<usize> {
        match CoopRuntime::<C>::placed_layout(Self::ROWS) {
            Some(span) => Some(span.size()),
            None => None,
        }
    }
}

/// The session's part in the making of each of its links' sessions (`LinkCalls`): what its tables
/// are told of a link, the gates it puts the link behind, and what the link's task hands its reads
/// to.
struct LinkMaking<'a, Rec: 'static, Abi: EngineCallbacks> {
    /// The session's state, which a link's dispatch reads its plane from (`queryable`), its shared
    /// key ids from and its round's lane from: none of them read in a build without them.
    #[cfg(any(feature = "queryable", feature = "shared-key-ids"))]
    session: &'a mut SessionState<Rec, Abi>,
    /// The session's borrow held by its lifetime alone, in a build where no field reads it.
    #[cfg(not(any(feature = "queryable", feature = "shared-key-ids")))]
    session: core::marker::PhantomData<&'a mut SessionState<Rec, Abi>>,
    /// The face whose link is made, by its place and id: what the link's records are dispatched
    /// to, its set found in its record by the face table.
    face: HeldFace,
    /// Whether the link was handed the key ids every node shares, which the face's tables are to
    /// read too: the maker's caller tells the face's set so once the link is made
    /// (`Core::link_tables`).
    #[cfg(feature = "shared-key-ids")]
    reads_key_ids: bool,
    /// The limits the session was opened with: what a link's gate (the room of the round it
    /// reads into) and its shared key ids are sized by. A read that hands each record out as it
    /// is read gates nothing, so only its shared key ids read them.
    #[cfg(feature = "shared-key-ids")]
    limits: &'a SessionLimits,
    /// The session's routing namespace, which each link's actions carry from its making
    /// ([`CoopConfig::namespace`]).
    #[cfg(feature = "routing-namespace")]
    namespace: Option<&'a SessionNamespace>,
    /// The session's traffic policy, whose egress rules each link is given as its gate when it is
    /// made ([`CoopConfig::traffic_policy`]).
    #[cfg(feature = "interceptors")]
    traffic_policy: Option<&'a SessionTrafficPolicy>,
}

impl<Rec: 'static, Abi: EngineCallbacks> LinkMaking<'_, Rec, Abi> {
    /// What the session's tables are told of the link whose actions are `actions`, made with the
    /// key-wire form `key_form` (`LinkCalls::link_made`).
    fn tell_made<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &mut self,
        actions: &LinkHandle<C, D>,
        key_form: Option<KeyWireForm>,
    ) {
        // The egress rules are the link's gate before it sends anything, the replay of the
        // session's declarations included: the gate keeps the keys the
        // link declares from then on, which it reads the ids of what the link sends by, so a
        // declaration sent before it would leave every key named by its id unread, and refused.
        #[cfg(feature = "interceptors")]
        if let Some(gate) = self.traffic_policy.and_then(egress::gate::<C, D>) {
            actions.set_egress_gate(Some(gate));
        }
        // The session keeps its declarations in its one table set and names each key it sends
        // itself, so the link keeps none and reads none; what the peer sends by the session's
        // ids is read from the same tables, which the dispatch of every face reads. What the
        // face's own set is told of the link (the answer to a query its tables cannot resolve, the
        // shared key ids) its maker's caller tells it, in the face's record (`Core::link_tables`).
        actions.keep_no_keyexprs();
        // The namespace decorates the link's sends and filters its receive before the link
        // carries anything, as upstream installs it on the session's face at its open.
        #[cfg(feature = "routing-namespace")]
        if let Some(namespace) = self.namespace {
            actions.set_namespace(namespace.clone());
        }
        // The key ids every node shares, on both sides of the link before it carries anything:
        // the link's actions, with the key-wire form stated for the endpoint it was dialled to or
        // taken on, so what is sent over it names its keys in that form, and the face's tables,
        // so an id of the dictionary the peer sends is read.
        #[cfg(feature = "shared-key-ids")]
        if let Some(key_form) = key_form {
            actions.install_link_keys(wz_session_core::shared_key_ids::LinkKeys::new(
                self.session.key_ids.clone(),
                key_form,
                self.limits.link_noted_requests(),
            ));
            self.reads_key_ids = self.session.key_ids.is_some();
        }
        #[cfg(not(feature = "shared-key-ids"))]
        let _ = key_form;
    }

    /// See the task form's: the read that steps the link itself reaches the registry under the
    /// session's lock for each record (`direct`), and the link holds no gates.
    fn link_parts<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: LinkHandle<C, D>,
    ) -> (direct::LinkRecords<C, D, Abi>, LinkSession<C, D>) {
        let dispatch = direct::FaceRecords {
            // The face's record holds its set before its link is made.
            face: self.face,
            actions: actions.clone(),
            abi: core::marker::PhantomData,
            // SAFETY: the records are held beside the link's session in the engine's face, which
            // lets them go before the session's state, which owns the plane.
            #[cfg(feature = "queryable")]
            plane: unsafe { self.session.plane.share() },
            #[cfg(feature = "queryable")]
            generation: self.session.plane.next_generation(),
            #[cfg(all(test, feature = "std", feature = "queryable"))]
            after_pushes: false,
        };
        (dispatch, LinkSession { actions })
    }
}

/// Each record is handed out as it is read, so nothing holds the link back: the link is its own
/// gate, read as the stack's links are, by a reference on it, and takes no cell of the gates.
impl<
        C: ClockSource + 'static,
        L: ?Sized + DynLink,
        D: ?Sized + DynSink,
        Rec: 'static,
        Abi: EngineCallbacks,
    > LinkCalls<C, SessionLock, L, D> for LinkMaking<'_, Rec, Abi>
{
    type Gate = CellRef<L, LinkCount>;
    type Link = L;
    type Dispatch = direct::LinkRecords<C, D, Abi>;
    type Session = LinkSession<C, D>;

    fn link_made(
        &mut self,
        _face: FaceId,
        actions: &LinkHandle<C, D>,
        key_form: Option<KeyWireForm>,
    ) {
        self.tell_made(actions, key_form);
    }

    fn gate(
        &self,
        pump: CellRef<L, LinkCount>,
        _actions: &LinkHandle<C, D>,
    ) -> CellRef<L, LinkCount> {
        pump
    }

    fn gated_link(gate: &CellRef<L, LinkCount>) -> CellRef<L, LinkCount> {
        *gate
    }

    fn wire_parts(
        &self,
        _face: FaceId,
        actions: LinkHandle<C, D>,
        _gate: &Self::Gate,
    ) -> (Self::Dispatch, LinkSession<C, D>) {
        self.link_parts(actions)
    }
}

/// The refusal a session whose walk over its endpoints ended ends with: the walk's last,
/// `refusal`, which names the endpoint it passed by its row; no endpoint at all when the walk
/// passed none. Out of line, cold and generic over nothing: the open and the read of every engine
/// end a session in this one body.
#[cold]
#[inline(never)]
fn walk_ended(refusal: Option<TransportRefusal>) -> OpenError {
    refusal.map_or(OpenError::NoEndpoint, OpenError::from)
}

/// The refusal of an open whose dial role's walk ended the session, `why`: partial connectivity
/// where the session listens and was told to fail on its endpoints to dial (`partial`,
/// `Core::rest_or_require`), as zenoh-pico's peer whose listener opened maps its failed peers
/// (`vendor/zenoh-pico/src/net/session.c` @ `if (ret == _Z_ERR_TRANSPORT_OPEN_FAILED) {`).
fn dial_refusal(why: OpenError, partial: bool) -> OpenError {
    if partial && matches!(why, OpenError::Unreachable(_)) {
        OpenError::PartialConnectivity
    } else {
        why
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> EngineHalf<L, C, Abi> {
    /// The session's clock, read (`Core::now_us`), each reading counted by a test.
    fn now_us(&self) -> u64 {
        #[cfg(test)]
        self.clock_reads.set(self.clock_reads.get() + 1);
        self.clock.now_us()
    }

    /// The shared memory of the session where the group of the config's row `at` is one of shared
    /// memory: the group's join says the session's transports on it are (`GroupJoin::is_shm`) and
    /// the session holds shared memory to read and send through. `None` for any other group.
    #[cfg(all(feature = "group", feature = "transport-shm"))]
    fn group_shm(&self, at: usize) -> Option<&crate::SessionShm> {
        self.config
            .groups
            .get(at)
            .filter(|group| group.is_shm)
            .and(self.config.shared_memory.as_ref())
    }
}

/// Where the lives of the session's faces lie: in each place's row of its table of faces
/// (`SessionState::look`).
impl<Rec: 'static, Abi: EngineCallbacks> FaceLives for CoopSession<Rec, Abi> {
    fn life_mut(faces: &mut FaceTable<Rec>, at: usize) -> Option<&mut UnicastLink> {
        faces.get_mut(at).map(|place| &mut place.row.life)
    }

    fn up_mut(faces: &mut FaceTable<Rec>, at: usize) -> Option<&mut CoreFaceUp> {
        faces.get_mut(at).map(|place| &mut place.up)
    }
}

/// Whether the departure of the lost link of the face at `at` of `state` is told: told by the
/// hand-out after the read or the step, which the life's next look reads. One body for the I/O of
/// every form of the engine (`FaceIo::departure`).
#[cfg(feature = "connectivity")]
fn departure_of<C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks>(
    state: &SessionState<FaceRec<C, L, Abi>, Abi>,
    at: usize,
) -> LinkInput {
    state
        .faces
        .place(at)
        .map_or(LinkInput::DepartureTold, |place| {
            place.face.read_departure(place.row, place.told)
        })
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Core<L, C, Abi> {
    /// What a dispatch of a face is handed of the session ([`Dispatch`]): its state and its face
    /// table, each borrowed for the dispatch.
    // A read that keeps the round and lends nothing of its own to the planes dispatches through
    // the round, whose lost links take the session apart from the engine's half.
    // A queryable answers its own session's get only where the build asks too (`local-queryable`,
    // which takes `query`), so a queryable alone calls it nowhere.
    fn hand(&mut self) -> Dispatch<'_, FaceRec<C, L, Abi>, Abi> {
        Dispatch::over(&mut self.session)
    }

    /// Whether the session holds a group the write filters do not ask, which is sent a write
    /// whatever a filter says (`CoopEngine::holds_back_in`).
    fn filters_left_unasked(&self) -> bool {
        #[cfg(feature = "group")]
        if self
            .engine
            .groups
            .joins()
            .any(|group| !group.declarations().asks_for_filters())
        {
            return true;
        }
        false
    }

    /// What the peers of the session's faces declared, as a write filter's answer and its matching
    /// listeners read it: each face's node read off what its link said of its peer as it came up,
    /// so a filter addressed to one node reads that node's face alone (`Peers::declares_at`); in
    /// a build that sends no addressed write no face is any node's.
    fn peers(&self) -> Peers<'_> {
        #[cfg(feature = "publish-target")]
        {
            Peers::of(&self.session).naming(&self.session.faces)
        }
        #[cfg(not(feature = "publish-target"))]
        {
            Peers::of(&self.session)
        }
    }

    /// Write each write filter's verdict where a put reads it (`published`), and where a dropped
    /// put is handed on each one's plain way, when what they are read off moved since they were
    /// last written (`VerdictInputs`): by every hold as it lets the session go, and by a put that
    /// reads a verdict under its take, so the one walk is the one writer of every verdict a put
    /// reads. A filter holds a write back on this session when its own answer does
    /// (`SessionTables::write_filter_row_open`), read off each face's node (`Core::peers`),
    /// unless the session holds a group it does not ask, which is sent whatever the filter says
    /// (a filter addressed to one node excepted, whose node no group is), or `write-filter-scope` is off, under which
    /// the deployment's peers declare nothing and the filter's answer would hold every write back.
    fn publish_verdicts(&self, published: Published<'_>) {
        let tables = tables(&self.session.app);
        let inputs = VerdictInputs {
            written: self.session.matching.written(),
            declared: tables.declared_epoch(),
            unasked: self.filters_left_unasked(),
        };
        if self.engine.verdicts_at.get() == Some(inputs) {
            return;
        }
        self.engine.verdicts_at.set(Some(inputs));
        let scoped = self.engine.policy.write_filter_scope() != WriteFilterScope::Off;
        let peers = self.peers();
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        published.ways.publish(tables.kept_write_filter_rows());
        // A group is no one node's link, so one the filters do not ask lets no write of a filter
        // addressed to a node through.
        published
            .verdicts
            .publish(tables.kept_write_filter_rows(), |row| {
                scoped
                    && (row.node().is_some() || !inputs.unasked)
                    && !tables.write_filter_row_open(row, &peers)
            });
    }

    /// Whether an operation passes over a face whose link ended under it, before its send or in
    /// it ([`face_took`]), which no read has let go of yet, as over a face that is not up, rather
    /// than answer the link's refusal: a peer's does, as it sends to each of its peers and fails
    /// for none, as zenoh-pico's peer writes each peer's socket and reads no answer
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, &curr_peer->_socket);`). A client's one link is
    /// its session's, whose failed send is the call's, as zenoh-pico's client answers it.
    #[cfg(feature = "query")]
    fn passes_ended_links(&self) -> bool {
        self.engine.config.whatami != WhatAmI::Client
    }
}

/// How one face took a get leg's send ([`face_took`]).
#[cfg(feature = "query")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FaceTook {
    /// The link took it.
    Sent,
    /// The face's link ended under the call and the session passes over such a face
    /// ([`Core::passes_ended_links`]): its next link is told what this one missed.
    Ended,
    /// The link refused it, or ended under it in a session that answers its link's refusal.
    Refused,
}

/// What `send` to one face came to, `link_ended` read before it where `passes_ended`, and again
/// after a refused one: a link that ends in the send (a first message finds its writer gone, which
/// closes the gate to the next) or beside it is passed over as one that ended before, so which of
/// the two came first does not decide the call.
#[cfg(feature = "query")]
fn face_took(
    passes_ended: bool,
    link_ended: impl Fn() -> bool,
    send: impl FnOnce() -> bool,
) -> FaceTook {
    if passes_ended && link_ended() {
        return FaceTook::Ended;
    }
    if send() {
        FaceTook::Sent
    } else if passes_ended && link_ended() {
        FaceTook::Ended
    } else {
        FaceTook::Refused
    }
}

/// The place of the session's one group in the face table where the group is the session's
/// transport (no `multicast-beside-unicast`): the first past the dial role's, which no other face
/// takes in such a session, the open having refused a link and a port beside the group.
#[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
const GROUP_PLACE: usize = group::FIRST_GROUP_PLACE;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Core<L, C, Abi>
{
    /// The first place past the dial role's no face holds a row at, where the next face taken
    /// beside it goes (a group's place is its row's, `group::group_place`): none where every place
    /// is held, and none in a table of the dial role's face alone.
    #[cfg(feature = "listen")]
    fn free_place(&self) -> Option<usize> {
        let faces = &self.session.faces;
        (1..faces.places()).find(|at| faces.kind(*at).is_none())
    }

    /// Install the session's gate ([`Self::key_gate`]) on its tables, where a peer's message, a
    /// key it declares and a local declaration are judged, and on the replies of its own
    /// queryables; each face is given it as its link comes up (`Self::link_tables`). Before the
    /// first link is opened, so nothing reaches the session past a gate it has not.
    #[cfg(feature = "key-set-closed")]
    fn install_key_gates(&mut self) {
        let gate = self.engine.key_gate();
        tables_mut(&mut self.session.app).set_key_gate(gate);
        #[cfg(feature = "local-queryable")]
        self.session.gets.set_key_gate(gate);
    }

    /// Tell the session's tables whether they keep a row of each subscriber Interest a peer asks,
    /// as the session's `interest-future` policy says; off, an Interest is answered by
    /// subscription and nothing of it is kept. A session whose links answer (`interest-answer`
    /// on) keeps them whatever `interest-future` says, as a link's answer keeps what it is asked:
    /// an AGGREGATE Interest (a client's write filter) is answered under its own key, and a later
    /// subscription is told a FUTURE one as its answer. Before the first link is opened, so no
    /// peer asks one first.
    #[cfg(wz_interest_future)]
    fn keep_peer_interests(&mut self) {
        let keeps = self.engine.policy.interest_future() || self.engine.policy.interest_answer();
        tables_mut(&mut self.session.app).keep_interests(keeps);
    }

    /// Listen on each endpoint the config lists, as the open's persistence says
    /// ([`OpenPersistence::listen`]): a port that is required and not listened on fails the
    /// open, one that is not is passed over, as zenoh-pico's peer goes on to its connect locators
    /// past a listener it could not open (`vendor/zenoh-pico/src/net/session.c` @
    /// `if (listen_exit_on_failure) {`); a session left with nothing to open fails, as pico's
    /// does (`vendor/zenoh-pico/src/net/session.c` @
    /// `_Z_ERROR("Failed to establish primary transport via listen or connect locators");`).
    /// A port whose open the stack answers later is kept (`LinkSupervisor::ports_listening` tells
    /// it apart). A build without `listen` refuses every port.
    fn open_ports(&mut self) -> Result<(), OpenError> {
        #[cfg(feature = "listen")]
        {
            let persistence = self.engine.config.persistence;
            let mut kept = false;
            let mut passed = None;
            for row in 0..self.engine.transport.endpoints.listens() {
                let listened = self.listen_retrying(
                    |refused| {
                        matches!(refused, TransportRefusal::Listen(why) if matches!(why.why, Refusal::Link(_)))
                    },
                    |core| core.engine.transport.listen_row(row),
                );
                match listened {
                    Ok(()) => kept = true,
                    Err(why) if persistence.listen_required => return Err(why.into()),
                    Err(why) => passed = Some(why),
                }
            }
            let opens_else = self.engine.transport.endpoints.dials() > 0
                || !self.engine.config.groups.is_empty();
            match passed {
                Some(why) if !self.goes_on_without(Without::Listen(None), kept || opens_else) => {
                    Err(why.into())
                }
                _ => Ok(()),
            }
        }
        #[cfg(not(feature = "listen"))]
        {
            self.engine.transport.listen_on_config()?;
            Ok(())
        }
    }

    /// Open a listen locator, a port or a group, by `open`, again at the pace of the open's
    /// persistence (`OpenPersistence::listen`) while the network refuses it (`by_network`) and
    /// the retry lasts, as zenoh-pico opens each listen locator, a multicast group among them
    /// (`vendor/zenoh-pico/src/net/session.c` @
    /// `z_result_t _z_open_bind_listener(_z_session_rc_t *zn, _z_string_t *locator, const _z_id_t *zid, _z_config_t *config,`):
    /// a refusal no retry mends (an endpoint that does not parse) is answered at once, as pico's
    /// error that is not retried is. The retry is counted in the waits the open sleeps, which a
    /// clock the program moves would not count.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn listen_retrying<T, E>(
        &mut self,
        by_network: impl Fn(&E) -> bool,
        mut open: impl FnMut(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let persistence = &self.engine.config.persistence;
        let mut pace = RetryPace::from(persistence.listen, persistence.listen_pace, 0);
        let mut waited_us = 0_u64;
        loop {
            let refused = match open(self) {
                Err(refused) if by_network(&refused) => refused,
                other => return other,
            };
            let Some(wait_us) = pace.next_wait_us(waited_us) else {
                return Err(refused);
            };
            sleep_ms(u32::try_from(wait_us.div_ceil(1000)).unwrap_or(u32::MAX));
            waited_us = waited_us.saturating_add(wait_us);
        }
    }

    /// Judge the dial role's face before its first dial (`Self::rest_dial`), and answer whether
    /// an end of its walk is then the open's partial connectivity (`dial_refusal`): a port
    /// listens and the session is told to fail on its endpoints to dial. A port whose open is
    /// still under way does not listen yet, so it makes no partial connectivity.
    fn rest_or_require(&mut self) -> bool {
        #[cfg(any(feature = "listen", feature = "group"))]
        self.rest_dial();
        #[cfg(feature = "listen")]
        {
            self.engine.config.persistence.connect_required
                && self.engine.transport.links.ports_listening()
        }
        #[cfg(not(feature = "listen"))]
        {
            false
        }
    }

    /// Have the dial role's face rest where no endpoint answers its open, the open's connect retry
    /// over, exactly while the session goes on without its endpoints to dial
    /// (`Self::goes_on_without`), and end the session otherwise
    /// (`UnicastLink::rest_when_unreached`, `UnicastLink::end_when_unreached`): the one rule
    /// a listen locator is judged by, read for the connect locators. Asked before the first dial
    /// and again whenever a listen locator is let go of, so the face rests on what the session
    /// still holds; a face whose walk already ended at rest dials nothing more either way.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn rest_dial(&mut self) {
        if self.engine.transport.endpoints.dials() == 0 {
            return;
        }
        let rests = self.goes_on_without(Without::Dial, false);
        if let Some(place) = self.session.faces.get_mut(0) {
            if rests {
                place.row.life.rest_when_unreached();
            } else {
                place.row.life.end_when_unreached();
            }
        }
    }

    /// The times the life of each of the session's links is counted in: asked of a face taken
    /// beside the dial role's, which only this build holds.
    #[cfg(feature = "listen")]
    fn link_times(&self) -> LinkTimes {
        link_times(&self.engine.config)
    }

    /// Read the face at `at` as one that no longer stands (`UpFacts`) once its link's session is
    /// no longer `established`, as the face's own read, which steps the link, reads it off its
    /// own handle on the link's actions: called by that read under the session's lock and before
    /// it lets go of it, so a face stands for a reader of the session exactly while its link's
    /// session does, and the look lends nothing of the face's send place, which a send may hold.
    /// Its facts stay until the loss is taken, which is told by them.
    fn end_closed_facts(
        &mut self,
        at: usize,
        established: bool,
        cause: wz_session_core::link::LinkCause,
    ) {
        // Looked at in place first: a face reached to be written counts as a move of the links,
        // which a look that ended no session must not make.
        let stands = self
            .session
            .faces
            .place(at)
            .is_some_and(|place| place.face.facts(place.row).is_some());
        if !face_ended(stands, established) {
            return;
        }
        if let Some(facts) = self
            .engine
            .transport
            .links
            .face_mut(&mut self.session.faces, at)
            .and_then(|face| face.up.facts.as_mut())
        {
            facts.ended = true;
            // The face's departure tells why: what the session was told its link ended for.
            #[cfg(feature = "connectivity")]
            if let Some(row) = facts.row.as_mut() {
                row.cause = cause;
            }
            #[cfg(not(feature = "connectivity"))]
            let _ = cause;
        }
    }

    /// Tell the peer of every face whose link is up everything the session holds again, as a link
    /// that has just come up is told (`begin_replay`), at the session's pace; the count of faces.
    /// What the application asks for when it holds that a peer lost declarations the session made.
    /// A face whose first turn the replay is given up on is not counted: its link ends, and the
    /// read's next look at the face takes it as lost. `legs` is what the caller holds
    /// of the faces, through which each is told. A build that writes plans begins each face's
    /// replay under the lock and tells each its first turn from a plan of its own
    /// (`CoopEngine::redeclare_faces`).
    #[cfg(not(wz_plans))]
    fn redeclare(&mut self, legs: &mut Legs<'_, C, L, Abi>) -> usize {
        let now_ms = self.engine.clock.now_us() / 1000;
        let places = self.session.faces.places();
        (0..places)
            .filter(|&at| self.redeclare_on(at, now_ms, legs))
            .count()
    }

    /// Tell the peer of the face at `at` everything the session holds again (`redeclare`),
    /// through `legs`: whether it was told, which a place with no face, or a face whose link is
    /// not up, is not.
    #[cfg(not(wz_plans))]
    fn redeclare_on(&mut self, at: usize, now_ms: u64, legs: &mut Legs<'_, C, L, Abi>) -> bool {
        let up = self
            .session
            .faces
            .place(at)
            .is_some_and(|place| place.face.up(place.row).is_some());
        if !up {
            return false;
        }
        match self
            .engine
            .begin_replay(&mut self.session, at, now_ms, legs)
        {
            TurnEnd::Kept => true,
            TurnEnd::EndsLink => {
                if let Some(wire) = self
                    .session
                    .faces
                    .place(at)
                    .and_then(|place| place.face.up_wire(place.row))
                {
                    wire.abort();
                }
                false
            }
        }
    }

    /// How many groups the open joins: the session's one group, its transport, unless
    /// `multicast-beside-unicast` holds groups beside its links, then each the config lists.
    #[cfg(feature = "group")]
    fn group_count(&self) -> usize {
        #[cfg(not(feature = "multicast-beside-unicast"))]
        {
            usize::from(!self.engine.config.groups.is_empty())
        }
        #[cfg(feature = "multicast-beside-unicast")]
        {
            self.engine.config.groups.len()
        }
    }

    /// The place of the face table the group of the config's row `at` is joined at: the first
    /// place past the dial role's for the session's one group, or, where `multicast-beside-unicast`
    /// holds groups beside the session's links, the place the group's row names, taken before any
    /// other face, the open having refused a second group and a link beside it (`admit_carrier`).
    /// A place held, or past the table, refuses the group before the stack is asked.
    #[cfg(feature = "group")]
    fn group_place_of(&self, at: usize) -> Result<usize, OpenError> {
        #[cfg(not(feature = "multicast-beside-unicast"))]
        {
            debug_assert_eq!(at, 0, "the session's transport is its one group");
            Ok(GROUP_PLACE)
        }
        #[cfg(feature = "multicast-beside-unicast")]
        {
            // The open counts a set of tables and a receive buffer for each group up to
            // `GROUP_FACES`, so a group past them is refused before it takes a set: a set left
            // beside them is a face's that `max_faces` admits, and no buffer is left for the
            // group's datagrams.
            if at >= crate::arena::GROUP_FACES {
                return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
            }
            group::group_place(at)
                .filter(|&place| {
                    place < self.session.faces.places() && self.session.faces.kind(place).is_none()
                })
                .ok_or(OpenError::NoTask(SpawnRefusal::NoTaskCell))
        }
    }

    /// A build without `group` joins no group: a config that lists one is refused by name.
    #[cfg(not(feature = "group"))]
    fn join_groups(&mut self) -> Result<(), OpenError> {
        if !self.engine.config.groups.is_empty() {
            return Err(OpenError::Group(EndpointRefusal::new(
                EndpointAt::Group(0),
                Refusal::GroupsNotBuilt,
            )));
        }
        Ok(())
    }

    /// Read the endpoint of the config's group `at` into the plan each of its joins is opened from,
    /// kept in the group's row of the table of groups (`TransportState::plan_group`), where the
    /// open admits the group: the plan holds the endpoint as written, so the config's copy of the
    /// text is let go of and the row's is the session's one. [`OpenError::Group`] naming the row
    /// for an endpoint that names no group this build joins, the config's text left as it was.
    #[cfg(feature = "group")]
    fn plan_group(&mut self, at: usize) -> Result<(), OpenError> {
        let EngineHalf {
            config,
            transport,
            groups,
            ..
        } = &mut self.engine;
        let Some(join) = config.groups.get_mut(at) else {
            return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
        };
        let plan = transport
            .plan_group(&join.endpoint)
            .map_err(|why| OpenError::Group(EndpointRefusal::new(EndpointAt::Group(at), why)))?;
        join.endpoint = String::new();
        groups.set_plan(at, plan);
        Ok(())
    }

    /// Join the group of the config's row `at` as the face at place `at_place`, in two phases, as
    /// a prepare comes before its commit: first what can refuse the join, the stack's join of the
    /// group, its driver held and its state made in the group's row of the table of groups, and its
    /// session and send part given the row's pump `column`; then the face, its set made where it
    /// lies in the face table and its record, all of which the open's plan sized, the face's row
    /// of the reads made by the caller before. A join refused before its face is made leaves the
    /// face table as it was.
    #[cfg(feature = "group")]
    fn join_group_face(
        &mut self,
        at: usize,
        at_place: usize,
        column: &mut group::GroupColumn<'_, SinkOf<L>, C, GroupOf<L>, Abi>,
    ) -> Result<(), OpenError> {
        // The key of the group's row of the table of groups, made at the open for each group the
        // config states up to `GROUP_FACES`, which the group's place names.
        let Some(key) = self.engine.groups.key_at(at_place) else {
            return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
        };
        let id = self.engine.transport.links.next_face_id();
        let held = HeldFace::new(at_place, id);
        let group = self.listen_retrying(
            // A group on another's port is refused for as long as the other is joined.
            |refused| {
                matches!(refused, OpenError::Group(why)
                    if matches!(why.why, Refusal::Link(link)
                        if link != wz_session_core::transport_refusal::LinkOpenError::GroupPortShared))
            },
            |core| core.join_group(held, at, &mut *column),
        )?;
        self.make_group_face(at, held)?;
        self.hold_group_room(at_place, &group);
        // The group's join is held in its row of the table of groups, which its face names.
        self.engine.groups.hold(key, group);
        self.engine.transport.links.advance_face_id();
        Ok(())
    }

    /// Judge the join of the group of the config's row `at` (`joined`) as the open judges a port
    /// it could not listen on: a group the stack did not join, or whose link did not open, is
    /// passed over where the session goes on without it (`Self::goes_on_without`), what the open
    /// still dials or joins past it counted as ahead; any other refusal is the open's.
    #[cfg(feature = "group")]
    fn group_judged(&self, at: usize, joined: Result<(), OpenError>) -> Result<(), OpenError> {
        let Err(refused) = joined else {
            return Ok(());
        };
        let ahead = self.engine.transport.endpoints.dials() > 0
            || at.saturating_add(1) < self.engine.config.groups.len();
        if matches!(refused, OpenError::Group(_))
            && self.goes_on_without(Without::Listen(None), ahead)
        {
            return Ok(());
        }
        Err(refused)
    }

    /// Make the face of the group of the config's row `at`, which `face` names: its set made where
    /// it lies in the session's table of faces, and no record, the place's kind being the group's.
    /// They are the face's for as long as the session holds the group, across its joins, and
    /// answer a query whose key they cannot resolve by the session's policy. Refused only where the
    /// place is held or past the table, which the open's plan and its place rule out.
    #[cfg(feature = "group")]
    fn make_group_face(&mut self, at: usize, face: HeldFace) -> Result<(), OpenError> {
        let at_place = face.at();
        #[cfg(feature = "transport-shm")]
        let reader = self.engine.group_shm(at).map(SessionShm::reader);
        let times = link_times(&self.engine.config);
        let reply_keys = self.engine.config.reply_keys;
        #[cfg(all(feature = "key-set-closed", feature = "query"))]
        let gate = self.engine.key_gate();
        let Core {
            engine: EngineHalf { policy, .. },
            session,
            ..
        } = &mut *self;
        // SAFETY: `make_place` writes the place whole, the row's set columns by the sets' maker.
        let taken = unsafe {
            session
                .faces
                .take(at_place, FaceKind::Group, |place, sets| {
                    registry::make_place(
                        place,
                        face.id(),
                        (times, LinkRole::Taken, 0),
                        link_sets::group(at),
                        |row| sets.make_set(at_place, row),
                        // A group's place holds no face record: its kind is the group's.
                        |record| {
                            record.write(wz_runtime_coop::faces::TablePlace::free());
                        },
                    );
                })
        };
        if taken.is_none() {
            return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
        }
        let Some(place) = session.faces.get_mut(at_place) else {
            return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
        };
        let set = &mut *place.row;
        set.answer_unresolved_with(policy.query_unanswerable_final());
        set.read_reply_keys_in(reply_keys);
        // A group of shared memory negotiates nothing with its members: its face reads every
        // descriptor a member sends, as upstream's multicast transport maps every message it
        // receives once it holds a shared-memory context
        // (`io/zenoh-transport/src/multicast/rx.rs` @ `if let Some(shm_context) = &self.shm_context {`),
        // and holds no handoff, which an unreliable transport has none of.
        #[cfg(feature = "transport-shm")]
        if let Some(reader) = &reader {
            registry::read_shm_with(set, reader);
            registry::ShmStamp::UNHANDED.stamp(set);
        }
        #[cfg(all(feature = "key-set-closed", feature = "query"))]
        set.replies.set_key_gate(gate);
        // Each member's keyexprs are its own, and the face holds them all.
        #[cfg(feature = "multicast-declarations")]
        set.hold_aliases_for(crate::arena::GROUP_FACE_ALIASES);
        // An id of the key ids every node shares is read on the group as on a link.
        #[cfg(feature = "shared-key-ids")]
        if let Some(ids) = &session.key_ids {
            set.read_shared_key_ids(ids.clone());
        }
        session.matching.wrote();
        Ok(())
    }

    /// A droppable publish that finds the session held asks the group's socket for room as it asks
    /// a link's, and its wait goes with the group's face, at place `at`.
    #[cfg(feature = "group")]
    fn hold_group_room(&mut self, at: usize, group: &GroupFace<SinkOf<L>, C, GroupOf<L>, Abi>) {
        if let Some(on) = group.room() {
            self.engine.rooms.hold(at, on);
        }
    }

    /// The face of the least id past `after` (any, for none) whose link is up and that `reach`
    /// takes a get to, when `remote`: how a get limited to a set, a querier's under
    /// `write-filter-scope = link`, or one addressed to one node, walks the faces it asks, in the
    /// order `TransportState::next_up_face` walks them.
    ///
    /// One walk of the places, each read once for its link, its reach and its id, where a walk for
    /// the least face up past `after` and another for that face's reach were made again for each
    /// face the reach turned away.
    #[cfg(feature = "query")]
    fn next_face_on(
        &self,
        remote: bool,
        after: Option<FaceId>,
        reach: Reach<'_>,
    ) -> Option<FaceId> {
        if !remote {
            return None;
        }
        // The router asks the faces for the session (`EngineHalf::speaks_on_faces`).
        #[cfg(feature = "router")]
        if !self.engine.speaks_on_faces() {
            return None;
        }
        self.session
            .faces
            .placed()
            .filter(|(_, place)| {
                place.face.up(place.row).is_some()
                    && reach.face(place.row)
                    && reach.reaches_peer(|| {
                        place
                            .face
                            .facts(place.row)
                            .and_then(|facts| facts.peer.as_ref())
                    })
            })
            .filter_map(|(_, place)| place.face.id(place.row))
            .filter(|id| after.is_none_or(|after| *id > after))
            .min()
    }

    /// The link of face `id` while it is up, which a send to that face's peer goes over.
    // Out of line: a get's walk of the faces looks for the link before its leg is held and again
    // after, each look a copy of the walk inlined.
    #[cfg(feature = "query")]
    #[inline(never)]
    fn up_wire(&self, id: FaceId) -> Option<FaceLink<'_, C, L, Abi>> {
        let (_, place) = self
            .session
            .faces
            .placed()
            .find(|(_, place)| place.row.id == id)?;
        place.face.up_wire(place.row)
    }

    /// The head of the receive buffer `payload` lies in, for a subscriber that keeps the payload to
    /// take a share of the buffer rather than copy it: named only while the pool keeps another
    /// buffer free, so the links can read on while the payload is kept, and `None` for an empty
    /// payload or one that lies in no buffer of the pool.
    #[cfg(not(wz_on_use))]
    fn payload_cell(&self, payload: &[u8]) -> Option<wz_session_core::byte_cells::PayloadCell> {
        let pool = self.engine.rx_shares.as_ref()?;
        if payload.is_empty() || pool.in_use() >= pool.capacity() {
            return None;
        }
        pool.payload_cell(payload.as_ptr())
    }

    /// The links of the faces that are up, each with its face's place: what a put is sent over.
    fn up_wires_at(&self) -> impl Iterator<Item = (usize, FaceLink<'_, C, L, Abi>)> {
        self.up_wires_on(Reach::every())
    }

    /// [`Self::up_wires_at`] of the faces `reach` takes a put to (`filter_scope`): those its set
    /// of links admits and, under `write-filter-scope = link`, those whose peer declared what its
    /// filter counts; of a put addressed to one node, that node's face alone, read off what the
    /// face's link said of its peer as it came up.
    fn up_wires_on<'r>(
        &'r self,
        reach: Reach<'r>,
    ) -> impl Iterator<Item = (usize, FaceLink<'r, C, L, Abi>)> + 'r {
        self.session
            .faces
            .placed()
            .filter(move |(_, place)| {
                reach.face(place.row)
                    && reach.reaches_peer(|| {
                        place
                            .face
                            .facts(place.row)
                            .and_then(|facts| facts.peer.as_ref())
                    })
            })
            .filter_map(|(at, place)| Some((at, place.face.up_wire(place.row)?)))
    }

    /// The places of the groups `reach` takes a put or a get to (`Reach::groups`): `None` for
    /// every group, read off each group's face, whose peers are its members.
    #[cfg(feature = "group")]
    fn groups_reached(&self, reach: Reach<'_>) -> Option<filter_scope::GroupPlaces> {
        let faces = &self.session.faces;
        reach.groups(self.engine.groups.joins().map(|group| {
            let row = faces.get(group.at()).map(|place| &*place.row);
            (group.at(), group.declarations(), row)
        }))
    }

    /// The link of the face at place `at` a query came over under `generation`, while it is up
    /// and still the link of that session: where the query's answer goes. Read off the face's
    /// record of the link, as a lend of the link may find it held by the face's own read. `None`
    /// once the place holds another session, whose peer never asked the query.
    #[cfg(feature = "queryable")]
    fn answer_wire(&self, at: usize, generation: u64) -> Option<FaceLink<'_, C, L, Abi>> {
        let place = self.session.faces.place(at)?;
        match &place.face.up.facts {
            Some(facts) if facts.generation == generation => place.face.up_wire(place.row),
            _ => None,
        }
    }

    /// Whether the face at the place a Final left in its row goes to is up on the session its
    /// query came on ([`Self::answer_wire`], read off the generation's key the row keeps), or is
    /// the group the query came in on, under the same join of it.
    #[cfg(wz_finals_kept)]
    fn answers_unsent(&self, unsent: &wz_session_core::query_plane::UnsentFinal) -> bool {
        #[cfg(feature = "group")]
        if let Some(group) = group_at(&self.session.faces, &self.engine.groups, unsent.place()) {
            return group.answers_unsent(unsent);
        }
        let Some(place) = self.session.faces.place(unsent.place()) else {
            return false;
        };
        matches!(
            (place.face.up(place.row), &place.face.up.facts),
            (Some(_), Some(facts)) if unsent.is_of(facts.generation)
        )
    }

    /// Take the entity `row` names out of the tables, of any kind: the one body of a row's going,
    /// an undeclaration's and a declaration's taken back whole alike. Its row goes, every face's
    /// replay is moved past its place, the key expression declarations it held last are
    /// retracted, and the row is handed back, with the program's callback, to be let go of after
    /// the lock (`None` inside while a call of it runs). An undeclaration (`tell`) tells each link
    /// and group its links admit the entity's retraction; a declaration taken back tells nothing
    /// of the entity, which no destination holds. Nothing for a row that stands in no slot.
    // Out of line: the undeclaration of every kind and the declaration's take-back share it.
    #[inline(never)]
    fn remove_row(
        &mut self,
        row: DeclaredRow,
        tell: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> Option<Option<wz_session_core::session_tables::TakenRow<CoopRows<Abi>>>> {
        // The entity's place is read while the row and the declarations it holds stand, as every
        // face's replay counts them until each retraction is told. A row of an earlier generation,
        // or of another kind than its table's name says, is retracted by nothing.
        let place = self.place_of(row);
        // What the links are told the tables read off the rows as they went: the entity's links,
        // and the place and links of each declaration it held last.
        let undeclared = tables_mut(&mut self.session.app).undeclare_entity(row)?;
        // The rows went before the links and the groups are told: a send never finds the tables
        // borrowed. The retraction names the key as the row named it, from the facts the row
        // handed as it went, which hold its key past the row.
        let gone = tell
            .then(|| retraction_of(row.table, undeclared.id, undeclared.retraction.as_ref()))
            .flatten();
        self.retract(place, gone, undeclared.links, legs);
        self.retract_keyexpr(undeclared.keyexpr, legs);
        self.retract_keyexpr(undeclared.named, legs);
        Some(undeclared.taken)
    }

    /// Undeclare the entity `row` names, under either hold of the session ([`CoopEngine::undeclare_row`]):
    /// its row taken out and its retraction told ([`Self::remove_row`]), and a listener declared on
    /// a key taking the filter it owns with it, its Interest ended. With `joins`, the row's calls
    /// in flight are joined, said before the row is retired so the call that ends last reads it.
    /// What the tables handed back, and the join; nothing for a row that stands in no slot.
    // Out of line: the live session's undeclaration and that of a session a step ended are this one
    // body.
    #[inline(never)]
    fn take_entity(
        &mut self,
        row: DeclaredRow,
        joins: bool,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> Option<(
        Option<wz_session_core::session_tables::TakenRow<CoopRows<Abi>>>,
        Option<Joined>,
    )> {
        let joined = joins
            .then(|| join_latch(tables(&self.session.app).join_entity(row)))
            .flatten();
        #[cfg(feature = "key-matching-listener")]
        let owned = owned_filter(tables(&self.session.app), row);
        let removed = self.remove_row(row, true, legs);
        #[cfg(feature = "key-matching-listener")]
        if let Some(filter) = owned {
            self.unwatch_filter(filter, legs);
        }
        removed.map(|taken| (taken, joined))
    }

    /// Undeclare the write filter `filter` once no matching listener is declared on it: its row
    /// leaves the tables, then the links are told the end of its Interest, at the place it held in
    /// the replay's order, the groups it asked are told the asking ended, and the declaration its
    /// key was named by is given back as a holder's is. `None` when the tables held no such filter,
    /// `Some(None)` once it went, and the listener declared on it while one is, nothing done.
    // Out of line: a filter's undeclaration and that of a listener that owns its filter end the
    // filter by this one body.
    #[inline(never)]
    fn unwatch_filter(
        &mut self,
        filter: WriteFilterHandle,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> Option<Option<MatchingListenerHandle>> {
        // The place, the set its Interest was told through and the id the groups were asked by
        // are read while the filter stands.
        let (place, links) = {
            let tables = tables(&self.session.app);
            if let Some(listener) = tables.listener_on(filter) {
                return Some(Some(listener));
            }
            (
                filter_rank(tables, filter),
                tables.links_of(DeclaredRow::of(filter)),
            )
        };
        // A listener's own filter asked no group; an entity's asked each group by the id its row
        // spent, whether or not the links were asked an Interest by it.
        #[cfg(feature = "group")]
        let asked_groups = tables(&self.session.app)
            .kept_write_filter(filter)
            .and_then(|row| row.group_ask_id());
        #[cfg(not(feature = "group"))]
        let asked_groups = None;
        let gone = tables_mut(&mut self.session.app).unwatch(filter)?;
        // The row went before the links are told: a send never finds the tables borrowed.
        self.end_interest(gone.interest_final, asked_groups, place, links, legs);
        // The key expressions come first in the replay's order, so the Interest's end moved no
        // place of theirs.
        if let Some(held) = gone.held {
            self.let_go_of_keyexpr(held, legs);
        }
        Some(None)
    }

    /// Give back one hold of the declaration `row` names, the last retracting it: its place read
    /// while it stands, then its row let go of, then the links told. The one body of a key's
    /// release, for a holder the program keeps and for a write filter's row alike.
    // Out of line: a key's release, a filter's unwatch and a refused declaration's give-back each
    // let go of a hold through this one body.
    #[inline(never)]
    fn let_go_of_keyexpr(&mut self, row: KeyexprHandle, legs: &mut Legs<'_, C, L, Abi>) {
        let gone = tables_mut(&mut self.session.app).let_go_of_keyexpr(row);
        // The row went before the links are told: a send never finds the table borrowed.
        self.retract_keyexpr(gone, legs);
    }

    /// Take back the key expression declaration `row` names, which failed whole as it was announced
    /// (`Core::announce_whole`): its place is read while it stands, its row goes, and every face's
    /// replay is moved past the place it counted it at. No destination is told: none took it, and
    /// no group was told it.
    fn take_back_keyexpr(&mut self, row: KeyexprHandle, legs: &mut Legs<'_, C, L, Abi>) {
        let place = self.place_of(DeclaredRow::of(row));
        tables_mut(&mut self.session.app).undeclare_keyexpr(row);
        self.retract(place, None, RowLinks::ANY, legs);
    }

    /// Tell the links whose peers were told of it, and each group the session joined, that the
    /// declaration `gone` is retracted, at the place its rank gives it in the replay's order and
    /// to the links of its set, once the tables let it go: what its last holder's going sends,
    /// after the rows went, so a send never finds the tables borrowed. Nothing for a declaration
    /// another holder still holds.
    #[inline(never)]
    fn retract_keyexpr(
        &mut self,
        gone: Option<wz_session_core::session_tables::KeyexprGone>,
        legs: &mut Legs<'_, C, L, Abi>,
    ) {
        let Some(gone) = gone else {
            return;
        };
        let place = self.place(DeclaredTable::Keyexprs, gone.rank.get());
        self.retract(place, Some(Delta::KeyexprGone(gone.id)), gone.links, legs);
    }

    /// Ask each link, through `legs`, and each group the session joined for the tokens of the
    /// liveliness subscriber `handle`, from its row as it stands now. A subscriber its own
    /// history's callback undeclared asks nothing: its row is gone, and so is its place in the
    /// replay's order.
    #[cfg(feature = "liveliness")]
    fn ask_liveliness_subscriber(
        &mut self,
        handle: LivelinessSubscriberHandle,
        legs: &mut Legs<'_, C, L, Abi>,
    ) {
        let stands = tables(&self.session.app)
            .liveliness_subscribers()
            .get(handle)
            .is_some();
        if !stands {
            return;
        }
        self.announce(DeclaredRow::of(handle), None, legs);
    }

    /// Each member of the group whose face lies at place `at` went with the group's session, which
    /// ended: its departure held untold, as a member's that left alone is, its row kept until that
    /// is told. A member that went before is not told again.
    #[cfg(feature = "group")]
    fn members_went(&mut self, at: usize) {
        let faces = &mut self.session.faces;
        loop {
            let Some(id) = faces.peers_of(at).next().map(|(id, _)| id) else {
                break;
            };
            #[cfg(feature = "connectivity")]
            let went = faces.depart_peer(at, id, &self.session.watchers);
            #[cfg(not(feature = "connectivity"))]
            let went = faces.drop_peer(at, id);
            if !went {
                break;
            }
        }
    }

    /// Move the group whose row lies at place `at` on, at `now_us`, a reading of the session's
    /// clock; a place no group stands at is passed over. A group whose session ended on its own
    /// (its link was lost) takes with it what its members declared and the gets asked of them, as
    /// a lost link does, and is joined again `redial_ms` later, and again after each attempt that
    /// fails, as zenoh-pico's reopen task rejoins a lost multicast transport on the period it
    /// redials a lost link. Which ends are worth a new join is the session core's rule
    /// (`MulticastOutcome::warrants_rejoin`); a session that redials nothing joins nothing again.
    /// Where the read steps each group's session itself, the row's own turn moves it
    /// (`CoopEngine::row_turn`), so no read walks the face table again for the groups, and a join
    /// again is given the row's pump `column`, which that turn lends.
    #[cfg(feature = "group")]
    fn upkeep_group(
        &mut self,
        at: usize,
        now_us: u64,
        redial_ms: Option<u64>,
        column: &mut group::GroupColumn<'_, SinkOf<L>, C, GroupOf<L>, Abi>,
    ) {
        let again_at = |ms: u64| now_us.saturating_add(ms.saturating_mul(1000));
        let Some(group) = group_at_mut(&self.session.faces, &mut self.engine.groups, at) else {
            return;
        };
        let id = group.id();
        let row = group.row();
        let face = HeldFace::new(group.at(), id);
        let outcome = group.take_outcome();
        let rejoins = group.rejoins();
        if let Some(outcome) = outcome {
            // A join refused before any was joined is joined again when the judgment of it said,
            // not at the redial.
            let opened_again = group.take_open_again();
            // What the join received is retired as its end is read: a join of the group again
            // places its cells in the group's row, the ended join's own let go of.
            #[cfg(feature = "resource-snapshot")]
            self.engine.retired_groups.retire(&group.ended_reading());
            self.engine.lose_link(&mut self.session, id);
            self.members_went(face.at());
            let redialled = redial_ms
                .filter(|_| rejoins && outcome.warrants_rejoin())
                .map(again_at);
            if let Some(at_us) = opened_again.or(redialled) {
                self.rejoin_group_at(at, at_us);
            }
            return;
        }
        let due = group_at(&self.session.faces, &self.engine.groups, at)
            .is_some_and(|group| group.rejoin_due(now_us));
        if due {
            let joined = self.join_group(face, row, column);
            match joined {
                Ok(joined) => {
                    self.hold_group_room(face.at(), &joined);
                    // The new join was given the row's pump column, in the place of the one that
                    // ended, by the turn of the row that holds the row's read slot
                    // (`CoopEngine::group_look`), and that turn asks the liveliness subscribers'
                    // tokens again once it holds the row's send place (`Self::ask_group`), as the tokio engine's group asks again when
                    // it comes up. What the session announced is not told again: neither upstream
                    // tells a group that comes up of the entities a session already holds.
                    #[cfg(feature = "liveliness")]
                    joined.owe_liveliness_ask();
                    if let Some(ended) =
                        group_at_mut(&self.session.faces, &mut self.engine.groups, at)
                    {
                        // A change of a member untold outlives the join that ended in the
                        // member's peer row of the group's face; what the join received was
                        // retired as its end was read.
                        let opening = ended.opening();
                        *ended = joined;
                        ended.carry_opening(opening);
                    }
                }
                Err(_) => {
                    // A join again refused before any was joined is judged as the open judges
                    // it (`Self::group_join_judged`), by the turn that made it.
                    if group_at_mut(&self.session.faces, &mut self.engine.groups, at)
                        .is_some_and(GroupFace::refused_again)
                    {
                        return;
                    }
                    if let Some(ms) = redial_ms {
                        self.rejoin_group_at(at, again_at(ms));
                    }
                }
            }
        }
    }

    /// Ask `group`, through `push`, for the declarations each write filter of the session's
    /// entities asks for, in the group's own words (`GroupFace::tell`): by the id the filter
    /// spent, as its declaration asked the groups, with the key as the group is told it. None
    /// under `write-filter-scope = off`, which asks no group, as a filter's declaration asks none
    /// then. Asked again of a group once a member let go of for a gap arrived again: that member
    /// declares nothing to a node it holds no change of, and its declarations were retracted
    /// here when it was let go of.
    #[cfg(feature = "group")]
    fn ask_filters_of<P: group::GroupPush + ?Sized>(
        &self,
        group: &GroupFace<SinkOf<L>, C, GroupOf<L>, Abi>,
        push: &P,
    ) {
        if self.engine.policy.write_filter_scope() == WriteFilterScope::Off {
            return;
        }
        let tables = tables(&self.session.app);
        for (_, row) in tables.kept_write_filter_rows() {
            if let Some(id) = row.group_ask_id() {
                let wire = group::wire_key_of(tables.filter_wire_of(row));
                let ask = group::FilterAsk {
                    id: u64::from(id),
                    plane: filter_plane_of(row.plane()),
                    keyexpr: row.key(),
                    names: wire.names_in(row.key()),
                };
                group.tell(
                    push,
                    &Delta::Filter {
                        links: None,
                        groups: Some(ask),
                    },
                );
            }
        }
    }

    /// What the group at place `at` owes its members, asked through `push`, the group's send part
    /// as the read's hold of the group's row's send place reaches it, with the session taken after
    /// that place (`CoopEngine::group_look`): its members' keyexprs once the join's first JOIN has
    /// left, as `Self::ask_group_for_keyexprs` asks them where each face's session is a task,
    /// and, for a join again, the tokens of each of the session's liveliness subscribers. A member
    /// let go of for a gap that arrived again (`GroupFace::renew_asks`) owes the group all of
    /// these again and the asks of the session's write filters ([`Self::ask_filters_of`]).
    #[cfg(feature = "group")]
    fn ask_group(&mut self, at: usize, push: &dyn group::GroupPush) {
        let Some(group) = group_at(&self.session.faces, &self.engine.groups, at) else {
            return;
        };
        let again = group.renew_asks();
        if group.owes_keyexpr_ask() {
            if let Some(interest_id) = self.session.take_entity_id() {
                group.ask_keyexprs(push, u64::from(interest_id));
            }
        }
        #[cfg(feature = "liveliness")]
        {
            let owed = group.take_liveliness_ask();
            if owed || again {
                self.ask_liveliness_of(group, push);
            }
        }
        if again {
            self.ask_filters_of(group, push);
        }
    }

    /// Ask `group`, through `push`, for the tokens of each of the session's liveliness subscribers
    /// whose links reach it, each read off its row as a link is told it (`replay::declared_value`)
    /// and told in the group's own words (`GroupFace::tell`): what a join again owes the group. A
    /// subscriber limited to a set asks the groups whose slots it names alone.
    #[cfg(all(feature = "group", feature = "liveliness"))]
    fn ask_liveliness_of<P: group::GroupPush + ?Sized>(
        &self,
        group: &GroupFace<SinkOf<L>, C, GroupOf<L>, Abi>,
        push: &P,
    ) {
        let tables = tables(&self.session.app);
        let rows = tables.liveliness_subscribers().iter();
        for (handle, _) in
            rows.filter(|(_, row)| link_sets::reaches_group(row.links(), group.row()))
        {
            if let Some(ask) = replay::declared_value(tables, DeclaredRow::of(handle), None) {
                group.tell(push, &ask);
            }
        }
    }

    /// Join the group whose row lies at place `at` again at `at_us`, on the session's clock; a
    /// place no group stands at waits for nothing.
    #[cfg(feature = "group")]
    fn rejoin_group_at(&mut self, at: usize, at_us: u64) {
        if let Some(group) = group_at_mut(&self.session.faces, &mut self.engine.groups, at) {
            group.wait_to_rejoin(at_us);
        }
    }

    /// Listen again, at `now_us` on the session's clock, on each port whose time came
    /// (`LinkSupervisor::port_due_again`), each refusal judged as a port refused after the open
    /// returned is (`Self::port_refused_at`): `Err` when that ends the session.
    #[cfg(feature = "listen")]
    fn listen_again(&mut self, now_us: u64) -> Result<(), TransportRefusal> {
        while let Some(row) = self.engine.transport.links.port_due_again(now_us) {
            if let Err(refused) = self.engine.transport.listen_row(row) {
                self.port_refused_at(row, refused, now_us)?;
            }
        }
        Ok(())
    }

    /// Judge a port whose open the network refused once the session's open had returned with it
    /// under way (`refused`), at `now_us` on the session's clock, as the open judges a port it
    /// could not listen on (`Self::open_ports`): by the row the refusal names
    /// (`Self::port_refused_at`), and a refusal that names none as one whose port is gone.
    #[cfg(feature = "listen")]
    fn port_refused(
        &mut self,
        refused: TransportRefusal,
        now_us: u64,
    ) -> Result<(), TransportRefusal> {
        match &refused {
            TransportRefusal::Listen(EndpointRefusal {
                endpoint: EndpointAt::Listen(row),
                ..
            }) => self.port_refused_at(*row, refused, now_us),
            _ => self.judge_ports(refused),
        }
    }

    /// Judge the port in `row`, refused with `refused` at `now_us` after the session's open
    /// returned, as the open retries a port it could not listen on (`Self::listen_retrying`): a
    /// refusal of the network is tried again at the pace of the open's persistence
    /// (`OpenPersistence::listen`), counted from the port's first such refusal, the port
    /// listened on again when the wait is over (`Self::listen_again`); once the retry is over,
    /// and for a refusal no retry mends (an endpoint that does not parse), the port is let go of
    /// and the session judged without it (`Self::judge_ports`).
    #[cfg(feature = "listen")]
    fn port_refused_at(
        &mut self,
        row: usize,
        refused: TransportRefusal,
        now_us: u64,
    ) -> Result<(), TransportRefusal> {
        if matches!(&refused, TransportRefusal::Listen(why) if matches!(why.why, Refusal::Link(_)))
        {
            let kept = self.engine.transport.links.port_pace(row);
            if let Some((pace, again_us)) = self.listen_again_pace(kept, now_us) {
                self.engine
                    .transport
                    .links
                    .listen_again_at(row, pace, again_us);
                return Ok(());
            }
        }
        self.engine.transport.links.let_go_port(row);
        self.judge_ports(refused)
    }

    /// Judge the session after a port was let go of for `refused`: a port the open requires
    /// (`OpenPersistence::listen_required`) ends it with the refusal, and so does a loss that
    /// leaves it no port, endpoint to dial that still stands, or group. A port held is one that
    /// listens, is under way or waits to be listened on again. Where the session goes on, the
    /// dial role's face is judged again on what is left (`Self::rest_dial`).
    #[cfg(feature = "listen")]
    fn judge_ports(&mut self, refused: TransportRefusal) -> Result<(), TransportRefusal> {
        if !self.rest_or_end(Without::Listen(None)) {
            return Err(refused);
        }
        Ok(())
    }

    /// Whether the session goes on without the listen locator `without` names, let go of after
    /// the open returned (`Self::goes_on_without`, nothing counted ahead), and, where it does, the
    /// locator passed over, a group by its place (`GroupFace::pass_over`), and the dial role's face
    /// judged again on what is left (`Self::rest_dial`). `false` when the session ends.
    // Out of line: a port's loss and a group's are judged by this one body.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(never)]
    fn rest_or_end(&mut self, without: Without) -> bool {
        if !self.goes_on_without(without, false) {
            return false;
        }
        #[cfg(feature = "group")]
        if let Without::Listen(Some(at)) = without {
            if let Some(group) = group_at_mut(&self.session.faces, &mut self.engine.groups, at) {
                group.pass_over();
            }
        }
        self.rest_dial();
        true
    }

    /// The next try of a listen locator, a port or a group, the network refused at `now_us` on
    /// the session's clock after the open returned, at the pace of the open's persistence
    /// (`OpenPersistence::listen`): the pace as the locator's last refusal left it (`kept`), or
    /// counted from now for its first, moved on, and when the try is made; `None` once the retry
    /// is over, at once where the open tries nothing again.
    // Out of line: a port's retry and a group's read the one pace.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(never)]
    fn listen_again_pace(&self, kept: Option<RetryPace>, now_us: u64) -> Option<(RetryPace, u64)> {
        let persistence = &self.engine.config.persistence;
        let mut pace = kept.unwrap_or_else(|| {
            RetryPace::from(persistence.listen, persistence.listen_pace, now_us)
        });
        let wait_us = pace.next_wait_us(now_us)?;
        Some((pace, now_us.saturating_add(wait_us)))
    }

    /// Whether the session goes on without what `without` names, a listen locator (a port or a
    /// group) or the endpoints to dial, which it could not open or let go of: the one judgment of
    /// every locator, at the open and after it, as zenoh-pico's peer open judges its listen and its
    /// connect locators (`vendor/zenoh-pico/src/net/session.c` @ `if (listen_exit_on_failure) {`).
    /// Not where the open requires that kind of locator (`OpenPersistence::listen_required`,
    /// `OpenPersistence::connect_required`), nor where nothing is left to go on with
    /// (`vendor/zenoh-pico/src/net/session.c` @
    /// `_Z_ERROR("Failed to establish primary transport via listen or connect locators");`):
    /// what the open still opens past it (`ahead`), or what the session holds besides it
    /// (`Self::holds_else`).
    // Out of line: every locator's judgment, at the open and after it, is this one call.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(never)]
    fn goes_on_without(&self, without: Without, ahead: bool) -> bool {
        let persistence = &self.engine.config.persistence;
        let required = match without {
            Without::Listen(_) => persistence.listen_required,
            Without::Dial => persistence.connect_required,
        };
        !required && (ahead || self.holds_else(without))
    }

    /// Whether the session holds something to go on with besides what `without` names: a port
    /// (one that listens, is under way or waits to be listened on again), the endpoints to dial
    /// while the dial role's face still stands (up, dialling, or waiting to dial again), or a
    /// group that stands (`GroupFace::stands`). Read alone: what the face does once its walk
    /// ends is `Self::rest_dial`'s.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn holds_else(&self, without: Without) -> bool {
        #[cfg(feature = "listen")]
        if self.engine.transport.listens() {
            return true;
        }
        let dial_stands = without != Without::Dial
            && self.engine.transport.endpoints.dials() > 0
            && self.session.faces.get(0).is_some_and(|place| {
                place.row.life.phase() != wz_session_core::link_life::LinkPhase::Closed
            });
        if dial_stands {
            return true;
        }
        #[cfg(feature = "group")]
        {
            let besides = match without {
                Without::Listen(at) => at,
                Without::Dial => None,
            };
            self.engine
                .groups
                .placed()
                .any(|(at, group)| Some(at) != besides && group.stands())
        }
        #[cfg(not(feature = "group"))]
        {
            false
        }
    }

    /// Judge, at `now_us` on the session's clock, the group at place `at` if the stack refused
    /// a join of it before any was joined, a refusal not judged yet
    /// (`GroupFace::first_join_refused`): as the open judges a group it could not join
    /// (`Self::group_refused`). `false` when that ends the session; any other group at `at`
    /// is let be.
    #[cfg(feature = "group")]
    fn group_join_judged(&mut self, at: usize, now_us: u64) -> bool {
        if !group_at(&self.session.faces, &self.engine.groups, at)
            .is_some_and(|group| group.first_join_refused())
        {
            return true;
        }
        self.group_refused(at, now_us)
    }

    /// Judge, at `now_us` on the session's clock, the group at place `at` if its session ended at
    /// its first step before any of its joins was joined (`GroupFace::link_did_not_open`), at the
    /// open or after it: as a join the stack refused (`Self::group_refused`), not as a group
    /// lost once joined, which is joined again at the redial. `false` when that ends the session;
    /// any other group at `at` is let be.
    #[cfg(feature = "group")]
    fn group_link_judged(&mut self, at: usize, now_us: u64) -> bool {
        if !group_at(&self.session.faces, &self.engine.groups, at)
            .is_some_and(|group| group.link_did_not_open())
        {
            return true;
        }
        self.group_refused(at, now_us)
    }

    /// Judge, at `now_us` on the session's clock, the group at place `at` the session held
    /// when no join of it was joined yet and the stack refused one, or its link did not open, as a
    /// port refused after the open returned is judged (`Self::port_refused_at`): the group is
    /// joined again at the pace of the open's persistence (`Self::listen_again_pace`), counted
    /// from its first refusal; once the retry is over, and at once where the open tries nothing
    /// again, the session goes on without it (`Self::goes_on_without`), which passes it over
    /// (`GroupFace::pass_over`) and judges the dial role's face again on what is left
    /// (`Self::rest_dial`), or ends (`false`).
    #[cfg(feature = "group")]
    fn group_refused(&mut self, at: usize, now_us: u64) -> bool {
        let kept =
            group_at(&self.session.faces, &self.engine.groups, at).and_then(GroupFace::open_pace);
        if let Some((pace, again_us)) = self.listen_again_pace(kept, now_us) {
            if let Some(group) = group_at_mut(&self.session.faces, &mut self.engine.groups, at) {
                group.retry_open(pace, again_us);
            }
            return true;
        }
        self.rest_or_end(Without::Listen(Some(at)))
    }

    /// The next call a declaration watch is owed (`DeclWatches::next_call`), its event copied
    /// into `told`: what the dispatch of the last record held, the events a watch lost, then each
    /// new watch's catch-up from the peers of the links up now, each declaration named as its
    /// link's peer.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    fn next_decl_watch_call(
        &self,
        told: &mut decl_watch::Told,
    ) -> Option<decl_watch::WatchCall<Abi::DeclWatch>> {
        let watches = &self.session.decl_watches;
        // The faces as the session's face table holds them, each beside its row: the supervisor
        // holds no face of its own.
        let rows = &self.session.faces;
        let faces = move || {
            rows.placed().filter_map(move |(_, place)| {
                let face = place.face;
                face.link.placed()?;
                // A link in its handshake names no peer yet: its facts come with it up.
                let up = face.up(place.row).is_some();
                let peer = decl_watch::named(|| {
                    face.up
                        .facts
                        .as_ref()
                        .filter(|_| up)
                        .and_then(|facts| facts.peer)
                });
                Some((&**place.row, peer))
            })
        };
        watches.next_call(faces, told)
    }

    /// `most` milliseconds, or the whole milliseconds left at `now_us` until `due_ms` (rounded up,
    /// so a wait never ends a clock reading before the time it waits for), whichever is less.
    fn wait_until(most: u32, due_ms: u64, now_us: u64) -> u32 {
        let left_us = due_ms.saturating_mul(1000).saturating_sub(now_us);
        u32::try_from(left_us.div_ceil(1000)).map_or(most, |left| left.min(most))
    }

    /// The session's clock, read: what a read's wait is worked out from and what its step moves
    /// the links, sweeps the gets and looks for a due job against, each read once.
    fn now_us(&self) -> u64 {
        self.engine.now_us()
    }

    /// The session's send epoch: equal at two reads, the links that are up and how each names
    /// what it sends, what the peers declared and the session's own subscribers are as they were,
    /// so a put planned at the one (`WriteFilterRow::planned_put`) is sent as planned at the
    /// other. Each count it adds up moves by one at a time and never back, so the sum moves
    /// whenever any of them does.
    fn send_epoch(&self) -> u64 {
        #[cfg(test)]
        self.engine
            .epoch_reads
            .set(self.engine.epoch_reads.get() + 1);
        self.engine
            .transport
            .links
            .generation()
            .wrapping_add(self.session.matching.written())
            .wrapping_add(wz_session_core::pubsub::LocalSubscribers::epoch(tables(
                &self.session.app,
            )))
    }

    /// The milliseconds of `now_us`, a step's reading of the clock, when a periodic job is due
    /// by it: what the read runs its jobs against once its delivery is done.
    #[cfg(feature = "ticker")]
    fn jobs_due_at(&self, now_us: u64) -> Option<u64> {
        let now_ms = now_us / 1000;
        self.engine
            .tickers
            .next_due_ms()
            .is_some_and(|due_ms| due_ms <= now_ms)
            .then_some(now_ms)
    }

    /// A build without periodic jobs has none due.
    #[cfg(not(feature = "ticker"))]
    fn jobs_due_at(&self, _now_us: u64) -> Option<u64> {
        None
    }

    /// The session's own due, in the links' milliseconds as a face row's due word holds its link's
    /// (`wz_session_core::due_word`), for the word every hold writes as it lets go
    /// (`direct::SessionDue`): `DUE_READ_ANEW` while the session owes a look of its own whatever
    /// the time (its bookkeeping owed, a count it follows moved, a port to ask, a lost link's tokens
    /// to retract, a clock the program moves with no wake to end a wait on); else the earlier of
    /// the bookkeeping's due and its timers' (a periodic job, a refused port), `NO_DUE` for none:
    /// what the end of a read's pass reads (`CoopEngine::end_pass`), read once for every reading
    /// of the clock. The timers' due is kept beside the word for a read's wait (`Self::dues`),
    /// which so reads them once with the word and not again.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn quiet_dues(&self) -> LeftDue {
        let timers_us = u64::MAX;
        #[cfg(feature = "ticker")]
        let timers_us = self
            .engine
            .tickers
            .next_due_ms()
            .map_or(timers_us, |due_ms| {
                timers_us.min(due_ms.saturating_mul(1000))
            });
        // A port refused after the open is listened on again at its time; listening on it again
        // moves the links' count, which has the due read anew.
        #[cfg(feature = "listen")]
        let timers_us = self
            .engine
            .transport
            .links
            .ports_again_us()
            .map_or(timers_us, |at_us| timers_us.min(at_us));
        // The router's tick, taken where the session's own entry is served.
        #[cfg(feature = "router")]
        let timers_us = timers_us.min(self.engine.router_tick_us);
        LeftDue {
            word_ms: self.quiet_due_ms(timers_us),
            timers_us,
        }
    }

    /// The word of [`Self::quiet_dues`], its timers due at `timers_us`.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn quiet_due_ms(&self, timers_us: u64) -> u64 {
        use wz_session_core::due_word::{DUE_READ_ANEW, NO_DUE};
        #[cfg(test)]
        self.engine
            .due_readings
            .set(self.engine.due_readings.get() + 1);
        #[cfg(feature = "time-base")]
        if self.engine.wake.is_none() && self.engine.config.clock_moves.is_some() {
            return DUE_READ_ANEW;
        }
        let owed = self.engine.ledger.owed()
            || self
                .engine
                .ledger
                .counts_moved(self.engine.seen(&self.session))
            || self.engine.transport.links.ports_to_ask();
        // Endpoints owed their faces are dialled where the session's own entry is served
        // (`CoopEngine::session_turn`).
        #[cfg(feature = "listen")]
        let owed = owed || self.besides_due().is_some();
        #[cfg(feature = "liveliness")]
        let owed = owed || self.session.faces.retracting();
        // What the session's gossip answered is carried out where its own entry is served.
        #[cfg(feature = "gossip")]
        let owed = owed || self.engine.gossip_owes();
        if owed {
            return DUE_READ_ANEW;
        }
        let due_us = self.engine.ledger.next_due_us().min(timers_us);
        if due_us == u64::MAX {
            return NO_DUE;
        }
        // Rounded down, so a read of the word is never past the due: a whole turn it asks for short
        // of the due finds the bookkeeping not owed yet, and the gathered wait after it waits the
        // rest (`Core::idle_wait`); one rounded up would step a quiet face past the due and wait
        // on beyond it.
        self.engine.session_time.ms_at(due_us)
    }

    /// What the session's own due is read off as this hold leaves it (`DueInputs`).
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    #[inline]
    fn due_inputs(&self) -> DueInputs {
        DueInputs {
            ledger: self.engine.ledger.moves(),
            links: self.engine.transport.links.moves(),
            written: self.session.matching.written(),
            ports: self.engine.transport.links.ports_to_ask(),
            #[cfg(feature = "ticker")]
            tickers: self.engine.tickers.moves(),
            #[cfg(feature = "liveliness")]
            retractions: self.session.departed.retractions_moved(),
            #[cfg(feature = "router")]
            router_tick_us: self.engine.router_tick_us,
        }
    }

    /// The session's own due as this hold leaves it: read anew (`Self::quiet_dues`) only where
    /// what it is read off moved since the last hold that read it, and otherwise the due that hold
    /// read, which is the same. A hold that changes nothing the due depends on (a sample's
    /// dispatch, a put's decision) reads no due, as zenoh-pico's read task reads no timer of its
    /// session per message.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn left_dues(&self) -> LeftDue {
        let inputs = self.due_inputs();
        match self.engine.due_left.get() {
            Some((left, due)) if left == inputs => due,
            _ => {
                let due = self.quiet_dues();
                self.engine.due_left.set(Some((inputs, due)));
                due
            }
        }
    }

    /// The word of the session's own due as this hold leaves it (`Self::left_dues`), which every
    /// hold writes as it lets go (`direct::SessionDue`).
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn left_due_ms(&self) -> u64 {
        self.left_dues().word_ms
    }

    /// What a read waits for before it steps the session: the link's next input, for at most
    /// [`CoopConfig::idle_wait_ms`] and at most `most_ms`, unless the link already holds some or
    /// waits in its own loop;
    /// and while no link is open, the next dial, for no longer either. zenoh-pico's read waits
    /// the same way, on a socket whose receive timeout is that long (`Z_CONFIG_SOCKET_TIMEOUT`).
    /// Bounded at nothing, the wait is a look of no time where a step reads only what a wait found
    /// ready, and none elsewhere. `faces_due_us`: when the faces a read steps itself are next due,
    /// on the session's clock in microseconds, `u64::MAX` for none, as their rows hold it
    /// (`direct`): the session keeps no copy of it. A face whose row is `lent` to a step on another
    /// thread is passed over (`direct`).
    fn idle_wait(
        &mut self,
        room: &mut WaitRoom,
        faces_due_us: u64,
        lent: impl RowsLent,
        most_ms: u32,
    ) -> IdleWait {
        // The ports are waited on only while the session takes a connection off them: a handshake
        // that ended since the last take lets them go for this wait.
        #[cfg(feature = "listen")]
        self.hold_ports_while_handshaking();
        let Dues {
            due_ms,
            #[cfg(feature = "group")]
            group_took,
        } = self.dues(faces_due_us);
        // The clock is read when something is due, and that reading serves every bound after it:
        // a wait with nothing due reads it not at all.
        let mut clock_now: Option<u64> = None;
        let bound = self.engine.config.idle_wait_ms.min(most_ms);
        let most = match due_ms {
            Some(due_ms) => Self::wait_until(
                bound,
                due_ms,
                *clock_now.get_or_insert_with(|| self.now_us()),
            ),
            None => bound,
        };
        self.idle_wait_after(
            room,
            most,
            clock_now,
            #[cfg(feature = "group")]
            group_took,
            lent,
        )
    }

    /// How long from now the session can go unstepped before something other than input is due,
    /// in milliseconds of its clock, as [`Self::idle_wait`] reads it with no bound of its own:
    /// `u32::MAX` for nothing due, or for a due past what the count holds. What a program that
    /// steps the session sleeps for ([`CoopEngine::step_reported`]). `faces_due_us` as
    /// [`Self::idle_wait`] takes it.
    fn left_ms(&mut self, faces_due_us: u64) -> u32 {
        let due = self.dues(faces_due_us).due_ms;
        match due {
            Some(due_ms) => Self::wait_until(u32::MAX, due_ms, self.now_us()),
            None => u32::MAX,
        }
    }

    /// What is due other than input, the earliest of it in milliseconds of the session's clock,
    /// and whether a group's socket may hold a datagram not yet read. `faces_due_us` as
    /// [`Self::idle_wait`] takes it.
    fn dues(&mut self, faces_due_us: u64) -> Dues {
        // What is due other than input, the earliest of it in milliseconds of the session's clock:
        // a get whose deadline comes first is swept when it is due, not up to a whole wait late
        // (read from the gets' due time with no walk; a get that ended may leave it early, and the
        // sweep that wake runs settles it on the next standing get), and so is the next turn of a replay a link owes
        // its peer, a periodic job the program started, and a group's session when it is next due
        // with nothing arriving (its beacon, its sweep, what the session pushed onto it, its join
        // again). A group whose socket may hold a datagram not yet read is stepped again at once
        // (its task took one, or the read's step of it read to its bound), so its own time is
        // not asked.
        #[cfg(feature = "group")]
        let group_took = TransportState::<L, C, Abi>::group_took_input(self.engine.groups.joins());
        // Where every hold leaves the session's own due, its timers (a periodic job, a port
        // refused after the open) are read with it, once, and not again here.
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        let timers_us = self.left_dues().timers_us;
        let due_ms = [
            #[cfg(feature = "query")]
            self.session.next_get_deadline_ms(),
            self.session
                .faces
                .faces()
                .filter_map(|face| face.up.replay.next_turn_ms())
                .min(),
            #[cfg(all(
                feature = "ticker",
                not(all(feature = "threads", any(feature = "listen", feature = "group")))
            ))]
            self.engine.tickers.next_due_ms(),
            // The one link the read steps itself, by its life and its session's deadlines.
            (faces_due_us != u64::MAX).then_some(faces_due_us.div_ceil(1000)),
            // A port refused after the open is listened on again at its time.
            #[cfg(all(feature = "listen", not(feature = "threads")))]
            self.engine
                .transport
                .links
                .ports_again_us()
                .map(|at_us| at_us.div_ceil(1000)),
            #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
            (timers_us != u64::MAX).then_some(timers_us.div_ceil(1000)),
        ]
        .into_iter()
        .flatten()
        .min();
        Dues {
            due_ms,
            #[cfg(feature = "group")]
            group_took,
        }
    }

    /// The session's wake as a read's wait names it beside the links (`wake_beside`), for a wait
    /// whose one link input is a group's to leave out and wait in that group's receive instead
    /// (`group::awaited_alone`, `Self::group_receive_ms`): none where the session has no wake, and none where the clock is
    /// one the program moves, whose word that it moved only the wake carries.
    #[cfg(feature = "group")]
    fn wake_left_to_groups(&self) -> Option<wz_runtime_coop::session_drive::LinkWait> {
        #[cfg(any(feature = "time-base", all(feature = "threads", feature = "query")))]
        {
            #[cfg(feature = "time-base")]
            if self.engine.config.clock_moves.is_some() {
                return None;
            }
            self.engine
                .wake
                .as_ref()
                .map(|wake| wz_runtime_coop::session_drive::LinkWait::input(wake.on()))
        }
        #[cfg(not(any(feature = "time-base", all(feature = "threads", feature = "query"))))]
        {
            None
        }
    }

    /// How long a read of a session whose transport is its group waits in the group's receive
    /// (`CoopEngine::link_wait`), in milliseconds: at most `most_ms` and the config's bound of a
    /// wait for input, and no later than what falls due other than input, `faces_due_us` as
    /// [`Self::idle_wait`] takes it; no time where the group took a datagram its next step reads.
    /// `None` where the read cannot wait there and gathers its wait as a read over links does
    /// ([`Self::idle_wait`]): the group's half gives no receive that waits, or the session's wake
    /// must stay beside the input (`Self::wake_left_to_groups`). A wake left out bounds the
    /// receive at `group::WAKE_LEFT_MOST_MS`, as zenoh-pico's socket timeout bounds its read
    /// task's receive; a clock the program moves, with no wake to carry its word, at a
    /// millisecond, as it bounds a wait over links (`wake_beside`).
    #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
    fn group_receive_ms(&mut self, faces_due_us: u64, most_ms: u32) -> Option<u32> {
        if !self
            .engine
            .groups
            .joins()
            .any(|group| group.awaits_receive())
        {
            return None;
        }
        #[cfg(any(feature = "time-base", feature = "threads"))]
        let woken = self.engine.wake.is_some();
        #[cfg(not(any(feature = "time-base", feature = "threads")))]
        let woken = false;
        #[cfg(feature = "time-base")]
        let moves = self.engine.config.clock_moves.is_some();
        #[cfg(not(feature = "time-base"))]
        let moves = false;
        let wake_most_ms = if woken {
            if self.wake_left_to_groups().is_none() {
                return None;
            }
            group::WAKE_LEFT_MOST_MS
        } else if moves {
            1
        } else {
            u32::MAX
        };
        let Dues { due_ms, group_took } = self.dues(faces_due_us);
        if group_took {
            return Some(0);
        }
        let bound = self
            .engine
            .config
            .idle_wait_ms
            .min(most_ms)
            .min(wake_most_ms);
        Some(match due_ms {
            Some(due_ms) => Self::wait_until(bound, due_ms, self.now_us()),
            None => bound,
        })
    }

    /// The rest of [`Self::idle_wait`], its bound `most` read off the session's dues, the clock
    /// as `clock_now` read it if it did, a face whose row is `lent` passed over.
    fn idle_wait_after(
        &mut self,
        room: &mut WaitRoom,
        most: u32,
        mut clock_now: Option<u64>,
        #[cfg(feature = "group")] group_took: bool,
        lent: impl RowsLent,
    ) -> IdleWait {
        // A group's burst waits for nothing: the move that ends it has each link read again
        // (`LinkSupervisor::links_moved`).
        #[cfg(feature = "group")]
        if group_took {
            return IdleWait::None;
        }
        // A group whose stack gives no wait for its input is looked at on its tick.
        #[cfg(feature = "group")]
        let most = if TransportState::<L, C, Abi>::group_unwaited(self.engine.groups.joins()) {
            most.min(group::GROUP_TICK_MS)
        } else {
            most
        };
        // Bounded at nothing, the wait is still made where a step reads only what a wait found
        // ready, as a look of no time: a port is asked for a connection once a wait found it ready,
        // so steps that made no wait would ask it no more. Elsewhere a step reads every link and
        // group as it is.
        #[cfg(not(feature = "listen"))]
        if most == 0 {
            return IdleWait::None;
        }
        // What the read waits on is the driver's to make (`LinkSupervisor::idle_wait`): the input
        // of every link and port, and each group's after them, since a wait over several is made
        // by the first and a link's names a group's socket to the platform beside its own.
        let clock = &self.engine.clock;
        #[cfg(test)]
        let clock_reads = &self.engine.clock_reads;
        let mut now_us = || {
            *clock_now.get_or_insert_with(|| {
                #[cfg(test)]
                clock_reads.set(clock_reads.get() + 1);
                clock.now_us()
            })
        };
        // The bounds above are the clock's time read as the wall's, which a clock the program
        // moves is not: its word that the time moved on ends the wait as well.
        #[cfg(feature = "time-base")]
        let moves = self.engine.config.clock_moves.is_some();
        #[cfg(all(not(feature = "time-base"), feature = "threads"))]
        let moves = false;
        #[cfg(any(feature = "time-base", feature = "threads"))]
        let (most, beside) =
            wake_beside(most, moves, self.engine.wake.as_ref().map(SessionWake::on));
        #[cfg(not(any(feature = "time-base", feature = "threads")))]
        let beside = None;
        #[cfg(feature = "group")]
        let groups = TransportState::<L, C, Abi>::group_inputs(self.engine.groups.joins());
        #[cfg(not(feature = "group"))]
        let groups = core::iter::empty();
        // The scouting group the session answers on, after its links and groups.
        #[cfg(feature = "scout-answer")]
        let groups = groups.chain(
            self.engine
                .scout_answer
                .as_ref()
                .and_then(crate::scout_answer::ScoutAnswer::input),
        );
        self.engine.transport.idle_wait(
            room,
            WaitedFaces::beside(&self.session.faces, lent),
            groups,
            most,
            &mut now_us,
            beside,
        )
    }

    /// Answer the Scouts `wait` found on the scouting group the session answers on
    /// (`scout-answer`), as the session stands now: its role, its zid and the ports it listens on.
    #[cfg(feature = "scout-answer")]
    fn answer_scouts(&mut self, wait: &IdleWait) {
        let engine = &mut self.engine;
        let Some(answer) = engine.scout_answer.as_mut() else {
            return;
        };
        let whatami = engine.config.whatami;
        let transport = &engine.transport;
        answer.answer_found(wait, || {
            crate::scout_answer::identity(
                whatami,
                transport.wire_zid.as_slice(),
                transport.links.listening(),
            )
        });
    }

    /// Whether a group took a datagram its next step reads: the input the session holds beside
    /// what each face's read told its row (`CoopEngine::faces_hold_input`), which makes a read's
    /// wait none ([`Self::idle_wait`]).
    #[cfg(feature = "group")]
    fn groups_hold_input(&self) -> bool {
        TransportState::<L, C, Abi>::group_took_input(self.engine.groups.joins())
    }

    /// Let go of every group the session joined (`group`): what the close does once each group's
    /// session left its group. Each join is found in the table of groups; its face's place holds no
    /// record to drop, and the rows of the table of groups stay, holding none.
    #[cfg(feature = "group")]
    fn drop_groups(&mut self) {
        while self.engine.groups.let_go_next().is_some() {}
    }

    /// End every face's link, whatever it is doing, telling an established peer so. The dial
    /// role's face stays, with no link and no redial; the others go.
    fn end_links(&mut self) {
        #[cfg(test)]
        self.engine
            .links_let_go
            .set(self.engine.links_let_go.get() + 1);
        // Each group's session is asked to stop, and its next step, taken here, tells the group it
        // leaves and lets the group's link go; its tables go with the other faces' below.
        #[cfg(feature = "group")]
        if TransportState::<L, C, Abi>::stop_groups(self.engine.groups.joins()) {
            #[cfg(feature = "resource-snapshot")]
            for group in self.engine.groups.joins() {
                self.engine.retired_groups.retire(&group.message_reading());
            }
            self.drop_groups();
        }
        self.engine
            .transport
            .links
            .end_faces(&mut self.session.faces, |face| {
                face.up.replay.discard();
                // The link a dial made and no handshake took goes with the dial.
                face.let_go_opened();
            });
        // Every place but the dial role's went with its face's record, its row with it.
        for at in 1..self.session.faces.places() {
            self.session.faces.let_go(at);
        }
        self.engine.rooms.forget_all();
        #[cfg(all(feature = "query", any(feature = "listen", feature = "group")))]
        let gone = 1..self.session.faces.places();
        self.session.departed.faces_ended::<Abi>(
            #[cfg(all(feature = "query", any(feature = "listen", feature = "group")))]
            tables_mut(&mut self.session.app),
            #[cfg(all(feature = "query", any(feature = "listen", feature = "group")))]
            gone,
            &self.session.matching,
        );
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    EngineHalf<L, C, Abi>
{
    /// The gate the session's `key-set` policy states, as its open resolved it: open, or closed over
    /// the catalogue the ABI held for it ([`CoopEngine::hold_key_set`]) and over no key where it
    /// held none, which is the safe way for a closed session to be wrong.
    #[cfg(feature = "key-set-closed")]
    fn key_gate(&self) -> KeyGate<'static> {
        match (self.policy.key_set(), &self.key_set) {
            (wz_session_core::policy::KeySet::Open, _) => KeyGate::open(),
            // SAFETY: the catalogue lies in the session's state, which is not moved once the open
            // placed it, and is written once, before any gate borrows it; every gate made here is
            // held by that state (its tables, its faces' and its own replies), dropped with it.
            (wz_session_core::policy::KeySet::Closed, Some(catalogue)) => {
                KeyGate::closed(unsafe { &*core::ptr::from_ref(catalogue) })
            }
            (wz_session_core::policy::KeySet::Closed, None) => {
                KeyGate::closed(&KeyCatalogue::EMPTY)
            }
        }
    }

    /// The gate the session holds a key it declares to, as its `outbound-key-canon` policy states
    /// it: each link's session is opened under it, and a declaration is judged by it before any
    /// link is told.
    fn outbound_gate(&self) -> OutboundKeyGate {
        OutboundKeyGate::of_policy(&self.policy)
    }

    /// Tell the set of face `face`, in its record, what each link it is opened over states: the
    /// answer its session gives a query of its peer whose key its tables cannot resolve, the
    /// session's policy, and, where the link was handed them (`reads_key_ids`), the key ids every
    /// node shares, which its tables read from then on. Before the link carries anything.
    fn link_tables(
        &mut self,
        session: &mut SessionState<FaceRec<C, L, Abi>, Abi>,
        face: HeldFace,
        reads_key_ids: bool,
    ) {
        let answer = self.policy.query_unanswerable_final();
        let reply_keys = self.config.reply_keys;
        #[cfg(all(feature = "key-set-closed", feature = "query"))]
        let gate = self.key_gate();
        #[cfg(feature = "transport-shm")]
        let reader = self.config.shared_memory.as_ref().map(SessionShm::reader);
        if let Some(set) = session.faces.set_mut(face) {
            set.answer_unresolved_with(answer);
            set.read_reply_keys_in(reply_keys);
            // The link begins with no shared memory negotiated, whatever an earlier link of the
            // face had, and its handshake stamps what it negotiates (`direct::RecordsLent`).
            #[cfg(feature = "transport-shm")]
            {
                if let Some(reader) = &reader {
                    registry::read_shm_with(set, reader);
                }
                registry::ShmStamp::UNNEGOTIATED.stamp(set);
            }
            #[cfg(all(feature = "key-set-closed", feature = "query"))]
            set.replies.set_key_gate(gate);
            #[cfg(feature = "shared-key-ids")]
            if let (true, Some(ids)) = (reads_key_ids, &session.key_ids) {
                set.read_shared_key_ids(ids.clone());
            }
        }
        // What the peers declared is read again under the ids the face's tables read now.
        if reads_key_ids {
            session.matching.wrote();
        }
    }

    /// The parameters a link's session is opened with, with a cookie key of its own.
    /// [`TransportRefusal::EntropyUnavailable`] when the platform gives no cookie key for the
    /// attempt: a refusal of the link's making, as the transport's are.
    // Always inlined: the parameters are built in the frame of the making of the link.
    #[inline(always)]
    fn link_params(&mut self) -> Result<SessionInitParams, TransportRefusal> {
        // The cookie key of the attempt is drawn before the parameters are read off the config:
        // drawn among them, its refusal would leave every field read before it in a temporary
        // of its own, moved again into the parameters once the key is there. A build whose
        // session machine has no accepting role, or whose acceptor mints no cookie (no
        // `accept-cookie`), holds no key, and its draw takes nothing.
        let cookie_signing_key =
            CookieKey::draw(&mut self.entropy).map_err(|_| TransportRefusal::EntropyUnavailable)?;
        // The parameters the tokio engine gives a session (`wz-capi-core`'s `init_params`), with a
        // cookie key of its own per attempt.
        let params = SessionInitParams {
            whatami: self.config.whatami,
            zid: self.transport.wire_zid,
            seq_num_res: self.config.sn_resolution,
            req_id_res: 2,
            batch_size: self.config.batch_size,
            lease_ms: self.config.lease_ms,
            keep_alive: self.config.keep_alive,
            initial_sn: 0,
            cookie: Default::default(),
            tx_queue: self.config.tx_queue,
            link_rx: self.config.link_rx,
            policy: self.policy,
            // The snapshot the registry's tables were held to: the open decides it from the
            // config alone.
            limits: *resolve_limits(&self.config),
            cookie_signing_key,
            region: None,
            key_gate: self.outbound_gate(),
        };
        Ok(params)
    }

    /// The counts of the changes the step's bookkeeping follows, as they stand.
    fn seen(&self, session: &SessionState<FaceRec<C, L, Abi>, Abi>) -> Seen {
        Seen {
            moves: self.transport.links.moves(),
            written: session.matching.written(),
        }
    }

    /// Settle the ledger after the bookkeeping ran: due at the earliest of the links' due time
    /// and the gets' deadlines, and owed at once while the links are not settled, which a step
    /// moves on by what it reads.
    fn settle_ledger(&mut self, session: &mut SessionState<FaceRec<C, L, Abi>, Abi>) {
        // The tables keep the earliest deadline of a standing get, a snapshot's among them, read
        // with no walk.
        #[cfg(feature = "query")]
        let gets_due_ms = session.next_get_deadline_ms().unwrap_or(u64::MAX);
        // A face's own deadlines are its look's and its step's, which each read makes at them
        // (`direct`); the links owe the bookkeeping only the next turn of a replay a link owes
        // its peer, which only the bookkeeping takes. A face's due held here would be the one its
        // look saw before its step moved it, and would owe the bookkeeping at the next look.
        let (links_due_us, unsettled) = (
            session
                .faces
                .faces()
                .filter_map(|face| face.up.replay.next_turn_ms())
                .min()
                .map_or(u64::MAX, |turn_ms| turn_ms.saturating_mul(1000)),
            false,
        );
        let seen = self.seen(session);
        self.ledger.settle(
            Due {
                links_us: links_due_us,
                #[cfg(feature = "query")]
                gets_ms: gets_due_ms,
            },
            seen,
        );
        if unsettled {
            self.ledger.owe();
        }
    }

    /// The link of the place at `at` joined the face of another place: the row it joined as, `row`,
    /// and the names of its ends, `names`, kept in its place, and its arrival held untold where
    /// the session's faces are watched, a link of a face that stands.
    #[cfg(all(feature = "connectivity", wz_face_joins))]
    fn link_joined(
        &mut self,
        session: &mut SessionState<FaceRec<C, L, Abi>, Abi>,
        at: usize,
        row: FaceLinkRow,
        names: EndNames,
    ) {
        let watched = session.faces_watched();
        let SessionState {
            faces, watchers, ..
        } = &mut *session;
        if let Some(place) = self.transport.links.place_mut(faces, at) {
            // The texts are copied as the link joins: its arrival is told by them whenever it is
            // handed out.
            place.told.joined = Some(LinkTexts::copied(&row, &names));
            place.up.names = names;
            if watched {
                watchers.came(&mut place.told.links);
            }
        }
    }

    /// The link of the place at `at` that joined the face at `face_at` was lost, for `cause`: its
    /// departure is held untold as the row it joined as, with the texts copied then. Where the face goes with it, its last
    /// link (`ends_face`), the face's own link gone before, the face's departure is told by it
    /// instead, the names of its ends moved to the face's place, and no link's departure is.
    #[cfg(all(feature = "connectivity", wz_face_joins))]
    fn joined_link_lost(
        &mut self,
        session: &mut SessionState<FaceRec<C, L, Abi>, Abi>,
        at: usize,
        face_at: usize,
        ends_face: bool,
        cause: wz_session_core::link::LinkCause,
    ) {
        let watched = session.faces_watched();
        let SessionState {
            faces, watchers, ..
        } = &mut *session;
        let Some(place) = self.transport.links.place_mut(faces, at) else {
            return;
        };
        let Some((mut row, texts)) = place.told.joined.take() else {
            return;
        };
        row.cause = cause;
        if !ends_face {
            if watched {
                watchers.went(&mut place.told.links, (row, texts));
            }
            return;
        }
        let names = core::mem::take(&mut place.up.names);
        if let Some(face) = self.transport.links.place_mut(faces, face_at) {
            if let Some(facts) = face.face.up.facts.as_mut() {
                facts.row = Some(FaceLinkRow {
                    link: 0,
                    links: 1,
                    ..row
                });
                face.up.names = names;
            }
        }
    }

    /// The face at `at` lost its own link, for `cause`, and goes on over the links that joined it:
    /// the link's departure is held untold as the row the face came up with, a link of a face
    /// that stands.
    #[cfg(all(feature = "connectivity", wz_face_joins))]
    fn own_link_left(
        &mut self,
        session: &mut SessionState<FaceRec<C, L, Abi>, Abi>,
        at: usize,
        cause: wz_session_core::link::LinkCause,
    ) {
        if !session.faces_watched() {
            return;
        }
        let SessionState {
            faces, watchers, ..
        } = &mut *session;
        let Some(place) = self.transport.links.place_mut(faces, at) else {
            return;
        };
        let Some(mut row) = place
            .face
            .facts(&*place.row)
            .and_then(UpFacts::standing_row)
            .copied()
        else {
            return;
        };
        row.cause = cause;
        // The texts are copied as the link goes: the face's place may name the link that joined
        // it by the time the departure is handed out, where that link goes with the face.
        let told = LinkTexts::copied(&row, &place.up.names);
        watchers.went(&mut place.told.links, told);
    }

    /// What a lost link of the face at `at`, numbered `id`, takes with it: its peer's chains,
    /// its room, what its peer declared, and the face's watchers are told it went, for `told`
    /// when the caller read why off the link's session, else for what the row or the link says.
    fn lose_face_link(
        &mut self,
        session: &mut SessionState<FaceRec<C, L, Abi>, Abi>,
        at: usize,
        id: FaceId,
        told: wz_session_core::link::LinkCause,
    ) {
        #[cfg(not(feature = "connectivity"))]
        let _ = told;
        // The face is read before its facts go: what it was is what a watcher is told, its row
        // moved out of the facts, which go below, into the face's place, held untold there and
        // handed out once the session is let go of. Read whether or not the link's session was
        // seen to end before the loss.
        #[cfg(feature = "connectivity")]
        if session.faces_watched() {
            let SessionState {
                faces, watchers, ..
            } = &mut *session;
            if let Some(place) = self.transport.links.place_mut(faces, at) {
                // Why the link went: what the caller read off the link's session, else what the
                // read that saw its session end told the row (`Core::end_closed_facts`), else
                // read off the link's session as it goes. A session can note why its link ended
                // while it still counts as established, so the row may hold no cause yet.
                let ending = if told.is_stated() {
                    told
                } else {
                    place
                        .face
                        .link()
                        .wire()
                        .map_or(wz_session_core::link::LinkCause::UNSTATED, |wire| {
                            wire.end_cause()
                        })
                };
                if let Some(mut row) = place
                    .face
                    .up
                    .facts
                    .as_mut()
                    .and_then(|facts| facts.row.take())
                {
                    if told.is_stated() || !row.cause.is_stated() {
                        row.cause = ending;
                    }
                    watchers.went(&mut place.told.untold, row);
                }
            }
        }
        let facts = session
            .faces
            .face(at)
            .and_then(|face| face.up.facts.as_ref());
        // The lost peer's chains end with its link: the next link's fragments would be spliced
        // onto them.
        if let Some(zid) = facts.and_then(|facts| facts.peer) {
            self.transport.end_peer_chains(&zid);
        }
        self.transport
            .links
            .put_link(&mut session.faces, at, Link::Idle);
        // What the lost link's peer was told went with it: the next link's peer holds nothing.
        if let Some(face) = self.transport.links.face_mut(&mut session.faces, at) {
            face.up.replay.discard();
            face.up.facts = None;
            #[cfg(feature = "access-downsampling")]
            {
                face.up.ingress_rate = None;
            }
        }
        self.rooms.forget(at);
        #[cfg(feature = "gossip")]
        self.gossip_face_down(id);
        self.lose_link(session, id);
    }

    /// The face at `at`, whose handshake completed, holds its link up, its peer as `facts` says:
    /// what the session holds is
    /// declared over it from here on, and the watchers of the faces are told it came up. The link
    /// was admitted in its handshake (`install_link_admission`), so a link that got this far is
    /// the session's link to its node, and no other link to the node is kept beside it. A first
    /// turn the replay is given up on ends the link at once, and the read's next look at the face
    /// takes it as lost. The read reads `facts` off its own handle on the link's actions, so
    /// nothing of the face's send place is lent.
    fn bring_up_with(
        &mut self,
        session: &mut SessionState<FaceRec<C, L, Abi>, Abi>,
        at: usize,
        now_us: u64,
        facts: UpFacts,
    ) {
        let Some(face) = session.faces.face(at) else {
            return;
        };
        let Some(placed) = face.link.placed() else {
            return;
        };
        // A publish goes to the links that are up, so theirs are the rooms it asks.
        if let Some(on) = placed.room_wait() {
            self.rooms.hold(at, on);
        }
        // A face whose row its watchers are told by: its arrival is held untold below, and told
        // with the row its facts keep.
        #[cfg(feature = "connectivity")]
        let told = facts.row.is_some() && session.faces_watched();
        #[cfg(wz_initial_final)]
        let peer_hat = facts.peer_hat;
        // What the gossip of the session is told of the face, read before the facts are kept.
        #[cfg(feature = "gossip")]
        let gossip_identity = facts.gossip_identity();
        if let Some(place) = self.transport.links.place_mut(&mut session.faces, at) {
            // The names the row names are the face's from here on, kept with its place.
            #[cfg(feature = "connectivity")]
            let facts = facts.names_into(&mut place.up.names);
            place.face.up.facts = Some(facts);
        }
        // The link is now one the session's sends go through: what was planned over the links
        // before it no longer holds (`LinkSupervisor::generation`).
        self.transport.links.establish(&session.faces, at);
        // What an open told to reach every endpoint it dials reads (`Core::besides_short`).
        #[cfg(feature = "listen")]
        self.note_besides_up(session, at);
        #[cfg(feature = "gossip")]
        if let Some(id) = session.faces.get(at).map(|place| place.row.id) {
            self.gossip_face_up(id, &gossip_identity);
        }
        #[cfg(wz_initial_final)]
        self.owe_link_initial_final(session, at, peer_hat);
        // The one link's first turn goes through its wire, which the read takes with the link's
        // place once the look that brought it up has let go of the session's lock
        // (`CoopEngine::turn_replay`).
        self.start_replay(session, at, now_us / 1000);
        #[cfg(feature = "connectivity")]
        if told {
            let SessionState {
                faces, watchers, ..
            } = &mut *session;
            if let Some(place) = faces.get_mut(at) {
                watchers.came(&mut place.told.untold);
            }
        }
    }

    /// Take the face at `at` out of the session, with its tables. The dial role's face is never
    /// taken out, and is the only face of a session that takes none besides it.
    #[cfg(feature = "listen")]
    fn remove_face(&mut self, session: &mut SessionState<FaceRec<C, L, Abi>, Abi>, at: usize) {
        // A face still owed its departure untold or its lost link's tokens keeps its place, with
        // its tables, until it is owed nothing.
        #[cfg(any(feature = "connectivity", feature = "liveliness"))]
        if self.keep_departed(session, at) {
            return;
        }
        // The tables go with the face's record, which is dropped where it lies.
        if let Some(id) = session.faces.get(at).map(|place| place.row.id) {
            session.departed.remove_face::<Abi>(
                #[cfg(feature = "query")]
                tables_mut(&mut session.app),
                &session.matching,
                HeldFace::new(at, id),
            );
            self.transport.links.drop_face(&mut session.faces, at);
            session.faces.let_go(at);
        }
    }

    /// What a lost link of face `id` takes with it: what its set in its record holds
    /// (`Dispatch::lose_face`). What the peer was told is the caller's, which holds the face's
    /// place: a group keeps no replay.
    /// Out of line: a lost face and a group that ended each take what the peer declared.
    #[inline(never)]
    fn lose_link(&mut self, session: &mut SessionState<FaceRec<C, L, Abi>, Abi>, id: FaceId) {
        Dispatch::over(&mut *session).lose_face(id);
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    CoopEngine<L, C, Abi>
{
    /// Open a session over `links` to the first endpoint of `config` that completes the
    /// handshake, stepping it on this thread until it does. `entropy` mints the zid the config
    /// does not state and each attempt's cookie key, for this open and every redial after it.
    /// An open that no endpoint answers fails: the session redials only a link it had.
    ///
    /// The session runs under the snapshot this open resolves from `config` (`resolve_policy`);
    /// an ABI that has resolved its own opens with [`Self::open_with_policy`].
    #[cfg(any(feature = "runtime-plan", test))]
    pub fn open(
        links: L,
        clock: C,
        entropy: impl EntropySource + Send + 'static,
        config: CoopConfig,
    ) -> Result<EngineHold<Self>, OpenError> {
        let policy = resolve_policy(&config);
        Self::open_with_policy(links, clock, entropy, config, policy)
    }

    /// [`Self::open`], the session running under `policy`, the snapshot its creator resolved:
    /// every link's session is handed it, a link's declarations are replayed at the pace it
    /// states, and two links to one node are told apart by its `link-tie-order`.
    #[cfg(any(feature = "runtime-plan", test))]
    #[inline]
    pub fn open_with_policy(
        links: L,
        clock: C,
        entropy: impl EntropySource + Send + 'static,
        config: CoopConfig,
        policy: SessionPolicy,
    ) -> Result<EngineHold<Self>, OpenError> {
        Self::open_with_key_ids(links, clock, entropy, config, policy, OpenKeyIds::none())
    }

    /// [`Self::open_with_policy`], the session holding `key_ids`, the key ids every node of the
    /// deployment shares (`shared-key-ids`): every link of it reads an id only the dictionary
    /// names, the session declares no key expression under one of its ids, and a key goes on the
    /// wire as the policy's `key-wire-form` says. The form is judged first, so a session that
    /// cannot honour it dials and binds nothing: `shared` with no dictionary, or any form but
    /// `declared` in a build without the feature, is [`OpenError::KeyWireForm`], and a
    /// dictionary of more entries than the config's limits admit is
    /// [`OpenError::KeyIdsOverLimit`]. A dictionary on a session under a routing namespace is
    /// refused too (`OpenError::NamespaceKeyIds`).
    ///
    /// The session's arena is the allocator's ([`AllocatorMemory`]); an ABI that reserves it
    /// elsewhere opens with [`Self::open_in`].
    #[cfg(any(feature = "runtime-plan", test))]
    #[inline]
    pub fn open_with_key_ids(
        links: L,
        clock: C,
        entropy: impl EntropySource + Send + 'static,
        config: CoopConfig,
        policy: SessionPolicy,
        key_ids: OpenKeyIds,
    ) -> Result<EngineHold<Self>, OpenError> {
        Self::open_in(
            links,
            clock,
            entropy,
            config,
            policy,
            key_ids,
            &AllocatorMemory,
        )
    }

    /// [`Self::open_with_key_ids`], the session's arena reserved from `memory`. The arena is
    /// reserved once the key-wire form is judged and before anything else, as the limits the open
    /// resolved lay it out ([`ArenaPlan`]): a session whose memory cannot be given binds no port,
    /// joins no group and dials no endpoint, and is [`OpenError::Arena`]. The links' buffers are
    /// lent from it to `links` before anything is bound or dialled
    /// (`SessionLinks::lend_buffers`), so a link the session opens reads and encodes in the arena;
    /// where the tables take their memory on use, `links` is told instead the batch and slots each
    /// link takes of the heap as it opens.
    #[cfg(any(feature = "runtime-plan", test))]
    pub fn open_in(
        links: L,
        clock: C,
        entropy: impl EntropySource + Send + 'static,
        config: CoopConfig,
        policy: SessionPolicy,
        key_ids: OpenKeyIds,
        memory: &'static dyn ArenaMemory,
    ) -> Result<EngineHold<Self>, OpenError> {
        Self::open_made_in(
            links,
            clock,
            entropy,
            || config,
            policy,
            key_ids,
            OpenStorage {
                memory,
                plan: PlanFrom::config(&HeldPlaces::NONE),
            },
        )
    }

    /// The region an open of this engine by `rows` lays out no row for ([`OpenRegion`]): the rows
    /// of the session's tables, and after them the places this engine keeps beside its tables and
    /// those `held` names for the ABI, every one a size of a type of the engine or a constant of
    /// the ABI. A `const fn`, so a build that states its region as a constant has it laid out when
    /// it is compiled; refused as an open over a config refuses those places
    /// ([`ArenaPlan::holding`]).
    pub const fn open_region(
        rows: ArenaRegion,
        held: HeldPlaces,
    ) -> Result<OpenRegion, ArenaRefused> {
        Self::open_region_over::<L>(rows, held)
    }

    /// [`Self::open_region`], the links' cells laid out for the links of `S`: for an engine over a
    /// choice of two stacks (`either_links::EitherLinks`), the region of an open whose config
    /// chose the stack `S`, whose cells hold its links and no larger.
    pub const fn open_region_over<S: CoopLinks>(
        rows: ArenaRegion,
        held: HeldPlaces,
    ) -> Result<OpenRegion, ArenaRefused> {
        #[cfg(not(wz_on_use))]
        let driver = <S as SessionLinks<LinkCount>>::LINK_CELL_BYTES;
        #[cfg(not(wz_on_use))]
        let tables = RuntimeTables;
        #[cfg(not(wz_on_use))]
        let Some(runtime) = tables.placed_bytes::<C>() else {
            return Err(ArenaRefused::TooLarge);
        };
        #[cfg(not(wz_on_use))]
        let holds = Self::open_holds(driver, &held, runtime);
        #[cfg(wz_on_use)]
        let holds = Self::open_holds(&held);
        OpenRegion::laid(rows, &holds)
    }

    /// The regions an open of this engine by them lays out no row for ([`OpenRegions`]): one for
    /// each of `shapes`, in their order, laid out under `limits` as [`Self::open_region`] lays one
    /// out with the ABI's places `held`, and the limits once. A shape refused before it came, or
    /// one the limits or the places refuse, keeps its refusal in its place. A `const fn`, so a
    /// build that states its regions as a constant has them laid out when it is compiled.
    pub const fn open_regions<const N: usize>(
        limits: SessionLimits,
        shapes: [Result<PlanShape, ArenaRefused>; N],
        held: HeldPlaces,
    ) -> OpenRegions<[Result<ShapeRegion, ArenaRefused>; N]> {
        Self::open_regions_over::<L, N>(limits, shapes, held)
    }

    /// [`Self::open_regions`], the links' cells laid out for the links of `S`
    /// ([`Self::open_region_over`]).
    pub const fn open_regions_over<S: CoopLinks, const N: usize>(
        limits: SessionLimits,
        shapes: [Result<PlanShape, ArenaRefused>; N],
        held: HeldPlaces,
    ) -> OpenRegions<[Result<ShapeRegion, ArenaRefused>; N]> {
        let mut regions = [const { Err(ArenaRefused::TooLarge) }; N];
        let mut at = 0;
        while let (Some((_, [stated, ..])), Some((_, [place, ..]))) = (
            shapes.split_at_checked(at),
            regions.split_at_mut_checked(at),
        ) {
            *place = match *stated {
                Ok(shape) => match ArenaRegion::of(shape, limits) {
                    Ok(rows) => match Self::open_region_over::<S>(rows, held) {
                        Ok(region) => Ok(region.into_region()),
                        Err(refused) => Err(refused),
                    },
                    Err(refused) => Err(refused),
                },
                Err(refused) => Err(refused),
            };
            at = at.saturating_add(1);
        }
        OpenRegions::laid(limits, regions)
    }

    /// What an open of this engine lays out after the rows its limits size (`lay_out_open`): the
    /// cells of its links, a driver's `driver` bytes, its faces' rooms, the ABI's places `held`,
    /// the runtime's span of `runtime` bytes where the arena holds it and its planes': the
    /// engine's own place lies in the session's image (`crate::image`).
    pub(crate) const fn open_holds(
        #[cfg(not(wz_on_use))] driver: usize,
        held: &HeldPlaces,
        #[cfg(not(wz_on_use))] runtime: usize,
    ) -> OpenHolds<'_> {
        OpenHolds {
            #[cfg(not(wz_on_use))]
            cells: driver,
            #[cfg(not(wz_on_use))]
            rooms: link_rooms_bytes::<L>(),
            held,
            #[cfg(not(wz_on_use))]
            runtime,
            #[cfg(all(feature = "link-admission", not(wz_on_use)))]
            admission: core::mem::size_of::<Admission<C>>(),
            #[cfg(not(wz_on_use))]
            direct_face: Self::DIRECT_FACE_BYTES,
            #[cfg(all(feature = "group", not(wz_on_use)))]
            group_row: Self::GROUP_ROW_BYTES,
            #[cfg(wz_face_spans)]
            face_row: Self::FACE_ROW_BYTES,
        }
    }

    /// The region an open takes whole once it admitted its config, laid out with the places of this
    /// engine over the links its maker named (`Self::open_region_over`): those this open is
    /// handed.
    fn by_region<'r>(region: &'r ShapeRegion, #[cfg(not(wz_on_use))] links: &L) -> OpenFrom<'r> {
        #[cfg(not(wz_on_use))]
        debug_assert_eq!(region.cell_bytes(), link_cells(links));
        OpenFrom::Region(region)
    }

    /// The plan of an open laid out from its config ([`OpenFrom::Config`]): after the rows its
    /// limits size, the cells of `links`, the span the runtime's `tables` are placed in and the
    /// ABI's places `held` names ([`Self::open_holds`]).
    #[cfg(any(feature = "runtime-plan", test))]
    fn from_config<'h>(
        #[cfg(not(wz_on_use))] links: &L,
        held: &'h HeldPlaces,
        #[cfg(not(wz_on_use))] tables: RuntimeTables,
    ) -> Result<OpenFrom<'h>, OpenError> {
        #[cfg(not(wz_on_use))]
        let holds = Self::open_holds(
            links.link_cell_bytes(),
            held,
            tables.placed_bytes::<C>().ok_or(ArenaRefused::TooLarge)?,
        );
        #[cfg(wz_on_use)]
        let holds = Self::open_holds(held);
        Ok(OpenFrom::Config(holds))
    }

    /// `Self::open_in` (a build with `runtime-plan`), its config read from `source` inside the
    /// open, once, before anything else: a host that builds the config from its own values hands
    /// the source (a maker of the config is one), so neither the config nor its endpoints' texts
    /// are values of a frame the open's handshake runs under ([`OpenSource`]). An ABI that writes
    /// the texts in its own form opens with [`Self::assemble`] and [`Self::open_assembled`].
    ///
    /// The open is two frames that never lie on the stack together. The first builds the engine
    /// where it is kept (the session's state and its arena's tables, in the engine's place in the
    /// arena), and returns; the second binds the ports, joins the groups and dials over the
    /// engine it built, holding only a handle to it. So no part of the engine, and no copy of the
    /// config, is under the session's first steps. An open that fails once the engine is built
    /// ends what it began as a dropped session does (`end_links`): the ports it bound are let
    /// go of and a group it joined is told it leaves.
    ///
    /// The arena also holds the places `storage.plan` names for the ABI, lent after every table
    /// ([`ArenaPlan::holding`]): a place for the ABI's own handle of the session
    /// ([`CoopDrive::handle_place`]) and places for its objects of the session's entities
    /// ([`PlaceLender::claim_place`]). They are reserved with the session, and an open whose arena cannot
    /// hold them opens nothing.
    pub fn open_made_in<S: RegionSet + ?Sized>(
        links: L,
        clock: C,
        entropy: impl EntropySource + Send + 'static,
        source: impl OpenSource,
        policy: SessionPolicy,
        key_ids: OpenKeyIds,
        storage: OpenStorage<S>,
    ) -> Result<EngineHold<Self>, OpenError> {
        let engine = Self::assemble_from(links, clock, entropy, source, policy, key_ids, storage)?;
        Self::open_assembled(engine)
    }

    /// [`Self::assemble`] of the input `source` makes, made in this frame, which has returned
    /// before the first link is opened.
    #[inline(never)]
    fn assemble_from<S: RegionSet + ?Sized>(
        links: L,
        clock: C,
        entropy: impl EntropySource + Send + 'static,
        source: impl OpenSource,
        policy: SessionPolicy,
        key_ids: OpenKeyIds,
        storage: OpenStorage<S>,
    ) -> Result<EngineHold<Self>, OpenError> {
        source.open_with(|input| {
            Self::assemble(links, clock, entropy, input, policy, key_ids, storage)
        })
    }

    /// Open the links of `engine`, which [`Self::assemble`] built: an open that fails here ends
    /// what it began as a dropped session does.
    pub fn open_assembled(engine: EngineHold<Self>) -> Result<EngineHold<Self>, OpenError> {
        Self::open_assembled_until(engine, OpenUntil::LinkUp)
    }

    /// [`Self::open_assembled`], its first dial taken as far as `until` says before it returns.
    pub fn open_assembled_until(
        engine: EngineHold<Self>,
        until: OpenUntil,
    ) -> Result<EngineHold<Self>, OpenError> {
        engine.open_links_until(until)?;
        Ok(engine)
    }

    /// Open the links of the engine [`Self::assemble`] built, as far as `until` says: what
    /// [`Self::open_assembled_until`] and [`CoopDrive::open_links`] share.
    fn open_links_until(&self, until: OpenUntil) -> Result<(), OpenError> {
        // Nothing holds the link up while the program's steps bring it up, so a write made
        // meanwhile goes nowhere: it is refused and counted rather than dropped unseen.
        if until == OpenUntil::DialBegun {
            self.unlinked_writes.refused.store(true, Ordering::Relaxed);
        }
        self.open_links(until)?;
        #[cfg(feature = "scout-answer")]
        self.begin_answering();
        Ok(())
    }

    /// Have the session answer the Scouts of its scouting group from now on (`scout-answer`):
    /// its open returned. A reader already waiting is woken, so its next wait names the group.
    #[cfg(feature = "scout-answer")]
    fn begin_answering(&self) {
        if let Some(mut core) = self.live() {
            if let Some(answer) = core.0.engine.scout_answer.as_mut() {
                answer.arm();
            }
        }
        #[cfg(feature = "threads")]
        if let Some(waker) = &self.reader_wake {
            waker.wake_by_ref();
        }
    }

    /// The engine [`Self::open_made_in`] opens, built where it is kept and not yet bound, joined
    /// or dialled: the config made, the key-wire form judged, the arena reserved and its tables
    /// lent, the zid decided; then the links lent their buffers and cells, the task and timer
    /// tables reserved, the dial role's face and every table in place. Never inlined, for the
    /// stack: the frame has returned before the first link is opened.
    ///
    /// One frame from the config to the state: the links, the config and the entropy are each
    /// borrowed while the open decides, and a value borrowed once is copied when it is handed on by
    /// value. What the arena lent is written where the engine keeps it by the lend
    /// (`lend_session`) and read there; what is made here is moved once, into its field at the
    /// engine's place, where the state is written whole and the lock made beside it.
    ///
    /// The input is a value of no type of the ABI's ([`OpenInput`]): its config is moved into
    /// the session and its texts read and written into the rows the arena lends for them by one
    /// body of no type parameter, so no line of the ABI's is in this body.
    #[inline(never)]
    pub fn assemble<S: RegionSet + ?Sized>(
        mut links: L,
        clock: C,
        entropy: impl EntropySource + Send + 'static,
        input: OpenInput<'_>,
        policy: SessionPolicy,
        key_ids: OpenKeyIds,
        storage: OpenStorage<S>,
    ) -> Result<EngineHold<Self>, OpenError> {
        let OpenStorage { memory, plan } = storage;
        let OpenInput {
            config,
            endpoints,
            #[cfg(feature = "link-settings")]
            link_settings,
        } = input;
        // The authentication goes to the transport, which builds each link's dispatch from it; the
        // config the engine keeps holds no password and no private key.
        #[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
        let mut config = config;
        #[cfg(feature = "auth-usrpwd")]
        let usrpwd = config.usrpwd.take();
        #[cfg(feature = "auth-pubkey")]
        let pubkey = config.pubkey.take();
        #[cfg(feature = "interceptors")]
        let ingress_rules = ingress::IngressRules::of(config.traffic_policy.as_ref());
        admit_sn_widths(&config)?;
        #[cfg(any(feature = "transport-qos", feature = "transport-lowlatency"))]
        admit_transport_mode(config.transport_mode)?;
        #[cfg(all(feature = "transport-compression", feature = "tx-lend-only"))]
        if config.compression.is_some() {
            return Err(OpenError::CompressionLendOnly);
        }
        #[cfg(any(
            feature = "transport-qos",
            feature = "transport-lowlatency",
            feature = "transport-compression",
            feature = "transport-shm"
        ))]
        let offer = session_offer(&config);
        #[cfg(feature = "link-settings")]
        link_settings
            .admit_under(config.sn_resolution)
            .map_err(|(_, refused)| OpenError::LinkSettings(refused))?;
        #[cfg(feature = "routing-namespace")]
        if config.namespace.is_some() && !config.groups.is_empty() {
            return Err(OpenError::GroupNamespace);
        }
        #[cfg(all(feature = "routing-namespace", feature = "shared-key-ids"))]
        if config.namespace.is_some() && key_ids.holds_dictionary() {
            return Err(OpenError::NamespaceKeyIds);
        }
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        admit_carrier(&config)?;
        #[cfg(feature = "shared-key-ids")]
        let key_forms = key_ids.admit(&policy, resolve_limits(&config))?;
        #[cfg(not(feature = "shared-key-ids"))]
        key_ids.admit(&policy)?;
        #[cfg(all(feature = "router", feature = "transport-multilink"))]
        if config.max_links.is_some() {
            return Err(OpenError::RouterMultiLink);
        }
        // The session's multilink key, made after every refusal that costs nothing, as it costs a
        // key's generation.
        #[cfg(feature = "transport-multilink")]
        let peer_links = config
            .max_links
            .map(wz_runtime_coop::peer_links::PeerLinks::new)
            .transpose()
            .map_err(|_| OpenError::MultiLinkKey)?;
        // The session's auth segment of the shared memory, listing the protocols its reader maps,
        // made after every refusal that costs nothing, as it costs a segment of the host's.
        #[cfg(feature = "transport-shm")]
        let shm = config
            .shared_memory
            .as_ref()
            .map(|_| {
                wz_shm_host::shm_auth_segment::PosixShmAuthenticator::with_protocols(
                    offer.shm_protocols.as_slice(),
                )
            })
            .transpose()
            .map_err(|_| OpenError::ShmSegment)?;
        // The socket of the group the session answers Scouts on, bound and joined after every
        // refusal that costs nothing, as it costs the host's sockets.
        #[cfg(feature = "scout-answer")]
        let scout_answer = config
            .scout_answer
            .as_ref()
            .map(|ask| crate::scout_answer::ScoutAnswer::bind(ask).ok_or(OpenError::ScoutAnswer))
            .transpose()?;
        // The row the engine is reached through, taken before anything is reserved: an open that
        // finds no row, the fixed table full or the heap out of room, reserves nothing.
        #[cfg(any(feature = "engine-rows", test))]
        let row = RowClaim::take().ok_or(OpenError::NoEngineRow)?;
        // The runtime's tables: placed in the arena, whose plan then holds their span, or made of
        // the allocator where the tables take their memory on use.
        let tables = RuntimeTables;
        let from = match plan {
            // The first region that admits the config, the regions asked once here.
            PlanFrom::Regions(regions) => Self::by_region(
                regions.admitted(&config)?,
                #[cfg(not(wz_on_use))]
                &links,
            ),
            #[cfg(any(feature = "runtime-plan", test))]
            PlanFrom::Config(held) => Self::from_config(
                #[cfg(not(wz_on_use))]
                &links,
                held,
                #[cfg(not(wz_on_use))]
                tables,
            )?,
        };
        #[cfg(not(wz_on_use))]
        let runtime_bytes = from.runtime_bytes();
        #[cfg(feature = "udp-listen")]
        let mut ports_at = core::mem::MaybeUninit::<PortsLent>::uninit();
        // What the arena lent, written where the engine keeps it, held there from here and let go
        // of there by any refusal below (`OpenHold`); the hold is given up once nothing refuses.
        let mut held = lend_session::<L, C, Abi>(
            #[cfg(feature = "udp-listen")]
            &mut ports_at,
            &from,
            memory,
            &config,
            #[cfg(all(
                not(any(feature = "listen", feature = "group")),
                feature = "reassembly-router"
            ))]
            &policy,
        )?;
        // SAFETY: the lend answered Ok, so it wrote the ports in `ports_at`, read out once, here: a
        // value the open holds until its links take them, let go of by a refusal before then, before
        // the lend, being made after the hold.
        #[cfg(feature = "udp-listen")]
        let ports = unsafe { ports_at.assume_init() };
        // The texts of the endpoints, each read and written once into the row the plan laid out
        // for it: the session names an endpoint by its row from here, and a text that has no row
        // is refused here, before anything is bound or dialled.
        let written = endpoints.write_into(held.endpoints());
        // Every step from here that can refuse reads what the arena lent where the lend wrote it,
        // and the runtime takes of it only its span, which has nothing to drop: a refusal lets go
        // of each part where it lies, and gives the engine's place back, by its hold (`OpenHold`),
        // after what the open made beside it since, and of the ports where the build has them,
        // which the hold holds none of. The links' tables leave it once nothing after them refuses
        // (below). One refusal for the
        // three below; the rooms lie in the row the plan laid out for them, or in an allocation of
        // their own where the tables take their memory on use, reserved here and written once
        // nothing after them refuses, a handle at each place a face may hold, the dial role's and
        // each group's among them.
        let (wire, entropy, rooms_at) = written.and_then(|()| {
            // A heap with no room for the source's cell is memory the open cannot be given.
            // Where reads lead and follow each other, faces are stepped side by side and each link
            // draws as its handshake asks, under its own read slot: the source keeps a lock of its
            // own. Elsewhere one reader draws, under the session's lock or in the seat, and the
            // source is held as the session's lock kind holds its values.
            #[cfg(not(wz_leaders))]
            let mut entropy = SessionEntropy::<SharedCount>::try_held_by::<SessionLock>(entropy)
                .map_err(heap_refused)?;
            #[cfg(wz_leaders)]
            let mut entropy =
                SessionEntropy::<SharedCount>::try_locked(entropy).map_err(heap_refused)?;
            let wire = session_zid(&config, &policy, held.endpoints(), &mut entropy)?;
            #[cfg(not(wz_on_use))]
            let rooms_at = held
                .arena()
                .arena_mut()
                .vacant::<LinkRooms<L::Waits>>()
                .map_err(ArenaRefused::Lend)?;
            // Where the tables take their memory on use, the rooms lie in an allocation of their
            // own, reserved here alike and filled at the same step: a refusal before the fill
            // gives the allocation back unwritten, and once filled their owner (`Core::rooms`)
            // gives it back after it drops them.
            #[cfg(wz_on_use)]
            let rooms_at = OwnPlaced::<LinkRooms<L::Waits>>::vacant()?;
            Ok((wire, entropy, rooms_at))
        })?;
        #[cfg(feature = "node-clock")]
        let node_clock = node_clock_of(&config, &wire, &policy)?;
        #[cfg(feature = "gossip")]
        let session_gossip = gossip::SessionGossip::of(&wire, config.whatami, config.gossip);
        // The read slots and send places of the faces, the dial role's first, each with a Router
        // of its own over the session's chain buffers, lent to its pump in a cell of its own.
        #[cfg(all(any(feature = "listen", feature = "group"), not(wz_on_use)))]
        let taken = {
            let face_rows = held.beside().face_rows;
            #[cfg(feature = "reassembly-router")]
            let (arena, chains) = held.arena_and_chains();
            #[cfg(not(feature = "reassembly-router"))]
            let arena = held.arena();
            direct::lend_face_rows::<L, C, Abi>(
                arena.arena_mut(),
                face_rows,
                #[cfg(feature = "reassembly-router")]
                &policy,
                #[cfg(feature = "reassembly-router")]
                chains,
            )
        }
        .map_err(ArenaRefused::Lend)?;
        // Where the tables take their memory on use, a row for each of those faces and the dial
        // role's alone made: each other face is made at its place's first face or its group's
        // join, its Router over the same chain buffers.
        #[cfg(all(any(feature = "listen", feature = "group"), wz_on_use))]
        let taken = direct::count_face_rows::<L, C, Abi>(
            held.beside().face_rows,
            #[cfg(feature = "reassembly-router")]
            &policy,
            #[cfg(feature = "reassembly-router")]
            held.chains(),
        )?;
        // The rows of the groups the config states, as many as the open makes a place for (one, the
        // session's transport, unless `multicast-beside-unicast` holds groups beside its links),
        // each made where it lies and kept there for the session's life: the arena's, or, where the
        // tables take their memory on use, the allocator's, taken now.
        #[cfg(all(feature = "group", not(wz_on_use)))]
        let group_rows = {
            #[cfg(feature = "reassembly-router")]
            let arena = held.arena();
            #[cfg(not(feature = "reassembly-router"))]
            let (arena, chains) = held.arena_and_chains();
            group::GroupTable::<SinkOf<L>, C, GroupOf<L>, Abi>::lent_in(
                arena.arena_mut(),
                crate::arena::group_rows(config.groups.len()),
                #[cfg(not(feature = "reassembly-router"))]
                chains,
            )
        }
        .map_err(ArenaRefused::Lend)?;
        #[cfg(all(feature = "group", wz_on_use))]
        let group_rows = group::GroupTable::<SinkOf<L>, C, GroupOf<L>, Abi>::counted(
            crate::arena::group_rows(config.groups.len()),
            #[cfg(not(feature = "reassembly-router"))]
            held.chains(),
        )?;
        let wait_room = read_wait_room(&config);
        // The session's waits, taken once for its life (`SessionLinks::waits`): its wake is made of
        // them, and its rooms wait with them, so a stack whose waits are made anew at each ask
        // (a port of the session's own) wakes the waits the reader waits on.
        let waits = links.waits();
        // The session's one wake (`Core::wake`), the one its reader's seat waits on, made with the
        // session's other holds wherever another thread can cause the session work: a get asked
        // from another thread wakes its wait through the ledger, and a clock the program moves
        // wakes it by its word.
        #[cfg(feature = "threads")]
        let wake = waits.wake();
        #[cfg(all(feature = "time-base", not(feature = "threads")))]
        let wake = config.clock_moves.as_ref().and_then(|_| waits.wake());
        #[cfg(all(feature = "threads", feature = "query"))]
        // SAFETY: the ledger is a field of the session's state declared before its wake
        // (`EngineHalf::wake`), and a local declared after it until it is written there.
        let ledger = Ledger::watching(wake.as_ref().map(|wake| unsafe { wake.waker() }));
        #[cfg(not(all(feature = "threads", feature = "query")))]
        let ledger = Ledger::new();
        // No watcher yet: the plane holds its watchers itself and each face's place its changes,
        // so a program that watches after the open is told its faces with nothing allocated. The
        // plane lies in the region where the build fixes the session's shape, or in the session's
        // own state where its tables take their memory on use, never in this frame.
        // SAFETY: the state's places were placed by the open's lend and its faces' field is
        // reached by this write alone; the block is held by `Core` after the session's state,
        // which holds the plane's owner, and neither moves nor goes back before it.
        #[cfg(feature = "connectivity")]
        let watchers = unsafe { StatePlaces::faces(StateLayout::places_at(held.state().as_ptr())) };
        // A row for each link the plan holds buffers for, reserved here: a link the session takes
        // after its open is admitted in place. The admission lies in the row the plan laid out for
        // it (`ArenaPlan::lay_admission`); its rows are the heap's, and a heap that refuses them
        // refuses the open.
        #[cfg(feature = "link-admission")]
        let admission = {
            let link_rows = held.beside().link_rows;
            Admission::<C>::try_with_order(
                &wire,
                policy.link_tie_order(),
                wz_session_core::limit_binding::Quota::at_most(link_rows),
            )
            .ok_or_else(|| heap_refused(link_rows.saturating_mul(LinkBook::row_bytes())))?
        };
        #[cfg(all(feature = "link-admission", not(wz_on_use)))]
        let admission = held
            .arena()
            .arena_mut()
            .place(admission)
            .map_err(ArenaRefused::Lend)?;
        // Where the tables take their memory on use, the admission lies in an allocation of its
        // own, owned where the arena's place would be.
        #[cfg(all(feature = "link-admission", wz_on_use))]
        let admission = {
            let vacant = OwnPlaced::<Admission<C>>::vacant()?;
            // SAFETY: the write leaves the whole admission in the allocation reserved for it.
            unsafe { vacant.fill(|at| at.write(admission)) }
        };
        // SAFETY: the handle is held by the transport and by each link's lease, in the link's
        // actions, which the faces, the tasks and the transport hold: the engine's drop drops the
        // session's tasks before `Core` (`CoopLocalSet::drop_tasks`), and `Core` drops its
        // transport and its state before the owner, a field after theirs. Nothing changes the
        // admission through its owner.
        #[cfg(feature = "link-admission")]
        let link_admission = unsafe { admission.share() }.map(as_link_admission::<C>);
        // The waits a read makes at once, reserved here while the links hold nothing of what was
        // lent: none grows after.
        let room =
            WaitRoom::reserved(wait_room).ok_or_else(|| {
                lend_exhausted(wait_room.saturating_mul(core::mem::size_of::<
                    wz_runtime_coop::session_drive::LinkWait,
                >()))
            })?;
        // The task and timer tables and the session's local set, made here once, in the arena or of
        // the allocator: no spawn and no sleep of the session takes memory after its open
        // (`open_links` seals them).
        #[cfg(not(wz_on_use))]
        let (runtime, local) = tables
            // SAFETY: the runtime's place, which has nothing to drop, is read out of what was lent
            // beside the engine once, here, and read there no more.
            .runtime(clock.clone(), unsafe {
                core::ptr::read(&held.beside().runtime)
            })
            .ok_or_else(|| lend_exhausted(runtime_bytes))?;
        #[cfg(wz_on_use)]
        let (runtime, local) = tables
            .made(clock.clone())
            .ok_or_else(|| heap_refused(RuntimeTables::ROWS.reserved_bytes()))?;
        // The runtime is the session's alone: it and its local set go into the `Core` made below
        // and into no other value, the opening frame owns them until the `Core` is behind its
        // `CoreLock`, and from then on every spawn, pass and handle of its tasks is reached under
        // that lock (`UnderCoreLock`'s `ConfinedOwner`). That is the contract a host build states
        // for the runtime's cells by selecting its `single-context` (`std`, `host-sys`), so they
        // take no lock of the process.
        let session_time = CoopTime::new(&runtime);
        // The ports go to the links first: their book is the heap's, the open's last refusal, and
        // the lend holds none of them (`PortsLent`).
        #[cfg(feature = "udp-listen")]
        links.lend_ports(ports).map_err(heap_refused)?;
        // Nothing of the open refuses from here. The hold is given up: the parts the lend wrote stay
        // where they lie, the engine's from here, and what was lent beside them is taken apart once,
        // below, into the part of the engine that keeps it, the links' tables first. A part added to
        // what is lent beside the engine and not taken here fails this pattern.
        let (claim, beside) = held.let_go();
        let LentBeside {
            links: link_tables,
            #[cfg(feature = "group")]
            groups,
            #[cfg(not(wz_on_use))]
                cells: laid,
            #[cfg(all(
                not(any(feature = "listen", feature = "group")),
                feature = "reassembly-router"
            ))]
            router,
            #[cfg(any(feature = "listen", feature = "group"))]
                face_rows: _,
            #[cfg(feature = "link-admission")]
                link_rows: _,
            room_places,
            // Read out above, before the runtime was made; it has nothing to drop.
            #[cfg(not(wz_on_use))]
                runtime: _,
        } = beside;
        #[cfg(not(wz_on_use))]
        let rx_shares = {
            use wz_runtime_coop::link_storage::BufferSource;
            link_tables
                .tables()
                .map(wz_runtime_coop::link_storage::LinkTables::rx)
        };
        links.lend_buffers(link_tables);
        #[cfg(feature = "group")]
        links.lend_groups(groups);
        // Where the tables are lent at the open, every part of a link is made of a table the plan
        // laid out and of nothing else: a part of a kind the plan laid out no table for is refused,
        // never made on the heap (`OnLent`'s cells). Where the tables take their memory on use,
        // every part of a link is made on the heap as the link opens: the plan laid out no table of
        // cells, and the links' kind names none.
        #[cfg(not(wz_on_use))]
        let cells: <LinkCount as wz_runtime_coop::link_cells::CountKind>::Cells = laid.into();
        #[cfg(wz_on_use)]
        let cells = wz_runtime_coop::link_cells::HeapCells;
        links.lend_cells(cells);
        // A stream dial is left under way only under the session's `dial-in-flight` policy, and
        // is made in the call that begins it otherwise; told before the session dials.
        #[cfg(feature = "dial-in-flight")]
        links.dial_in_flight(policy.dial_in_flight());
        // A dial reads the address its endpoint writes with wz's reader only under the session's
        // `dial-address-reader` policy, and hands the resolver every host otherwise.
        #[cfg(feature = "dial-address-reader")]
        links.read_dial_addresses(policy.dial_address_reader());
        // SAFETY: the place reserved above, the arena's or the allocation of its own, was lent for
        // the rooms alone, aligned for them and valid for writes of them, where they stay.
        let rooms = unsafe {
            rooms_at.fill(|at| LinkRooms::init_at(NonNull::new_unchecked(at), waits, room_places))
        };
        // The engine's place, claimed by the lend, its state's parts the lend wrote there. The rest of
        // the state is written below where it stays, each field from the local it was made in, so
        // no part of it is moved whole on its way, and the lock is made beside it once it is whole:
        // nothing takes the lock before the engine is handed out.
        // SAFETY: the claim's place is valid for writes of a `Self` that stays there, so the place
        // of its lock lies inside it and is not null.
        let lock_at =
            unsafe { NonNull::new_unchecked(addr_of_mut!((*claim.value().as_ptr()).core)) };
        // SAFETY: `lock_at` is the place of the engine's lock, aligned for it.
        let core_at = unsafe { CoreLock::state_at(lock_at) };
        let at = core_at.as_ptr();
        // The dial role's face's life, over the endpoints it dials. Its record is built where its
        // place lies, with the face table, inside the engine's state below.
        let dial_life = (
            link_times(&config),
            LinkRole::Dial,
            // SAFETY: the lend wrote the endpoints' rows whole where the transport keeps them.
            unsafe { (*at).engine.transport.endpoints.dials() },
        );
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        let due = direct::SessionDue::new(
            clock.clone(),
            config.idle_wait_ms,
            Core::<L, C, Abi>::left_due_ms,
        );
        #[cfg(feature = "group")]
        let group_pace = group::ClockPace {
            clock: clock.clone(),
            waits: rooms.waits().clone(),
        };
        // SAFETY: `at` is the place of the state beside the lock, valid for writes of a `Core`
        // that stays there, and so is each of its fields, its transport's and its session's: each
        // the lend did not write (`lend_session`) is written once below, in the order its makers need (the config and the policy read before
        // they are moved), and nothing reads the state before it is whole. The parts the lend wrote
        // are read where they lie: the table of faces.
        unsafe {
            addr_of_mut!((*at).engine.local).write(local);
            addr_of_mut!((*at).engine.clock).write(clock);
            addr_of_mut!((*at).engine.rooms).write(rooms);
            let transport = addr_of_mut!((*at).engine.transport);
            // The dial role's row at the first place of the session's table of faces, its set made
            // where it lies: lent its rows from the first place's span, counted, or placed over the
            // rows the region keeps for the place.
            let made =
                (*addr_of_mut!((*at).session.faces)).take(0, FaceKind::Dial, |place, sets| {
                    registry::make_place(
                        place,
                        DIAL_FACE,
                        dial_life,
                        link_sets::dialled(),
                        |row| sets.make_set(0, row),
                        // The dial role's record, built where its place lies: no link yet.
                        |record| {
                            wz_runtime_coop::faces::TablePlace::write_holding(
                                record.as_mut_ptr(),
                                |dial| {
                                    Face::build_in(dial, Link::Idle);
                                },
                            );
                        },
                    );
                });
            debug_assert!(made.is_some(), "the dial role's place is free at the open");
            // The supervisor of the links, whose faces are the session's table's; the room
            // reserved above is the reader's seat's, where every read gathers its waits.
            LinkSupervisor::init_at(addr_of_mut!((*transport).links), links);
            // Two links to one node are judged as the node's peers judge them: by the two zids,
            // in the order of the session's `link-tie-order`.
            #[cfg(feature = "listen")]
            (*addr_of_mut!((*transport).links)).tie_links_by(wire, policy.link_tie_order());
            // A second link to a node is refused only where the session admits its links, as
            // each link's handshake asks the admission only then.
            #[cfg(feature = "listen")]
            (*addr_of_mut!((*transport).links)).admit_links(policy.link_admission());
            #[cfg(feature = "group")]
            addr_of_mut!((*at).engine.groups).write(group_rows);
            #[cfg(feature = "link-admission")]
            addr_of_mut!((*transport).admission).write(link_admission);
            addr_of_mut!((*transport).wire_zid).write(wire);
            #[cfg(feature = "shared-key-ids")]
            addr_of_mut!((*transport).key_forms).write(key_forms);
            #[cfg(feature = "link-settings")]
            addr_of_mut!((*transport).link_settings).write(link_settings);
            #[cfg(any(
                feature = "transport-qos",
                feature = "transport-lowlatency",
                feature = "transport-compression",
                feature = "transport-shm"
            ))]
            addr_of_mut!((*transport).offer).write(offer);
            #[cfg(feature = "auth-usrpwd")]
            addr_of_mut!((*transport).usrpwd).write(usrpwd);
            #[cfg(feature = "auth-pubkey")]
            addr_of_mut!((*transport).pubkey).write(pubkey);
            #[cfg(feature = "transport-multilink")]
            addr_of_mut!((*transport).peer_links).write(peer_links);
            #[cfg(feature = "transport-shm")]
            addr_of_mut!((*transport).shm).write(shm);
            // The Router lies beside the one link the read steps itself, apart from the session's
            // state (`direct`).
            addr_of_mut!((*transport).router).write(());
            let session = addr_of_mut!((*at).session);
            #[cfg(feature = "connectivity")]
            addr_of_mut!((*session).watchers).write(watchers);
            #[cfg(not(feature = "connectivity"))]
            addr_of_mut!((*session).watchers).write(());
            addr_of_mut!((*session).entities).write(());
            #[cfg(feature = "shared-key-ids")]
            addr_of_mut!((*session).key_ids).write(key_ids.at_open.ids);
            #[cfg(not(feature = "shared-key-ids"))]
            addr_of_mut!((*session).key_ids).write(());
            addr_of_mut!((*session).local_requests).write(());
            addr_of_mut!((*session).matching).write(MatchingRead::default());
            addr_of_mut!((*session).replay_pacing)
                .write(ReplayPacing::of_snapshot(&policy, resolve_limits(&config)));
            #[cfg(not(feature = "queryable"))]
            addr_of_mut!((*session).plane).write(());
            addr_of_mut!((*session).lane).write(());
            #[cfg(any(feature = "time-base", feature = "threads"))]
            addr_of_mut!((*at).engine.wake).write(wake);
            #[cfg(not(wz_on_use))]
            addr_of_mut!((*at).engine.rx_shares).write(rx_shares);
            addr_of_mut!((*at).engine.entropy).write(entropy);
            #[cfg(feature = "listen")]
            addr_of_mut!((*at).engine.besides).write(faces_added::Besides::at_open(
                config.dial_set,
                config.endpoints.count,
            ));
            #[cfg(feature = "gossip")]
            addr_of_mut!((*at).engine.gossip).write(session_gossip);
            #[cfg(feature = "router")]
            addr_of_mut!((*at).engine.router_tick_us).write(u64::MAX);
            #[cfg(feature = "scout-answer")]
            addr_of_mut!((*at).engine.scout_answer).write(scout_answer);
            addr_of_mut!((*at).engine.config).write(config);
            addr_of_mut!((*at).engine.policy).write(policy);
            #[cfg(feature = "key-set-closed")]
            addr_of_mut!((*at).engine.key_set).write(None);
            addr_of_mut!((*at).engine.released).write(false);
            addr_of_mut!((*at).engine.seat).write(seat::SeatMark::new());
            #[cfg(all(feature = "resource-snapshot", feature = "group"))]
            addr_of_mut!((*at).engine.retired_groups)
                .write(wz_session_core::resource_snapshot::BuildReceiveLedger::new());
            #[cfg(feature = "group")]
            addr_of_mut!((*at).engine.group_pace).write(group_pace);
            addr_of_mut!((*at).engine.ledger).write(ledger);
            addr_of_mut!((*at).engine.ended_by).write(None);
            addr_of_mut!((*at).engine.verdicts_at).write(core::cell::Cell::new(None));
            #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
            addr_of_mut!((*at).engine.due_left).write(core::cell::Cell::new(None));
            #[cfg(all(
                test,
                all(feature = "threads", any(feature = "listen", feature = "group"))
            ))]
            addr_of_mut!((*at).engine.due_readings).write(core::cell::Cell::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).engine.services).write(core::cell::Cell::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).engine.clock_reads).write(core::cell::Cell::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).engine.link_polls).write(core::cell::Cell::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).engine.links_let_go).write(core::cell::Cell::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).engine.filter_rows).write(core::cell::Cell::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).engine.epoch_reads).write(core::cell::Cell::new(0));
            #[cfg(all(test, feature = "std"))]
            addr_of_mut!((*at).engine.plan_links).write(core::cell::Cell::new(0));
            #[cfg(all(
                test,
                feature = "std",
                feature = "group",
                feature = "app-transport",
                not(feature = "threads")
            ))]
            addr_of_mut!((*at).engine.group_places_made).write(0);
            #[cfg(feature = "ticker")]
            addr_of_mut!((*at).engine.tickers).write(Tickers::reserved(caps::MAX_TICKERS));
            addr_of_mut!((*at).engine.session_time).write(session_time);
            #[cfg(feature = "link-admission")]
            addr_of_mut!((*at)._admission).write(admission);
        }
        // SAFETY: the state is written whole at its place above and nothing else of the lock's place
        // is; the lock is made where it stays, in the engine's place.
        unsafe {
            CoreLock::init_lock_at(
                lock_at,
                #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
                due,
            )
        };
        // Each field of the state, of its transport and of its session is written above or by the
        // lend (`lend_session`), one statement each: a field added to any of them and not in one
        // of the two fails this pattern.
        let _every_field_is_written = |core: &Core<L, C, Abi>| {
            let Core {
                engine:
                    EngineHalf {
                        local: _,
                        clock: _,
                        rooms: _,
                        #[cfg(feature = "group")]
                            groups: _,
                        transport:
                            TransportState {
                                #[cfg(feature = "listen")]
                                    tx_pool_short: _,
                                links: _,
                                endpoints: _,
                                #[cfg(feature = "link-admission")]
                                    admission: _,
                                wire_zid: _,
                                #[cfg(feature = "shared-key-ids")]
                                    key_forms: _,
                                #[cfg(feature = "link-settings")]
                                    link_settings: _,
                                #[cfg(any(
                                    feature = "transport-qos",
                                    feature = "transport-lowlatency",
                                    feature = "transport-compression",
                                    feature = "transport-shm"
                                ))]
                                    offer: _,
                                #[cfg(feature = "auth-usrpwd")]
                                    usrpwd: _,
                                #[cfg(feature = "auth-pubkey")]
                                    pubkey: _,
                                #[cfg(feature = "transport-multilink")]
                                    peer_links: _,
                                #[cfg(feature = "transport-shm")]
                                    shm: _,
                                router: _,
                            },
                        #[cfg(any(feature = "time-base", feature = "threads"))]
                            wake: _,
                        #[cfg(not(wz_on_use))]
                            rx_shares: _,
                        entropy: _,
                        #[cfg(all(feature = "resource-snapshot", feature = "group"))]
                            retired_groups: _,
                        #[cfg(feature = "group")]
                            group_pace: _,
                        ledger: _,
                        ended_by: _,
                        #[cfg(all(
                            feature = "threads",
                            any(feature = "listen", feature = "group")
                        ))]
                            due_left: _,
                        #[cfg(all(
                            test,
                            all(feature = "threads", any(feature = "listen", feature = "group"))
                        ))]
                            due_readings: _,
                        #[cfg(test)]
                            clock_reads: _,
                        #[cfg(test)]
                            link_polls: _,
                        #[cfg(test)]
                            links_let_go: _,
                        #[cfg(test)]
                            epoch_reads: _,
                        session_time: _,
                        config: _,
                        policy: _,
                        #[cfg(feature = "key-set-closed")]
                            key_set: _,
                        released: _,
                        verdicts_at: _,
                        #[cfg(feature = "listen")]
                            besides: _,
                        seat: _,
                        #[cfg(test)]
                            services: _,
                        #[cfg(test)]
                            filter_rows: _,
                        #[cfg(all(test, feature = "std"))]
                            plan_links: _,
                        #[cfg(all(
                            test,
                            feature = "std",
                            feature = "group",
                            feature = "app-transport",
                            not(feature = "threads")
                        ))]
                            group_places_made: _,
                        #[cfg(feature = "ticker")]
                            tickers: _,
                        places: _,
                        #[cfg(any(
                            feature = "listen",
                            feature = "group",
                            not(feature = "reassembly-router")
                        ))]
                            face_chains: _,
                        #[cfg(feature = "gossip")]
                            gossip: _,
                        #[cfg(feature = "router")]
                            router_tick_us: _,
                        #[cfg(feature = "scout-answer")]
                            scout_answer: _,
                    },
                session:
                    SessionState {
                        faces: _,
                        app: _,
                        departed: _,
                        watchers: _,
                        decl_watches: _,
                        delivery: _,
                        entities: _,
                        keys: _,
                        key_ids: _,
                        local_requests: _,
                        matching: _,
                        replay_pacing: _,
                        plane: _,
                        gets: _,
                        lane: _,
                    },
                #[cfg(wz_on_use)]
                    _handle: _,
                #[cfg(feature = "link-admission")]
                    _admission: _,
                _state: _,
                #[cfg(not(wz_on_use))]
                    arena: _,
            } = core;
        };
        Ok(Self::engine_of(
            claim,
            core_at,
            room,
            #[cfg(all(
                not(any(feature = "listen", feature = "group")),
                feature = "reassembly-router"
            ))]
            router,
            #[cfg(feature = "node-clock")]
            node_clock,
            #[cfg(any(feature = "listen", feature = "group"))]
            taken,
            #[cfg(any(feature = "engine-rows", test))]
            row,
            #[cfg(feature = "interceptors")]
            ingress_rules,
        ))
    }

    /// The engine at the place the open claimed for it (`claim`): the place it lent it in the
    /// session's arena, or the allocation of its own where the tables take their memory on use,
    /// counted by its holders there, its state written by the open beside its lock at `core`
    /// ([`CoreLock::init_lock_at`]) and the parts of the engine the lend wrote there
    /// (`lend_session`); put in the row `row` the open claimed for it, which reaches it without
    /// holding it (`EngineHandle`, in a build that keeps the table), with the reader's room
    /// (`room`), and the Router of the dial role's link (`router`) or the rows of the faces' read
    /// slots (`taken`) where they lie inline in the engine, and the session's ingress rules
    /// (`ingress_rules`). Out of line, so the open's measure shows it apart.
    #[inline(never)]
    fn engine_of(
        claim: SharedClaim<Self>,
        core: NonNull<Core<L, C, Abi>>,
        room: WaitRoom,
        #[cfg(all(
            not(any(feature = "listen", feature = "group")),
            feature = "reassembly-router"
        ))]
        router: SessionReassembly,
        #[cfg(feature = "node-clock")] node_clock: wz_node_time::node_clock::PlacedNodeHlc,
        #[cfg(any(feature = "listen", feature = "group"))] taken: direct::FaceSlots<L, C, Abi>,
        #[cfg(any(feature = "engine-rows", test))] row: RowClaim,
        #[cfg(feature = "interceptors")] ingress_rules: ingress::IngressRules,
    ) -> EngineHold<Self> {
        let this = claim.value();
        let at = this.as_ptr();
        // SAFETY: the open wrote the state whole at `core`, inside the lock at the engine's place,
        // and nothing takes the lock or reads the state but this body before the engine is handed
        // out below.
        let core = unsafe { core.as_ref() };
        // SAFETY: `at` is the engine's place, so the place of its lock lies inside it.
        CoreLock::guard_keys(
            unsafe { NonNull::new_unchecked(addr_of_mut!((*at).core)) },
            core,
        );
        let wire = core.engine.transport.wire_zid;
        // The links' milliseconds count from this reading: what the faces' rows read their links'
        // due words on.
        #[cfg(any(feature = "listen", feature = "group"))]
        let due_epoch_us = core.engine.session_time.us_at_ms(0);
        // SAFETY: the engine holds the handles beside the `Core` that owns the planes and reads
        // them last in its own drop, before its fields, `core` among them, are dropped.
        #[cfg(feature = "queryable")]
        let plane = unsafe { core.session.plane.share() };
        // SAFETY: as the plane's.
        #[cfg(feature = "connectivity")]
        let faces = unsafe { core.session.watchers.share() };
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        // SAFETY: as the plane's.
        let decl_watches = unsafe { core.session.decl_watches.share() };
        // SAFETY: the engine holds the handle beside the `Core` that owns the rooms, which is
        // dropped before the handle and hands out no `&mut` of them.
        let rooms = unsafe { core.engine.rooms.share() };
        let wait_before_drop_us = core.engine.config.tx_queue.wait_before_drop_us;
        let held_drop = core.engine.config.tx_queue.held_drop;
        #[cfg(feature = "local-subscriber")]
        let local_subscribers = core.engine.policy.local_subscriber();
        #[cfg(feature = "local-queryable")]
        let local_queryables = core.engine.policy.local_queryable();
        #[cfg(feature = "interest-answer")]
        let answers_link_interests = core.engine.policy.interest_answer();
        // A miss listener may be retracted from inside a call where the session's policy says so;
        // off, the rows are called with their lock held, as zenoh-pico calls its miss handlers.
        #[cfg(feature = "advanced")]
        let reentrant_listeners = core.engine.policy.advanced_miss_self_retract();
        #[cfg(any(feature = "query", feature = "queryable"))]
        let reply_keys = core.engine.config.reply_keys;
        let longest_key = resolve_limits(&core.engine.config).max_keyexpr_bytes();
        // The slots the session's value names, at most the room's, which holds the build's; a
        // value of no bound takes every slot the room holds (`PlanRoom::init_at`).
        #[cfg(wz_plans)]
        let plan_slots = resolve_limits(&core.engine.config)
            .plan_slots()
            .most()
            .unwrap_or(usize::MAX);
        // The program's word that its clock moved on wakes the session's wake through the time
        // base's watch, armed once the session's state stands whole: no refusal of the open after
        // it lets the wake go while the time base holds a clone of its waker.
        #[cfg(feature = "time-base")]
        if let (Some(moves), Some(wake)) = (
            core.engine.config.clock_moves.as_ref(),
            core.engine.wake.as_ref(),
        ) {
            // SAFETY: the word lies in the config, a field of the state declared before its wake,
            // and the watch it keeps returns from its drop once the time base holds no clone of
            // the waker (`wz_node_time::time_base::MoveWatch`).
            moves.watch(unsafe { wake.waker() });
        }
        // SAFETY: `CoopEngine::reader_wake` is declared before the engine's state, which holds
        // the wake, so it is let go of first.
        #[cfg(feature = "threads")]
        let reader_wake = core
            .engine
            .wake
            .as_ref()
            .map(|wake| unsafe { wake.waker() });
        #[cfg(all(wz_leaders, not(any(feature = "listen", feature = "group"))))]
        let lead_clock = core.engine.clock.clone();
        let reader_own = direct::ReaderOwn::new(room);
        // Under `every-face` a publish that finds the session held is dropped on every face and
        // kept for none, whatever places the arena laid out for kept ones.
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        let handed_limits = HandedLimits::new(
            if core.engine.policy.held_publish_drop()
                == wz_session_core::policy::HeldPublishDrop::HeldFaces
            {
                core.engine.config.tx_queue.sizes
            } else {
                [0; wz_session_core::qos::Priority::NUM]
            },
        );
        #[cfg(feature = "group")]
        let joins_groups = !core.engine.config.groups.is_empty();
        #[cfg(not(wz_on_use))]
        let arena_bytes = core.arena.bytes();
        // SAFETY: `this` is where the `Shared` the open places lays the engine, which is
        // taken out of its row at its close and first in its drop, before its place is given
        // back.
        #[cfg(any(feature = "engine-rows", test))]
        let reach = unsafe { row.fill(this) };
        // SAFETY: `at` is the engine's place, valid for writes of a `Self` that stays there
        // (`SharedClaim::value`), so each field is too; each field but the state, which the open
        // wrote, is written once, below, and the locks are made where they stay.
        unsafe {
            #[cfg(feature = "router")]
            addr_of_mut!((*at).router).write(std::sync::OnceLock::new());
            direct::init_face_rows(
                NonNull::new_unchecked(addr_of_mut!((*at).direct)),
                #[cfg(all(
                    not(any(feature = "listen", feature = "group")),
                    feature = "reassembly-router"
                ))]
                router,
                #[cfg(any(feature = "listen", feature = "group"))]
                taken,
            );
            #[cfg(any(feature = "listen", feature = "group"))]
            addr_of_mut!((*at).epoch_us).write(due_epoch_us);
            #[cfg(any(feature = "listen", feature = "group"))]
            addr_of_mut!((*at).timers).write(direct::RowsTimers::new());
            #[cfg(any(feature = "listen", feature = "group"))]
            addr_of_mut!((*at).link_timers).write(direct::LinkTimers::new());
            #[cfg(wz_face_places)]
            addr_of_mut!((*at).put_takes).write(AtomicU64::new(0));
            #[cfg(wz_transmit_hold)]
            addr_of_mut!((*at).transmit_holder).write(core::sync::atomic::AtomicUsize::new(0));
            #[cfg(all(
                test,
                feature = "group",
                feature = "app-transport",
                feature = "threads"
            ))]
            addr_of_mut!((*at).groups_told).write(core::sync::atomic::AtomicUsize::new(0));
            #[cfg(feature = "group")]
            addr_of_mut!((*at).joins_groups).write(joins_groups);
            #[cfg(feature = "group")]
            addr_of_mut!((*at).groups_joined).write(AtomicBool::new(false));
            #[cfg(feature = "group")]
            addr_of_mut!((*at).groups_rest_owed).write(AtomicBool::new(false));
            addr_of_mut!((*at).batching).write(AtomicBool::new(false));
            addr_of_mut!((*at).rooms).write(rooms);
            addr_of_mut!((*at).wait_before_drop_us).write(wait_before_drop_us);
            addr_of_mut!((*at).held_drop).write(held_drop);
            #[cfg(feature = "local-subscriber")]
            addr_of_mut!((*at).local_subscribers).write(local_subscribers);
            #[cfg(feature = "local-queryable")]
            addr_of_mut!((*at).local_queryables).write(local_queryables);
            #[cfg(feature = "interest-answer")]
            addr_of_mut!((*at).answers_link_interests).write(answers_link_interests);
            #[cfg(feature = "interceptors")]
            addr_of_mut!((*at).ingress).write(ingress_rules);
            #[cfg(any(feature = "query", feature = "queryable"))]
            addr_of_mut!((*at).reply_keys).write(reply_keys);
            addr_of_mut!((*at).sending_on).write(AtomicU64::new(Holder::Step.mark()));
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            addr_of_mut!((*at).owed).write(AtomicBool::new(false));
            addr_of_mut!((*at).unlinked_writes).write(UnlinkedWrites::new());
            seat::ReaderSeat::init_at(NonNull::new_unchecked(addr_of_mut!((*at).seat)), reader_own);
            #[cfg(wz_plans)]
            plan::PlanRoom::init_at(
                NonNull::new_unchecked(addr_of_mut!((*at).plans)),
                plan_slots,
            );
            #[cfg(feature = "threads")]
            addr_of_mut!((*at).reader_wake).write(reader_wake);
            #[cfg(wz_leaders)]
            addr_of_mut!((*at).returned).write(leader_seat::ReturnedRows::new());
            #[cfg(all(wz_leaders, not(any(feature = "listen", feature = "group"))))]
            addr_of_mut!((*at).lead_clock).write(lead_clock);
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            addr_of_mut!((*at).handed_limits).write(handed_limits);
            #[cfg(feature = "transport-stats")]
            addr_of_mut!((*at).unsent_drops).write(AtomicU64::new(0));
            #[cfg(feature = "transport-stats")]
            addr_of_mut!((*at).reassembly_drops).write(AtomicU64::new(0));
            addr_of_mut!((*at).releases).write(RowReleases::new());
            #[cfg(feature = "queryable")]
            addr_of_mut!((*at).plane).write(plane);
            #[cfg(feature = "connectivity")]
            addr_of_mut!((*at).faces).write(faces);
            #[cfg(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            addr_of_mut!((*at).decl_watches).write(decl_watches);
            addr_of_mut!((*at).zid).write(wire);
            #[cfg(feature = "node-clock")]
            addr_of_mut!((*at).node_clock).write(node_clock);
            addr_of_mut!((*at).longest_key).write(longest_key);
            addr_of_mut!((*at).closed).write(AtomicBool::new(false));
            addr_of_mut!((*at).closing).write(AtomicBool::new(false));
            addr_of_mut!((*at).dial_opened).write(AtomicBool::new(false));
            #[cfg(feature = "ticker")]
            addr_of_mut!((*at).next_local).write(AtomicU64::new(1));
            #[cfg(feature = "threads")]
            os::mutex_in(
                NonNull::new_unchecked(addr_of_mut!((*at).reader)),
                |reader| reader.write(None),
            );
            #[cfg(feature = "threads")]
            addr_of_mut!((*at).reader_run).write(core::sync::atomic::AtomicUsize::new(0));
            #[cfg(feature = "threads")]
            os::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).reader_ended)));
            Deliveries::init_at(NonNull::new_unchecked(addr_of_mut!((*at).deliveries)));
            #[cfg(not(wz_on_use))]
            addr_of_mut!((*at).arena_bytes).write(arena_bytes);
            #[cfg(feature = "advanced")]
            wz_session_core::ext_listeners::ExtListenerRows::write_in(
                NonNull::new_unchecked(addr_of_mut!((*at).ext_listeners)),
                false,
                reentrant_listeners,
            );
            #[cfg(test)]
            addr_of_mut!((*at).takes).write(Takes::default());
            #[cfg(any(feature = "engine-rows", test))]
            addr_of_mut!((*at).reach).write(reach);
        }
        // Each field of the engine is written above, one statement each, and its state (`core`), the
        // handle's place, the ABI's value, the handed table and the caches' ring by the open
        // (`lend_session`): a field added to the engine and not in one of them fails this pattern.
        let _every_field_is_written = |engine: &Self| {
            let Self {
                #[cfg(feature = "router")]
                    router: _,
                direct: _,
                #[cfg(any(feature = "listen", feature = "group"))]
                    epoch_us: _,
                #[cfg(any(feature = "listen", feature = "group"))]
                    timers: _,
                #[cfg(any(feature = "listen", feature = "group"))]
                    link_timers: _,
                #[cfg(wz_face_places)]
                    put_takes: _,
                #[cfg(wz_transmit_hold)]
                    transmit_holder: _,
                #[cfg(all(
                    test,
                    feature = "group",
                    feature = "app-transport",
                    feature = "threads"
                ))]
                    groups_told: _,
                #[cfg(feature = "group")]
                    joins_groups: _,
                #[cfg(feature = "group")]
                    groups_joined: _,
                #[cfg(feature = "group")]
                    groups_rest_owed: _,
                batching: _,
                core: _,
                rooms: _,
                wait_before_drop_us: _,
                held_drop: _,
                #[cfg(feature = "local-subscriber")]
                    local_subscribers: _,
                #[cfg(feature = "local-queryable")]
                    local_queryables: _,
                #[cfg(feature = "interest-answer")]
                    answers_link_interests: _,
                #[cfg(feature = "interceptors")]
                    ingress: _,
                #[cfg(any(feature = "query", feature = "queryable"))]
                    reply_keys: _,
                sending_on: _,
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                    handed: _,
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                    owed: _,
                unlinked_writes: _,
                seat: _,
                #[cfg(wz_plans)]
                    plans: _,
                #[cfg(feature = "threads")]
                    reader_wake: _,
                #[cfg(wz_leaders)]
                    returned: _,
                #[cfg(all(wz_leaders, not(any(feature = "listen", feature = "group"))))]
                    lead_clock: _,
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                    handed_limits: _,
                #[cfg(feature = "transport-stats")]
                    unsent_drops: _,
                #[cfg(feature = "transport-stats")]
                    reassembly_drops: _,
                releases: _,
                #[cfg(feature = "queryable")]
                    plane: _,
                #[cfg(feature = "connectivity")]
                    faces: _,
                #[cfg(any(
                    feature = "remote-declaration-watch",
                    feature = "declarations-synced-event"
                ))]
                    decl_watches: _,
                zid: _,
                #[cfg(feature = "node-clock")]
                    node_clock: _,
                longest_key: _,
                closed: _,
                closing: _,
                dial_opened: _,
                #[cfg(feature = "ticker")]
                    next_local: _,
                #[cfg(feature = "threads")]
                    reader: _,
                #[cfg(feature = "threads")]
                    reader_run: _,
                #[cfg(feature = "threads")]
                    reader_ended: _,
                deliveries: _,
                #[cfg(not(wz_on_use))]
                    arena_bytes: _,
                handle_place: _,
                abi_value: _,
                #[cfg(feature = "advanced-cache")]
                    cache: _,
                #[cfg(feature = "advanced")]
                    ext_listeners: _,
                #[cfg(test)]
                    takes: _,
                #[cfg(any(feature = "engine-rows", test))]
                    reach: _,
            } = engine;
        };
        // SAFETY: every field of the engine is written: its state by the open, the rest above.
        let engine = unsafe { claim.written() };
        EngineHold::of(engine)
    }

    /// How many places of the faces' rooms are made, and how many rows their table counts
    /// ([`LinkRooms::places_made`]).
    #[cfg(all(test, feature = "std", wz_on_use))]
    pub(crate) fn room_places_made(&self) -> (usize, usize) {
        self.rooms.places_made()
    }

    /// Whether `at` is a byte of the session's arena, where the open reserves one.
    #[cfg(all(test, feature = "std", not(wz_on_use)))]
    pub(crate) fn arena_holds(&self, at: *const u8) -> bool {
        self.core.lock().0.arena.holds(at)
    }

    /// Whether `at` is a byte of the session's image (`crate::image`).
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn image_holds(&self, at: *const u8) -> bool {
        self.core.lock().0._state.image_holds::<Self>(at)
    }

    /// Whether `at` is a byte of the state the places of the session's own values lie in: the
    /// region the build fixes the session's shape in, the head of the block its arena is the tail
    /// of, or the session's own state where its tables take their memory on use.
    #[cfg(all(test, feature = "std", wz_state_planes))]
    pub(crate) fn state_holds(&self, at: *const u8) -> bool {
        let start = self.state_at() as usize;
        (start..start + core::mem::size_of::<StateLayout<FaceRec<C, L, Abi>, Abi>>())
            .contains(&(at as usize))
    }

    /// Where the session's state starts, in its image.
    #[cfg(all(test, feature = "std", wz_state_planes))]
    pub(crate) fn state_at(&self) -> *const u8 {
        self.core
            .lock()
            .0
            ._state
            .as_ptr()
            .as_ptr()
            .cast_const()
            .cast()
    }

    /// Where the planes the session's state owns lie, each where its feature is.
    #[cfg(all(test, feature = "std", wz_state_planes))]
    pub(crate) fn plane_places(&self) -> alloc::vec::Vec<*const u8> {
        [
            #[cfg(feature = "queryable")]
            core::ptr::from_ref::<QueryPlane<Abi>>(&self.plane).cast::<u8>(),
            #[cfg(feature = "connectivity")]
            core::ptr::from_ref::<FacePlane>(&self.faces).cast::<u8>(),
            #[cfg(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            core::ptr::from_ref::<DeclWatches<Abi::DeclWatch>>(&self.decl_watches).cast::<u8>(),
        ]
        .to_vec()
    }

    /// The plane the session's faces are told through, for a test that tells it rows itself.
    #[cfg(all(test, feature = "std", feature = "connectivity"))]
    pub(crate) fn face_plane(&self) -> &FacePlane {
        &self.faces
    }

    /// The session's say on a second link to a node, the one its links' handshakes ask, for a
    /// test that asks it as they do.
    #[cfg(all(test, feature = "std", feature = "link-admission"))]
    pub(crate) fn link_admission(&self) -> PlacedRef<dyn LinkAdmission> {
        self.core.lock().0.engine.transport.admission
    }

    /// How many places of `kind` the ABI holds now, and how many the session's arena lends at
    /// most.
    #[cfg(all(test, feature = "std", feature = "query"))]
    pub(crate) fn place_counts(&self, kind: EntityKind) -> (usize, usize) {
        self.core.lock().0.engine.places.counts(kind)
    }

    /// Run `f` while this thread holds the session's lock, as a drop made under it would.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn under_the_lock<R>(&self, f: impl FnOnce() -> R) -> R {
        let _held = self.core.lock();
        f()
    }

    /// The bytes the session's open reserved for its arena: the sum of its plan's spans
    /// ([`ArenaPlan::reserved_bytes`]); none where the tables take their memory on use, whose
    /// open reserves no arena.
    pub fn arena_bytes(&self) -> usize {
        #[cfg(not(wz_on_use))]
        {
            self.arena_bytes
        }
        #[cfg(wz_on_use)]
        {
            0
        }
    }

    /// The session's node clock (`CoopConfig::node_clock`), borrowed for as long as the engine is:
    /// a holder of the engine reaches it through its hold for the length of one use.
    #[cfg(feature = "node-clock")]
    pub fn node_clock(&self) -> &wz_node_time::node_clock::PlacedNodeHlc {
        &self.node_clock
    }

    /// How many declarations the replay of each face a change is walked to counts in its sequence,
    /// and how many the session holds: equal while every row's coming and going moved each replay.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn replay_totals(&self) -> (std::vec::Vec<usize>, usize) {
        self.core.lock().0.replay_totals()
    }

    /// How many faces left the view for a refusal and hold their links still. Its one reader is
    /// the refusal test, which needs a queryable (`feature = "query"`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "declaration-refusal-excludes",
        feature = "query"
    ))]
    pub(crate) fn excluded_faces(&self) -> usize {
        self.core.lock().0.excluded_faces()
    }

    /// What the session's key arena holds now, closed or not.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn key_counts(&self) -> wz_session_core::key_arena::KeyCounts {
        self.core.lock().0.session.keys.counts()
    }

    /// What the in-place receive cost the peers of the faces the session holds now
    /// ([`InPlaceFallbacks`](wz_session_core::pubsub::InPlaceFallbacks)): a message whose key,
    /// composed from the peer's declaration and the message's suffix, is past the row a face
    /// composes keys in is refused where it lies and counted there. A face's counts leave with it;
    /// a closed session reports none.
    pub fn in_place_fallbacks(&self) -> wz_session_core::pubsub::InPlaceFallbacks {
        self.live().map_or_else(Default::default, |core| {
            registry::in_place_fallbacks(&core.0.session.faces)
        })
    }

    /// The waits for room a publish that finds the session held asks. Compiled where its
    /// readers are: the tests of a full group's stage over the program's transport, in both forms
    /// of the engine's calls, where a held session waits for room on a group whose driver holds
    /// the frame its socket refused (`tests::group_congested`, under `tx-held-wait` and
    /// `multicast-send-hold`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "tx-held-wait",
        feature = "multicast-send-hold"
    ))]
    pub(crate) fn rooms(&self) -> &LinkRooms<L::Waits> {
        &self.rooms
    }

    /// How many messages of `priority` the session put on its groups were dropped for want of
    /// room on the group's stage. Compiled where its readers are, as [`Self::rooms`] is.
    #[cfg(all(test, feature = "std", feature = "group", feature = "app-transport"))]
    pub(crate) fn group_congestion_drops(&self, priority: wz_session_core::qos::Priority) -> u32 {
        self.live().map_or(0, |core| {
            core.0
                .engine
                .groups
                .joins()
                .map(|group| group.congestion_drops(priority))
                .sum()
        })
    }

    /// Each place of the session's face table whose kind is a group's, with the group its place
    /// names: its place, the place its group's tables name, and whether the place holds no face
    /// record with its row's life `Idle`. Compiled where its readers are, the tests of members
    /// stepped by their read tasks (`tests::group`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(crate) fn group_face_rows(&self) -> Vec<(usize, usize, bool)> {
        self.live().map_or_else(Vec::new, |core| {
            let faces = &core.0.session.faces;
            (0..faces.places())
                .filter(|at| faces.kind(*at) == Some(FaceKind::Group))
                .filter_map(|at| {
                    let group = group_at(faces, &core.0.engine.groups, at)?;
                    let idle = faces.get(at)?.row.life.phase()
                        == wz_session_core::link_life::LinkPhase::Idle;
                    let rests = faces.face(at).is_none() && idle;
                    Some((at, group.at(), rests))
                })
                .collect()
        })
    }

    /// Whether every group the session joined waits with the session's one pace, which the open
    /// made, and none with one its join made. Compiled where its readers are, as
    /// [`Self::group_face_rows`] is.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(crate) fn groups_wait_with_the_sessions_pace(&self) -> bool {
        self.live().is_some_and(|core| {
            core.0.engine.groups.joins().next().is_some()
                && core
                    .0
                    .engine
                    .groups
                    .joins()
                    .all(|group| group.waits_with(&core.0.engine.group_pace))
        })
    }

    /// Stage `count` replies that `reply` makes on each group the session joined, as a group's
    /// dispatch stages what a member asked for, with no step of the session between them. Compiled
    /// where its readers are: the tests of a full group's drops, in both forms of the engine's calls
    /// (`tests::group_congested`, `transport-stats`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "transport-stats"
    ))]
    pub(crate) fn stage_group_replies(
        &self,
        count: usize,
        reply: impl Fn() -> wz_session_core::owned_send::OwnedSend,
    ) {
        use wz_session_core::multicast_reply_sink::MulticastReplyEnqueue;
        if let Some(core) = self.live() {
            for group in core.0.engine.groups.joins() {
                for _ in 0..count {
                    group.reply_stage().enqueue(reply());
                }
            }
        }
    }

    /// The endpoints the session listens on, as bound: a port the config named as 0 is the one
    /// the stack chose. Empty once the session is closed (`listen`).
    #[cfg(feature = "listen")]
    pub fn listening(&self) -> Vec<String> {
        self.live().map_or_else(Vec::new, |core| {
            core.0
                .engine
                .transport
                .links
                .listening()
                .map(|at| at.to_string())
                .collect()
        })
    }

    /// The entities the session's admin space lists, each with the nodes it is sourced from, this
    /// node named `own_zid_hex`: none once the session is closed.
    #[cfg(feature = "admin-space")]
    pub(crate) fn admin_declarations(
        &self,
        own_zid_hex: &str,
    ) -> Vec<wz_admin::adminspace::AdminDeclaration> {
        self.live()
            .map_or_else(Vec::new, |core| core.0.admin_declarations(own_zid_hex))
    }

    /// The faces the session stands on (`wz_capi_port::SessionApi::face_snapshots`), each face of
    /// a link beside the region this node places its peer in, as upstream's admin space reports
    /// it (`wz_session_core::extbound::admin_region`): read off this node's role, the peer's and
    /// the bound the peer announced as its link came up. A member of a group is beside `None`.
    #[cfg(feature = "admin-space")]
    pub(crate) fn admin_faces(&self) -> Vec<(FaceSnapshot, Option<String>)> {
        self.live().map_or_else(Vec::new, |core| {
            let mode = core.0.engine.config.whatami;
            core.0
                .standing_faces_with(&self.direct, move |facts| {
                    wz_session_core::extbound::admin_region(
                        mode,
                        facts.whatami.and_then(wz_session_core::WhatAmI::from_wire),
                        facts.remote_bound,
                    )
                })
                .collect()
        })
    }

    /// Whether a write (a put, a delete, a get) made now is refused because the session holds no
    /// transport, in a session opened with [`OpenUntil::DialBegun`]: such a write is counted
    /// ([`Self::take_writes_not_sent`]) and the caller answers it as zenoh-pico answers a write
    /// with no transport. A transport is what the batch doors ask of the session too
    /// (`wz_capi_port::SessionApi::has_transport`): a link up, a port that listens or a group joined, so a
    /// session that only joins a group takes a write once the group is joined. A declaration is
    /// not a write: the session's tables keep it, and the link that comes up is told it as a link
    /// that comes up again is. `false` in any other session.
    pub fn write_unlinked(&self) -> bool {
        if !self.unlinked_writes.refused.load(Ordering::Relaxed) || self.has_transport() {
            return false;
        }
        self.unlinked_writes
            .not_sent
            .fetch_add(1, Ordering::Relaxed);
        true
    }

    /// How many writes [`Self::write_unlinked`] refused since the last take, counted anew from
    /// here.
    pub fn take_writes_not_sent(&self) -> u32 {
        self.unlinked_writes.not_sent.swap(0, Ordering::Relaxed)
    }

    /// [`SessionDrive::step_once`], answered with what the step left: when the session is next
    /// due, read as the next step's own wait would read it with no bound of the program's, how
    /// many links are up, and the writes refused since the last report. The due is the one the
    /// read task's wait is bounded by, so a program that sleeps for it and steps again serves each
    /// keep-alive, lease and dial again when the task would.
    pub fn step_reported(&self, most_ms: u32) -> Result<StepReport, StepRefused> {
        CoopEngine::step_once(self, most_ms)?;
        Ok(StepReport {
            next_due_ms: self.next_due_ms(),
            faces_up: self.links_up(),
            writes_not_sent: self.take_writes_not_sent(),
        })
    }

    /// Whether the program's close has begun ([`SessionDrive::close`]): what it refuses from
    /// then on is refused as on a closed session.
    pub(crate) fn is_closing(&self) -> bool {
        self.closing.load(Ordering::Acquire)
    }

    /// End the session where a move of its links ended it: a handle reads it closed from its row
    /// from here on, as after a close. The dial role's walk, and a port the session required that
    /// never listened, end it so.
    fn end_with_links(&self) {
        #[cfg(any(feature = "engine-rows", test))]
        self.reach.end();
        self.closed.store(true, Ordering::Release);
    }

    /// How many faces have a link that is up, whose handshake has completed.
    pub fn faces_up(&self) -> usize {
        self.live()
            .map_or(0, |core| Self::faces_up_in(&core.0.session.faces))
    }

    /// What the tables of each face whose link is up read of the shared memory its peer names, in
    /// the order of the faces' places: whether it was negotiated, and whether a handoff to
    /// acknowledge the peer's slices through is held (`registry::ShmStamp`).
    #[cfg(all(
        test,
        feature = "transport-shm",
        feature = "listen",
        feature = "connectivity"
    ))]
    pub(crate) fn faces_read_shm(&self) -> Vec<(bool, bool)> {
        self.live().map_or_else(Vec::new, |core| {
            core.0
                .session
                .faces
                .placed()
                .filter(|(_, place)| place.face.facts(place.row).is_some())
                .map(|(_, place)| {
                    let subscribers = place.row.peer.subscribers();
                    (subscribers.shm_negotiated(), subscribers.has_shm_handoff())
                })
                .collect()
        })
    }

    /// How many faces of `faces` have a link that is up, whose handshake has completed.
    fn faces_up_in(faces: &FaceTable<FaceRec<C, L, Abi>>) -> usize {
        faces
            .placed()
            .filter(|(_, place)| place.face.facts(place.row).is_some())
            .count()
    }

    /// How many links carry the session: each face whose link is up ([`Self::faces_up`]) and
    /// each group it joined, which is a transport of the session as a face's link is
    /// (`TransportState::holds_transport`). What a step's report counts as its links up.
    pub fn links_up(&self) -> usize {
        self.live().map_or(0, |core| {
            let faces = Self::faces_up_in(&core.0.session.faces);
            #[cfg(feature = "group")]
            let groups = core
                .0
                .engine
                .groups
                .joins()
                .filter(|group| group.joined())
                .count();
            #[cfg(not(feature = "group"))]
            let groups = 0;
            faces.saturating_add(groups)
        })
    }

    /// How many of the session's links owe their stack the rest of a frame it took only in part,
    /// each holding an outbound slot for it. Compiled where its readers are (`tests::tx_pool`).
    #[cfg(all(test, feature = "std", feature = "listen"))]
    pub(crate) fn links_owing(&self) -> usize {
        self.live().map_or(0, |core| {
            core.0
                .session
                .faces
                .placed()
                .filter(|(_, place)| {
                    place
                        .face
                        .link()
                        .wire()
                        .is_some_and(|wire| wire.owes_write())
                })
                .count()
        })
    }

    /// Where the frames of the session's first link that is up were written, the batch frames and
    /// the frames sent whole: in a slot its link lent, or on the heap. Compiled where its readers
    /// are (`tests::arena_links`).
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn lend_counts(
        &self,
    ) -> Option<(
        wz_session_core::transport_tx::BatchLendCounts,
        wz_session_core::transport_tx::FrameLendCounts,
    )> {
        self.live().and_then(|core| {
            let (_, wire) = core.0.up_wires_at().next()?;
            lend_actions(&wire, |actions: &LinkActions<C, SinkOf<L>>| {
                (actions.batch_lend_counts(), actions.frame_lend_counts())
            })
        })
    }

    /// State how the declarations of a link go out, for a caller that wants a pace regardless of
    /// the session's policies (a test, or a program whose image is built for another policy); the
    /// snapshots the session opened under state it otherwise (`ReplayPacing::of_snapshot`). `Some`
    /// sends a burst of declarations a step and waits at least the interval before the next burst;
    /// `None` sends them all in one. A pace is refused, and the session keeps what it had, in a
    /// build whose domain of `declaration-sync-pacing` leaves `on` out
    /// (`ReplayPacing::REACHABLE`): that build holds no code of the turns, so it answers as a
    /// snapshot that selects the policy's `on` is answered there.
    pub fn set_replay_pacing(
        &self,
        pacing: Option<ReplayPacing>,
    ) -> Result<(), OutsideDomain<DeclarationSyncPacing>> {
        if pacing.is_some() && !ReplayPacing::REACHABLE {
            return Err(OutsideDomain {
                value: DeclarationSyncPacing::On,
            });
        }
        if let Some(mut core) = self.live() {
            core.0.session.replay_pacing = pacing;
        }
        Ok(())
    }

    /// How the dial role's face replays its declarations now, and the snapshot the session opened
    /// under: what a test reads to tell the session's policies from the build's. Compiled where
    /// its readers are: the tests module is a host's (`all(test, feature = "std")`).
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn policy_in_force(&self) -> Option<(Option<ReplayPacing>, SessionPolicy)> {
        self.live()
            .map(|core| (core.0.session.replay_pacing, core.0.engine.policy))
    }

    /// How often the session's read path read its clock since the open ([`Core::now_us`]): what a
    /// test of the cost of one read step counts. Read under the lock, uncounted as a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn clock_reads(&self) -> usize {
        self.core.lock().0.engine.clock_reads.get()
    }

    /// How often a put looked its write filter's row up since the open (`Self::filter_row`):
    /// what a test of the cost of a put through a filter counts. Read under the lock, uncounted as
    /// a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn filter_rows(&self) -> usize {
        self.core.lock().0.engine.filter_rows.get()
    }

    /// How often the session's send epoch was read since the open (`Core::send_epoch`): what a
    /// test of the cost of a put through a filter's plan counts. Read under the lock, uncounted as
    /// a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn epoch_reads(&self) -> usize {
        self.core.lock().0.engine.epoch_reads.get()
    }

    /// The session's own tokens its tables still hold, read whether or not the session closed: what
    /// a test of the close reads it left. Under the lock, uncounted as a take.
    #[cfg(all(test, feature = "std", feature = "liveliness"))]
    pub(crate) fn tokens_left(&self) -> usize {
        let core = self.core.lock();
        tables(&core.0.session.app).tokens().iter().count()
    }

    /// The three counts the session's send epoch adds up (`Core::send_epoch`): the links' changes,
    /// the writes of what the peers declared and the session's subscribers' epoch, apart, for a
    /// test that tells which one moved. Read under the lock, uncounted as a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn epoch_parts(&self) -> (u64, u64, u64) {
        let core = self.core.lock();
        (
            core.0.engine.transport.links.generation(),
            core.0.session.matching.written(),
            wz_session_core::pubsub::LocalSubscribers::epoch(tables(&core.0.session.app)),
        )
    }

    /// What the row of write filter `filter` holds of its plain way: whether it keeps a head, and
    /// whether a plan stands at the session's send epoch now, for a test that tells which is
    /// missing. Read under the lock, uncounted as a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn plan_state(&self, filter: FilterId) -> (bool, bool, Option<bool>) {
        let core = self.core.lock();
        let Some(row) =
            row_of(filter).and_then(|handle| tables(&core.0.session.app).write_filter(handle))
        else {
            return (false, false, None);
        };
        let head = row.plain().and_then(|way| way.head);
        let epoch = core.0.send_epoch();
        // SAFETY: the row stands under the lock held here.
        let key = unsafe { Self::row_key(&core.0, row) };
        let names = tables(&core.0.session.app)
            .named_at(key.keyexpr, key.wire.get().declared())
            .zip(head)
            .map(|(named, head)| head.names(named.wire()));
        (
            head.is_some(),
            row.planned_put(epoch, row.key()).is_some(),
            names,
        )
    }

    /// How many links a put's plan asked how they name its key since the open
    /// (`Self::keep_plan`): what a test of the cost of a plan counts. Read under the lock,
    /// uncounted as a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn plan_links(&self) -> usize {
        self.core.lock().0.engine.plan_links.get()
    }

    /// How often the session moved its links on since the open (`Core::link_polls`): what a
    /// test of the cost of a batch counts. Read under the lock, uncounted as a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn link_polls(&self) -> usize {
        self.core.lock().0.engine.link_polls.get()
    }

    /// How often the faces' tables were handed out to a write since the open
    /// (`MatchingRead::written`): what a test of the bookkeeping a received sample owes counts.
    /// Read under the lock, uncounted as a take.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(crate) fn faces_written(&self) -> u64 {
        self.core.lock().0.session.matching.written()
    }

    /// How often the session's own due was read since the open (`Core::quiet_due_ms`): what a test
    /// of the cost of a hold counts. Read under the lock, whose drop reads nothing it changed.
    // Read only by the face-locks form's cost of a round trip (`tests::listen_host`, `std`), so
    // compiled where it is.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        not(wz_one_lock)
    ))]
    pub(crate) fn due_readings(&self) -> usize {
        self.core.lock().0.engine.due_readings.get()
    }

    /// Run `with` while the caller's thread holds the session's lock: what a test of the one-lock
    /// form holds the session with, to see the read task's step wait for it.
    #[cfg(all(test, wz_one_lock))]
    pub(crate) fn with_session_held<R>(&self, with: impl FnOnce() -> R) -> R {
        let _held = self.core.lock();
        with()
    }

    /// How often the step's bookkeeping ran since the open (`Self::service`): what a test of the
    /// cost of a stream of input counts. Read under the lock.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn services(&self) -> usize {
        self.core.lock().0.engine.services.get()
    }

    /// One hold of the session's lock (`CoreLock::lock_called`): the count of services read,
    /// `during` run with the hold kept, the count read again and written one past it, and both
    /// readings handed back. What a test of the lock handing the state from one thread to the next
    /// reads (`tests::arena`): the two readings are equal wherever no other hold reaches the state
    /// while this one is kept.
    #[cfg(all(test, feature = "std", feature = "threads"))]
    pub(crate) fn count_a_hold(&self, during: impl FnOnce()) -> (usize, usize) {
        let core = self.core.lock_called();
        let before = core.0.engine.services.get();
        during();
        let after = core.0.engine.services.get();
        core.0.engine.services.set(after + 1);
        (before, after)
    }

    /// How long from now the session can go unstepped before something other than input is due,
    /// its faces' own dues left out (`Core::left_ms`): what a test of the session's dues reads.
    /// Under the lock.
    #[cfg(all(test, feature = "std", feature = "ticker"))]
    pub(crate) fn dues_left_ms(&self) -> u32 {
        self.core.lock().0.left_ms(u64::MAX)
    }

    /// The most a read waits now for the earliest deadline of the session's gets, in whole
    /// milliseconds, as the index of their deadlines answers the read ([`Core::idle_wait`]); `None`
    /// when no get is due by time. Under the lock, uncounted as a reading of the session's clock.
    #[cfg(all(test, feature = "std", feature = "query"))]
    pub(crate) fn get_wait_ms(&self) -> Option<u32> {
        let mut held = self.core.lock();
        let core = &mut held.0;
        core.session.next_get_deadline_ms().map(|due_ms| {
            Core::<L, C, Abi>::wait_until(u32::MAX, due_ms, core.engine.clock.now_us())
        })
    }

    /// Where the dial role's link stands, as the life of its face's record says: what a test of
    /// the redials reads. Read under the lock, uncounted as a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn dial_phase(&self) -> Option<wz_session_core::link_life::LinkPhase> {
        self.core
            .lock()
            .0
            .session
            .faces
            .get(0)
            .map(|place| place.row.life.phase())
    }

    /// Where the link of the face at row `at` stands, as the life of its record says: what a test
    /// of a face beside the dial role's reads. `None` for a row no face holds. Read under the
    /// lock, uncounted as a take.
    #[cfg(all(test, feature = "std", feature = "listen"))]
    pub(crate) fn face_phase(&self, at: usize) -> Option<wz_session_core::link_life::LinkPhase> {
        self.core
            .lock()
            .0
            .session
            .faces
            .get(at)
            .map(|place| place.row.life.phase())
    }

    /// How many subscribers the session core's table holds, each one row: what a test of a
    /// subscriber's ends reads. Read under the lock, uncounted as a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn subscriber_rows(&self) -> usize {
        tables(&self.core.lock().0.session.app).subscribers().len()
    }

    /// `read` of the session's tables as they stand, whether or not the session is closed: what a
    /// test of what a session a step ended still holds reads. Read under the lock, uncounted as a
    /// take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn read_tables<U>(&self, read: impl FnOnce(&CoopTables<Abi>) -> U) -> U {
        read(tables(&self.core.lock().0.session.app))
    }

    /// Whether the program keeps the query `held` names, and how many queries hold a row of the
    /// Finals: read under their lock, which a test may take.
    #[cfg(all(test, feature = "std", feature = "queryable"))]
    pub(crate) fn held_query(&self, held: wz_capi_port::QueryRow) -> (bool, usize) {
        self.plane.with_holds(|holds| {
            (
                holds.kept_answer(held.generation, held.rid).is_some(),
                holds.len(),
            )
        })
    }

    /// The key expression declarations the session holds, `(id, keyexpr)` in declaration order:
    /// what a test reads of the session's tables.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn keyexpr_declarations(&self) -> Vec<(ExprId, String)> {
        self.live()
            .map(|core| {
                tables(&core.0.session.app)
                    .keyexprs()
                    .iter()
                    .map(|(_, row)| (row.id(), String::from(row.key())))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether the session's state could be taken now: what a callback of a test asks to tell
    /// that its read handed it out with the session free.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn session_is_free(&self) -> bool {
        self.core.try_lock().is_some()
    }

    /// How often the session's links were let go of since the open ([`Core::end_links`]).
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn links_let_go(&self) -> usize {
        self.core.lock().0.engine.links_let_go.get()
    }

    /// How many places for a group's session the session made since the open, its first join
    /// of each group and each join again (`CoopEngine::group_look`). Compiled where its reader
    /// is: the groups of one thread over the program's transport (`tests::one_thread::group`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        not(feature = "threads")
    ))]
    pub(crate) fn group_places_made(&self) -> usize {
        self.core.lock().0.engine.group_places_made
    }

    /// The text of the endpoint of each group the config lists, as the session's config holds it
    /// and as the plan in the group's row holds it: what a test of where the session keeps a
    /// group's one copy of its text reads.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(crate) fn group_endpoint_copies(&self) -> (Vec<String>, Vec<String>) {
        let core = self.core.lock();
        let engine = &core.0.engine;
        let config = engine
            .config
            .groups
            .iter()
            .map(|group| group.endpoint.clone())
            .collect();
        let plans = (0..engine.config.groups.len())
            .map(|row| {
                String::from(
                    engine
                        .groups
                        .plan(row)
                        .map_or("", |plan| plan.locator().endpoint()),
                )
            })
            .collect();
        (config, plans)
    }

    /// How many samples the session handed to its subscribers' callbacks since the open, each
    /// counted once however many callbacks it reached, whichever way it was delivered: what a
    /// test of the cost of one received sample counts.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn samples_handed(&self) -> usize {
        let pinned = self.takes.pinned_samples.load(Ordering::Relaxed);
        let round = 0;
        round + pinned
    }

    /// Of the samples [`Self::samples_handed`] counts, how many were handed where their datagram
    /// lies.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn samples_lent(&self) -> usize {
        let pinned = self.takes.pinned_lent.load(Ordering::Relaxed);
        let round = 0;
        round + pinned
    }

    /// How many peers' replies the read handed to the get each answers itself, with nothing of
    /// them held in the round (`replies`).
    #[cfg(all(test, feature = "std", feature = "query"))]
    pub(crate) fn replies_handed_by_the_read(&self) -> usize {
        self.takes.pinned_replies.load(Ordering::Relaxed)
    }

    /// How many calls of the session's queryables the read made itself for the peers' queries, one
    /// for each queryable a query reached, with nothing of them held in the round (`queries`).
    #[cfg(all(test, feature = "std", feature = "queryable"))]
    pub(crate) fn queries_handed_by_the_read(&self) -> usize {
        self.takes.pinned_queries.load(Ordering::Relaxed)
    }

    /// How many turns of an answer held their link's replies to leave with the Final in one send,
    /// each counted where it let them go ([`Self::answer`]). Compiled where its reader is: a build
    /// whose links a task or a listener reads (`tests::queryable`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "queryable",
        feature = "query-replies-with-final",
        any(feature = "threads", feature = "listen", feature = "group")
    ))]
    pub(crate) fn answers_held(&self) -> usize {
        self.takes.held_answers.load(Ordering::Relaxed)
    }

    /// How often the list of the threads delivering beside the first was taken since the open
    /// ([`Deliveries`]): what a test of the cost of one received sample counts.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn delivery_list_takes(&self) -> usize {
        self.deliveries.others_taken()
    }

    /// The lent Pushes the session's links handed to the subscribers' plane alone, the face
    /// lookups those dispatches made with the drains after them, and the lent Pushes the fan over
    /// every plane was handed (`Dispatch::dispatch_push`): what a test of the cost of one received
    /// sample counts.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn push_dispatches(&self) -> (usize, usize, usize) {
        self.core.lock().0.session.delivery.counts.push_dispatches()
    }

    /// The lent Responses and ResponseFinals the session's links handed to the pending gets alone
    /// (`Dispatch::dispatch_reply`).
    #[cfg(all(test, feature = "std", feature = "query"))]
    pub(crate) fn reply_dispatches(&self) -> usize {
        self.core
            .lock()
            .0
            .session
            .delivery
            .counts
            .reply_dispatches()
    }

    /// Whether the session's tables hold a get its answer or its deadline ended that no delivery
    /// has handed out yet (`SessionTables::owes_ended_get`).
    #[cfg(all(test, feature = "std", feature = "liveliness-get"))]
    pub(crate) fn owes_ended_get(&self) -> bool {
        tables(&self.core.lock().0.session.app).owes_ended_get()
    }

    /// How often the session's links ended a run of Pushes by a later record of its own frame:
    /// what tells a test that a Push and the record after it came in one frame.
    #[cfg(all(test, feature = "std", feature = "queryable"))]
    pub(crate) fn runs_ended_within_frames(&self) -> usize {
        self.core
            .lock()
            .0
            .session
            .delivery
            .counts
            .runs_ended_within_frames()
    }

    /// Whether the peer of every established link has been told every declaration the session
    /// holds. A session with no link established owes nothing yet, so it is synced, as the slot
    /// node's is before a client has come: synced is a statement about established sessions, not
    /// about whether a session exists.
    pub fn declarations_synced(&self) -> bool {
        self.live().is_none_or(|core| {
            core.0
                .session
                .faces
                .faces()
                .all(|face| face.up.replay.finished())
        })
    }

    /// Whether a link of the session answers its peer's Interest: in a build with this crate's
    /// `interest-answer`, as the session's policy of the same name says.
    #[inline]
    fn answers_link_interests(&self) -> bool {
        #[cfg(feature = "interest-answer")]
        {
            self.answers_link_interests
        }
        #[cfg(not(feature = "interest-answer"))]
        {
            false
        }
    }

    /// Whether the session's own put reaches its own subscribers: in a build carrying them, as the
    /// session's `local-subscriber` policy says.
    #[inline]
    fn delivers_to_own_subscribers(&self) -> bool {
        #[cfg(feature = "local-subscriber")]
        {
            self.local_subscribers
        }
        #[cfg(not(feature = "local-subscriber"))]
        {
            false
        }
    }

    /// Whether the session's own get asks its own queryables: in a build carrying them, as the
    /// session's `local-queryable` policy says.
    #[inline]
    fn asks_own_queryables(&self) -> bool {
        #[cfg(feature = "local-queryable")]
        {
            self.local_queryables
        }
        #[cfg(not(feature = "local-queryable"))]
        {
            false
        }
    }

    /// Whether an entity of `table` is one a matching listener may count as the session's own: a
    /// subscriber while the session delivers to its own ([`Self::delivers_to_own_subscribers`]),
    /// a queryable while its own get asks them ([`Self::asks_own_queryables`]). Its declaration
    /// and its undeclaration read the listeners again and deliver what they owe.
    fn counted_locally(&self, table: DeclaredTable) -> bool {
        (self.delivers_to_own_subscribers() && table == DeclaredTable::Subscribers)
            || (self.asks_own_queryables() && table == DeclaredTable::Queryables)
    }

    /// The session's state, for one operation. `None` once the session is closed.
    // Out of line: every entry point of the engine takes the session through it, each a copy
    // inlined.
    #[inline(never)]
    fn live(&self) -> Option<LiveCore<'_, L, C, Abi>> {
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        let guard = self.core.lock();
        #[cfg(test)]
        self.takes.core.fetch_add(1, Ordering::Relaxed);
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        Some(LiveCore {
            core: core::mem::ManuallyDrop::new(guard),
        })
    }

    /// The session's state for what a step that ended the session left to hand out, and for what
    /// the program lets go of there: reached past that end, which [`Self::live`] refuses, until
    /// the program's close lets go of what the session holds (`Core::released`). `None` once it
    /// has: the close ended every get and let go of every row and watch itself, and nothing of the
    /// session is handed out after it.
    ///
    /// What the program undeclares there leaves the tables under this hold, with nothing sent on
    /// the links, which are down, and the program's callback is let go of then, as zenoh-pico's
    /// undeclaration does past such an end: its session is closed by the program's close alone
    /// (`vendor/zenoh-pico/src/session/utils.c` @
    /// `_z_atomic_bool_store(&zn->_is_closed, true, _z_memory_order_release);`), a lease's end
    /// closing the transport (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
    /// `_z_unicast_transport_close(ztu, _Z_CLOSE_EXPIRED);`), so an undeclaration still reaches
    /// the session (`vendor/zenoh-pico/src/net/session.c` @
    /// `if (!_Z_RC_IS_NULL(&sess_rc) && _z_session_is_closed(_Z_RC_IN_VAL(&sess_rc))) {`).
    fn unreleased(&self) -> Option<CoreGuard<'_, L, C, Abi>> {
        let guard = self.core.lock();
        #[cfg(test)]
        self.takes.core.fetch_add(1, Ordering::Relaxed);
        (!guard.0.engine.released).then_some(guard)
    }

    /// `f` on the session's state under the hold [`Self::live`] takes, else, on a session a step
    /// ended, under the one [`Self::unreleased`] takes. `None` once the close let go of it.
    // One call of `f` whichever hold it runs under: a call in each arm would carry `f` inlined
    // twice.
    #[cfg(feature = "query")]
    fn live_or_unreleased<U>(&self, f: impl FnOnce(&mut Core<L, C, Abi>) -> U) -> Option<U> {
        let mut live = self.live();
        let mut ended = None;
        let core = match live.as_mut() {
            Some(live) => &mut live.0,
            None => &mut ended.insert(self.unreleased()?).0,
        };
        Some(f(core))
    }

    /// `decide` on the session's state, telling the faces through `legs`, where no plan is written
    /// (`wz_plans` off): each send made now, through the hold an operation takes
    /// (`Self::live_on_link`), as one thread, or the round under the session's lock, has nothing
    /// to keep waiting behind a face's write. `None` once the session is closed.
    #[cfg(not(wz_plans))]
    #[inline(always)]
    fn planned<U>(
        &self,
        decide: impl FnOnce(&mut Core<L, C, Abi>, &mut Legs<'_, C, L, Abi>) -> U,
    ) -> Option<U> {
        self.planned_with(None, decide)
    }

    /// [`Self::planned`] of an operation with a message of its own, `own`, which `decide` tells
    /// the faces it chooses (`Legs::own`).
    #[cfg(not(wz_plans))]
    #[inline(always)]
    fn planned_with<U>(
        &self,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
        decide: impl FnOnce(&mut Core<L, C, Abi>, &mut Legs<'_, C, L, Abi>) -> U,
    ) -> Option<U> {
        self.live_on_link(|core, tx| decide(core, &mut Legs::now(tx, own)))
    }

    /// [`Self::planned`] of an operation whose declaration fails whole where a link refuses it
    /// (`Core::announce_whole`), and whether a write after the lock refused it: never, where no
    /// plan is written, as each refusal is found under the hold as the face is sent to.
    #[cfg(not(wz_plans))]
    #[inline(always)]
    fn planned_whole<U>(
        &self,
        decide: impl FnOnce(&mut Core<L, C, Abi>, &mut Legs<'_, C, L, Abi>) -> U,
    ) -> Option<(U, bool)> {
        self.planned(decide).map(|decided| (decided, false))
    }
    /// The session's state for a publish's leg to its links. A publish that may not be dropped
    /// waits for it ([`Self::live`]). One that may is not held behind a send that holds the
    /// session while it waits for room on a link, up to `wait_before_close` for a blocking one:
    /// zenoh bounds a droppable message's wait by `wait_before_drop`
    /// (`commons/zenoh-config/src/defaults.rs` @ `wait_before_drop: 1000,`), where its own pipeline
    /// would queue it behind the blocking one on the stage that one holds
    /// (`io/zenoh-transport/src/common/pipeline.rs` @ `let mut queue = zlock!(self.stage_in[idx]);`).
    /// So it takes the session when it is free, and while it is held asks the faces that are up
    /// for room with nothing of the session held, or the one face whose send place the leg holds,
    /// at place `leg`, where each face's place is taken on its own. A face with no room within `wait_before_drop`
    /// is the congestion drop, which zenoh answers the put with success; room on every face means
    /// the holder is not waiting on one, and the session is tried again. A session whose faces
    /// give no wait to ask is waited for. Under the pico profile the publish is dropped at once on
    /// the face another publish is sending on, with nothing asked ([`LinkRooms::for_held`]), and
    /// the caller is told ([`FanoutError::HeldConduit`]), as pico's put fails when its held
    /// transmit lock drops it; behind a publish between its sends it tries the session again, and
    /// behind what is not a publish it waits for the session, blocked, since that holder holds no
    /// send and lets go once its step is done. Either drop is the faces' it names alone, as each
    /// of zenoh's transports drops on its own queue: the publish is still owed to the others
    /// ([`ToPublish::DroppedOn`], [`Self::hand_off`]).
    // Out of line: the loop that asks the faces for room is taken only when the session is held.
    #[inline(never)]
    fn live_to_publish(&self, droppable: bool, leg: Option<usize>) -> ToPublish<'_, L, C, Abi> {
        if !droppable {
            return self.live().map_or(ToPublish::Closed, ToPublish::Live);
        }
        loop {
            if self.closed.load(Ordering::Acquire) {
                return ToPublish::Closed;
            }
            if let Some(guard) = self.core.try_lock() {
                #[cfg(test)]
                self.takes.core.fetch_add(1, Ordering::Relaxed);
                // A close that took the session first is seen under it, as `live` sees it.
                if self.closed.load(Ordering::Acquire) {
                    return ToPublish::Closed;
                }
                return ToPublish::Live(LiveCore {
                    core: core::mem::ManuallyDrop::new(guard),
                });
            }
            let room =
                self.rooms
                    .for_held(self.held_drop, self.holder(), self.wait_before_drop_us, leg);
            let dropped = match room.behind() {
                Behind::TryAgain => {
                    #[cfg(test)]
                    self.takes.spins.fetch_add(1, Ordering::Relaxed);
                    core::hint::spin_loop();
                    continue;
                }
                Behind::WaitForSession => {
                    return self.live().map_or(ToPublish::Closed, ToPublish::Live);
                }
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                Behind::Dropped { on, told } => ToPublish::DroppedOn {
                    faces: match on {
                        DropSet::Faces(faces) => faces,
                        DropSet::Face(place) => self.rooms.dropped_on(place_of_mark(place)),
                    },
                    told,
                },
                // The dial face alone: the face congested, or held by another publish's send, is
                // that face, and there is no other to owe the publish to.
                #[cfg(not(all(wz_one_lock, any(feature = "listen", feature = "group"))))]
                Behind::Dropped { told, .. } => ToPublish::DroppedOn { told },
            };
            return dropped;
        }
    }

    /// Count a publish dropped before it reached a link (`transport-stats`): once, whatever the
    /// faces it was dropped on, and only once its write filter let it through
    /// (`Self::dropped_held_back`), as a put its filter holds back is dropped by nothing.
    #[inline(always)]
    fn count_unsent_drop(&self) {
        #[cfg(feature = "transport-stats")]
        self.unsent_drops.fetch_add(1, Ordering::Relaxed);
    }

    /// Whether the write filter of `put`, which found the session held and is dropped
    /// (`ToPublish::DroppedOn`), holds it back: read with nothing of the session taken, as the
    /// verdict the session's last hold published (`Core::publish_verdicts`), as zenoh-pico's put
    /// reads its filter before it tries its transmit lock
    /// (`vendor/zenoh-pico/src/api/api.c` @ `!_z_write_filter_active(&pub->_filter)`). A put held
    /// back is answered so, with nothing dropped: pico's put answers it `Z_OK` whether or not the
    /// lock was held. A put no filter names, or one of a filter with no verdict, is held back by
    /// nothing.
    fn dropped_held_back(&self, put: &PutOn<'_>) -> bool {
        put.filter()
            .and_then(row_of)
            .and_then(|filter| self.core.verdicts.holds_back(filter))
            .unwrap_or(false)
    }

    /// The plain way a dropped plain put is handed to the next holder by (`Self::hand_off`): the
    /// one its caller gave, or for a put that brings nothing of its own the one its write filter
    /// keeps, read with nothing of the session taken as the session's last hold wrote it
    /// (`Core::publish_verdicts`). `None` for a put by options, and for a filter that keeps no
    /// plain way, whose bare put is not plain here whether or not the session is held.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    fn dropped_way(&self, put: &PutOn<'_>) -> Option<PlainPutParams> {
        match put.by {
            PutBy::Options(_) => None,
            PutBy::Plain {
                given: Some(params),
                ..
            } => Some(params),
            PutBy::Plain { given: None, .. } => self.core.ways.plain_way(row_of(put.filter()?)?),
        }
    }

    /// Who holds the session now, as its holder marked itself ([`SendingOn`]).
    fn holder(&self) -> Holder {
        // Acquire, as the marks are released ([`SendingOn`] says why that is enough).
        Holder::of_mark(self.sending_on.load(Ordering::Acquire))
    }

    /// Run `held` while holding the session as a read step holds it: what a test of a publish that
    /// finds the session held by what is not a publish runs beside one.
    #[cfg(all(test, feature = "std", feature = "threads"))]
    pub(crate) fn holding_as_a_step(&self, held: impl FnOnce()) {
        let _core = self.live();
        held();
    }

    /// Run `held` while holding the session as a read working out its wait holds it.
    #[cfg(all(test, feature = "std", feature = "threads"))]
    pub(crate) fn holding_as_a_read_wait(&self, held: impl FnOnce()) {
        let _core = self.live();
        let _waiting = SendingOn::enter(&self.sending_on, Holder::Waiting);
        held();
    }

    /// Whether a publish dropped behind a send is kept for the session's other faces and not sent
    /// yet (`Self::hand_off`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        wz_one_lock
    ))]
    pub(crate) fn handed_owed(&self) -> bool {
        self.owed.load(Ordering::SeqCst)
    }

    /// Run `held` while holding the session as a publish's send on the face at place `at` holds
    /// it: what a test of a droppable publish that finds one face's send under way runs beside one.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        wz_one_lock
    ))]
    pub(crate) fn holding_as_a_send_on(&self, at: usize, held: impl FnOnce()) {
        let _core = self.live();
        let _sending = SendingOn::enter(&self.sending_on, Holder::Sending(mark_of_place(at)));
        held();
    }

    /// What the session's transports counted (`transport-stats`), in the report a tokio session
    /// gives (`OpenedSession::stats`): the counters of each link that is up and of each group
    /// joined, summed, and in
    /// `tx.n_dropped`, where a link's session charges the messages it dropped for congestion,
    /// the droppable publishes this engine dropped before they reached a link (one each,
    /// whatever the number of links), and in `rx.n_dropped` the messages dropped for want of a
    /// chain buffer in the session's pool, whichever face dropped them. A link's counters leave
    /// with it, as a tokio session's
    /// leave with that session; a closed session reports the engine's drops alone.
    #[cfg(feature = "transport-stats")]
    pub fn transport_stats(&self) -> wz_session_core::stats::TransportStatsReport {
        let mut report = wz_session_core::stats::TransportStatsReport::default();
        if let Some(core) = self.live() {
            for (_, wire) in core.0.up_wires_at() {
                lend_actions(&wire, |actions: &LinkActions<C, SinkOf<L>>| {
                    report.absorb(&actions.stats_report());
                });
            }
            // A group charges what its queue dropped, for want of room or past the reply limit,
            // where the tokio engine's group charges it, the transport's dropped messages; it
            // leaves with the group's join, as what the group received does.
            #[cfg(feature = "group")]
            for group in core.0.engine.groups.joins() {
                report.absorb(&group.stats_report());
                report.tx.n_dropped = report
                    .tx
                    .n_dropped
                    .saturating_add(usize::try_from(group.drops_total()).unwrap_or(usize::MAX));
            }
        }
        let unsent = self.unsent_drops.load(Ordering::Relaxed);
        report.tx.n_dropped = report
            .tx
            .n_dropped
            .saturating_add(usize::try_from(unsent).unwrap_or(usize::MAX));
        let rejoined = self.reassembly_drops.load(Ordering::Relaxed);
        report.rx.n_dropped = report
            .rx
            .n_dropped
            .saturating_add(usize::try_from(rejoined).unwrap_or(usize::MAX));
        report
    }

    /// What the receive paths of the session's links and groups counted (`resource-snapshot`),
    /// those up and those let go of (`LinkSupervisor::message_reading`,
    /// `EngineHalf::retired_groups`), as one reading that only grows. Read under the session's
    /// lock, the one a link or a join is let go of under, so one that goes meanwhile is counted
    /// once; a closed session reads what its links and groups had counted when they ended.
    #[cfg(feature = "resource-snapshot")]
    pub fn message_reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        let held = self.core.lock();
        #[cfg(feature = "group")]
        {
            let groups = held.0.engine.groups.joins();
            let mut total = held
                .0
                .engine
                .retired_groups
                .total(groups.map(|group| group.message_reading()));
            total.merge(
                &held
                    .0
                    .engine
                    .transport
                    .links
                    .message_reading(&held.0.session.faces),
            );
            total
        }
        #[cfg(not(feature = "group"))]
        {
            held.0
                .engine
                .transport
                .links
                .message_reading(&held.0.session.faces)
        }
    }

    /// Run the periodic jobs that are due, with no lock held: what a job does (a beacon is a
    /// publish) takes the session's lock itself. One is taken at a time, so a job that stops
    /// another finds it not yet started, and each is put back a period after its run ended. What
    /// is due is read against `started_ms`, the reading of the clock the read's step made, so a
    /// job that takes longer than its own period runs once per call and does not keep the caller
    /// here.
    ///
    /// A read calls this only when its step found a job due by that reading, so a read with
    /// nothing due takes the lock for its jobs not at all. The first due job is taken under one
    /// take, and a job that ran is put back and the next taken under one more.
    #[cfg(feature = "ticker")]
    fn run_due_tickers(&self, started_ms: u64) {
        let mut next = match self.live() {
            Some(mut core) => core.0.engine.tickers.take_next_due(started_ms),
            None => return,
        };
        while let Some((id, tick)) = next {
            // A delivery of the session: a stop made inside the run, of this job or another,
            // returns at once (`Self::join`), as the run it would wait for may be its own.
            let goes_on = self.deliveries.within(|_| tick.call());
            let (done, after) = match self.live() {
                Some(mut core) => {
                    let now_ms = core.0.engine.clock.now_us() / 1000;
                    let done = core.0.engine.tickers.rearm(id, tick, goes_on, now_ms);
                    (done, core.0.engine.tickers.take_next_due(started_ms))
                }
                // The session closed during the run: the job is its runner's to let go of.
                None => (Some(tick), None),
            };
            // Let go of with no lock held: what a job holds may take the session's lock as it goes.
            // Its row stands until then, which is what a stop made on another thread waits on.
            if let Some(done) = done {
                drop(done);
                // Whether or not the session closed meanwhile: a close leaves a running job's row
                // for its runner to free, so a stop waiting on it returns only now. The row's hold
                // of the column that owns the job goes after the lock.
                // Owed from before the row goes until its hold went, after the stop is told, so
                // the join of the let-goes after a stop (`Self::join_owed`) waits for the
                // column's let-go the hold may run.
                let _owed = self.deliveries.owe();
                let _hold = self.core.lock().0.engine.tickers.let_go(id);
                #[cfg(feature = "threads")]
                self.deliveries.tell_let_go();
            }
            next = after;
        }
    }

    /// A build without periodic jobs has none due ([`Core::jobs_due_at`]).
    #[cfg(not(feature = "ticker"))]
    fn run_due_tickers(&self, _started_ms: u64) {}

    /// Hand each declaration watch what a hold of this thread left it owed (the events a record's
    /// dispatch held, the catch-up of a watch just declared), a call at a time, once that hold let
    /// the session's lock go: the row pinned under the session's lock and its sink called with no
    /// lock held, so a sink may reach back into the session. One caller hands them out at a time
    /// (`DeclWatches::tell`), so no event is handed to a sink out for another call: a caller that
    /// finds the hand-out taken, on another thread or below on its own stack, leaves what is owed
    /// to it, and that caller looks again once it lets go.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    #[inline(never)]
    fn tell_decl_watches(&self) {
        let mut told = decl_watch::Told::default();
        while self.decl_watches.owes() {
            let Some(_telling) = self.decl_watches.tell() else {
                return;
            };
            let closed = self.deliveries.within(|_| loop {
                let call = match self.live() {
                    Some(core) => core.0.next_decl_watch_call(&mut told),
                    None => break true,
                };
                let Some(call) = call else {
                    break false;
                };
                let handed_back = call.hand(told.event());
                call.end();
                // The undeclare that waits for the call takes the sink back once told. With one
                // thread no undeclare waits on a call.
                #[cfg(feature = "threads")]
                if handed_back {
                    self.deliveries.tell_let_go();
                }
                #[cfg(not(feature = "threads"))]
                let _ = handed_back;
            });
            if closed {
                return;
            }
        }
    }

    /// See the build with declaration watches: one without holds none to tell.
    #[cfg(not(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )))]
    #[inline(always)]
    fn tell_decl_watches(&self) {}

    /// Hand out every get its answer or its deadline ended, one call at a time: under the
    /// session's lock the first such get is found (`SessionTables::next_ended_get`) and either a
    /// reply it held back is taken out of the tables with a call begun on its row, or, none left,
    /// a call begun for its timeout when its deadline ended it, the get retired, its legs' column
    /// with its row; the call is made and ended with no lock held, and the row let go of
    /// by the call that ended last, or here when none ran. What it held, then its timeout, as
    /// upstream's querier hands them. A step that ended the session (its link lost with nothing to
    /// dial) ended the gets asked over that link with it, and the delivery after the step hands
    /// them out as one of a session that goes on does, as it hands that loss's retractions: the
    /// session is reached past its end until the program's close ([`Self::unreleased`]). Whether
    /// any call was made.
    #[cfg(feature = "query")]
    fn hand_out_ended_gets(&self) -> bool {
        let mut handed = false;
        // One walk of the ended gets, carried across the holds of the session: each is read once,
        // whatever its retirement answers, so the walk ends. A get ended behind the cursor meanwhile
        // is handed out by the hold that ended it (`Self::end_gets`), or, where the round is kept,
        // marks the engine again for the next delivery.
        let mut cursor = 0;
        let mut current = None;
        // The room each reply a get held back is copied into, its parts and not its row's room, to
        // be handed with no lock held: one for the walk, its row freed in the tables.
        let mut room = wz_session_core::reply_hold::HeldReply::room();
        loop {
            let Some(mut core) = self.unreleased() else {
                break;
            };
            let tables = tables_mut(&mut core.0.session.app);
            let found = current.or_else(|| tables.next_ended_get(&mut cursor));
            let Some((handle, end)) = found else {
                break;
            };
            current = found;
            if tables.take_held_into(handle, &mut room) {
                // Owed from its begin to its end: a canceller that finds the get retired after
                // waits for the call (`Self::join_owed`).
                let call = tables
                    .begin_reply(handle)
                    .map(|call| (GetCall::new(call), self.deliveries.owe()));
                drop(core);
                if let Some((call, _owed)) = call {
                    self.make_get_call(call, &room.record());
                    handed = true;
                }
                continue;
            }
            // How the get's caller is told of its deadline is the get's own, kept in its row: a
            // get told silently ends with the drop of its callback alone. A call is begun only for
            // a reply it will hand: a begun call holds the row until it is ended, so one begun and
            // never made would keep the retired row, and with it the callback, for good.
            let timeout = match end {
                GetEnd::TimedOut => tables.timeout_reply_of(handle).and_then(|reply| {
                    tables
                        .begin_reply(handle)
                        .map(|call| (reply, GetCall::new(call)))
                }),
                GetEnd::Answered | GetEnd::Standing => None,
            };
            // The row's key is the key arena's, let go of under the session's lock: only its
            // callback leaves it.
            let outcome = match end {
                GetEnd::TimedOut => wz_capi_port::GetOutcome::TimedOut,
                GetEnd::Answered | GetEnd::Standing => wz_capi_port::GetOutcome::Answered,
            };
            let retired = tables
                .cancel_get(handle, |row: &ReplyRow<Abi>| row.end_as(outcome))
                .map(|removal| removal.map(CoopGet::<Abi>::into_callback));
            // The get left the tables, its timeout's call and its drop still to come with no lock
            // held: owed until both are over, so a cancellation of its owner's gets, or the close,
            // that finds it gone waits for them.
            let _owed = (timeout.is_some() || retired.is_some()).then(|| self.deliveries.owe());
            drop(core);
            current = None;
            if let Some((reply, call)) = timeout {
                self.make_get_call(call, &reply);
                handed = true;
            }
            // The callback of a row no call held is handed back here and dropped with no lock
            // held; a row a call still holds is let go of by the call that ends last.
            drop(retired);
        }
        handed
    }

    /// Whether a get its answer or its deadline ended is still to be handed out, read off
    /// `session`'s tables under the session's lock by a hold that may have ended one: after a
    /// step, and after each hold that ends a leg of a get. The hold's caller carries it past the
    /// lock and hands the ends out itself (`Self::end_gets`); in the form that keeps the round,
    /// the round's delivery hands them out, told by the engine's word.
    #[cfg(feature = "query")]
    fn ended_gets(&self, session: &SessionState<FaceRec<C, L, Abi>, Abi>) -> bool {
        let ended = tables(&session.app).owes_ended_get();
        ended
    }

    /// [`Self::ended_gets`] kept in `ended`, the mark an operation of several holds carries to
    /// the end of its last, where it hands the ends out (`Self::end_gets`).
    #[cfg(feature = "query")]
    fn note_ended_gets(
        &self,
        session: &SessionState<FaceRec<C, L, Abi>, Abi>,
        ended: &core::cell::Cell<bool>,
    ) {
        if self.ended_gets(session) {
            ended.set(true);
        }
    }

    /// See the build with gets: one without ends none.
    #[cfg(not(feature = "query"))]
    #[inline(always)]
    fn ended_gets(&self, _session: &SessionState<FaceRec<C, L, Abi>, Abi>) -> bool {
        false
    }

    /// Hand out the gets a hold of this thread ended (`ended`, read under that hold by
    /// [`Self::ended_gets`]), its lock let go of: the producer of a get's end, a Final read, a
    /// deadline swept, a link lost or a leg the issue could not send, makes the get's calls itself,
    /// as zenoh-pico's Final hands a get what it held and drops it where the Final is read
    /// (`vendor/zenoh-pico/src/session/query.c` @
    /// `bool do_finalize = (pen_qry->_remaining_finals == 0);`). No list of ended gets is kept
    /// between the two: the tables mark each get's row, and the walk finds the rows so marked.
    #[cfg(feature = "query")]
    #[inline(always)]
    fn end_gets(&self, ended: bool) {
        if ended {
            self.hand_ended_gets();
        }
    }

    /// See the build that keeps no round: the round's delivery hands the ends out.
    #[cfg(not(feature = "query"))]
    #[inline(always)]
    fn end_gets(&self, _ended: bool) {}

    /// [`Self::hand_out_ended_gets`] as a delivery of this thread's, so a callback it calls reads
    /// nothing and finds its own call. Out of line: every producer of a get's end calls this one
    /// body.
    #[cfg(feature = "query")]
    #[inline(never)]
    fn hand_ended_gets(&self) {
        self.deliveries.within(|_| self.hand_out_ended_gets());
    }

    /// Hand out, with no lock held, the verdicts the producer's hold left owed (`owed`): a read of
    /// the listeners that found a change (`Self::read_matching`), or a listener's declaration,
    /// which is owed its first verdict whether or not a filter's status changed. Called by the
    /// producer on its own thread once it let go of that hold, as zenoh-pico calls each callback
    /// where the filter's state changed (`vendor/zenoh-pico/src/net/filtering.c` @
    /// `_z_write_filter_ctx_update_state`). Each listener owed its verdict is told one at a time,
    /// by the one hand-out every sample, token and query takes (`Self::call_pinned`): a call of
    /// its callback is begun on its row under the session's lock and made after it. A row whose
    /// call runs begins none, so two calls of one never overlap, and the pin after a call ends
    /// finds the verdict owed since. A listener undeclared since its verdict changed is handed
    /// nothing.
    #[inline(never)]
    fn tell_matching(&self, owed: bool) {
        if !owed {
            return;
        }
        let Some(held) = self.live() else {
            return;
        };
        self.pin_and_call(held, pinned::Walk::Verdict(false), false);
    }

    /// Tell the faces' watchers the changes a hold of this thread made (a link a look brought up
    /// or lost, a group's member that came or went, the end of a history that held them back),
    /// with no lock held, once that hold let the session's lock go and before anything read after
    /// the change is handed out. The producer of a change tells it itself; one thread tells at a
    /// time (`FacePlane::hand_out`), so a change held while another thread tells is told by that
    /// thread, in the order the face table made the changes.
    #[cfg(feature = "connectivity")]
    #[inline(never)]
    fn tell_faces(&self) {
        if self.faces.owed() {
            self.deliveries
                .within(|_| self.faces.hand_out(|| self.next_face_change()));
        }
    }

    /// See the build that watches the faces: one without holds no change to tell.
    #[cfg(not(feature = "connectivity"))]
    #[inline(always)]
    fn tell_faces(&self) {}

    /// The first change of the session's faces its places hold untold, taken out of its place
    /// under the session's lock, in the order the face table made them; `None` when none is
    /// owed, which is answered with no lock taken. A pass that finds none clears the plane's word
    /// under the lock every change is held under, so a change held after it keeps its word.
    #[cfg(feature = "connectivity")]
    fn next_face_change(&self) -> Option<(FaceEventKind, NumberedRow)> {
        if !self.faces.owed() {
            return None;
        }
        // Not `Self::live`: a session a step ended holds the faces it lost, whose departures are
        // still told; one its close let go of holds none to tell.
        let mut guard = self.core.lock();
        let core = &mut guard.0;
        let released = core.engine.released;
        self.faces.take_next(|| {
            if released {
                None
            } else {
                core.take_face_change()
            }
        })
    }

    /// Undeclare the declaration watch `id`, then return once its sink is let go of, as an
    /// entity's undeclaration does. Answers whether the table held it.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    fn undeclare_decl_watch(&self, id: DeclWatchId) -> bool {
        // A session a step ended keeps its watches until the program's close lets them go: the
        // watch leaves its table all the same. A session the close released holds no watch. A
        // call of its sink on another thread is waited for and the sink let go of here, after it
        // (`Self::join`); from inside a delivery the call lets it go as it returns.
        let joins = self.joins();
        let gone = match self.unreleased() {
            Some(mut core) => self
                .decl_watches
                .undeclare(&mut core.0.session.app, id, joins),
            None => None,
        };
        let found = gone.is_some();
        if let Some(gone) = gone {
            gone.let_go(|held| self.join(held));
        }
        found
    }

    /// Run the callback `call` was begun for on `query`, which arrived on the link of
    /// `generation`, and send what it answered: its replies go out, then the hold its arrival took
    /// on the Final is let go. A queryable undeclared since lets go of the hold all the same. The
    /// caller ends the call.
    #[cfg(feature = "queryable")]
    fn run_queryable(
        &self,
        call: &QueryableCall<Abi::Queryable>,
        query: &QueryRef<'_>,
        generation: u64,
    ) {
        // The record of the answer lies in this frame for the call, so every reply the callback
        // makes by its row is built from it and joins one turn.
        let raised = !call.retired() && {
            let answer = self.answer_of(query, generation);
            let row = wz_capi_port::QueryRow {
                generation,
                rid: answer.rid,
            };
            query::answering::HEADS.answering(&answer, || call.ask(query, row));
            answer.raised.get()
        };
        self.answer(generation, query.rid, query::Release::Hold, raised);
    }

    /// One put of the session, the body every put goes through: a publish with options
    /// (`wz_capi_port::SessionApi::publish_on_wire_all`, `wz_capi_port::SessionApi::publish_filtered`) and a plain put
    /// through a write filter (`wz_capi_port::SessionApi::publish_filtered` with none,
    /// `wz_capi_port::SessionApi::put_plain_filtered`), sent to the peers the session's faces reach, then to
    /// its own subscribers, as zenoh-pico's `_z_write` sends one put over its transmit path.
    /// Where each face's leg is sent apart, one take of the session answers the put, reads the
    /// faces it goes to and writes each group's row (`Self::put_on_faces`); elsewhere each face's leg (`Self::put_leg`) takes the session in its turn and the
    /// first that holds it answers the put (`Asked`). A put no leg held the session for is
    /// answered here, by a take of its own. A link that is down skips it, as a send over it would.
    ///
    /// `Suppressed` with nothing sent when the put's filter holds it back, `NotPlain` with
    /// nothing sent for a plain put this node does not send plain (no plain way kept, or a
    /// subscriber of the session that wants it), for the caller to send it the general way.
    // Out of line: the doors' three entries send through this one body.
    #[inline(never)]
    fn put_on_links(&self, put: &PutOn<'_>) -> FilteredPut {
        // The router sends the session's puts to its faces from the options it is handed
        // (`Self::route_own_put`), so a plain put is sent the general way, as the router node of
        // the tokio engine answers one.
        #[cfg(feature = "router")]
        if matches!(put.by, PutBy::Plain { .. }) && self.router().is_some() {
            return FilteredPut::NotPlain;
        }
        // This engine reserves no frame, offers one without waiting only where the build and the
        // arm carry a retry out and the session's policy admits one, and honours a set of links
        // only where the build keeps sets and the session's policy admits one, so a publish that
        // states what it does not carry out is refused by name before anything is sent, to a
        // link or to a subscriber of the session: a refusal of the call, whatever its filter
        // answers.
        if let PutBy::Options(opts) = put.by {
            if let Err(refused) = link_sets::refused_of_publish(
                opts,
                || self.refuses_links(),
                || self.refuses_retry(),
            ) {
                return FilteredPut::Sent(Err(refused.into()));
            }
        }
        // Each face's place is taken before the session, as every send on it takes them; one that
        // may be dropped is not held behind another holder of a face's place (`direct`), nor behind
        // a holder of the session. A plain put is judged by how its caller says it rides, so a
        // bare put that may be dropped is dropped as one by options is, before anything it would
        // wait for is taken.
        let droppable = put.by.droppable();
        let remote = match put.by {
            PutBy::Options(opts) => opts.allowed_destination.allows_remote(),
            PutBy::Plain { given, .. } => {
                given.is_none_or(|params| params.destination.allows_remote())
            }
        };
        // Where each face's leg is sent apart, the one take that decides the put answers it and
        // writes it on each group's row (`Self::put_on_faces`); a put that take did not decide
        // (no face or group it may reach, or dropped before it) is answered by a take of its own.
        // A put let through is answered with the key that take named it on, which the session's
        // own subscribers are handed it on after the legs, so one put reads its filter's row once.
        #[cfg(wz_face_places)]
        let (answer, sent) = {
            let (decided, sent) = if remote {
                self.put_on_faces(put, droppable)
            } else {
                (None, Ok(0))
            };
            (decided.unwrap_or_else(|| self.decide_alone(put)), sent)
        };
        // Where the faces share one send place, the first leg that holds the session answers the
        // put for the legs after it (`Asked`), and the one leg reaches the groups' rows too
        // (`Self::put_on_group_rows_held`).
        #[cfg(not(wz_face_places))]
        let (answer, sent) = {
            let asked = Asked::new();
            let sent = if remote {
                self.put_legs(put, &asked, droppable)
            } else {
                Ok(0)
            };
            (asked.answer_or(|| self.decide_alone(put)), sent)
        };
        // The key a put let through was named on is read where the session's own subscribers are
        // handed it.
        #[cfg(feature = "local-subscriber")]
        let keyexpr = match answer {
            Answer::HeldBack => return FilteredPut::Suppressed,
            Answer::NotPlain => return FilteredPut::NotPlain,
            Answer::Dropped => return FilteredPut::Sent(sent),
            Answer::Through(keyexpr) => keyexpr,
        };
        #[cfg(not(feature = "local-subscriber"))]
        match answer {
            Answer::HeldBack => return FilteredPut::Suppressed,
            Answer::NotPlain => return FilteredPut::NotPlain,
            Answer::Dropped => return FilteredPut::Sent(sent),
            Answer::Through(_) => {}
        }
        let sent = match sent {
            Ok(sent) => sent,
            Err(error) => return FilteredPut::Sent(Err(error)),
        };
        // The faces' leg of a put the router speaks for the session on, which no face's leg above
        // sent (`Self::put_on_faces`).
        #[cfg(feature = "router")]
        if let (true, Answer::Through(keyexpr), PutBy::Options(opts)) = (remote, answer, put.by) {
            if let Err(error) = self.route_own_put(keyexpr, put.payload, opts) {
                return FilteredPut::Sent(Err(error));
            }
        }
        // The session's own subscribers after the link, and nothing local when the link refused
        // it; a plain put one of them wants was answered `NotPlain` for the general publish. A put
        // addressed to one node is that node's alone, and no subscriber of the session's.
        #[cfg(feature = "local-subscriber")]
        let sent = match put.by {
            PutBy::Options(opts) if opts.target_peer().is_none() => {
                match self.publish_to_subscribers(keyexpr, put.payload, opts, put.shm) {
                    Ok(more) => sent.saturating_add(more),
                    Err(error) => return FilteredPut::Sent(Err(error)),
                }
            }
            PutBy::Options(_) | PutBy::Plain { .. } => sent,
        };
        FilteredPut::Sent(Ok(sent))
    }

    /// Whether this session refuses an admission retry: a build that cannot carry one out
    /// ([`crate::CARRIES_ADMISSION_RETRY`]) always, and a session opened with its
    /// `publisher-admission-retry` off. A closed session refuses none here, as
    /// `Self::refuses_links` says.
    fn refuses_retry(&self) -> bool {
        !crate::CARRIES_ADMISSION_RETRY
            || self
                .live()
                .is_some_and(|core| !core.0.engine.policy.publisher_admission_retry())
    }

    /// Whether this session refuses a set of links by name: a build without `link-sets` always,
    /// and a session opened with its `entity-link-restriction` off. A closed session refuses none
    /// here, the call that states one being answered as every call on a closed session is.
    fn refuses_links(&self) -> bool {
        #[cfg(feature = "link-sets")]
        {
            self.live()
                .is_some_and(|core| !core.0.engine.policy.entity_link_restriction())
        }
        #[cfg(not(feature = "link-sets"))]
        {
            true
        }
    }

    /// The answer to `put`, dropped before any take (`ToPublish::DroppedOn`), its filter's verdict
    /// letting it through (`Self::dropped_held_back`): a take now would wait behind the very send
    /// it was dropped for, as zenoh-pico's put that its held transmit lock drops is answered by
    /// that drop. One its caller names is answered
    /// on that key, as a take answers it; one its write filter names is answered dropped and handed
    /// to none of the session's own subscribers, as zenoh-pico delivers locally only a put its
    /// transport took (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `if (ret == _Z_RES_OK && _z_locality_allows_local(allowed_destination)) {`).
    fn dropped_answer<'p>(put: &PutOn<'p>) -> Answer<'p> {
        match put.named {
            PutNamed::Given { keyexpr, .. } => Answer::Through(keyexpr),
            PutNamed::Row(_) => Answer::Dropped,
        }
    }

    /// The answer to `put` where no take that sends it decided it (no link took it, its
    /// destination admits no peer, or it was dropped before) or a leg waits for its link's room
    /// before it takes the session: read now by a take of its own, nothing sent
    /// (`Self::decide_put`). A closed session holds nothing back, as
    /// `wz_capi_port::SessionApi::write_filter_holds_back` answers, for a publish its caller names; a write
    /// of a filter's entity on one has no row to name its key, and sends nothing.
    // Out of line: a put whose take decided it takes none of this.
    #[inline(never)]
    fn decide_alone<'p>(&self, put: &PutOn<'p>) -> Answer<'p> {
        let given = match put.named {
            PutNamed::Given { keyexpr, .. } => Some(keyexpr),
            PutNamed::Row(_) => None,
        };
        // A publish no publisher made has no filter to ask, and takes nothing to learn it.
        if let (Some(keyexpr), PutBy::Options(_)) = (given, put.by) {
            return Answer::Through(keyexpr);
        }
        let Some(core) = self.live() else {
            return given.map_or(Answer::HeldBack, Answer::Through);
        };
        match Self::decide_put(&core.0, self.core.published(), put, true) {
            PutGoes::Unsent(answer) => answer,
            PutGoes::Sent(sent) => Answer::Through(sent.key.keyexpr()),
        }
    }

    /// How the leg of `put` that holds `core` sends it, `first` when no leg of the put answered it
    /// before (`Asked`). The filter's row is looked up once, for its plan, its answer and the plain
    /// way it keeps, whose head the leg's send writes a plain Put from (`Publication::head`). A
    /// plain put of the row's way on the row's key at the send epoch its way was planned at is
    /// written from the plan, as what the filter's answer, the key's naming and each link's form
    /// of it are read from is as it was then; a group the session joined since is sent it the
    /// general way, which no epoch counts. The first leg asks the filter, which holds the put
    /// back on this session unless the session holds a group it does not ask
    /// (`Self::holds_back_in`), and of a plain put whether it is plain on this node.
    // Out of line in every build: each take that decides a put calls it, and a call is nothing
    // beside the take of the session it is made under. Where each face's leg is sent apart the
    // four legs that decide a put (a face's, the take of its own and the groups' two) would each
    // carry it whole; elsewhere the leg that sends a put and the take of its own
    // (`Self::decide_alone`) would carry it twice.
    #[inline(never)]
    fn decide_put<'p>(
        core: &Core<L, C, Abi>,
        published: Published<'_>,
        put: &PutOn<'p>,
        first: bool,
    ) -> PutGoes<'p> {
        let row = Self::filter_row(core, put.filter());
        // A write of a filter's entity is named by the filter's row; one whose filter the tables
        // hold no more has no entity to name it, and sends nothing.
        let Some(key) = Self::key_of(core, put, row) else {
            return PutGoes::Unsent(Answer::HeldBack);
        };
        // The send epoch is read once, for a bare put of the row's way where no group the session
        // joined is sent it the general way: the plan stands at it or not, and the first leg plans
        // the way at this same reading once the put is sent. A plan kept at a reading the epoch
        // moved past is never taken, which costs one more put that is named, and sends none as
        // planned at an epoch that moved.
        // A plan sends to every face, so under `write-filter-scope = link`, which sends a filter's
        // write only to the faces whose peers declared a match, no put is planned and none is sent
        // from a plan.
        let scope = core.engine.policy.write_filter_scope();
        // A plan sends to every face, too, so a publisher limited to a set is not planned either.
        let plan_at = match (put.by, row) {
            (PutBy::Plain { given: None, .. }, Some(row))
                if scope != WriteFilterScope::Link && link_sets::states_no_set(row.links()) =>
            {
                #[cfg(feature = "group")]
                let groups_left = !core.engine.groups.joins().next().is_some();
                #[cfg(not(feature = "group"))]
                let groups_left = true;
                if groups_left {
                    let epoch = core.send_epoch();
                    if let Some(planned) = row.planned_put(epoch, key.keyexpr) {
                        return PutGoes::Sent(SentPut {
                            plain: Some(planned.params()),
                            head: Some(planned.head()),
                            plan_at: None,
                            key: LegKey::Planned(planned.key(), key),
                        });
                    }
                    first.then_some(epoch)
                } else {
                    None
                }
            }
            _ => None,
        };
        // The filter's verdict as it was published, which a put that finds the session held reads.
        if first
            && row.is_some()
            && put
                .filter()
                .is_some_and(|id| Self::holds_back_in(core, published, id))
        {
            return PutGoes::Unsent(Answer::HeldBack);
        }
        // A put of a filter addressed to one node is never sent the plain way, which writes to
        // every face: the caller takes the general publish, which reaches that node alone.
        if key.node.is_some() && matches!(put.by, PutBy::Plain { .. }) {
            return PutGoes::Unsent(Answer::NotPlain);
        }
        // The way the row keeps, read once: what a bare put is sent from, and the head any plain
        // Put of the filter's entity is written from, one with options among them.
        let way = row.and_then(|row| row.plain());
        let head = way.and_then(|way| way.head);
        let params = match put.by {
            PutBy::Options(_) => {
                return PutGoes::Sent(SentPut {
                    plain: None,
                    head,
                    plan_at: None,
                    key: LegKey::Named(key),
                })
            }
            PutBy::Plain {
                given: Some(params),
                ..
            } => params,
            PutBy::Plain { given: None, rides } => match way {
                Some(way) => {
                    // The caller states how the put rides from the declaration the way was kept
                    // from: a statement that disagrees would have judged its take by another way.
                    debug_assert_eq!(
                        face_send::droppable(rides.reliable, rides.congestion),
                        face_send::droppable(
                            way.params.reliable,
                            way.params.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
                        ),
                        "a bare put rides as the way its filter's row keeps"
                    );
                    way.params
                }
                None => return PutGoes::Unsent(Answer::NotPlain),
            },
        };
        // A put one of the session's own subscribers wants is the general publish's, which sends
        // it and delivers it there.
        #[cfg(feature = "local-subscriber")]
        if first
            && core.engine.policy.local_subscriber()
            && params.destination.allows_local()
            && wz_session_core::pubsub::LocalSubscribers::has_local_matching(
                tables(&core.session.app),
                key.keyexpr,
            )
        {
            return PutGoes::Unsent(Answer::NotPlain);
        }
        if !params.destination.allows_remote() {
            return PutGoes::Unsent(Answer::Through(key.keyexpr));
        }
        PutGoes::Sent(SentPut {
            plain: Some(params),
            head,
            plan_at,
            key: LegKey::Named(key),
        })
    }

    /// The key `put` is named by and its wire form, read under the take `core` is, `row` its
    /// filter's row as the take looked it up: the caller's, or, for a write of a filter's entity,
    /// the key the row keeps and the declaration it holds that names the whole key, the literal
    /// where it holds none, as the entity was declared with them
    /// (`wz_capi_port::SessionApi::declare_filtered`). `None` for a filter the tables hold no more.
    #[inline(always)]
    fn key_of<'p>(
        core: &Core<L, C, Abi>,
        put: &PutOn<'p>,
        row: Option<
            &wz_session_core::session_tables::WriteFilterRow<
                <RowPolicy as wz_session_core::bounded::Storage>::Key,
            >,
        >,
    ) -> Option<PutKey<'p>> {
        match put.named {
            PutNamed::Given { keyexpr, wire } => Some(PutKey {
                keyexpr,
                wire: PutWire::Given(wire),
                matching: None,
                links: RowLinks::ANY,
                node: None,
            }),
            // SAFETY: the filter stands across its entity's put: its entity's owner, the one that
            // retracts it, cannot while the put runs (`Self::row_key`).
            PutNamed::Row(_) => Some(unsafe { Self::row_key(core, row?) }),
        }
    }

    /// The key the write filter's `row` keeps for its entity and its wire form: the declaration
    /// the row holds that names the whole key, the literal where it holds none, as the entity was
    /// declared with them (`wz_capi_port::SessionApi::declare_filtered`).
    ///
    /// # Safety
    /// The filter stands for `'p`: the key's text lies in the session's key arena, unmoved while
    /// the row does, and is read past the take `core` is. The filter's entity is the one that
    /// retracts it, by its owner's undeclaration, which cannot run while one of the entity's own
    /// puts does: a C program that undeclares a publisher on one thread while it puts on the same
    /// publisher on another already breaks the ABI's contract, which reads the handle the
    /// undeclaration lets go of.
    #[inline(always)]
    unsafe fn row_key<'p>(
        core: &Core<L, C, Abi>,
        row: &wz_session_core::session_tables::WriteFilterRow<
            <RowPolicy as wz_session_core::bounded::Storage>::Key,
        >,
    ) -> PutKey<'p> {
        // SAFETY: the caller's.
        let keyexpr: &'p str = unsafe { &*core::ptr::from_ref::<str>(row.key()) };
        let declared = row
            .own()
            .and_then(|own| Some((own, tables(&core.session.app).keyexpr(own)?.id())));
        let wire = match declared {
            Some((own, id)) => WireKey::aliased_tail(id, 0).at_row(Some(own)),
            None => WireKey::literal(),
        };
        PutKey {
            keyexpr,
            wire: PutWire::Row(wire),
            matching: FilterMatch::under(
                core.engine.policy.write_filter_scope(),
                row.plane(),
                keyexpr,
            ),
            links: row.links(),
            node: row.node(),
        }
    }

    /// The row of write filter `filter`: `None` for a put no publisher made, or a filter the
    /// tables hold no more. What a put's leg reads its plan, its filter's answer and its plain way
    /// from (`Self::decide_put`), and what its first plain put at a send epoch plans
    /// (`Self::keep_plan`): the one place a put looks the row up.
    #[inline(always)]
    fn filter_row(
        core: &Core<L, C, Abi>,
        filter: Option<FilterId>,
    ) -> Option<
        &wz_session_core::session_tables::WriteFilterRow<
            <RowPolicy as wz_session_core::bounded::Storage>::Key,
        >,
    > {
        let handle = row_of(filter?)?;
        #[cfg(test)]
        core.engine
            .filter_rows
            .set(core.engine.filter_rows.get() + 1);
        tables(&core.session.app).write_filter(handle)
    }

    /// What a leg of `put` answers when the put was dropped before anything of the session was
    /// taken: behind a send that holds the session (`ToPublish::DroppedOn`), or at the one face's
    /// place another send holds (`direct`), `told` when its caller is told (the pico profile).
    /// The first leg answers the put by its filter's verdict, read with nothing taken
    /// (`Self::dropped_held_back`): one held back is answered so, nothing dropped or counted; a
    /// leg after the first sends as the first answered. Where the session's other faces are owed
    /// the put (the one-lock form with faces of its own), it is handed to the next holder of the session
    /// (`Self::send_handed_now`), by its options or by the plain way it rides, which makes options
    /// of the same put; a bare put of a filter that keeps no plain way is not plain here, and is
    /// answered so before anything of it is dropped or counted, its caller's put by options being
    /// the one that is. Otherwise it is the one drop counted, and answered as its drop.
    #[cfg(not(wz_face_places))]
    fn dropped_leg<'p>(
        &self,
        put: &PutOn<'p>,
        asked: &Asked<'p>,
        told: bool,
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))] faces: DroppedOn,
    ) -> Result<usize, FanoutError> {
        if asked.first() && self.dropped_held_back(put) {
            asked.answer_first(Answer::HeldBack);
            return Ok(0);
        }
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        {
            let plain;
            let opts = match put.by {
                PutBy::Options(opts) => opts,
                PutBy::Plain { .. } => match self.dropped_way(put) {
                    Some(params) => {
                        plain = params.options();
                        &plain
                    }
                    None => {
                        asked.answer_first(Answer::NotPlain);
                        return Ok(0);
                    }
                },
            };
            self.hand_off(Self::handed_key(put), put.payload, opts, faces);
        }
        self.count_unsent_drop();
        asked.answer_first(Self::dropped_answer(put));
        if told {
            Err(FanoutError::HeldConduit)
        } else {
            Ok(0)
        }
    }

    /// `put`'s legs where the faces share the session's lock or the dial role's face is the only
    /// face (`Self::put_on_links`), each through `Self::put_leg`. A put that may not be dropped,
    /// where the dial role's face is the only face, waits for its face's room as every such send
    /// waits, with nothing held (`Self::on_dial_unheld`).
    #[cfg(not(wz_face_places))]
    fn put_legs<'p>(
        &self,
        put: &PutOn<'p>,
        asked: &Asked<'p>,
        droppable: bool,
    ) -> Result<usize, FanoutError> {
        // One body of the leg for both holds of the dial role's face, its blocking put's and its
        // droppable put's: a closure of each would carry `Self::put_leg` inlined whole.
        let leg = |tx: LinkTxOf<'_, C, L>| self.put_leg(put, asked, tx);
        #[cfg(wz_dial_alone)]
        if !droppable {
            return self.on_dial_unheld(&leg);
        }
        self.on_faces(
            droppable,
            leg,
            // A put dropped at a face's place another send holds, before anything of the session
            // is taken, is answered as one dropped behind the session. The one-lock form holds no
            // place apart from the session's lock and asks this never.
            |told| {
                self.dropped_leg(
                    put,
                    asked,
                    told,
                    // Named as every face: no place of a face was read for it.
                    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                    self.rooms.dropped_on(usize::MAX),
                )
            },
        )
    }

    /// `put`'s leg through `tx`, what the caller holds of the one link (`Self::put_on_links`):
    /// the session taken as the put's options say, the put answered by the first leg that holds
    /// it (`Self::decide_put`), and sent from its plan, from its plain way or from its options;
    /// one that may not be dropped by passes that wait for room with the session let go of
    /// (`Self::fan_out_unheld`). A build that sends each face's leg apart decides a put once for
    /// its faces instead (`Self::put_on_faces`).
    #[cfg(not(wz_face_places))]
    #[inline(always)]
    fn put_leg<'p>(
        &self,
        put: &PutOn<'p>,
        asked: &Asked<'p>,
        tx: LinkTxOf<'_, C, L>,
    ) -> Result<usize, FanoutError> {
        if asked.stops() {
            return Ok(0);
        }
        // A plain put's facts are read under the take; how it rides, its caller's.
        let options = match put.by {
            PutBy::Options(opts) => Some((opts, opts.push_metadata())),
            PutBy::Plain { .. } => None,
        };
        let droppable = put.by.droppable();
        let leg = tx.leg_place();
        let mut core = match self.live_to_publish(droppable, leg) {
            ToPublish::Live(core) => core,
            ToPublish::Closed => return Ok(0),
            ToPublish::DroppedOn {
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                faces,
                told,
            } => {
                return self.dropped_leg(
                    put,
                    asked,
                    told,
                    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                    faces,
                );
            }
        };
        let first = asked.first();
        let sent = match Self::decide_put(&core.0, self.core.published(), put, first) {
            PutGoes::Unsent(answer) => {
                asked.answer_first(answer);
                return Ok(0);
            }
            PutGoes::Sent(sent) => sent,
        };
        // Named in the session's tables by a face's leg alone (`publish_through`), a plain put that
        // reaches a face up is counted for the tests, as the face places' leg counts one.
        #[cfg(test)]
        let plain_named = sent.plain.is_some()
            && matches!(sent.key, LegKey::Named(_))
            && core.0.up_wires_at().next().is_some();
        let plain_meta;
        let (kind, meta, send) = match sent.plain {
            // A plain put carries its QoS and nothing else of a publication's, and rides as its
            // facts say, whether its plan writes it or its key is named.
            Some(params) => {
                plain_meta = PushMetadata {
                    qos: params.qos,
                    ..PushMetadata::default()
                };
                let send = wz_session_core::session_actions::SendAs {
                    reliable: params.reliable,
                    express: params.express,
                    priority: params.priority,
                };
                (SampleKind::Put, &plain_meta, send)
            }
            // A put by options read them before the take.
            None => {
                let Some((opts, meta)) = &options else {
                    return Ok(0);
                };
                let send = wz_session_core::session_actions::SendAs {
                    reliable: opts.reliable_bool(),
                    express: meta.is_express(),
                    priority: opts.priority_band(),
                };
                (opts.kind, meta, send)
            }
        };
        let SentPut {
            head, plan_at, key, ..
        } = sent;
        asked.answer_first(Answer::Through(key.keyexpr()));
        let key = match key {
            LegKey::Planned(named, key) => {
                #[cfg(test)]
                self.takes.plans.fetch_add(1, Ordering::Relaxed);
                let leg = LinkLeg {
                    named,
                    payload: put.payload,
                    kind,
                    meta,
                    send,
                    head,
                    planned: true,
                    shm: put.shm,
                    #[cfg(not(wz_face_places))]
                    reach: Reach::new(put.links(), None),
                };
                // A blocking put whose leg holds its face alone is sent with that face's send
                // place held and nothing of the session, as a put by options is
                // (`Self::publish_alone`) and as zenoh-pico's blocking put sends under its transmit
                // lock alone: a send under the session's lock holds the read up for the whole
                // system call, through which a loopback peer may already have answered, and for as
                // long as the sending thread is off its CPU.
                if <CoopForm as ThreadForm>::OTHER_THREADS && !droppable {
                    if let Some(alone) = tx.alone_wire() {
                        let up = Self::up_alone(&core.0, tx, leg.reach);
                        drop(core);
                        return self.send_leg_alone(&leg, alone, up, Ok(0));
                    }
                }
                // A blocking put whose faces are sent under the session's lock waits for their
                // room with the session let go of (`Self::fan_out_unheld`): its first pass sends
                // the plan's leg, and each after it the key the take resolved, named afresh.
                #[cfg(not(wz_dial_alone))]
                if !droppable {
                    let publication = Publication {
                        keyexpr: key.keyexpr,
                        wire: key.wire.get(),
                        payload: put.payload,
                        kind,
                        meta,
                        send,
                        head,
                        shm: put.shm,
                        reach: put.reach(
                            link_sets::of_put(put.links(), key.links),
                            key.matching,
                            key.node,
                        ),
                    };
                    return self.fan_out_unheld(core, &publication, Some(leg), None, tx);
                }
                // Marked as a publish for as long as it holds the session, as every put is.
                let publishing = SendingOn::enter(&self.sending_on, Holder::Publish);
                // The key a put is sent again by is read only where a blocking put waits unheld.
                #[cfg(wz_dial_alone)]
                let _ = &key;
                let outcome = self.send_on_links(&core.0, &leg, Fan::every(droppable), tx);
                drop(publishing);
                return outcome;
            }
            LegKey::Named(key) => key,
        };
        #[cfg(test)]
        if plain_named {
            self.takes.namings.fetch_add(1, Ordering::Relaxed);
        }
        let publication = Publication {
            keyexpr: key.keyexpr,
            wire: key.wire.get(),
            payload: put.payload,
            kind,
            meta,
            send,
            head,
            shm: put.shm,
            reach: put.reach(
                link_sets::of_put(put.links(), key.links),
                key.matching,
                key.node,
            ),
        };
        let plan = plan_at.map(|epoch| (put, epoch));
        // A blocking leg that holds its face alone is sent with that face's send place held and
        // nothing of the session, as zenoh-pico's blocking put sends under its transmit lock
        // alone: every wait of its send for the link's room (each fragment's of a chain) would
        // otherwise hold up every other face's leg and the read. A bare put is judged by how its
        // caller says it rides, so it is sent so too, its first at a send epoch planning its way
        // under the take as the fan-out's would.
        if !droppable && <CoopForm as ThreadForm>::OTHER_THREADS {
            if let Some(alone) = tx.alone_wire() {
                return self.publish_alone(core, &publication, alone, tx, plan);
            }
        }
        // A blocking put whose faces are sent under the session's lock waits for their room with
        // the session let go of (`Self::fan_out_unheld`), as zenoh-pico's blocking put waits for
        // its transmit lock with nothing of the session held.
        #[cfg(not(wz_dial_alone))]
        if !droppable {
            return self.fan_out_unheld(core, &publication, None, plan, tx);
        }
        // Marked as the holder for as long as it holds the session: a droppable publish that
        // finds it held between this one's sends tries the session again, where one behind what
        // is not a publish waits for it.
        let publishing = SendingOn::enter(&self.sending_on, Holder::Publish);
        // What was handed to the session before this publish leaves before it, and what was
        // handed while this publish held the session leaves after it.
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        self.send_handed(&mut core.0);
        // The put's leg is made once: the fan-out sends it, and the plan is made with the key it
        // named. An empty key names nothing a link carries.
        let leg = Self::leg_of(&core.0, &publication);
        let outcome = match &leg {
            Some(leg) => {
                self.fan_out_leg(&mut core.0, &publication, leg, Fan::every(droppable), tx)
            }
            None => Err(FanoutError::ExceedsCapacity),
        };
        if let (Some((filtered, epoch)), Some(leg)) = (plan, &leg) {
            Self::keep_plan(&core.0, filtered, epoch, leg.named, tx);
        }
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        self.send_handed(&mut core.0);
        drop(publishing);
        drop(core);
        outcome
    }

    /// The faces' part of `put` where each face's leg is sent apart (`Self::put_on_links`): one
    /// take of the session answers the put (`Self::decide_put`), names its leg (its key the put's
    /// own text, so the leg outlives the take) and reads the faces it goes to, those that are up
    /// (`Self::mark_faces_up`), with the plan of a first bare put at a send epoch; the session is
    /// let go of, and each of those faces is sent the leg with its own send place held and nothing
    /// of the session (`Self::send_leg_alone`), a droppable put's place tried, as zenoh-pico's put
    /// writes each peer under that peer's transmit lock. A put the take finds held back is sent
    /// nowhere, and a session none of whose faces may be up takes nothing for them. The take's
    /// answer to the put, `None` for a put no take decided (no face or group it may reach, a closed
    /// session, a put dropped before the take), with what the last face that failed came to, else
    /// `Ok(0)`.
    // Out of line: a put's faces are sent through this one body, whatever door the put came by.
    #[cfg(wz_face_places)]
    #[inline(never)]
    fn put_on_faces<'p>(
        &self,
        put: &PutOn<'p>,
        droppable: bool,
    ) -> (Option<Answer<'p>>, Result<usize, FanoutError>) {
        // A session whose transport is its group builds no face's leg: its put is the group's one
        // write, and no face's row is looked at.
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        let faces_awake = !self.joins_groups && self.direct.any_awake();
        // A session's groups are rows the take reaches whatever its faces' state.
        #[cfg(not(all(feature = "group", not(feature = "multicast-beside-unicast"))))]
        let faces_awake = self.direct.any_awake();
        // The router sends the put to the faces once it speaks for the session on them
        // (`Self::route_own_put`): no face's leg is built here.
        #[cfg(feature = "router")]
        let faces_awake = faces_awake && self.router().is_none();
        #[cfg(feature = "group")]
        let reaches_rows = faces_awake || self.joins_groups;
        #[cfg(not(feature = "group"))]
        let reaches_rows = faces_awake;
        if !reaches_rows {
            return (None, Ok(0));
        }
        // A put by options read them before the take; a plain put's facts are read under it.
        let options = match put.by {
            PutBy::Options(opts) => Some((opts, opts.push_metadata())),
            PutBy::Plain { .. } => None,
        };
        // The put's reach is kept here, not in its leg: the take that decides the put marks the
        // faces it reaches alone (`Self::mark_faces_up`), and the groups' rows it reaches are read
        // under the same take.
        let links = put.links();
        // The take holds no face's place, and a droppable put that finds the session held is
        // dropped by no holder there: it is dropped, if at all, on each face's place after.
        let deciding: LinkTxOf<'_, C, L> = direct::FaceTx::deciding();
        // The take is made at the deciding place whatever the put reaches: each group's leg is
        // sent on its own row's place after the take (`Self::put_on_group_rows`).
        let leg_place = deciding.leg_place();
        let core = match self.live_to_publish(droppable, leg_place) {
            ToPublish::Live(core) => core,
            ToPublish::Closed => return (None, Ok(0)),
            ToPublish::DroppedOn { told } => {
                // Its filter's verdict, read with nothing taken (`Self::dropped_held_back`).
                if self.dropped_held_back(put) {
                    return (Some(Answer::HeldBack), Ok(0));
                }
                self.count_unsent_drop();
                let answer = Some(Self::dropped_answer(put));
                return if told {
                    (answer, Err(FanoutError::HeldConduit))
                } else {
                    (answer, Ok(0))
                };
            }
        };
        let sent = match Self::decide_put(&core.0, self.core.published(), put, true) {
            PutGoes::Unsent(answer) => return (Some(answer), Ok(0)),
            PutGoes::Sent(sent) => sent,
        };
        // Named in the session's tables only for a face's leg (`Self::leg_of`), a plain put is
        // counted for the tests.
        #[cfg(test)]
        match sent.key {
            LegKey::Planned(..) => {
                self.takes.plans.fetch_add(1, Ordering::Relaxed);
            }
            LegKey::Named(_) if sent.plain.is_some() && faces_awake => {
                self.takes.namings.fetch_add(1, Ordering::Relaxed);
            }
            LegKey::Named(_) => {}
        }
        let plain_meta;
        let (kind, meta, send) = match sent.plain {
            // A plain put carries its QoS and nothing else of a publication's, and rides as its
            // facts say, whether its plan writes it or its key is named.
            Some(params) => {
                plain_meta = PushMetadata {
                    qos: params.qos,
                    ..PushMetadata::default()
                };
                let send = wz_session_core::session_actions::SendAs {
                    reliable: params.reliable,
                    express: params.express,
                    priority: params.priority,
                };
                (SampleKind::Put, &plain_meta, send)
            }
            None => {
                let Some((opts, meta)) = &options else {
                    return (None, Ok(0));
                };
                let send = wz_session_core::session_actions::SendAs {
                    reliable: opts.reliable_bool(),
                    express: meta.is_express(),
                    priority: opts.priority_band(),
                };
                (opts.kind, meta, send)
            }
        };
        let SentPut {
            head, plan_at, key, ..
        } = sent;
        let keyexpr = key.keyexpr();
        // A session whose faces all rest sends the put to its groups' rows alone, after the take
        // that decided it, its key named nowhere in the session's tables. An empty key is no
        // group's: a plain put is left to the general publish, which refuses it on every leg alike,
        // and a put by options is refused here. A planned put is named by its plan, and is no
        // group's.
        // The faces and groups the put reaches: those of its set, and under
        // `write-filter-scope = link` those its filter sends it to, read under this take.
        let reach = put.reach(
            link_sets::of_put(links, key.links()),
            key.matching(),
            key.node(),
        );
        #[cfg(feature = "group")]
        let groups_to = core.0.groups_reached(reach);
        // A put limited to a set is sent the groups whose slots it names alone, as `groups_to`
        // says.
        #[cfg(feature = "group")]
        let group_put = match &key {
            LegKey::Named(key) => Some(GroupPut {
                keyexpr: key.keyexpr,
                wire: key.wire.get(),
                payload: put.payload,
                kind,
                meta,
                reliable: send.reliable,
                priority: send.priority,
                shm: put.shm,
            }),
            _ => None,
        };
        #[cfg(feature = "group")]
        if !faces_awake {
            if keyexpr.is_empty() {
                return if matches!(put.by, PutBy::Plain { .. }) {
                    (Some(Answer::NotPlain), Ok(0))
                } else {
                    (
                        Some(Answer::Through(keyexpr)),
                        Err(FanoutError::ExceedsCapacity),
                    )
                };
            }
            let Some(group_put) = group_put else {
                return (Some(Answer::Through(keyexpr)), Ok(0));
            };
            drop(core);
            return (
                Some(Answer::Through(keyexpr)),
                self.put_on_group_rows(group_put, droppable, groups_to),
            );
        }
        // A planned put is sent on its plan's key; any other is named in the session's tables, and
        // an empty key names nothing a link carries.
        let leg = match &key {
            LegKey::Planned(named, _) => LinkLeg {
                named: *named,
                payload: put.payload,
                kind,
                meta,
                send,
                head,
                planned: true,
                shm: put.shm,
            },
            LegKey::Named(key) => {
                let publication = Publication {
                    keyexpr: key.keyexpr,
                    wire: key.wire.get(),
                    payload: put.payload,
                    kind,
                    meta,
                    send,
                    head,
                    shm: put.shm,
                };
                let Some(leg) = Self::leg_of(&core.0, &publication) else {
                    return (
                        Some(Answer::Through(keyexpr)),
                        Err(FanoutError::ExceedsCapacity),
                    );
                };
                leg
            }
        };
        let take = self.mark_faces_up(&core.0, reach);
        if let Some(epoch) = plan_at {
            Self::keep_plan(&core.0, put, epoch, leg.named, deciding);
        }
        // A put that may not be dropped sends without waiting for room and waits for it with
        // nothing held (`Self::legs_unheld`).
        let blocking = !face_send::droppable(
            send.reliable,
            meta.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
        );
        drop(core);
        // Where groups lie beside the links, each group's row is sent its leg on the row's own
        // place, after the take that decided the put, as each face is (`Self::put_on_group_rows`),
        // so the put is decided once for faces and groups alike. A planned put's plan stands at an
        // epoch no group was joined at, so a planned put is no group's. Where the session's
        // transport is its links or its group, a put that reached the faces is no group's.
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let groups = match group_put {
            Some(group_put) if self.joins_groups => {
                self.put_on_group_rows(group_put, droppable, groups_to)
            }
            _ => Ok(0),
        };
        #[cfg(not(all(feature = "group", feature = "multicast-beside-unicast")))]
        let groups: Result<usize, FanoutError> = Ok(0);
        // A group that failed answers the put, as the faces' failure would.
        let mut leg_on = |tx: LinkTxOf<'_, C, L>| -> Result<usize, FanoutError> {
            match tx.alone_wire() {
                Some(alone) => self.send_leg_alone(&leg, alone, true, Ok(0)),
                None => Ok(0),
            }
        };
        // A put that states an admission retry offers its faces the leg by passes
        // (`Self::retry_on_faces`); the groups' rows were sent it once, above.
        #[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
        if let PutBy::Options(PublishOptions {
            admission_retry: Some(retry),
            ..
        }) = put.by
        {
            let sent = groups.and(self.retry_on_faces(&leg, droppable, take, *retry));
            return (Some(Answer::Through(keyexpr)), sent);
        }
        // A put that may not be dropped waits for a face's room with none of the face's send place
        // held (`Self::legs_unheld`).
        if blocking {
            let sent = groups.and(self.legs_unheld(&leg, take));
            return (Some(Answer::Through(keyexpr)), sent);
        }
        let sent = groups.and(self.on_face_legs(droppable, take, None, &mut leg_on));
        (Some(Answer::Through(keyexpr)), sent)
    }

    /// The faces' legs of a put that may not be dropped, whose take is numbered `take`
    /// (`Self::put_on_faces`), sent as every such send is (`Self::until_room`): each face the
    /// take found up is sent `leg` under a hold of its send place by a send that waits for
    /// nothing (`FaceSend::Probe`), a face whose link has no room for it now passed by, and once
    /// every place is let go of the leg is offered again to the faces that had no room and to no
    /// other. A wait under a face's place would hold up the read of that face, which takes the
    /// place to answer its peer, and a peer whose read is so held stops reading too: two such
    /// peers would wait on each other until a lease ended. Once the wait is spent each of those
    /// faces is sent the leg by a send that has spent it (`FaceSend::Spent`). What the last leg
    /// that failed came to, else `Ok(0)`. The session's reader, a callback's put on it among
    /// them, is refused the put by a face that had no room (`FanoutError::NoRoom`).
    #[cfg(wz_face_places)]
    fn legs_unheld(&self, leg: &LinkLeg<'_>, take: u64) -> Result<usize, FanoutError> {
        let mut outcome = Ok(0);
        self.until_room(
            take,
            |spent, again, no_room| {
                let how = if spent {
                    FaceSend::Spent
                } else {
                    FaceSend::Probe
                };
                let mut on = |tx: LinkTxOf<'_, C, L>| -> Result<usize, FanoutError> {
                    let Some(alone) = tx.alone_wire() else {
                        return Ok(0);
                    };
                    let mut sent = Ok(0);
                    if self.send_alone(leg, alone, how, &mut sent) {
                        no_room.insert(tx.leg_place().unwrap_or(0));
                    }
                    sent
                };
                let pass = self.on_face_legs(false, take, again, &mut on);
                if pass.is_err() {
                    outcome = pass;
                }
                outcome
            },
            |_| {
                self.count_unsent_drop();
                Err(FanoutError::NoRoom)
            },
        )
    }

    /// The faces' legs of a put that states the admission retry `retry` (`Self::put_on_faces`),
    /// passed as every engine passes them (`RetryPasses`): the first pass offers `leg` to each
    /// face the take numbered `take` found up, without waiting for room (`LinkLeg::offer_to`,
    /// `Self::offer_face_legs`). A pass in which a face took it ends the put. One in which none
    /// did and some had no room waits `delay_ms` with nothing of the session held, has every link
    /// write what it owes under a take of the session, so a slot its stack has since taken the
    /// bytes of is free again, and offers the leg to the faces that had no room and to no other,
    /// up to the retry's further passes. A put that found no room on its last pass ends having
    /// reached no face, `Ok(0)`, the session open. A face that failed ends the put with its
    /// failure.
    #[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
    fn retry_on_faces(
        &self,
        leg: &LinkLeg<'_>,
        droppable: bool,
        take: u64,
        retry: AdmissionRetry,
    ) -> Result<usize, FanoutError> {
        // A pass after the first offers the put only to a link that admitted it and had no room.
        let ask = core::cell::Cell::new(EgressAsk::Admission);
        let mut offer_on = |tx: LinkTxOf<'_, C, L>| match tx.alone_wire() {
            Some(alone) => leg.offer_to(&alone.actions, ask.get()),
            None => (Ok(0), None),
        };
        let mut passes = RetryPasses::of(retry);
        let mut again = None;
        loop {
            let mut no_room = DroppedOn::none(take);
            let sent = self.offer_face_legs(
                droppable,
                take,
                again.as_ref(),
                &mut no_room,
                &mut passes,
                &mut offer_on,
            )?;
            let Some(delay_ms) = passes.after_pass() else {
                return Ok(sent);
            };
            #[cfg(test)]
            self.takes.retry_pauses.fetch_add(1, Ordering::Relaxed);
            sleep_ms(u32::from(delay_ms));
            let Some(core) = self.live() else {
                return Ok(0);
            };
            core.0
                .engine
                .transport
                .links
                .write_owed_now(&core.0.session.faces);
            drop(core);
            again = Some(no_room);
            ask.set(EgressAsk::Qos);
        }
    }

    /// Plan the plain way of `put`'s write filter at the sender's `epoch`, its first put at that
    /// epoch sent with its key named `named`, as its leg named it (`Self::leg_of`): kept when that
    /// is the filter's key and every link names it as the session does, by the head's declaration
    /// alone (`WriteFilterRow::keep_plan`), so a plan is never made of a key the put was not sent
    /// on. The epoch counts the session's own subscribers, the queryables none, so a filter that
    /// counts queryables plans nothing. `tx` is the deciding take's, which holds no face's place:
    /// a link whose place another sender holds is not asked, nor waited for under the lock, so no
    /// plan is kept and the next bare put at the epoch plans again.
    fn keep_plan(
        core: &Core<L, C, Abi>,
        put: &PutOn<'_>,
        epoch: u64,
        named: NamedKey<'_>,
        tx: LinkTxOf<'_, C, L>,
    ) {
        let Some(row) = Self::filter_row(core, put.filter()) else {
            return;
        };
        if row.plane() != Plane::Subscribers {
            return;
        }
        // Where a link names a key its own way, each link up is asked how it names this one, and
        // the way is planned only when every one names it as the session does. Without the shared
        // key ids every link names every key as the session does (`key_on_link`), so what is left
        // to check is the row's own: no link is asked. A link whose face's place another put's leg
        // holds goes unasked (`ask_through`), and the way is left for a later put to plan.
        #[cfg(feature = "shared-key-ids")]
        if !core.up_wires_at().all(|(_, wire)| {
            #[cfg(all(test, feature = "std"))]
            core.engine.plan_links.set(core.engine.plan_links.get() + 1);
            ask_through(&wire, tx, &|actions: &LinkActions<C, SinkOf<L>>| {
                key_on_link(actions, named).wire() == named.wire()
            }) == Some(true)
        }) {
            return;
        }
        #[cfg(not(feature = "shared-key-ids"))]
        let _ = tx;
        row.keep_plan(epoch, named);
    }

    /// A put that may not be dropped where every face is sent under the session's lock, the faces
    /// sharing it as their one send place or the one-lock form holding the dial role's face under
    /// it, sent as every such send is (`Self::until_room`): each pass takes the session, sends
    /// each face the put by a send that waits for no room (`FaceSend::Probe`), a face whose link
    /// has none passed by, and lets go of the session before the wait for that room, which a wait
    /// under the lock would hold the read of every face up for. The pass after the wait offers the
    /// put to the faces that had no room and to no other, and once the wait is spent each is sent
    /// it by a send that has spent it (`FaceSend::Spent`). The first pass sends `first`, the leg
    /// the take made where it made one (a planned put's), and the groups; each pass after it names
    /// the put's key afresh (`Self::leg_of`), as the session was let go of between them. What was
    /// handed to the session meanwhile is sent around each pass, and a bare put's first at a send
    /// epoch (`plan`) plans its way on the first. What the last leg that failed came to, else
    /// `Ok(0)`; the session's reader, a callback's put among them, is refused the put by a face
    /// that had no room (`FanoutError::NoRoom`).
    // Out of line: only a put that may not be dropped is sent by passes.
    #[cfg(not(any(wz_face_places, wz_dial_alone)))]
    #[inline(never)]
    fn fan_out_unheld<'s, 'p>(
        &'s self,
        core: LiveCore<'s, L, C, Abi>,
        put: &Publication<'p>,
        first: Option<LinkLeg<'p>>,
        plan: Option<(&PutOn<'_>, u64)>,
        tx: LinkTxOf<'_, C, L>,
    ) -> Result<usize, FanoutError> {
        let mut held = Some(core);
        let mut first = first;
        let mut outcome = Ok(0);
        self.until_room(
            0,
            |spent, again, no_room| {
                let Some(mut core) = held.take().or_else(|| self.live()) else {
                    return outcome;
                };
                // Marked as the holder for as long as it holds the session, as every publish is.
                let publishing = SendingOn::enter(&self.sending_on, Holder::Publish);
                // What was handed to the session before this pass leaves before it, and what was
                // handed while it held the session leaves after it.
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                self.send_handed(&mut core.0);
                let leg = first.take().or_else(|| Self::leg_of(&core.0, put));
                let sent = match &leg {
                    Some(leg) => {
                        if let Some((filtered, epoch)) = plan.filter(|_| again.is_none()) {
                            Self::keep_plan(&core.0, filtered, epoch, leg.named, tx);
                        }
                        let fan = Fan {
                            how: if spent {
                                FaceSend::Spent
                            } else {
                                FaceSend::Probe
                            },
                            droppable: false,
                            skip: None,
                            again,
                            no_room: Some(no_room),
                        };
                        self.fan_out_leg(&mut core.0, put, leg, fan, tx)
                    }
                    // An empty key names nothing a link carries.
                    None => Err(FanoutError::ExceedsCapacity),
                };
                if sent.is_err() {
                    outcome = sent;
                }
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                self.send_handed(&mut core.0);
                drop(publishing);
                drop(core);
                outcome
            },
            |_| {
                self.count_unsent_drop();
                Err(FanoutError::NoRoom)
            },
        )
    }

    /// Send `put` to each face whose link is up and to each group the session joined, but the
    /// faces in `skip`. Each face is sent the put, and one a face's link could not have carried is
    /// the one that is reported; a face whose link is down is skipped, as a send over it would.
    /// The face being sent to is marked as the one this publish holds ([`SendingOn`]) for as long
    /// as its send takes. What a handed leg is sent by, its key named afresh, as the session was
    /// let go of since the leg was handed; a build that hands none has none.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    fn fan_out(
        &self,
        core: &mut Core<L, C, Abi>,
        put: &Publication<'_>,
        skip: Option<&DroppedOn>,
    ) -> Result<usize, FanoutError> {
        // An empty key names nothing a link carries.
        let Some(leg) = Self::leg_of(core, put) else {
            return Err(FanoutError::ExceedsCapacity);
        };
        // A handed publish is one that may be dropped.
        let fan = Fan {
            skip,
            ..Fan::every(true)
        };
        self.fan_out_leg(core, put, &leg, fan, self.every_face())
    }

    /// `leg`, the leg `put` is sent each link by (`Self::leg_of`), sent as `fan` says: on a
    /// session whose transport is its group, to that group alone; otherwise to the faces
    /// (`Self::send_on_links`), then to each group beside them, which a pass after a wait for a
    /// face's room sends nothing, its first pass having sent every group.
    // Inlined whole: a put's leg sends through it in its own body, with no call added.
    #[cfg(not(wz_face_places))]
    #[inline(always)]
    fn fan_out_leg(
        &self,
        core: &mut Core<L, C, Abi>,
        put: &Publication<'_>,
        leg: &LinkLeg<'_>,
        fan: Fan<'_>,
        tx: LinkTxOf<'_, C, L>,
    ) -> Result<usize, FanoutError> {
        // A session whose transport is its group has no link to send the put on: the put is the
        // group's one write, on the group whose face lies at its fixed place.
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        if !core.engine.config.groups.is_empty() {
            let group_put = Self::group_put(put, leg.send);
            return self.put_on_group_rows_held(core, group_put, leg.reach, fan.skip);
        }
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let (skip, groups) = (fan.skip, fan.again.is_none());
        let outcome = self.send_on_links(core, leg, fan, tx);
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        if groups {
            if let sent @ Err(_) =
                self.put_on_group_rows_held(core, Self::group_put(put, leg.send), leg.reach, skip)
            {
                return sent;
            }
        }
        #[cfg(not(all(feature = "group", feature = "multicast-beside-unicast")))]
        let _ = put;
        outcome
    }

    /// The put `put` as each link is sent it ([`LinkLeg`]), read off the session's tables:
    /// `None` for a key that names nothing a link carries.
    fn leg_of<'p>(core: &Core<L, C, Abi>, put: &Publication<'p>) -> Option<LinkLeg<'p>> {
        let Publication {
            keyexpr,
            wire,
            payload,
            kind,
            meta,
            send,
            head,
            shm,
            #[cfg(not(wz_face_places))]
            reach,
        } = *put;
        // The key as the session's tables name it, by the declaration the ABI named it by while
        // that declaration stands, and whole otherwise. A plain put of a publisher, with options
        // or none, is written from the head its plain way wrote, which the put's decision read:
        // each link's send takes the head where the link names the key by the head's declaration
        // and the put is a plain Put carrying the head's QoS, and the parts otherwise.
        let named = tables(&core.session.app).named_at(keyexpr, wire.declared())?;
        Some(LinkLeg {
            named,
            payload,
            kind,
            meta,
            send,
            head,
            planned: false,
            shm,
            #[cfg(not(wz_face_places))]
            reach,
        })
    }

    /// The publication `put` as each group is sent it, riding as `send` says.
    #[cfg(all(feature = "group", not(wz_face_places)))]
    fn group_put<'p>(
        put: &Publication<'p>,
        send: wz_session_core::session_actions::SendAs,
    ) -> GroupPut<'p> {
        let Publication {
            keyexpr,
            wire,
            payload,
            kind,
            meta,
            shm,
            ..
        } = *put;
        GroupPut {
            keyexpr,
            wire,
            payload,
            kind,
            meta,
            reliable: send.reliable,
            priority: send.priority,
            shm,
        }
    }

    /// A blocking publish's leg on the one face `tx` holds alone, whose wire is `alone`
    /// (`Self::put_leg`): the key named and the groups sent under `core`, which is let go of
    /// before the face is sent the put, so the send is made with that face's send place held and
    /// nothing of the session, its want of room answered as the hold of that place named it on the
    /// link (`Self::on_dial_unheld`). The face is sent it while the session's record of it is up,
    /// as a fan-out sends only the faces that are. A bare put's first at a send epoch (`plan`, its
    /// put and the epoch) plans its way under `core`, with the key its leg named, before the
    /// session is let go of.
    #[cfg(not(wz_face_places))]
    #[inline(never)]
    fn publish_alone(
        &self,
        core: LiveCore<'_, L, C, Abi>,
        put: &Publication<'_>,
        alone: &WireOf<C, L>,
        tx: LinkTxOf<'_, C, L>,
        plan: Option<(&PutOn<'_>, u64)>,
    ) -> Result<usize, FanoutError> {
        let Some(leg) = Self::leg_of(&core.0, put) else {
            return Err(FanoutError::ExceedsCapacity);
        };
        if let Some((filtered, epoch)) = plan {
            Self::keep_plan(&core.0, filtered, epoch, leg.named, tx);
        }
        let up = Self::up_alone(&core.0, tx, leg.reach);
        // Each group is sent the put where the put's reach takes it (`Reach::groups`), where groups
        // lie beside the links: a session whose transport is its links holds no group.
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let groups =
            self.put_on_group_rows_held(&core.0, Self::group_put(put, leg.send), leg.reach, None);
        drop(core);
        // What the publish came to before the leg: the groups' failure, where groups lie beside
        // the links.
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let outcome = groups.and(Ok(0));
        #[cfg(not(all(feature = "group", feature = "multicast-beside-unicast")))]
        let outcome = Ok(0);
        self.send_leg_alone(&leg, alone, up, outcome)
    }

    /// What a leg sent with nothing of the session held reads of the session first: whether the
    /// link `tx` holds is up and one `reach` takes the put to, as a fan-out sends only the faces
    /// that are.
    #[cfg(not(wz_face_places))]
    fn up_alone(core: &Core<L, C, Abi>, tx: LinkTxOf<'_, C, L>, reach: Reach<'_>) -> bool {
        core.up_wires_on(reach).any(|(_, link)| tx.reaches(&link))
    }

    /// Send `leg` over `alone`, the one link a leg holds, with nothing of the session held, as
    /// the caller's own send (`Self::publish_alone`, `Self::put_on_faces`): nothing when the link
    /// was not `up`. The send asks its link for room as the hold of the face's place named it
    /// (`Self::on_dial_unheld`); a put whose faces' legs are each sent apart and that may not be
    /// dropped is sent by passes of its own (`Self::legs_unheld`). `outcome` is what the publish
    /// came to before the leg, which a failed send replaces.
    fn send_leg_alone(
        &self,
        leg: &LinkLeg<'_>,
        alone: &WireOf<C, L>,
        up: bool,
        mut outcome: Result<usize, FanoutError>,
    ) -> Result<usize, FanoutError> {
        if up {
            self.send_alone(leg, alone, FaceSend::Send, &mut outcome);
        }
        outcome
    }

    /// Send `leg` over `alone` as `how` says, with nothing of the session held, the failure kept
    /// in `outcome`: whether the link had no room for a send that waits for none.
    fn send_alone(
        &self,
        leg: &LinkLeg<'_>,
        alone: &WireOf<C, L>,
        how: FaceSend,
        outcome: &mut Result<usize, FanoutError>,
    ) -> bool {
        let sent = leg.send_to(&alone.actions, how);
        #[cfg(test)]
        if sent.planned {
            self.takes.planned.fetch_add(1, Ordering::Relaxed);
        }
        if sent.outcome.is_err() {
            *outcome = sent.outcome;
        }
        sent.stop
    }

    /// Send `leg` to the session's links as `fan` says, each face marked as the session's holder's
    /// send on it while it is sent (`SendingOn`), as every put the session sends to its links is, a
    /// plain one through a write filter among them. A link that does not take the plain form (one
    /// that rewrites the keys the session originates) is sent the owned message in its place, so
    /// each link answers for itself. A face whose link had no room for a send that waits for none
    /// is put in the pass's set (`Fan::no_room`), and the faces after it are sent the put as ever.
    // Out of line: the publish and the put through a write filter send through this one body.
    #[cfg(not(wz_face_places))]
    #[inline(never)]
    fn send_on_links(
        &self,
        core: &Core<L, C, Abi>,
        leg: &LinkLeg<'_>,
        mut fan: Fan<'_>,
        tx: LinkTxOf<'_, C, L>,
    ) -> Result<usize, FanoutError> {
        let mut outcome = Ok(0);
        #[cfg(not(all(wz_one_lock, any(feature = "listen", feature = "group"))))]
        let _ = fan.skip;
        // A face a blocking send waits on for its room, with the session let go of, is passed over
        // by a droppable put, as each face's leg is where the places are held apart: the room the
        // wait is for is not given to the droppable send that happens to look first.
        #[cfg(wz_one_lock)]
        let mut behind = BehindWaiters::new(fan.droppable, self.wait_before_drop_us);
        #[cfg(not(wz_one_lock))]
        let _ = fan.droppable;
        // A put goes to the faces its reach takes it to alone (`Reach::face`).
        for (at, wire) in core.up_wires_on(leg.reach) {
            // A publish's leg held for one face goes to that face alone.
            if !tx.reaches(&wire) {
                continue;
            }
            // A pass after a wait for room goes to the faces the pass before found none on alone.
            if fan.again.is_some_and(|again| !again.contains(at)) {
                continue;
            }
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            if fan
                .skip
                .is_some_and(|dropped| self.rooms.skips(dropped, at))
            {
                continue;
            }
            #[cfg(wz_one_lock)]
            if behind.drops(&self.rooms, self.held_drop, at) {
                continue;
            }
            let place = mark_of_place(at);
            let _sending = SendingOn::enter(&self.sending_on, Holder::Sending(place));
            #[cfg(all(test, feature = "std"))]
            self.takes.face_marks.fetch_add(1, Ordering::Relaxed);
            // A link not lent to the put skips it, as a link that is down does.
            let Some(sent) = publish_through(&wire, tx, leg, fan.how) else {
                continue;
            };
            #[cfg(test)]
            if sent.planned {
                self.takes.planned.fetch_add(1, Ordering::Relaxed);
            }
            if sent.outcome.is_err() {
                outcome = sent.outcome;
            }
            // Only a send that waits for no room finds none, and its pass waits for that face's.
            if sent.stop {
                if let Some(no_room) = fan.no_room.as_deref_mut() {
                    no_room.insert(at);
                }
            }
        }
        // A put so dropped is counted once and its caller told as its profile says. A publish
        // handed to the session, which names the faces it was dropped on (`skip`), was counted
        // when it was handed and has no caller left to tell.
        #[cfg(wz_one_lock)]
        if let Some(told) = behind.dropped() {
            if fan.skip.is_none() {
                self.count_unsent_drop();
                if told && outcome.is_ok() {
                    outcome = Err(FanoutError::HeldConduit);
                }
            }
        }
        outcome
    }

    /// How a dropped put names its key to the holder that sends it: its caller's text, or the write
    /// filter whose row names it, which that holder reads under its take, as the dropping thread
    /// holds none.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    fn handed_key<'p>(put: &PutOn<'p>) -> wz_session_core::handed::HandedKey<'p> {
        match put.named {
            PutNamed::Given { keyexpr, .. } => wz_session_core::handed::HandedKey::Text(keyexpr),
            PutNamed::Row(filter) => wz_session_core::handed::HandedKey::Filter(filter),
        }
    }

    /// Owe the publish of `payload` on `key` (its text, or the write filter whose row names it,
    /// read back by the holder that sends it) with `opts` to the session's faces it was not
    /// dropped on (`dropped_on`): it is kept in a place the session took at open and sent by
    /// whoever next holds the session for a publish or a read, ahead of what that holder sends, and
    /// here at once when the session is free by now. Past the publishes of its priority the session
    /// keeps at most, or with no place for it, it is dropped on the other faces too, as a message
    /// that finds its queue full is, and counted as the one drop it already is.
    // Out of line: the copy of a dropped publish is taken only when a holder drops it.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    #[inline(never)]
    fn hand_off(
        &self,
        key: wz_session_core::handed::HandedKey<'_>,
        payload: &[u8],
        opts: &PublishOptions<'_>,
        dropped_on: DroppedOn,
    ) {
        {
            let mut handed = self.handed();
            if handed.keep_within(&self.handed_limits, key, payload, opts, dropped_on) {
                self.owed.store(true, Ordering::SeqCst);
            }
        }
        // The holder may have let go of the session since the publish found it held, with
        // nobody left to send what was handed.
        if let Some(mut core) = self.core.try_lock() {
            if !self.closed.load(Ordering::Acquire) {
                self.send_handed(&mut core.0);
            }
        }
    }

    /// Send what was handed to the session ([`Self::hand_off`]), in the order it was handed, each
    /// publish to the faces it was not dropped on.
    // Out of line: four sends of a publish and of its hand-off ask it, each a copy inlined.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    #[inline(never)]
    fn send_handed(&self, core: &mut Core<L, C, Abi>) {
        if self.owed.load(Ordering::SeqCst) {
            self.send_handed_now(core);
        }
    }

    /// [`Self::send_handed`] by a read, which holds nothing of the session: the session taken only
    /// where a publish is owed, so a read that finds none owed takes nothing for it.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    pub(super) fn send_handed_owed(&self) {
        if self.owed.load(Ordering::SeqCst) {
            if let Some(mut core) = self.live() {
                self.send_handed_now(&mut core.0);
            }
        }
    }

    /// [`Self::send_handed`], looking at the table under its lock whatever `owed` says. Each publish is taken out under the table's lock, sent with the lock let go, since a
    /// send may wait for room and a publish that finds the session held must not wait behind it,
    /// and given back under the lock, so its place is free for the next. It is sent by its whole
    /// key, which holds no declaration the session might retract meanwhile, or, when its write
    /// filter names it, as the filter's row names it, whose declaration stands while the row does.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    fn send_handed_now(&self, core: &mut Core<L, C, Abi>) {
        let whole = WireKey::literal();
        loop {
            // The empty table almost every step finds returns under the lock, before a leg's
            // place exists: an `Option` of a leg carried out of the block is a copy of a whole
            // leg, made even when it holds none.
            let leg = {
                let mut handed = self.handed();
                let Some(leg) = handed.take_first() else {
                    self.owed.store(false, Ordering::SeqCst);
                    return;
                };
                leg
            };
            // A publish its write filter names was judged by that filter's verdict as the thread
            // that dropped it read it (`Self::dropped_filter`), once, as zenoh-pico's put reads
            // its filter once before it writes. It is named by the filter's row, read under this
            // take; one whose filter went since is its entity's no more, and is sent nowhere.
            let named = match leg.filter() {
                Some(filter) => Self::filter_row(core, Some(filter)).map(|row| {
                    // SAFETY: the row stands across the send, made under the take that read it.
                    unsafe { Self::row_key(core, row) }
                }),
                None => Some(PutKey {
                    keyexpr: leg.keyexpr(),
                    wire: PutWire::Given(&whole),
                    matching: None,
                    links: RowLinks::ANY,
                    node: None,
                }),
            };
            if let Some(named) = named {
                let opts = leg.options();
                let meta = opts.push_metadata();
                // The caller was answered when the publish was kept.
                let _ = self.fan_out(
                    core,
                    &Publication {
                        keyexpr: named.keyexpr,
                        wire: named.wire.get(),
                        payload: leg.payload(),
                        kind: opts.kind,
                        meta: &meta,
                        send: wz_session_core::session_actions::SendAs {
                            reliable: opts.reliable_bool(),
                            express: meta.is_express(),
                            priority: opts.priority_band(),
                        },
                        head: None,
                        shm: InShm::default(),
                        reach: Reach::new(
                            link_sets::of_put(
                                link_sets::of_set(link_sets::of_publish(&opts)),
                                named.links,
                            ),
                            named.matching,
                        )
                        .of_row(named.node)
                        .of_publish(&opts),
                    },
                    Some(leg.dropped_on()),
                );
            }
            self.handed().give_back(leg);
        }
    }

    /// The table of handed publishes, held.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    fn handed(&self) -> MutexGuard<'_, HandedTable> {
        #[cfg(test)]
        self.takes.handed.fetch_add(1, Ordering::Relaxed);
        lock(&self.handed)
    }

    /// End the get `get` names, as its token's cancellation does: marked cancelled and retired under
    /// the session's lock, what it held back going with it and nothing of it handed out after, its
    /// legs forgotten on every face, and its row dropped with no lock held, or waited for while a
    /// call of it runs, so a token's `cancel` returns with no call of its callback running or to
    /// come, whether or not the session is stepped, as zenoh's cancellation token waits for its
    /// callbacks. Nothing for a get that ended and went, whose row's generation no longer names
    /// it, nor once the close let go of the session, which retired it; a session a step ended
    /// holds its gets until then, and ends one here as a live one does ([`Self::ending_gets`]).
    // The one retirement of the gets, of one get as of many (`Self::retire_gets_by`).
    #[cfg(feature = "query")]
    #[inline(always)]
    fn cancel_get(&self, get: PendingGetHandle) {
        self.retire_gets_by(GetsEnder::One(get), self.joins());
    }

    /// End the gets `ender` picks, one walk of the tables carried across the holds of the
    /// session, each get ended one at a time: marked with `ender`'s end and retired under the
    /// session's lock, and its row dropped with no lock held, or, while a call of it runs, waited
    /// for where `joins` (as zenoh-pico's close waits for the callbacks in flight) or left to the
    /// call that ends last. Out of line: a token's cancellation of its one get, an owner's
    /// cancellation and the close end their gets through this one body.
    #[cfg(feature = "query")]
    #[inline(never)]
    fn retire_gets_by(&self, ender: GetsEnder, joins: bool) {
        let end = match ender {
            GetsEnder::Owner(_) | GetsEnder::One(_) => wz_capi_port::GetOutcome::Cancelled,
            GetsEnder::Close => wz_capi_port::GetOutcome::Closed,
        };
        let mut cursor = 0;
        let mut next = |hand: Dispatch<'_, FaceRec<C, L, Abi>, Abi>| match ender {
            // One get, named by its handle: read once, with no walk of the table.
            GetsEnder::One(get) => {
                if core::mem::replace(&mut cursor, 1) != 0 {
                    return None;
                }
                cancel_get_in(hand, get, joins).map(|(retired, joined)| (get, retired, joined))
            }
            GetsEnder::Owner(_) | GetsEnder::Close => cancel_next_get(
                hand,
                &mut cursor,
                |row| match ender {
                    GetsEnder::Owner(owner) => row.owned_by(owner),
                    GetsEnder::One(_) | GetsEnder::Close => true,
                },
                end,
                joins,
            ),
        };
        loop {
            // The close has let go of the session already, which no other hold reaches.
            let ended = match ender {
                GetsEnder::Owner(_) | GetsEnder::One(_) => self.ending_gets(&mut next),
                GetsEnder::Close => next(self.core.lock_called().0.hand()),
            };
            let Some((handle, retired, joined)) = ended else {
                break;
            };
            match retired {
                Removal::Taken(callback) => drop(callback),
                // Unjoined, the call that ends last lets the row go.
                Removal::AfterCalls => self.let_go_when_joined(joined, |tables| {
                    tables
                        .release_get(handle)
                        .map(CoopGet::<Abi>::into_callback)
                }),
            }
        }
    }

    /// Make `call`, begun on a get's row under the session's lock, with no lock held, in either
    /// form: hand it `reply`, then end it ([`Self::end_get_call`]). A callback that steps the
    /// session inside the call hands out nothing itself; the delivery the caller is inside of, or
    /// enters after, does.
    #[cfg(feature = "query")]
    fn make_get_call(&self, call: GetCall<Abi::Reply>, reply: &ReplyRef<'_>) {
        self.deliveries.within(|_| call.hand(reply));
        self.end_get_call(call);
    }

    /// End `call`, made of a get's row: a get retired while it ran, whose last call it was, is let
    /// go of here, with no lock held, as a Push's walk lets a subscriber's go (`pinned`).
    #[cfg(feature = "query")]
    fn end_get_call(&self, call: GetCall<Abi::Reply>) {
        self.get_call_ended(call.end());
    }

    /// Act on how a call of a row of the one table of entities ended ([`CallEnd`]), with no lock
    /// held: the last call of a row retired with no undeclaration waiting lets it go, found by
    /// where it lies, its callback dropped after the lock; the last call of one an undeclaration
    /// waits for wakes it. The one end of every kind's call, as zenoh-pico's last drop of a
    /// subscription's record frees it (`vendor/zenoh-pico/src/session/subscription.c` @
    /// `_z_subscription_rc_drop(sub);`). Where the round is kept, its delivery's walk lets the
    /// rows go instead.
    fn entity_call_ended(&self, end: CallEnd) {
        self.call_ended(end, |tables, at| tables.release_entity_over(at));
    }

    /// [`Self::entity_call_ended`] for a call of a get's row.
    #[cfg(feature = "query")]
    fn get_call_ended(&self, end: CallEnd) {
        self.call_ended(end, |tables, at| {
            tables
                .release_get_over(at)
                .map(CoopGet::<Abi>::into_callback)
        });
    }

    /// The work of [`Self::entity_call_ended`] and its kin, `take` giving the row back by its place.
    #[inline(always)]
    fn call_ended<R>(
        &self,
        end: CallEnd,
        take: impl FnOnce(&mut CoopTables<Abi>, NonNull<u8>) -> Option<R>,
    ) {
        match end {
            CallEnd::Running => {}
            CallEnd::LetGo(at) => self.let_go_over(at, take),
            // Read after the call's end, with no lock held: the undeclaration that waits reads no
            // call running once told. With one thread no undeclaration waits on a call.
            CallEnd::Joined => {
                #[cfg(feature = "threads")]
                self.deliveries.tell_let_go();
            }
        }
    }

    /// Let go of the row that lies at `at`, its last call ended ([`CallEnd::LetGo`]), by `take`
    /// under the session's lock, and drop it after the lock.
    // One body per kind: each place a call of a row ends would carry the lock, the take and the
    // drop of that kind's row, where the call that ends is rarely the last. Not held out of line:
    // a build where one place ends a kind's calls keeps that body in line at it, as its only use.
    fn let_go_over<R>(
        &self,
        at: NonNull<u8>,
        take: impl FnOnce(&mut CoopTables<Abi>, NonNull<u8>) -> Option<R>,
    ) {
        // Counted as under way until it is dropped, for an undeclaration after the close that
        // waits for the row (`Self::undeclare_row`).
        let row = {
            let mut guard = self.core.lock();
            take(tables_mut(&mut guard.0.session.app), at)
                .map(|row| (row, self.releases().releasing()))
        };
        // The program's drop runs with no lock held.
        drop(row);
        #[cfg(feature = "threads")]
        self.deliveries.tell_let_go();
    }

    /// Undeclare the write filter `filter` once no matching listener is declared on it
    /// (`Core::unwatch_filter`): `None` when the tables held no such filter, `Some(None)` once it
    /// went, and the listener still declared on it, which goes first, as an entity's
    /// undeclaration, while one is.
    // Out of line: the port's undeclaration of a filter is a loop over this call.
    #[inline(never)]
    fn unwatch(&self, filter: WriteFilterHandle) -> Option<Option<MatchingListenerHandle>> {
        match self.planned(|core, legs| core.unwatch_filter(filter, legs)) {
            Some(gone) => gone,
            // On a session a step ended the filter goes all the same ([`Self::unreleased`]),
            // through the same body by legs that tell no one (`Legs::untold`), the declaration
            // it held given back with it, as zenoh-pico's filter drops its listeners' callbacks
            // with it whatever its session
            // (`vendor/zenoh-pico/src/net/filtering.c` @
            // `_z_write_filter_ctx_remove_callbacks(_Z_RC_IN_VAL(&filter->ctx));`).
            None => self.unreleased().and_then(|mut core| {
                core.0
                    .unwatch_filter(filter, &mut Legs::untold(self.unheld_tx()))
            }),
        }
    }

    /// Declare the entity `order` names on `keyexpr`, of any kind, its key named on the wire as
    /// the order's says and its retraction as `retraction` does: the one body of every kind's
    /// declaration, a write filter's too. A closed session declares nothing and takes no id. The tables admit the row,
    /// numbered by the id they hand out next, before anything is sent: a full table, a key the
    /// session cannot hold or no id left refuses it, and what the program handed goes back with
    /// the refusal, let go of after the session's lock. The row holds the key expression
    /// declarations its key and its retraction name while it stands. Each link and group is told
    /// the entity from its row; a liveliness subscriber is told as its Interest instead, at once
    /// without history, and with history once it was handed the tokens the session knows. A write
    /// filter is told as its Interest, at its place in the replay's order whether it asks or not,
    /// and each group that a write filter asks is asked by the id the filter spent. `unmade` is
    /// the order, `Some` as each kind's call hands it; `None` declares nothing.
    // Out of line: the port's declarations of every kind are this one call.
    #[inline(never)]
    fn declare_row(
        &self,
        keyexpr: &str,
        retraction: Retraction,
        // The links the entity is limited to: its row keeps them, and only the faces they admit
        // are told it, and no group but where they reach the groups (`link_sets`).
        links: LinkRestriction,
        // An `Option` handed whole, so the declaration takes the order where the caller made it
        // rather than copy it into one of its own: what it does not take into a row, and what the
        // tables refuse, is let go of after the lock, as is a token's key, which its row does not
        // keep.
        mut unmade: Option<RowOrder<'_, Abi>>,
    ) -> Result<Declared<EntityRow>, Declined> {
        // A close that has begun takes no new row, though the session is not marked closed until
        // the read task has stopped: the order goes back with the refusal, before anything of the
        // session is taken.
        if self.is_closing() {
            return Err(Declined::Closed);
        }
        // Read before the order is taken: a declaration a listener counts delivers after the lock.
        let counted = unmade
            .as_ref()
            .is_some_and(|order| self.counted_locally(order.table()));
        // What a refused declaration hands back, the program's callback among it, and the row of
        // one that failed whole once made: let go of after the lock.
        let mut refused = None;
        // A token's key the ABI named it by, which the token's row does not keep: held to the end
        // of the call, past the lock, as what a key keeps may re-enter the session as it goes.
        #[cfg(feature = "liveliness")]
        let mut unkept: Option<WireKey> = None;
        // Whether the declaration moved a matching listener's verdict, told once the lock is let go.
        let mut matched = false;
        // The row the declaration was made in, which a refusal at a plan's write takes back.
        let mut made = None;
        // The id of the session's own token this declares, told to its own liveliness subscribers
        // once the declaration stands, where the ABI tells them (`Self::hand_own_token`).
        #[cfg(feature = "liveliness-to-self")]
        let mut own_token: Option<u64> = None;
        // A subscriber's origin, which the router hosts it by once it stands (`Self::host_in_router`).
        #[cfg(feature = "router")]
        let hosted = match unmade.as_ref() {
            Some(RowOrder::Subscriber { origin, .. }) => Some(*origin),
            _ => None,
        };
        let declared = self.planned_whole(|core, legs| {
            // Taken once: the declaration runs once.
            let Some(order) = unmade.take() else {
                return Err(Declined::NoEntityId);
            };
            let wire = order.wire();
            let form = core
                .session
                .key_form(wire.declared(), retraction)
                .owning(tables(&core.session.app).own_at(wire.own_declared(), wire.hands_own()));
            // What a write filter asks the groups, read off its order before the order is taken
            // apart.
            #[cfg(feature = "group")]
            let mut filter_ask: Option<(FilterPlane, &WireKey)> = None;
            #[cfg(feature = "liveliness")]
            let asks_now = matches!(order, RowOrder::LivelinessSubscriber { history: false, .. });
            // Every kind is one ask of the tables' one declaration: the row's callback is made of
            // what the program handed and handed back with a refusal, let go of after the lock.
            let ask = match order {
                // The declaration states no choice about the timestamp, so a subscriber takes the
                // session's `entity-timestamp-opt-in`, as the policy the session was opened under
                // resolves it.
                RowOrder::Subscriber { wire, origin, sink } => EntityAsk::subscriber(
                    origin,
                    SubscriberRow::<Abi>::new(
                        wire.into_anchor(),
                        sink,
                        exposed_by(&core.engine.policy),
                    ),
                ),
                #[cfg(feature = "queryable")]
                RowOrder::Queryable {
                    wire,
                    origin,
                    complete,
                    history,
                    sink,
                } => EntityAsk::queryable(
                    origin,
                    complete,
                    history,
                    QueryableRow::<Abi>::new(wire.into_anchor(), sink),
                ),
                // The token's row holds the declaration its key is named by, so the key the ABI
                // named it by is not kept.
                #[cfg(feature = "liveliness")]
                RowOrder::Token { wire } => {
                    unkept = Some(wire);
                    EntityAsk::Token
                }
                #[cfg(feature = "liveliness")]
                RowOrder::LivelinessSubscriber {
                    wire,
                    history,
                    sink,
                } => EntityAsk::liveliness_subscriber(
                    history,
                    LivelinessRow::<Abi>::new(wire.into_anchor(), sink),
                ),
                // A full table, a plane at its own bound (a publisher's MAX_PUBLISHERS, a
                // querier's MAX_QUERIERS, in the one table lent for both), a key the session
                // cannot hold, or an Interest it cannot hold or number refuses the filter,
                // with nothing held, asked or numbered. Its row holds the declaration its key
                // is named by, so the entity keeps no hold of its key and lends it from the
                // row.
                RowOrder::WriteFilter {
                    wire,
                    plane,
                    ask,
                    count_local,
                    schema,
                } => {
                    // Under `write-filter-scope = off` no face and no group is asked: the
                    // deployment's peers declare nothing, and its writes are not held back for an
                    // answer. The filter still spends its id.
                    let asks = core.engine.policy.write_filter_scope() != WriteFilterScope::Off;
                    #[cfg(feature = "group")]
                    if asks {
                        filter_ask = Some((plane, wire));
                    }
                    #[cfg(not(feature = "group"))]
                    let _ = wire;
                    EntityAsk::WriteFilter {
                        plane: plane_of(plane),
                        count_local: counts_own(plane, count_local, &core.engine.policy),
                        ask: ask.filter(|_| asks).map(|form| InterestName {
                            mapping_id: form.mapping_id,
                            suffix: form.suffix,
                            aggregate: form.aggregate,
                        }),
                        schema,
                    }
                }
            };
            let links = link_sets::of_set(links);
            let declared = match tables_mut(&mut core.session.app)
                .declare_entity_on(keyexpr, form, ask, links)
            {
                Ok(declared) => declared,
                // What the program handed is let go of after the lock; a token's and a write
                // filter's refusal hands back nothing. A hold the refusal could not give back,
                // the last of its declaration, is let go of as a holder's last one goes: the
                // table lets the declaration go and the links are told it is retracted.
                Err(why) => {
                    let (prefix, named) = why.kept;
                    for kept in [prefix, named].into_iter().flatten() {
                        core.let_go_of_keyexpr(kept, legs);
                    }
                    refused = Some(why.callback);
                    return Err(Declined::from(why.why));
                }
            };
            let row = declared.row;
            // The key as the tables read it off the row they put it in: its text is the row's own,
            // which does not move while the row stands.
            let lent = lent_key(tables(&core.session.app), declared.key);
            #[cfg(feature = "liveliness")]
            let interest = row.table == DeclaredTable::LivelinessSubscribers;
            #[cfg(not(feature = "liveliness"))]
            let interest = false;
            // Each link is told it from the row, which names the key as the tables keep it, and
            // so is each group the session joined. A token is held before it is announced (its
            // row, which a peer's and a group member's Interest are answered from), so a member
            // that asks right after it hears the announcement finds it held.
            // A write filter asks each group for its members' declarations by the id it spent,
            // as the tokio engine's group is asked (`asks_for_filters`).
            #[cfg(feature = "group")]
            let ask = filter_ask.map(|(plane, wire)| group::FilterAsk {
                id: u64::from(declared.id),
                plane,
                keyexpr,
                names: wire.names_in(keyexpr),
            });
            #[cfg(not(feature = "group"))]
            let ask = None;
            if !interest && core.announce_whole(row, ask, legs) {
                // A client's one link refused it: the declaration fails whole, as zenoh-pico's
                // client takes back a subscription its one transport refused and answers the
                // refusal (`vendor/zenoh-pico/src/net/primitives.c` @
                // `_z_unregister_subscription(_Z_RC_IN_VAL(zn), _Z_SUBSCRIBER_KIND_SUBSCRIBER, &sp_s);`).
                // Its row goes as an undeclaration's does, nothing of the entity told, and the
                // program's callback is let go of after the lock.
                if let Some(taken) = core.remove_row(row, false, legs) {
                    refused = taken;
                }
                return Err(Declined::ExceedsCapacity);
            }
            made = Some(row);
            #[cfg(feature = "liveliness-to-self")]
            if row.table == DeclaredTable::Tokens && core.engine.config.liveliness_to_self.is_some()
            {
                own_token = Some(u64::from(declared.id));
            }
            #[cfg(feature = "liveliness")]
            if let Some(handle) = row.handle().filter(|_| interest && asks_now) {
                core.ask_liveliness_subscriber(handle, legs);
            }
            // A matching listener that counts the session's own entities of its kind may now
            // match: it is told, outside the lock.
            if self.counted_locally(row.table) {
                matched = self.read_matching(core);
            }
            Ok(Declared {
                id: entity_row(row),
                key: lent,
            })
        });
        drop(unmade);
        drop(refused);
        let (declared, refused_at_write) = match declared {
            Some((Ok(declared), refused_at_write)) => (declared, refused_at_write),
            Some((Err(why), _)) => return Err(why),
            None => return Err(Declined::Closed),
        };
        // A client's one link refused it at the plan's write, after the lock: it fails whole, as one
        // refused under the lock does, taken back as an undeclaration, which tells each destination
        // the decision told it, a group among them, its retraction, and lets its callback go.
        if let (true, Some(row)) = (refused_at_write, made) {
            self.undeclare_row(row);
            return Err(Declined::ExceedsCapacity);
        }
        #[cfg(feature = "router")]
        if let (Some(origin), Some(row)) = (hosted, made) {
            self.host_in_router(row, keyexpr, origin);
        }
        #[cfg(feature = "liveliness-to-self")]
        if let Some(token_id) = own_token {
            self.hand_own_token(LivelinessSample {
                kind: LivelinessSampleKind::Put,
                keyexpr,
                token_id,
            });
        }
        if counted {
            self.tell_matching(matched);
        }
        Ok(declared)
    }

    /// Declare a write filter on `filter`'s key, its entity limited to `links`: one row of the
    /// tables, which keeps the set from the declaration, so its Interest is told to the faces and
    /// the groups the set admits alone, and its writes go by it. Its Interest's end names no key:
    /// its id alone does.
    fn declare_filter_on(
        &self,
        filter: wz_capi_port::FilterOrder<'_>,
        links: LinkRestriction,
    ) -> Result<Declared<FilterId>, Declined> {
        let wz_capi_port::FilterOrder {
            plane,
            keyexpr,
            wire,
            ask,
            count_local,
            schema,
        } = filter;
        if !counts(plane) {
            return Err(Declined::NotBuilt);
        }
        let declared = self.declare_row(
            keyexpr,
            Retraction::ById,
            links,
            Some(RowOrder::WriteFilter {
                wire,
                plane,
                ask,
                count_local,
                schema,
            }),
        )?;
        // The row is the filter's: its id is the handle's bits, as `Handle::to_word` makes it.
        Ok(Declared {
            id: row_id_of(declared.id),
            key: declared.key,
        })
    }

    /// Undeclare the entity `row` names, of any kind, its kind read off its table: the one body
    /// of every kind's undeclaration. Its row goes from the tables under the lock, each link and
    /// group is told its retraction and those of the key expression declarations it held last,
    /// and the row, with the program's callback, is let go of after the lock. One a call of which
    /// runs is let go of by the call that ends last, which this waits for (P11): after its last
    /// call has returned and its row was dropped. A thread that delivers now returns at once: the
    /// call that runs may be its own, below it on its stack (a callback that undeclares its own
    /// entity), whose end lets the row go as the delivery it is inside of ends.
    ///
    /// On a session a step ended the row goes all the same, with nothing told ([`Self::unreleased`]):
    /// zenoh-pico unregisters a subscriber and a queryable whatever their retraction's send answered
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_unregister_subscription(zn, _Z_SUBSCRIBER_KIND_SUBSCRIBER, &s);`;
    /// `vendor/zenoh-pico/src/net/primitives.c` @ `_z_unregister_session_queryable(zn, &q);`), its closure dropped with the last hold of its
    /// record (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_rc_drop(sub);`),
    /// and takes a token out before it sends (`vendor/zenoh-pico/src/net/liveliness.c` @
    /// `ke = _z_declared_keyexpr_intmap_extract(&zn->_local_tokens, token->_id);`). Its liveliness
    /// subscriber alone returns at a failed send before it unregisters
    /// (`vendor/zenoh-pico/src/net/liveliness.c` @ `_Z_ERROR_RETURN(_Z_ERR_TRANSPORT_TX_FAILED);`),
    /// leaving its closure to the close; here it goes as every other kind's does.
    ///
    /// A row the close let go of, or is letting go of, is waited for as one undeclared here: the
    /// call returns once the row's last call has returned and its callback was let go of, and
    /// answers [`wz_capi_port::Retraction::Closed`] (at once inside a callback, as above).
    // Out of line: the port's undeclarations of every kind are this one call.
    #[inline(never)]
    fn undeclare_row(&self, row: DeclaredRow) -> wz_capi_port::Retraction {
        // The router hands the row nothing more once it no longer hosts it.
        #[cfg(feature = "router")]
        self.unhost_in_router(row);
        let joins = self.joins();
        // Whether the undeclaration moved a matching listener's verdict, told once the lock is let
        // go.
        let mut matched = false;
        // The session's own token this retracts, by id and key, told to its own liveliness
        // subscribers once the lock is let go where the ABI tells them (`Self::hand_own_token`).
        #[cfg(feature = "liveliness-to-self")]
        let mut own_token: Option<u64> = None;
        #[cfg(feature = "liveliness-to-self")]
        let mut own_key =
            wz_session_core::bounded::PlacedText::<{ caps::MAX_KEYEXPR_BYTES }>::new();
        // What the tables found of the row, `None` for no row: on an open session, or on one a
        // step ended, which the program's close has not let go of yet. `None` whole once it has.
        let found = match self.planned(|core, legs| {
            #[cfg(feature = "liveliness-to-self")]
            if core.engine.config.liveliness_to_self.is_some() {
                let token = row
                    .handle()
                    .and_then(|handle| tables(&core.session.app).tokens().get(handle));
                // A key past the buffer's bound is no token's: none is held.
                if let Some(token) =
                    token.filter(|token| own_key.push_str(token.key().as_str()).is_ok())
                {
                    own_token = Some(u64::from(token.id()));
                }
            }
            let removed = core.take_entity(row, joins, legs);
            // A row that stood in no slot changed nothing more; a listener that counted one that
            // did may now match no more.
            if removed.is_some() && self.counted_locally(row.table) {
                matched = self.read_matching(core);
            }
            removed
        }) {
            Some(undeclared) => Some(undeclared),
            // On a session a step ended the row goes all the same, through the same body, through
            // legs that tell no one.
            None => self.unreleased().map(|mut core| {
                core.0
                    .take_entity(row, joins, &mut Legs::untold(self.unheld_tx()))
            }),
        };
        let retraction = match found {
            Some(Some((Some(taken), _))) => {
                drop(taken);
                wz_capi_port::Retraction::Retracted
            }
            Some(Some((None, joined))) => {
                self.let_go_when_joined(joined, |tables| tables.release_entity(row));
                wz_capi_port::Retraction::Retracted
            }
            Some(None) => wz_capi_port::Retraction::Unknown,
            // The close took the session's rows: this one is out of its table once the close's walk
            // reached it, and let go of once its last call ended. Out of its table, the row is
            // dropped by whoever took it, after the lock: settled, no drop is under way.
            None => {
                self.join(&mut || {
                    let still_held = {
                        let guard = self.core.lock_called();
                        tables(&guard.0.session.app).holds_row(row)
                    };
                    still_held || !self.releases().settled()
                });
                wz_capi_port::Retraction::Closed
            }
        };
        #[cfg(feature = "liveliness-to-self")]
        if let Some(token_id) = own_token {
            self.hand_own_token(LivelinessSample {
                kind: LivelinessSampleKind::Delete,
                keyexpr: own_key.as_str(),
                token_id,
            });
        }
        if self.counted_locally(row.table) {
            self.tell_matching(matched);
        }
        retraction
    }

    /// The drops under way of the rows taken out of their tables, which an undeclaration after the
    /// close waits for ([`Self::undeclare_row`]).
    fn releases(&self) -> &RowReleases {
        &self.releases
    }

    /// Whether an operation's hold says now, before any send, that no send through it reaches a
    /// link ([`lends_no_link`]); `None` once the session is closed.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn hold_lends_no_link(&self) -> Option<bool> {
        self.as_an_operation(|_, tx| lends_no_link(tx))
    }

    /// Whether the legs an undeclaration on a session a step ended tells through
    /// (`Legs::untold`) say, before any send, that no send through them reaches a link.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn untold_lends_no_link(&self) -> bool {
        Legs::<C, L, Abi>::untold(self.unheld_tx()).lends_no_link()
    }

    /// The row of the liveliness subscriber the wire numbers `id`, for a test whose callback
    /// retracts its own subscriber before the declaration has answered its row.
    #[cfg(all(test, feature = "std", feature = "liveliness"))]
    pub(crate) fn liveliness_subscriber_numbered(&self, id: EntityId) -> Option<EntityRow> {
        let guard = self.live()?;
        let found = tables(&guard.0.session.app)
            .liveliness_subscribers()
            .iter()
            .find(|(_, row)| row.id() == id)
            .map(|(handle, _)| handle);
        found.map(|handle| entity_row(DeclaredRow::of(handle)))
    }

    /// Whether an undeclaration made on this thread now waits for the calls of its row that run
    /// (C3): only where calls run on other threads, and only on a thread no call of the session
    /// runs on, as a call that runs there is below the undeclaration on its own stack and would be
    /// waited on for good (C3a). Read before the session's lock is taken. With one thread every
    /// call in flight is this thread's own, so none is waited for.
    #[inline(always)]
    fn joins(&self) -> bool {
        #[cfg(feature = "threads")]
        {
            !self.deliveries.delivers_here()
        }
        #[cfg(not(feature = "threads"))]
        {
            false
        }
    }

    /// The one join of every wait on a call in flight (D1.6): return once `held` answers `false`,
    /// asked with no lock of the session held, and again each time something a wait waits on is
    /// let go of (`Deliveries::tell_let_go`): a row's last call, a periodic job's run, a row the
    /// close took. At once on a thread that delivers for the session now, as the call waited for
    /// may be below on its own stack (C3a), and where every call runs on the caller's thread.
    // Out of line: every wait of the session's calls is this one body.
    #[inline(never)]
    fn join(&self, held: &mut dyn FnMut() -> bool) {
        #[cfg(feature = "threads")]
        if self.joins() {
            self.deliveries.wait_let_go(held);
        }
        #[cfg(not(feature = "threads"))]
        let _ = held;
    }

    /// The drop of a row the close took, counted as under way until it is dropped, after the
    /// lock, so an undeclaration of the row that waits reads it out of its table then
    /// ([`Self::undeclare_row`]).
    #[cfg(feature = "threads")]
    #[inline(always)]
    fn under_way(&self) -> wz_session_core::round::Releasing<'_> {
        self.releases().releasing()
    }

    /// See the build with threads: where every call runs on one thread no undeclaration waits
    /// ([`Self::join`]), so no drop is counted.
    #[cfg(not(feature = "threads"))]
    #[inline(always)]
    fn under_way(&self) {}

    /// Return once no let-go of the session is owed on another thread ([`Deliveries::owes`]): a
    /// get its deadline or its answer retired whose last call or drop still runs, a job's hold its
    /// runner still lets go of, a column's let-go deferred behind a delivery in flight. Joined as
    /// every wait on a call is ([`Self::join`]): at once inside a delivery, and where every call
    /// runs on one thread. It may wait for the let-goes of other entities too, never longer than
    /// the calls in flight on other threads they wait on.
    #[cfg(feature = "threads")]
    fn join_owed(&self) {
        self.join(&mut || self.deliveries.owes());
    }

    /// See the build with threads: every let-go runs on the one thread, before this is reached.
    #[cfg(not(feature = "threads"))]
    #[inline(always)]
    fn join_owed(&self) {}

    /// Return once the row an undeclaration joined has no call running ([`Self::join`]), then let
    /// it go with `take` under the session's lock and drop it after: the undeclaration returns
    /// after its row's calls and its callback's drop (P11), as zenoh-pico's undeclare waits on its
    /// row's sync group until no notifier is alive. Woken after the call that ends last
    /// ([`CallEnd::Joined`]); the row keeps its slot until `take` gives it back. Nothing where no
    /// join was said: the call that ends last lets the row go itself.
    #[cfg(feature = "threads")]
    fn let_go_when_joined<R>(
        &self,
        joined: Option<Joined>,
        take: impl FnOnce(&mut CoopTables<Abi>) -> Option<R>,
    ) {
        let Some(joined) = joined else {
            return;
        };
        self.join(&mut || joined.running());
        let row = {
            let mut guard = self.core.lock_called();
            take(tables_mut(&mut guard.0.session.app))
        };
        // The program's drop runs with no lock held.
        drop(row);
    }

    /// [`Self::let_go_when_joined`] where every call runs on one thread: no undeclaration joins.
    #[cfg(not(feature = "threads"))]
    #[inline(always)]
    fn let_go_when_joined<R>(
        &self,
        joined: Option<Joined>,
        _: impl FnOnce(&mut CoopTables<Abi>) -> Option<R>,
    ) {
        if let Some(joined) = joined {
            match joined {}
        }
    }

    /// Let go of the rows of the session's own declarations, which its close emptied: each row is
    /// taken out under the session's lock, and the row let go of after the lock, one at a time, so
    /// the last holder of a callback, a C program's `drop`, never runs under it. A row a call of
    /// which runs is let go of once the call ends, as an undeclaration waits for it
    /// ([`Self::undeclare_row`]). The kinds with a callback the build keeps are walked by one
    /// loop, the kind read off each table ([`CALLED_TABLES`]).
    fn let_go_of_rows(&self) {
        let joins = self.joins();
        for &table in CALLED_TABLES {
            loop {
                let undeclared = {
                    let mut guard = self.core.lock_called();
                    let tables = tables_mut(&mut guard.0.session.app);
                    let Some(row) = tables.slots_of(table).nth_live(0) else {
                        break;
                    };
                    let row = DeclaredRow { table, row };
                    let joined = joins.then(|| join_latch(tables.join_entity(row))).flatten();
                    tables.undeclare_row(row).map(|undeclared| {
                        let taken = undeclared.taken.map(|taken| (taken, self.under_way()));
                        (row, taken, joined)
                    })
                };
                match undeclared {
                    Some((_, Some((taken, _releasing)), _)) => {
                        drop(taken);
                        #[cfg(feature = "threads")]
                        drop(_releasing);
                        #[cfg(feature = "threads")]
                        self.deliveries.tell_let_go();
                    }
                    Some((row, None, joined)) => {
                        self.let_go_when_joined(joined, |tables| {
                            tables
                                .release_entity(row)
                                .map(|taken| (taken, self.under_way()))
                        });
                        #[cfg(feature = "threads")]
                        self.deliveries.tell_let_go();
                    }
                    None => {}
                }
            }
        }
    }

    /// Walk the column of `row` with `entry` under the session's lock, and hand on what the
    /// machine kept of the walk as the lock is let go of, `lent` handed where the walk kept its
    /// entry's place. One thread at a time hands a column's outs, each walk's in
    /// its turn: so what one walk kept is handed before the next walk's.
    #[cfg(feature = "advanced")]
    pub(super) fn walk_kept(
        &self,
        row: &SubscriberRow<Abi>,
        entry: wz_capi_port::column::Entry<'_>,
        lent: Option<&SampleRef<'_>>,
    ) {
        let Some(machine) = row.column() else {
            return;
        };
        #[cfg(feature = "threads")]
        let _handing = row.shown.handing();
        {
            let Some(held) = self.live() else {
                return;
            };
            let now_ms = held.0.engine.clock.now_us() / 1000;
            // SAFETY: under the session's lock, which serializes the walks of every column; the
            // column stays attached while its row stands.
            unsafe { machine.walk(entry, now_ms) };
        }
        // The hand-out calls the program's callbacks, so it runs as a delivery of the session, on
        // whichever thread walked the column: a wait of the session made inside one of them reads
        // it so.
        self.deliveries.within(|_| {
            // SAFETY: no lock of the session is held, and what is handed was kept by the walk
            // just made of this column.
            unsafe { machine.hand_out(lent) }
        });
    }

    /// `end` the gets under the hold a cancellation takes: the session's while it is live, else
    /// that of a session a step ended, whose gets stand, each holding the program's callback,
    /// until the program ends them or its close does ([`Self::unreleased`]), as zenoh-pico's
    /// cancellation and its querier's undeclaration unregister their pending queries whenever the
    /// program's close has not closed the session (`vendor/zenoh-pico/src/session/query.c` @
    /// `_z_unregister_pending_query(_Z_RC_IN_VAL(&s_rc), a->_qid);`, and
    /// `vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_unregister_pending_queries_from_querier(_Z_RC_IN_VAL(&s), querier->_id);`). `None`
    /// once the close let go of the session, which ended every get itself.
    #[cfg(feature = "query")]
    fn ending_gets<U>(
        &self,
        end: impl FnOnce(Dispatch<'_, FaceRec<C, L, Abi>, Abi>) -> Option<U>,
    ) -> Option<U> {
        self.live_or_unreleased(|core| end(core.hand())).flatten()
    }

    /// The core's one get ([`wz_capi_port::SessionApi::get`]), of either kind, its kind read as
    /// data: its legs by the one walk (`Self::ask_legs`), whose holds end the asker's own leg as
    /// well, the last leg ending the get answered; and the ends written meanwhile handed out, with
    /// no lock held, as a step hands out the ends its read wrote. Out of line: every door of every
    /// kind issues its get through this one body.
    #[cfg(feature = "query")]
    #[inline(never)]
    pub fn get(
        &self,
        ask: wz_capi_port::GetAsk<'_, '_>,
        token: Option<TokenRef>,
        callback: Abi::Reply,
    ) -> Result<usize, Declined> {
        self.get_on(
            ask,
            RowLinks::ANY,
            None,
            #[cfg(feature = "transport-shm")]
            None,
            token,
            callback,
        )
    }

    /// [`Self::get`] of a liveliness snapshot asked on the links of `snapshot_links` alone; a
    /// query is asked on the links its options state, whatever this says, and, for a querier
    /// whose write filter counts `filtered` (`write-filter-scope = link`), of the faces and
    /// groups whose peers declared what it counts alone. A query whose value lies in the buffer of
    /// shared memory `shm` sends each link whose peer reads it the buffer's descriptor.
    #[cfg(feature = "query")]
    fn get_on(
        &self,
        ask: wz_capi_port::GetAsk<'_, '_>,
        snapshot_links: RowLinks,
        filtered: Option<Plane>,
        #[cfg(feature = "transport-shm")] shm: InShm<'_>,
        token: Option<TokenRef>,
        callback: Abi::Reply,
    ) -> Result<usize, Declined> {
        // As a declaration: a close that has begun asks nothing more, the callback let go of with
        // the refusal.
        if self.is_closing() {
            return Err(Declined::Closed);
        }
        let asked_for = match ask.of {
            wz_capi_port::GetOf::Query(opts) => GetAsked {
                filtered,
                #[cfg(feature = "transport-shm")]
                shm,
                ..GetAsked::query(opts)
            },
            #[cfg(feature = "liveliness-get")]
            wz_capi_port::GetOf::Tokens { timeout_ms, told } => {
                GetAsked::snapshot(timeout_ms, told, snapshot_links)
            }
            // A build with no liveliness get asks none, and lets the callback go.
            #[cfg(not(feature = "liveliness-get"))]
            wz_capi_port::GetOf::Tokens { .. } => {
                let _ = snapshot_links;
                return Err(Declined::NotBuilt);
            }
        };
        // Whether a hold of the issue ended a get, the asked one where no leg went out among them:
        // what the issue ended it hands out itself, with no lock held.
        let ended = core::cell::Cell::new(false);
        let issued = self.ask_legs(ask.keyexpr, ask.wire, asked_for, token, callback, &ended);
        self.end_gets(ended.get());
        issued
    }

    /// The issue of a get's legs, of either kind ([`GetAsked`]): a query's Requests and a
    /// liveliness snapshot's Interests are held and written by this one walk of the faces. The
    /// get's asker is held by its `LegAsk` and ended in the hold the walk ends in, whichever way
    /// it ends while the session is live; a session gone under the issue ended every get with its
    /// close. `ended` is set where a hold ended a get, for the caller to hand out.
    #[cfg(feature = "query")]
    fn ask_legs(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        asked_for: GetAsked<'_, '_>,
        token: Option<TokenRef>,
        callback: Abi::Reply,
        ended: &core::cell::Cell<bool>,
    ) -> Result<usize, Declined> {
        let mut asker = None;
        let get = &mut asker;
        // One leg for each face whose link is up, when the destination admits a peer, and for a
        // query one to the session's own queryables, when it admits the session, the build has
        // them and the session's `local-queryable` policy is on (zenoh-pico's default build asks
        // none, `Z_FEATURE_LOCAL_QUERYABLE` 0), and one to each group that asks queries. A snapshot asks
        // every face whose link is up and nothing else. A get that reaches nobody, because its
        // destination admits neither or because no link is up, is over at once. Each leg is issued
        // under the session's lock and no lock is held between two of them.
        //
        // A query addressed to one node the build cannot address is refused by that statement,
        // and one limited to some links where the session honours no set: asking every link
        // would widen it.
        if let Some(opts) = asked_for.opts {
            link_sets::refused_of_query(opts, || self.refuses_links())?;
        }
        // The faces and groups the get is asked of: those of its set, and of a querier's under
        // `write-filter-scope = link` those whose peers declared what its filter counts; of a
        // query addressed to one node, that node's face alone, as the tokio engine asks it
        // (`QueryFace` in `wz-capi-core`'s `fan_query`).
        let reach = Reach::new(
            asked_for.links,
            asked_for
                .filtered
                .map(|plane| FilterMatch::counting(plane, keyexpr)),
        );
        let reach = match asked_for.opts {
            Some(opts) => reach.of_query(opts),
            None => reach,
        };
        // What the get reads of the session before its first leg (the row of its own Final, the
        // timestamp policy) is read under the hold of that leg, the faces' places taken before the
        // session's lock as every operation that sends takes them: one hold for both.
        //
        // The session's own queryables are asked all or none, under a row of the plane's held
        // Finals taken before any leg is issued: a session with none free refuses the get whole,
        // with nothing sent and no queryable asked, where zenoh-pico refuses a get whose delivery
        // to its own queryables failed (`vendor/zenoh-pico/src/net/primitives.c` @
        // `_Z_CLEAN_RETURN_IF_ERR(ret, _z_unregister_pending_query(zn, qid));`).
        #[cfg(feature = "local-queryable")]
        let mut own: Option<query::OwnFinalHold<'_, Abi>> = None;
        // A snapshot's leg on the session's own tokens, held first where the ABI answers its own
        // gets (`CoopConfig::liveliness_to_self`), its tokens handed once the links were asked.
        #[cfg(wz_own_snapshot)]
        let mut own_tokens: Option<PendingGetHandle> = None;
        // Whether the get was refused whole under its first hold, before its callback was made or
        // any leg asked: the tables hold no more queries, or the session's own queryables no more
        // Finals.
        let mut refused = false;
        // What every link is asked by a query, read from the options once: the sink of each leg
        // consolidates as the Request states. A snapshot states none: its tokens are handed as they
        // come, under the key gate of the session's dialect alone
        // (`ReplyKeyDialect::snapshot_accepts`).
        let request = asked_for.opts.map(|opts| opts.query_parts());
        // What every leg of this get is held with, its one callback among it until its row holds
        // it; whether that callback shows a reply's timestamp is read under the first hold.
        let mut ask = LegAsk {
            kind: asked_for.kind(),
            keyexpr,
            consolidation: request.map_or(
                wz_session_core::query_mode::ConsolidationMode::None,
                |request| request.sink_consolidation(),
            ),
            accept: asked_for
                .opts
                .map_or(self.reply_keys.snapshot_accepts(), |opts| {
                    opts.effective_accept_replies_in(self.reply_keys)
                }),
            expose: false,
            callback: Some(callback),
            token,
            cancelled: false,
            get,
            deadline_ms: None,
            told: asked_for.told,
        };
        // A get the tables refused to begin, its callback with it, dropped once no lock is held.
        let mut unbegun: Option<ReplyRow<Abi>> = None;
        let remote = match asked_for.opts {
            Some(opts) => opts.allowed_destination.allows_remote(),
            None => true,
        };
        // Whether groups are asked after the links: a query's, in a build that joins groups, unless
        // it is limited to a set that names no group's slot. One that names some is asked of the
        // groups whose slots it names alone (`Reach::groups`).
        let asks_groups = cfg!(feature = "group")
            && asked_for.opts.is_some()
            && !reach.addresses_a_node()
            && link_sets::may_reach_a_group(asked_for.links);
        let mut issued: usize = 0;
        // The legs refused for want of a row in their face's table of pending gets: a get that
        // issued none, and found no room for one, is refused whole.
        let mut unheld = 0usize;
        // Why the last leg whose face was up did not go out: a get that issued none is refused
        // with it, as zenoh-pico's get answers the error of the send that failed.
        let mut unsent: Option<Declined> = None;
        // The links' legs, decided in one hold: each face whose link is up and that the get reaches
        // has its place set in the get's column under the session's lock, its leg planned (or sent
        // now where the build writes no plan), and the message resolved per link at its write: the
        // key in the form that link declared, the id fixed at the decision. What no link took is
        // reported by the write (`GetSend::told`) and taken back in the hold after it.
        let send = GetSend {
            keyexpr,
            abi: abi_names(wire, keyexpr),
            request,
            rid: core::cell::Cell::new(0),
            refused: core::cell::Cell::new(None),
            took: core::cell::RefCell::new(registry::GetColumn::NONE),
            passes_ended: core::cell::Cell::new(false),
            ended_now: core::cell::Cell::new(false),
            ended: core::cell::RefCell::new(registry::GetColumn::NONE),
            #[cfg(feature = "interceptors")]
            answered_now: core::cell::Cell::new(false),
            #[cfg(feature = "interceptors")]
            answered: core::cell::RefCell::new(registry::GetColumn::NONE),
            #[cfg(feature = "transport-shm")]
            shm: asked_for.shm,
        };
        use wz_session_core::get_legs::LegColumn;
        let mut planned = registry::GetColumn::NONE;
        let mut planned_get = None;
        let decided = self.planned_with(Some(&send), |core, legs| {
            // The tables' row of the get is what bounds the gets of its kind pending
            // (`MAX_PENDING_QUERIES`, `MAX_PENDING_LIVELINESS_GETS`), whatever room the
            // legs have: a get past it is refused here, before anything is sent, as
            // zenoh-pico refuses one it cannot register
            // (`vendor/zenoh-pico/src/net/primitives.c` @
            // `_z_pending_query_t *pq = _z_unsafe_register_pending_query(zn);`, and
            // `vendor/zenoh-pico/src/net/liveliness.c` @
            // `_z_liveliness_pending_query_t *pq = _z_unsafe_liveliness_register_pending_query(zn);`).
            if !tables(&core.session.app).has_room_for_get(ask.kind) {
                refused = true;
                return;
            }
            // A face whose link ends under its send is passed over where the session passes over such
            // a face (`GetSend::told`).
            send.passes_ended.set(core.passes_ended_links());
            // `entity-timestamp-opt-in`: the query's choice, or the session's policy when
            // it states none, applied to every leg's callback, after its replies are
            // consolidated; a snapshot's tokens are shown as they came.
            ask.expose = match asked_for.opts {
                Some(opts) => opts.expose_timestamp_by(&core.engine.policy),
                None => true,
            };
            // One deadline for every leg, read here as the expose is: the legs time out
            // in one sweep, so the get ends with one timeout.
            let timeout_ms = asked_for.timeout_ms;
            ask.deadline_ms =
                (timeout_ms > 0).then(|| leg_deadline_ms(core.engine.clock.now_us(), timeout_ms));
            // The session's own queryables are asked under the get's own request id,
            // answered under the local generation (`query::LOCAL_QUERY`), so the get's
            // row is read off a reply's id as a peer's: the leg is held first, which
            // begins the row and names the id, then the plane's row of its Final is taken
            // under that id. A session with no such row free cancels the row it began.
            // The session's own queryables are not the node a query is addressed to, and are
            // asked only while its `local-queryable` policy is on, which upstream leaves off.
            #[cfg(feature = "local-queryable")]
            if self.local_queryables
                && !reach.addresses_a_node()
                && asked_for
                    .opts
                    .is_some_and(|opts| opts.allowed_destination.allows_local())
            {
                let entry = LegEntry {
                    face: LOCAL_FACE,
                    rid: LegRid::OfGet,
                    owes: wz_session_core::get_legs::LegOwes::Final,
                    last: false,
                };
                match self.hold_leg(
                    Dispatch::over(&mut core.session),
                    &mut core.engine.ledger,
                    &mut ask,
                    entry,
                ) {
                    LegHeld::Held { rid, get, .. } => {
                        match query::OwnFinalHold::take(&self.plane, rid) {
                            Some(hold) => own = Some(hold),
                            // Refused whole, as zenoh-pico refuses a get its own queryables
                            // could not be handed: told so, not cancelled.
                            None => {
                                *ask.get = None;
                                if let Some((Removal::Taken(row), _)) =
                                    cancel_get_in(Dispatch::over(&mut core.session), get, false)
                                {
                                    row.refuse();
                                    unbegun = Some(row);
                                }
                                refused = true;
                                return;
                            }
                        }
                    }
                    LegHeld::Refused { table_full, row } => {
                        unheld = unheld.saturating_add(usize::from(table_full));
                        unbegun = Some(row);
                        return;
                    }
                    // A row begun this hold takes its first leg: never refused here, and a row
                    // that did stand would be refused with its asker's leg in this hold.
                    LegHeld::Gone | LegHeld::Ended | LegHeld::NoRoom | LegHeld::PastGroups => {
                        refused = true;
                        self.end_asker_in(core, &mut *ask.get, ended, true);
                        return;
                    }
                }
            }
            // A snapshot of a session that answers itself holds its leg on the session's own tokens
            // first, as a query holds its leg on the session's own queryables: never its last, it
            // keeps the get standing until its tokens were handed, and a session with no room for
            // the get refuses it before any is.
            #[cfg(wz_own_snapshot)]
            if asked_for.opts.is_none() && core.engine.config.liveliness_to_self.is_some() {
                let entry = LegEntry {
                    face: LOCAL_FACE,
                    rid: LegRid::Snapshot,
                    owes: wz_session_core::get_legs::LegOwes::Final,
                    last: false,
                };
                match self.hold_leg(
                    Dispatch::over(&mut core.session),
                    &mut core.engine.ledger,
                    &mut ask,
                    entry,
                ) {
                    LegHeld::Held { get, .. } => own_tokens = Some(get),
                    LegHeld::Refused { table_full, row } => {
                        unheld = unheld.saturating_add(usize::from(table_full));
                        unbegun = Some(row);
                        return;
                    }
                    // A row begun this hold takes its first leg: never refused here.
                    LegHeld::Gone | LegHeld::Ended | LegHeld::NoRoom | LegHeld::PastGroups => {
                        refused = true;
                        return;
                    }
                }
            }
            // The links' legs are the get's last where no group is asked after them: the last of
            // them then takes the asker's own leg as it is held, or the asker's own leg ends in this
            // hold where none is held, so the issue takes no hold of its own to end it. The session's
            // own queryables' leg was held first, and keeps the get standing until its Final.
            let links_last = !asks_groups;
            let mut asked = None;
            let mut entry = None;
            while let Some(face) = core.next_face_on(remote, asked, reach) {
                asked = Some(face);
                // A face whose link went since the walk found it is not asked.
                if core.up_wire(face).is_none() {
                    continue;
                }
                // Whether a face is up after this one: where none is, this leg is the get's last.
                let last = links_last && core.next_face_on(remote, asked, reach).is_none();
                // A query's leg carries the get's own request id, which its peer's answer names; a
                // snapshot's the Interest id its row names, in the range no other Interest of the
                // session takes.
                let rid = match request {
                    Some(_) => LegRid::OfGet,
                    #[cfg(feature = "liveliness-get")]
                    None => LegRid::Snapshot,
                    // A build that asks for no snapshot has a request for every get.
                    #[cfg(not(feature = "liveliness-get"))]
                    None => return,
                };
                // One Final: the face's peer's. Owed before the request goes out, so no answer can
                // arrive before its bit.
                let (rid, get, at) = match self.hold_leg(
                    Dispatch::over(&mut core.session),
                    &mut core.engine.ledger,
                    &mut ask,
                    LegEntry {
                        face,
                        rid,
                        owes: wz_session_core::get_legs::LegOwes::Final,
                        last,
                    },
                ) {
                    LegHeld::Held { rid, get, at } => (rid, get, at),
                    LegHeld::Gone => continue,
                    // The row was begun in this hold, or before it by the session's own leg, and
                    // a hold ends no get it holds a leg of: never here, and nothing asked if so,
                    // the asker's own leg ended with the walk.
                    LegHeld::Ended => {
                        let refused = refuses(&get_outcome(0, unheld, unsent));
                        self.end_asker_in(core, &mut *ask.get, ended, refused);
                        return;
                    }
                    LegHeld::NoRoom | LegHeld::PastGroups => {
                        unheld = unheld.saturating_add(1);
                        continue;
                    }
                    LegHeld::Refused { table_full, row } => {
                        unheld = unheld.saturating_add(usize::from(table_full));
                        // A get the tables cannot begin is asked of nobody.
                        unbegun = Some(row);
                        return;
                    }
                };
                send.rid.set(rid);
                planned_get = Some(get);
                match core
                    .up_wire(face)
                    .and_then(|link| legs.own(at, &link, &mut entry))
                {
                    // Planned, or taken by its link where the build writes no plan.
                    Some(true) => {
                        let _ = planned.owe(at, wz_session_core::get_legs::LegOwes::Final);
                        // A leg its link's egress gate refused is answered now: no Final of it
                        // will come.
                        #[cfg(feature = "interceptors")]
                        if send.answered.borrow_mut().take(at) > 0 {
                            let _ = tables_mut(&mut core.session.app).answer_leg(get, at);
                            self.note_ended_gets(&core.session, ended);
                        }
                    }
                    // Refused now, or no wire, or no room in the plan: nothing goes out, and the leg
                    // is over. A last leg took the asker's own, so its end may end the get, which the
                    // delivery after the issue hands out.
                    took => {
                        // A link that refused the leg as it was sent leaves the view, as one that
                        // refused it at a plan's write does.
                        if took == Some(false) {
                            core.exclude_refused_now(at);
                        }
                        // What the leg owed is taken back from the get's row; where it was the get's last that
                        // took the asker's own count, which ends the get.
                        let over = tables_mut(&mut core.session.app).unsent_leg(get, at)
                            == Some(LegEnded::Over);
                        // A face whose link ended under it is not asked where the session passes
                        // over such a face, as one whose link went before the walk is not: no
                        // refusal.
                        if !send.ended.borrow().owes(at) {
                            unsent = Some(unsent_refusal(took.and_then(|_| send.refused.get())));
                        }
                        // A get its forget ended in this hold had no leg go out: no other leg
                        // stands, and none of this hold's is answered within it. Refused when the
                        // call will answer an error, in this hold, so no delivery tells it an end.
                        if over && refuses(&get_outcome(0, unheld, unsent)) {
                            refuse_get_in(&core.session.app, get);
                        }
                        self.note_ended_gets(&core.session, ended);
                    }
                }
            }
            // The asker's own leg ends the get here only when no leg of it is held, so none went
            // out.
            if links_last {
                let refused = refuses(&get_outcome(0, unheld, unsent));
                self.end_asker_in(core, &mut *ask.get, ended, refused);
            }
        });
        #[cfg(test)]
        self.hand_out_mid_issue();
        if refused {
            return Err(Declined::TableFull);
        }
        // The token was cancelling as the row was begun, which cancelled the get in that hold.
        if ask.cancelled {
            return Err(Declined::Cancelled);
        }
        if decided.is_none() {
            return issued_so_far(issued);
        }
        // The write's report: each face whose link took its leg is a leg issued; each other a plan's
        // write reported (`GetSend::told`) the get takes back under the session's lock
        // (`SessionTables::unsent_leg`), told why when no other leg goes out, not ended as one that
        // reached nobody. Where every leg went out no hold is taken.
        let took = send.took.borrow();
        let mut untaken = registry::GetColumn::NONE;
        // The places that owe are walked by the column's words, not by every place of the build.
        let mut from = 0;
        while let Some(at) = planned.next_owed(from) {
            from = at.saturating_add(1);
            if took.owes(at) {
                issued = issued.saturating_add(1);
            } else {
                let _ = untaken.owe(at, wz_session_core::get_legs::LegOwes::Final);
            }
        }
        drop(took);
        // The legs a plan's write found refused by their link's egress gate, each answered in the
        // hold after the write, as a Final that came would be.
        #[cfg(feature = "interceptors")]
        let answered = send.answered.replace(registry::GetColumn::NONE);
        #[cfg(feature = "interceptors")]
        let none_answered = answered.is_empty();
        #[cfg(not(feature = "interceptors"))]
        let none_answered = true;
        if let (Some(get), false) = (planned_get, untaken.is_empty() && none_answered) {
            let Some(mut guard) = self.live() else {
                return issued_so_far(issued);
            };
            let core = &mut guard.0;
            #[cfg(feature = "interceptors")]
            {
                let mut from = 0;
                while let Some(at) = answered.next_owed(from) {
                    from = at.saturating_add(1);
                    let _ = tables_mut(&mut core.session.app).answer_leg(get, at);
                }
            }
            // A face whose link ended under the write, which the session passes over, is not asked,
            // as one whose link went before the walk is not: no refusal of its is the get's.
            let link_ended = send.ended.borrow();
            let mut refused_by_a_link = false;
            let mut over = false;
            let mut from = 0;
            while let Some(at) = untaken.next_owed(from) {
                from = at.saturating_add(1);
                over |=
                    tables_mut(&mut core.session.app).unsent_leg(get, at) == Some(LegEnded::Over);
                refused_by_a_link |= !link_ended.owes(at);
            }
            drop(link_ended);
            if refused_by_a_link {
                unsent = Some(unsent_refusal(send.refused.get()));
            }
            // A get these forgets ended has every leg it will have over: refused in this hold when
            // the call will answer an error.
            if over && refuses(&get_outcome(issued, unheld, unsent)) {
                refuse_get_in(&core.session.app, get);
            }
            self.note_ended_gets(&core.session, ended);
            drop(guard);
            #[cfg(test)]
            self.hand_out_mid_issue();
        }
        // Where the read steps each group itself, each group's row is walked in the order of the
        // face table, its send place held first and then the session, as every send on the row
        // takes them, and the leg written through the send part that place holds. A snapshot asks
        // no group.
        #[cfg(feature = "group")]
        if let (Some(opts), Some(request)) = (asked_for.opts.filter(|_| asks_groups), request) {
            for (at, row) in self.direct.group_rows() {
                // A get the tables refused to begin is asked of no group either.
                if unbegun.is_some() {
                    break;
                }
                // A row whose place holds no send part is a group no join was seated in yet.
                let Some(mut place) = row.group_place() else {
                    continue;
                };
                #[cfg(test)]
                self.takes.group_places_held.fetch_add(1, Ordering::Relaxed);
                let Some(mut guard) = self.live() else {
                    return issued_so_far(issued);
                };
                let core = &mut guard.0;
                // The groups the get's reach takes it to (`Reach::groups`).
                if core
                    .groups_reached(reach)
                    .is_some_and(|reached| !reached.contains(at))
                {
                    continue;
                }
                // The groups are read by their field, apart from the face table the leg is held in.
                let Some(group) = core
                    .engine
                    .groups
                    .placed()
                    .find(|(placed, _)| *placed == at)
                    .map(|(_, group)| group)
                    .filter(|group| remote && group.declarations().asks_queries())
                else {
                    continue;
                };
                let face = group.id();
                let finals = opts.remote_finals(group.member_count());
                // A group that holds no member reaches nobody, as zenoh-pico's get with no peer
                // does.
                if finals == 0 {
                    continue;
                }
                // Held before the query is written, as a link's leg is before it is sent, under
                // the get's own request id, which a member's answer names. A group's leg is never
                // known to be the get's last in its hold: the asker's own leg ends in the hold
                // after the walk, which finds no group left.
                let (rid, get, at) = match self.hold_leg(
                    Dispatch::over(&mut core.session),
                    &mut core.engine.ledger,
                    &mut ask,
                    LegEntry {
                        face,
                        rid: LegRid::OfGet,
                        owes: wz_session_core::get_legs::LegOwes::Members(
                            u16::try_from(finals).unwrap_or(u16::MAX),
                        ),
                        last: false,
                    },
                ) {
                    LegHeld::Held { rid, get, at } => (rid, get, at),
                    LegHeld::Gone => continue,
                    // Cancelled, or past its deadline, since the links' legs went: no group is
                    // asked, the get was ended by what ended it, and the asker's own leg ends in
                    // this hold, the one that found it so.
                    LegHeld::Ended => {
                        self.end_asker_in(core, &mut *ask.get, ended, false);
                        return Ok(issued);
                    }
                    LegHeld::NoRoom => {
                        unheld = unheld.saturating_add(1);
                        continue;
                    }
                    // A group the get's row has no count for: asked nothing, told why when no
                    // other leg goes out.
                    LegHeld::PastGroups => {
                        unsent = Some(Declined::GroupsPastBound);
                        continue;
                    }
                    LegHeld::Refused { table_full, row } => {
                        unheld = unheld.saturating_add(usize::from(table_full));
                        unbegun = Some(row);
                        break;
                    }
                };
                let written = place.tx().is_some_and(|tx| {
                    group.ask(
                        tx,
                        rid,
                        keyexpr,
                        wire,
                        request,
                        #[cfg(feature = "transport-shm")]
                        asked_for.shm,
                    )
                });
                if !written {
                    // Nothing was queued: the leg goes, and with it its count on the get's row.
                    let _ = tables_mut(&mut core.session.app).unsent_leg(get, at);
                    continue;
                }
                drop(guard);
                drop(place);
                issued = issued.saturating_add(1);
            }
            // A group's leg that began the row found the token cancelling.
            if ask.cancelled {
                return Err(Declined::Cancelled);
            }
            // The groups' legs are the get's last: the asker's own leg ends in the hold that finds
            // no group left.
            if unbegun.is_none() {
                let Some(mut guard) = self.live() else {
                    return issued_so_far(issued);
                };
                let refused = refuses(&get_outcome(issued, unheld, unsent));
                self.end_asker_in(&mut guard.0, &mut *ask.get, ended, refused);
                drop(guard);
                #[cfg(test)]
                self.hand_out_mid_issue();
            }
        }
        // And the session's own queryables, which a query alone asks, their leg held under the first
        // hold: asked once the legs to the peers were, as zenoh-pico asks them only once the send
        // succeeded. A get whose row no longer holds the leg (cancelled since) asks none.
        #[cfg(feature = "local-queryable")]
        if let (Some(own), Some(opts)) = (own, asked_for.opts) {
            let rid = own.rid();
            // A get whose Query the wire refuses is one no link could carry either: it asks no
            // queryable, and its Final is owed as one that matched none.
            let get = opts.own_query(rid, keyexpr).ok();
            let Some(mut guard) = self.live() else {
                return issued_so_far(issued);
            };
            let core = &mut guard.0;
            let asked = registry::own_get_of(tables(&core.session.app), rid)
                .map(|_| self.ask_own_queryables(core, own, opts, get.as_ref(), ended));
            drop(guard);
            if let Some(asked) = asked {
                issued = issued.saturating_add(1);
                self.hand_own_get(
                    asked,
                    get.as_ref(),
                    #[cfg(feature = "transport-shm")]
                    asked_for.shm,
                );
            }
        }
        // And the session's own tokens, which a snapshot alone asks, their leg held under the first
        // hold: handed once the legs to the peers were asked, as upstream's tables route the
        // snapshot's Interest to the peers before they answer it from the session's own tokens
        // (`zenoh/src/net/routing/dispatcher/interests.rs` @
        // `hats[region].send_current_tokens(`).
        #[cfg(wz_own_snapshot)]
        if let Some(get) = own_tokens {
            issued = issued.saturating_add(1);
            self.hand_own_tokens(get, keyexpr, ended);
        }
        drop(unbegun);
        let outcome = get_outcome(issued, unheld, unsent);
        // A get that reached nobody took no row: its callback, let go of with the issue, is told
        // it was answered, as zenoh-pico ends a get with no peer at once
        // (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_drop_handler_execute(dropper, arg);`).
        if let (Ok(0), Some(callback)) = (outcome, ask.callback.as_ref()) {
            callback.note_end(wz_capi_port::GetOutcome::Answered);
        }
        outcome
    }

    /// Hold one leg of a get pending under `entry`: the get's row begun at its first leg (its gate,
    /// consolidation, deadline and callback, the deadline owed in `ledger` so a read waits no
    /// longer and the step's bookkeeping sweeps the get when it is due), and the leg owed in that
    /// row's column at its face's place, its Finals counted on the row
    /// (`SessionTables::owe_leg`). Out of line
    /// where a get issues more than one kind of leg (to groups, or to the session itself, besides
    /// its links), so those legs are held by one body and not by a copy each; a build whose get
    /// asks its links alone has one caller, which keeps it inline.
    ///
    /// The get's last leg is not counted beside the asker's own leg: it takes it, so the row counts
    /// the legs that owe a Final and the asker ends nothing once the leg is held. A row begun in
    /// this hold stands; one begun in an earlier hold is looked at once, as a cancellation or a
    /// deadline may have ended it between the two.
    #[cfg(feature = "query")]
    #[cfg_attr(
        any(feature = "group", feature = "local-queryable", wz_own_snapshot),
        inline(never)
    )]
    fn hold_leg(
        &self,
        hand: Dispatch<'_, FaceRec<C, L, Abi>, Abi>,
        ledger: &mut Ledger,
        ask: &mut LegAsk<'_, Abi>,
        entry: LegEntry,
    ) -> LegHeld<Abi> {
        let LegEntry {
            face,
            rid,
            owes,
            last,
        } = entry;
        // A leg of a face the session no longer holds is refused before the get's row is begun.
        let Some(at) = registry::leg_place(&hand.state.faces, face) else {
            return LegHeld::Gone;
        };
        let get = match *ask.get {
            Some(get) => get,
            None => {
                // The get's one callback goes into its row; a get whose asker ended moved it there
                // already, and takes no leg.
                let Some(callback) = ask.callback.take() else {
                    return LegHeld::Gone;
                };
                let deadline_ms = ask.deadline_ms;
                // A get a subscriber's column owns holds the column's place in its row while it
                // stands, the hold let go of after its callback, whose drop is the get's end.
                #[cfg(feature = "advanced")]
                let shown = GetShown::new(ask.expose).holding(
                    callback
                        .owned_context()
                        .and_then(|at| column_hold_of(&hand.state.app, at)),
                );
                #[cfg(not(feature = "advanced"))]
                let shown = GetShown::new(ask.expose);
                let token = ask.token.take();
                let row = ReplyRow::<Abi>::for_get(callback, shown.linked(token.is_some()));
                let begun = tables_mut(&mut hand.state.app).begin_get(
                    PendingGetAsk {
                        kind: ask.kind,
                        accept: ReplyAcceptance::for_query(ask.keyexpr, ask.accept),
                        mode: ask.consolidation,
                        legs: 1,
                        deadline: deadline_ms.unwrap_or(u64::MAX),
                        told: ask.told,
                    },
                    row,
                );
                match begun {
                    Ok(begun) => {
                        // The engine took the get: its callback, let go of with no end noted
                        // from here, is told closed.
                        if let Some((_, row)) = tables(&hand.state.app).pending_get(begun.request) {
                            row.callback().sink.accept();
                        }
                        ledger.owe_leg_due(deadline_ms);
                        if let Some(token) = token {
                            // Registered where the row lies, before any leg is asked, as zenoh-pico
                            // registers a query's cancellation on its pending query before it
                            // sends the query (`vendor/zenoh-pico/src/net/primitives.c` @
                            // `ret = _z_pending_query_register_cancellation(pq, opt_cancellation_token, session);`),
                            // naming this engine and the row: from here the token's cancel ends
                            // the get, whenever it comes (`Self::cancel_get`).
                            let link = tables(&hand.state.app)
                                .pending_get(begun.request)
                                .and_then(|(_, row)| row.callback().shown.link());
                            let key = FanKey::of_row(begun.handle.to_word());
                            // SAFETY: the link lies in the row in the session's arena, which never
                            // moves a standing row, and stays there until the row is retired,
                            // which takes it off its token first; it is registered once, here,
                            // before anything else reads it.
                            let registered = link.is_some_and(|link| unsafe {
                                link.register(token, self.reach.canceller(), key)
                            });
                            if !registered {
                                // A token already cancelling: the get is cancelled in this hold,
                                // its callback told so, and nothing is asked.
                                ask.cancelled = true;
                                return match cancel_get_in(hand, begun.handle, false) {
                                    Some((Removal::Taken(row), _)) => LegHeld::Refused {
                                        table_full: false,
                                        row,
                                    },
                                    _ => LegHeld::Gone,
                                };
                            }
                        }
                        *ask.get = Some(begun.handle);
                        begun.handle
                    }
                    Err(refused) => {
                        return LegHeld::Refused {
                            table_full: refused.why == RegisterError::TableFull,
                            row: refused.callback,
                        }
                    }
                }
            }
        };
        // A get that ended while its legs were issued (cancelled, or timed out) takes no leg, nor
        // any after it, and a group past the groups its column counts (`arena::GROUP_FACES`, the
        // groups a session joins at most) takes none either, which the get is refused for as for
        // want of a row. A refused leg changes nothing: the asker's own leg keeps the get standing.
        let tables = tables_mut(&mut hand.state.app);
        if !tables.owe_leg(get, at, owes, last) {
            let stands = tables
                .pending_get(wz_session_core::session_tables::request_of(get))
                .is_some_and(|(_, row)| row.end() == GetEnd::Standing);
            return match owes {
                _ if !stands => LegHeld::Ended,
                // A standing get that refuses a group's count has no group's count left.
                wz_session_core::get_legs::LegOwes::Members(_) => LegHeld::PastGroups,
                _ => LegHeld::NoRoom,
            };
        }
        if last {
            *ask.get = None;
        }
        LegHeld::Held {
            rid: rid.of(get),
            get,
            at,
        }
    }

    /// The asker's own leg of the get `get` names ends under the hold `core` is, the last leg
    /// ending the get answered, which the delivery after the hold hands out; `get` then names
    /// none, so the issue's caller ends nothing more. Called in the hold that finds no leg left to
    /// issue, or in that of a last leg that was not held, so the issue takes no hold of its own to
    /// end it; a last leg that was held took the asker's own leg, and `get` names none.
    #[cfg(feature = "query")]
    ///
    /// A get this end ends with no leg that went out is refused in this same hold when the call
    /// answers an error (`refused`), before any delivery can retire it.
    fn end_asker_in(
        &self,
        core: &mut Core<L, C, Abi>,
        get: &mut Option<PendingGetHandle>,
        ended: &core::cell::Cell<bool>,
        refused: bool,
    ) {
        let Some(get) = get.take() else {
            return;
        };
        let over = tables_mut(&mut core.session.app).end_leg(get) == Some(LegEnded::Over);
        if over && refused {
            refuse_get_in(&core.session.app, get);
        }
        self.note_ended_gets(&core.session, ended);
    }

    /// [`Takes::hands_out_mid_issue`]: the ended gets handed out here, with no lock held, when a
    /// test asks for it, after what a test set to run here once ([`Takes::mid_issue`]).
    #[cfg(all(test, feature = "query"))]
    fn hand_out_mid_issue(&self) {
        #[cfg(feature = "std")]
        if let Some(run) = self
            .takes
            .mid_issue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            run();
        }
        if self.takes.hands_out_mid_issue.load(Ordering::SeqCst) {
            self.hand_ended_gets();
        }
    }

    /// One reply of `answer`, as its queryable makes it: to the place the answer's record says its
    /// query's row came by, written into that place's transmit slot under the session's lock, or to
    /// the session's own get. Refused, sending nothing, when its payload or its attachment is longer
    /// than the session's `MAX_REPLY_PAYLOAD_BYTES`; dropped, as a lost link drops it, when the
    /// session is closed or the place holds another session than the query came on. A reply onto
    /// a link holds the link's replies unless the record's `raised` says this turn of the answer
    /// holds them already, and sets it when this one raised the hold, which the turn's end lets go
    /// of ([`Self::answer`]).
    #[cfg(feature = "queryable")]
    fn send_reply(
        &self,
        answer: &query::answering::Answer,
        parts: ReplyParts<'_>,
    ) -> Result<(), ReplyError> {
        let (generation, raised) = (answer.generation, &answer.raised);
        let fits = |core: &Core<L, C, Abi>| {
            let (payload, attachment) = parts.bounded_lengths();
            let most = core.engine.config.limits.max_reply_payload_bytes();
            if !most.admits(payload) || !most.admits(attachment) {
                return Err(ReplyError::PayloadTooLarge);
            }
            Ok(())
        };
        // The session's own get is answered to its pending entry, which is the registry's: what
        // the entry's consolidation forwards at once is handed to the leg's callback by this
        // thread, once it lets go of the session, and what it holds is handed out when the answer
        // ends (`Self::answer`).
        #[cfg(feature = "local-queryable")]
        if generation == query::LOCAL_QUERY {
            let Some(mut core) = self.live() else {
                return Ok(());
            };
            fits(&core.0)?;
            // Handed as it lies: a requester that keeps the reply copies what it keeps, and keeps
            // a buffer of shared memory as its page, as it keeps the owned projection's.
            let reply = wz_session_core::reply::LocalReplyView::new(parts);
            let reply = reply.record();
            let call = core.0.hand().admit_local_reply(&reply);
            drop(core);
            if let Some(call) = call {
                // A callback that steps the session from inside the reply hands out nothing
                // itself, as one inside a delivery does.
                self.make_get_call(call, &reply);
            }
            return Ok(());
        }
        // The place the query came by, kept in its row as it arrived and read off it once for the
        // answer: a reply goes there while the place holds the session the query came on, and is
        // dropped and counted once it holds another, whose peer never asked it.
        let Some(at) = answer.at else {
            self.plane.note_stale();
            return Ok(());
        };
        // Held from the first reply, so the rest and the Final join its frame and the answer
        // leaves in one send. A hold another turn raised is that turn's to let go of. The reply
        // is the operation's own message: its parts are the caller's, written to the query's
        // face as they lie.
        let hold = !raised.get();
        let held = core::cell::Cell::new(false);
        // The session's reader waits for no room (`Self::write_plan`): a reply it makes, in a
        // callback of a query it read, that its link has no room for is not sent, and the callback
        // is told, while the query's Final still leaves (`Self::answer`).
        #[cfg(wz_finals_kept)]
        let reads = self.reads_here();
        #[cfg(wz_finals_kept)]
        let unsent = core::cell::Cell::new(false);
        let reply = |actions: &LinkActions<C, SinkOf<L>>| {
            // A reply the link had no room for is written again by the plan's write once it has:
            // the hold an earlier try raised stands, and is not raised twice.
            if hold && !held.get() {
                held.set(actions.hold_replies());
            }
            wz_session_core::response_sink::ResponseSink::send_reply_parts(actions, parts);
            // Read here, the refusal is the reply's own, and the plan's write finds none to
            // write again.
            #[cfg(wz_finals_kept)]
            if reads && actions.take_room_refused() {
                unsent.set(true);
            }
            true
        };
        // A query that came in on a group is answered through the group's answer sink, under the
        // group's row's send place (`Legs::own_group`).
        #[cfg(feature = "group")]
        let reply = replay::Answer {
            link: reply,
            group: |push: &dyn group::GroupPush| {
                push.answer(&mut |sink| {
                    if !raised.get() {
                        raised.set(sink.hold_replies());
                    }
                    sink.send_reply_parts(parts);
                });
            },
        };
        let sent = self.planned_with(Some(&reply), |core, legs| -> Result<(), ReplyError> {
            fits(core)?;
            // A query that came in on a group is answered through the group's row's send place.
            #[cfg(feature = "group")]
            if let Some(group) = group_at(&core.session.faces, &core.engine.groups, at) {
                if !group.answers_as(generation) {
                    self.plane.note_stale();
                    return Ok(());
                }
                legs.own_group(group);
                return Ok(());
            }
            let Some(link) = core.answer_wire(at, generation) else {
                self.plane.note_stale();
                return Ok(());
            };
            let _ = legs.own(at, &link, &mut None);
            Ok(())
        });
        if held.get() {
            raised.set(true);
        }
        #[cfg(wz_finals_kept)]
        if unsent.get() {
            return Err(ReplyError::NoRoom);
        }
        sent.unwrap_or(Ok(()))
    }

    /// One turn of the answer to the query `rid` on the link of `generation` has ended, its
    /// replies written as they were made ([`Self::send_reply`]): with `release`, let go of one
    /// hold on its Final, sending the Final when it was owed and this was the last hold, then let
    /// go of the hold on the link's replies the turn raised (`replies`), so the replies and the
    /// Final leave in one send. Nothing is sent on a link that is no longer the session's. On a
    /// group, what the replies staged there is written by this call, on the calling thread.
    ///
    /// On a session a step ended, up to the program's close ([`Self::unreleased`]), the hold is let
    /// go of all the same and nothing is sent, as zenoh-pico's query, dropped while its session is
    /// not closed, ends its local get and lets go of what it holds whatever its Final's send
    /// (`vendor/zenoh-pico/src/net/query.c` @
    /// `if (!_Z_RC_IS_NULL(&q->_zn) && _z_query_send_reply_final(q) != _Z_RES_OK) {`,
    /// `return _z_session_deliver_reply_final_locally(session, query_id);` and
    /// `_z_query_clear_inner(q);`).
    #[cfg(feature = "queryable")]
    fn answer(
        &self,
        generation: u64,
        rid: wz_session_core::wire_id::RequestId,
        release: query::Release,
        replies: bool,
    ) {
        // Let go of the hold under the session's lock, the place the query came by read before,
        // as the last hold takes the row with it; or, with `keep`, leaves it leaving until the
        // link took the Final (`FinalHolds::keeping_finals`).
        let due = |keep: bool| {
            self.plane.with_holds(|holds| {
                let at = holds.place_of(generation, rid);
                let due = if keep {
                    holds.keeping_finals(|holds| match release {
                        query::Release::Hold => holds.release(generation, rid),
                        query::Release::Kept => holds.release_kept(generation, rid),
                        query::Release::Turn => None,
                    })
                } else {
                    match release {
                        query::Release::Hold => holds.release(generation, rid),
                        query::Release::Kept => holds.release_kept(generation, rid),
                        query::Release::Turn => None,
                    }
                };
                (at, due)
            })
        };
        // The session's own get is answered to its pending entry, which is the registry's.
        #[cfg(feature = "local-queryable")]
        if generation == query::LOCAL_QUERY {
            // The Final may have ended its get, which this release hands out once the lock is
            // let go of.
            let Some(ended) = self.live_or_unreleased(|core| {
                due(false).1.is_some() && {
                    core.hand().end_local_leg(rid);
                    self.ended_gets(&core.session)
                }
            }) else {
                return;
            };
            self.end_gets(ended);
            return;
        }
        // The Final joins the frame the turn's replies were held in, and the hold the turn raised is
        // let go of after it, so the replies and the Final leave in one send: the operation's own
        // message, written to the query's face. Whether the Final is owed is read at the decision.
        let due_now = core::cell::Cell::new(None);
        // A leg the link had no room for is written again by the plan's write once it has: the
        // hold is let go of by the first try, so the replies it held leave, and only once.
        let released = core::cell::Cell::new(false);
        // Whether the link took the Final, once it was sent on the share of the link's room kept
        // for it (`direct::send_final_reserved`): sent once, a Final the link had no room for
        // staying in its query's row to be sent again (`Self::send_finals_owed`), so no requester
        // waits out its get for a Final a full link dropped.
        #[cfg(wz_finals_kept)]
        let took = core::cell::Cell::new(None);
        let end = |actions: &LinkActions<C, SinkOf<L>>| {
            if let Some(qos) = due_now.get() {
                #[cfg(wz_finals_kept)]
                if took.get().is_none() {
                    took.set(Some(direct::send_final_reserved(actions, rid, qos)));
                }
                #[cfg(not(wz_finals_kept))]
                actions.send_response_final(rid, qos);
            }
            if !released.replace(true) {
                actions.release_replies(replies);
            }
            true
        };
        // A query that came in on a group is ended through the group's send part, under the
        // group's row's send place (`Legs::own_group`): its Final, where the build keeps one in its
        // row, offered once and left there for the next walk where the socket has no room, as a
        // link's is.
        #[cfg(feature = "group")]
        let end = replay::Answer {
            link: end,
            group: |push: &dyn group::GroupPush| {
                if let Some(qos) = due_now.get() {
                    #[cfg(wz_finals_kept)]
                    if took.get().is_none() {
                        took.set(Some(push.final_taken(rid, qos)));
                    }
                    #[cfg(not(wz_finals_kept))]
                    push.answer(&mut |sink| sink.send_response_final(rid, qos));
                }
                push.answer(&mut |sink| sink.release_replies(replies));
            },
        };
        let answered = self.planned_with(Some(&end), |core, legs| {
            let (at, due) = due(cfg!(wz_finals_kept));
            // A query with no row was answered already: its turn holds no reply of the link.
            let Some(at) = at else {
                return;
            };
            due_now.set(due);
            // A query that came in on a group is ended through the group's row's send place; one
            // whose place holds another session since sends nothing, its Final counted as dropped.
            #[cfg(feature = "group")]
            if let Some(group) = group_at(&core.session.faces, &core.engine.groups, at) {
                if !group.answers_as(generation) {
                    if due.is_some() {
                        self.plane.note_stale();
                    }
                    return;
                }
                legs.own_group(group);
                return;
            }
            let Some(link) = core.answer_wire(at, generation) else {
                if due.is_some() {
                    self.plane.note_stale();
                }
                return;
            };
            let _ = legs.own(at, &link, &mut None);
        });
        // A Final that was due left its row leaving: the row goes with the link's take of it, or
        // with a place that holds another session since or a leg written on no link, and stays to
        // be sent again where the link had no room.
        #[cfg(wz_finals_kept)]
        if due_now.get().is_some() {
            let kept = took.get() == Some(false);
            self.plane
                .with_holds(|holds| holds.final_left(generation, rid, !kept));
            if kept {
                self.plane.note_unsent();
            }
        }
        // The session a step ended has no link to send on: its hold is let go of alone.
        if answered.is_none() {
            if let Some(_core) = self.unreleased() {
                let _ = due(false);
            }
        }
        #[cfg(test)]
        if replies {
            self.takes.held_answers.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Hand the liveliness subscriber `handle` names the tokens the session already knows, which
    /// its declaration with history is owed, on this thread with no lock held while each is handed:
    /// a call is begun on its row, under the session's lock the next token's key is copied into a
    /// buffer on this stack ([`registry::next_history_token`]), the lock is let go, the callback is
    /// called, and the next is looked for from where the last stood. A session closed meanwhile, or
    /// the subscriber undeclared, hands no more; the call is ended as the history is.
    #[cfg(feature = "liveliness")]
    fn hand_history(&self, handle: LivelinessSubscriberHandle) {
        // A callback that steps the session from inside its history hands out nothing itself, as
        // one inside a delivery does.
        self.deliveries.within(|_| self.tell_history(handle));
    }

    /// Hand `sample` to the liveliness subscriber `call` was begun on, made where this engine hands
    /// the call: a side row's is walked through the column of the row its route names, a callback's
    /// handed to it, neither once the subscriber was undeclared.
    #[cfg(feature = "liveliness")]
    pub(super) fn tell_token(
        &self,
        call: &LivelinessCall<Abi::Liveliness>,
        sample: LivelinessSample<'_>,
    ) {
        #[cfg(feature = "advanced")]
        if let Some(row) = call.route() {
            if !call.retired() {
                wz_capi_port::SessionApi::walk_column(
                    self,
                    row,
                    wz_capi_port::column::Entry::Token(&sample),
                );
            }
            return;
        }
        call.hand(sample);
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Core<L, C, Abi>
{
    /// End the gets whose deadline passed by `now_us`: a get whose deadline has passed ends with
    /// zenoh's timeout reply and its Final, at the step's bookkeeping, because the entries are the
    /// registry's.
    fn sweep_gets(&mut self, now_us: u64) {
        #[cfg(feature = "query")]
        {
            let now_ms = now_us / 1000;
            let tables = tables_mut(&mut self.session.app);
            // The tables keep a due time at or before the earliest deadline of a standing get, read
            // with no walk, so a step no get is due at walks none; a get due ends in place, timed
            // out, and the delivery after the hold hands out what it held and its timeout. The walk
            // runs to its end, where the tables settle the due time on the gets still standing.
            if tables.next_get_deadline().is_some_and(|due| due <= now_ms) {
                let mut cursor = 0;
                while let Some(get) = tables.next_expired_get(now_ms, &mut cursor) {
                    tables.time_out_get(get);
                }
            }
        }
        #[cfg(not(feature = "query"))]
        let _ = now_us;
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    CoopEngine<L, C, Abi>
{
    /// The id of something the session holds and never names to a peer (`next_local`).
    #[cfg(feature = "ticker")]
    fn next_local_id(&self) -> u64 {
        self.next_local.fetch_add(1, Ordering::Relaxed)
    }

    /// Spend every interest id of the session of each face whose link is up, as a session that
    /// has asked `u32::MAX` Interests has.
    #[cfg(all(test, feature = "std", feature = "liveliness-get"))]
    pub(crate) fn spend_interest_ids(&self) {
        let Some(guard) = self.live() else {
            return;
        };
        let core = &guard.0;
        let mut asked = None;
        while let Some(face) = core
            .engine
            .transport
            .next_up_face(&core.session.faces, true, asked)
        {
            asked = Some(face);
            if let Some(link) = core.up_wire(face) {
                lend_actions(&link, |actions: &LinkActions<C, SinkOf<L>>| {
                    actions
                        .next_outbound_interest_id
                        .store(u64::from(u32::MAX) + 1, Ordering::Relaxed);
                });
            }
        }
    }

    /// A matching listener's declaration, `declare`, made in the tables under the session's lock
    /// taken inside the one link's place (`Self::live_on_link`): its new Interest asked of each
    /// link and its first verdict delivered once both are let go, or the refusal, its callback
    /// let go of with neither held.
    fn matching_declared(
        &self,
        declare: impl FnOnce(&mut Core<L, C, Abi>) -> MatchingDeclared<Abi::Matching>,
    ) -> Result<MatchId, Declined> {
        // The listener's callback the tables refuse, let go of once neither is held: the
        // declaration answers only why, so its answer carries no callback.
        let mut refused_call = None;
        let declared = self.planned(|core, legs| -> Result<MatchId, Declined> {
            let watching = match declare(core) {
                Ok(watching) => watching,
                Err(refused) => {
                    refused_call = Some(refused.callback);
                    return Err(Declined::from(refused.why));
                }
            };
            // The listener's row holds a place in the replay's order that tells nothing, counted
            // by each face as it is declared, so the places after it stay where the faces count
            // them; then a listener on a key asks its own Interest of each link from its row, and
            // one on a filter asks nothing.
            core.announce(DeclaredRow::of(watching.handle), None, legs);
            if let Some(opened) = watching.interest {
                core.announce(DeclaredRow::of(opened.handle), None, legs);
            }
            // A listener that matches already is told so as it is declared, as zenoh-pico tells
            // it (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_ctx_add_callback`):
            // its row is owed its first verdict whether or not a filter's status changed here.
            self.read_matching(core);
            Ok(watching.handle.to_word())
        });
        drop(refused_call);
        match declared {
            Some(Ok(id)) => {
                self.tell_matching(true);
                Ok(id)
            }
            Some(Err(why)) => Err(why),
            None => Err(Declined::Closed),
        }
    }

    /// Read the verdict of every matching listener off what the peers and the session itself
    /// declare now, each one that changed owed to its callback in its row: after a step that wrote
    /// the faces' tables, and after each declaration of the session's own that may move a verdict.
    /// Whether one changed, which the caller hands out once it lets the lock go
    /// (`Self::tell_matching`).
    fn read_matching(&self, core: &Core<L, C, Abi>) -> bool {
        let peers = core.peers();
        core.session
            .matching
            .read_at(core.session.matching.written());
        let mut cursor = 0;
        let mut changed = false;
        while tables(&core.session.app)
            .next_matching_change(&mut cursor, &peers)
            .is_some()
        {
            changed = true;
        }
        changed
    }

    /// Ask the session's own queryables a get of this session, as zenoh-pico's
    /// `_z_session_deliver_query_locally` does after the query went out: each queryable that
    /// matches holds the get's Final, the Final is owed now and the row `own` took for it is let
    /// go, so it reaches the get once the last of them has answered, at once when none matched.
    /// `get` is the get read off `opts`, none where the wire refuses its Query, which asks none.
    /// The queryables it matched, which the get hands its query itself ([`Self::hand_own_get`]).
    #[cfg(feature = "local-queryable")]
    fn ask_own_queryables(
        &self,
        core: &mut Core<L, C, Abi>,
        own: query::OwnFinalHold<'_, Abi>,
        opts: &QueryOptionsOf<'_>,
        get: Option<&OwnQuery<'_>>,
        ended: &core::cell::Cell<bool>,
    ) -> query::Asked<Abi> {
        let rid = own.rid();
        let qos = opts.qos.unwrap_or(QosLevel::DEFAULT);
        // The session's queryables only begin a call and hold the query's Final
        // (`QueryPlane::arrive`, `QueryPlane::arrive_own`), so none writes a reply here, under
        // the lock: one that did would be refused, its query having no route from there.
        let mut hand = core.hand();
        if let Some(get) = get {
            let query = get.record();
            self.plane.asking_locally(|| {
                hand.ask_own_queryables(
                    opts.effective_target(),
                    self.reply_keys,
                    &query,
                    &mut wz_session_core::reply_pass::NoReplyUnderLock,
                )
            });
        }
        self.plane
            .with_holds(|holds| holds.owe(query::LOCAL_QUERY, rid, qos));
        // The session's own leg is the get's last and, for a get no token can cancel, holds its
        // asker's own leg (`Self::hold_leg`), so its Final owed now may end the get, which the
        // delivery after the issue hands out.
        if own.release().is_some() {
            hand.end_local_leg(rid);
            self.note_ended_gets(&core.session, ended);
        }
        self.plane.take_asked()
    }

    /// Hand the session's own get to each of its queryables it was asked of, inside the get and
    /// with no lock held, then hand out what they answered. Each is called at once on the caller's
    /// thread, one whose callback this thread is inside of as well, as zenoh-pico's
    /// `_z_session_deliver_query_locally` hands it to `_z_trigger_queryables`, which calls each
    /// callback where it stands (`vendor/zenoh-pico/src/session/queryable.c` @
    /// `qle_info->_callback(&query, qle_info->_arg);`): a callback is called through a shared
    /// borrow, from inside itself too, so nothing of the query is kept or copied. A query whose
    /// value lies in a buffer of shared memory (`shm`) hands it as the range of the page a
    /// receiver of this session views, which a queryable that keeps the value takes a share of, as
    /// the session's own subscriber is handed a put's buffer; a buffer that gives no view is handed
    /// its bytes.
    #[cfg(feature = "local-queryable")]
    fn hand_own_get(
        &self,
        asked: query::Asked<Abi>,
        get: Option<&OwnQuery<'_>>,
        #[cfg(feature = "transport-shm")] shm: InShm<'_>,
    ) {
        // A callback that steps the session or asks a get from inside one of these hands out
        // nothing itself, as one inside a delivery does.
        let get = get.map(OwnQuery::record);
        #[cfg(feature = "transport-shm")]
        let view = shm.and_then(wz_session_core::extshm::ShmSendHandle::receiver_view);
        #[cfg(feature = "transport-shm")]
        let get = get.map(|record| QueryRef {
            payload_shared: view.as_ref().or(record.payload_shared),
            ..record
        });
        self.deliveries.within(|_| {
            // A get whose Query the wire refuses asked none of them.
            let Some(get) = get else {
                return;
            };
            for call in asked {
                self.run_queryable(&call, &get, query::LOCAL_QUERY);
                self.end_own_call(call);
            }
        });
    }

    /// End `call`, which the session's own get made of one of its queryables: a row whose last
    /// call it was is let go of here, with no lock held, as a link's query's walk lets it go
    /// (`queries`).
    #[cfg(feature = "local-queryable")]
    fn end_own_call(&self, call: QueryableCall<Abi::Queryable>) {
        self.entity_call_ended(call.end());
    }

    /// Hand the snapshot `get` names each of the session's own tokens its key `keyexpr` meets, on
    /// this thread, then end its leg on the session itself, the last leg ending the get, which
    /// `ended` notes for the issue to hand out. Each token is handed as a history's is
    /// ([`Self::tell_history`]): under the session's lock its key is copied into a buffer on this
    /// stack and admitted to the snapshot's row, the lock is let go of, and the call is made. The
    /// next is looked for above the id of the last, so a token declared or retracted meanwhile is
    /// handed or passed over in its turn; a snapshot that ended meanwhile admits none, and a
    /// session closed meanwhile hands no more, its close ending the get.
    #[cfg(wz_own_snapshot)]
    fn hand_own_tokens(
        &self,
        get: PendingGetHandle,
        keyexpr: &str,
        ended: &core::cell::Cell<bool>,
    ) {
        let interest_id = u64::from(wz_session_core::session_tables::snapshot_interest_of(get));
        // Written only as far as each key's bytes, as a history's buffer is.
        let mut key = wz_session_core::bounded::PlacedText::<{ caps::MAX_KEYEXPR_BYTES }>::new();
        let mut after = None;
        loop {
            let Some(mut held) = self.live() else {
                return;
            };
            let Some((id, text)) =
                registry::next_own_token(tables(&held.0.session.app), keyexpr, after)
            else {
                held.0.hand().end_own_tokens(get);
                self.note_ended_gets(&held.0.session, ended);
                return;
            };
            after = Some(id);
            key.clear();
            // A token's key is held to the same bound as the buffer: one past it is no token.
            if key.push_str(text).is_err() {
                continue;
            }
            let reply =
                wz_session_core::declare::liveliness_get::token_reply(interest_id, key.as_str());
            let call = held.0.hand().admit_own_token(get, &reply);
            drop(held);
            if let Some(call) = call {
                self.make_get_call(call, &reply);
            }
        }
    }

    /// Whether write filter `id` holds what it filters back: a filter is created suppressing,
    /// until a peer declares what it counts, or the session itself does when it counts its own
    /// (`vendor/zenoh-pico/src/net/filtering.c` @ `ctx->state = WRITE_FILTER_ACTIVE`). A filter
    /// the session does not hold holds nothing back.
    fn filter_active_in(core: &Core<L, C, Abi>, id: FilterId) -> bool {
        let Some(handle) = row_of(id) else {
            return false;
        };
        // What the peers answered is kept by the filter's row until a face's tables are written.
        let open = tables(&core.session.app).write_filter_open(handle, &core.peers());
        open.is_some_and(|open| !open)
    }

    /// What write filter `id` answers link by link (`wz_capi_port::SessionApi::write_filter_links`): each
    /// face that is up and each group, by the slot it is numbered by, whose peers declared what
    /// the filter counts, and to which a write of its entity goes now, as a put reaches it: not at
    /// all while the filter holds the write back ([`Self::holds_back_in`]), else to the faces and
    /// groups its set and the session's scope take it to ([`Reach`]). A group the filters do not
    /// ask, whose members declare nothing, has no peer that declared a match. `None` for a filter
    /// the session does not hold.
    #[cfg(feature = "filter-links")]
    fn filter_links_in(
        core: &Core<L, C, Abi>,
        published: Published<'_>,
        id: FilterId,
    ) -> Option<wz_capi_port::FilterLinks> {
        let row = tables(&core.session.app).write_filter(row_of(id)?)?;
        let (plane, keyexpr) = (row.plane(), row.key());
        let declared = FilterMatch::counting(plane, keyexpr);
        let reach = Reach::new(
            row.links(),
            FilterMatch::under(core.engine.policy.write_filter_scope(), plane, keyexpr),
        );
        let goes = !Self::holds_back_in(core, published, id);
        let mut links = wz_capi_port::FilterLinks::default();
        for (_, place) in core.session.faces.placed() {
            if place.face.up(place.row).is_none() {
                continue;
            }
            links.note(
                link_sets::face_link(place.row).slot(),
                declared.declared_on(place.row),
                goes && reach.face(place.row),
            );
        }
        #[cfg(feature = "group")]
        for group in core.engine.groups.joins() {
            let row = core.session.faces.get(group.at()).map(|place| &*place.row);
            let link = row.map_or(
                wz_session_core::link_restriction::FaceLink::UNNAMED,
                link_sets::face_link,
            );
            let asked = group.declarations().asks_for_filters();
            links.note(
                link.slot(),
                asked && row.is_some_and(|row| declared.declared_on(row)),
                goes && reach.group(group.declarations(), row),
            );
        }
        Some(links)
    }

    /// Where the token `declared` names stands with each link it may use (its row's set): a face
    /// that is up tells its peer of the session's declarations in its replay's order, so it told
    /// the token once its replay is past the token's place, and owes it until then, held back when
    /// the replay's last turn was refused (`Replay::has_told`, `Replay::held_back`); a group that
    /// stands was told it as it was declared, when the group's declarations announce a token.
    /// `None` for a row that names no standing entity.
    #[cfg(all(feature = "link-sets", feature = "liveliness"))]
    fn token_state_in(
        core: &Core<L, C, Abi>,
        declared: DeclaredRow,
    ) -> Option<wz_capi_port::TokenState> {
        let tables = tables(&core.session.app);
        let (id, _) = tables.entity_of(declared)?;
        let links = tables.links_of(declared);
        let place = core.place_of(declared);
        let mut state = wz_capi_port::TokenState::default();
        for (_, at) in core.session.faces.placed() {
            let link = link_sets::face_link(at.row);
            if at.face.up(at.row).is_none() || !links.admits(link) {
                continue;
            }
            if at.face.up.replay.has_told(place) {
                state.note_told(link.slot());
            } else {
                state.owed = true;
                state.held_back |= at.face.up.replay.held_back();
            }
        }
        #[cfg(feature = "group")]
        for group in core.engine.groups.joins() {
            let announced = group
                .declarations()
                .announced_id(
                    wz_session_core::declare_form::GroupDeclaration::Token,
                    id,
                    Locality::Any,
                )
                .is_some();
            if group.has_ended() || !announced || !link_sets::reaches_group(links, group.row()) {
                continue;
            }
            let row = core.session.faces.get(group.at()).map(|place| &*place.row);
            let link = row.map_or(
                wz_session_core::link_restriction::FaceLink::UNNAMED,
                link_sets::face_link,
            );
            state.note_told(link.slot());
        }
        #[cfg(not(feature = "group"))]
        let _ = id;
        Some(state)
    }

    /// [`Self::filter_active_in`], except on a session that holds a group the filter does not
    /// ask: such a group is sent a write whatever the filter says, as the tokio engine sends one
    /// (`GroupDeclarations::asks_for_filters`), since on it zenoh-pico sends what its filter would
    /// hold back. Without a group no write must reach anyone regardless.
    ///
    /// Under `write-filter-scope = off` nothing is held back: the deployment's peers declare
    /// nothing, so the filter's answer would hold every write back for good. The filter's own
    /// answer, which a matching status reports, is the same under every scope.
    ///
    /// Read as the filter's verdict was published (`Core::publish_verdicts`), published first
    /// when what it is read off moved under this take: the one answer a put that finds the
    /// session held reads with nothing taken (`Self::dropped_filter`). A filter the session does
    /// not hold holds nothing back.
    fn holds_back_in(core: &Core<L, C, Abi>, published: Published<'_>, id: FilterId) -> bool {
        // What the faces' peers declare reaches the router and not the session once the router
        // speaks for it (`EngineHalf::speaks_on_faces`): the router routes each write by its own
        // tables, and the filter holds nothing back.
        #[cfg(feature = "router")]
        if !core.engine.speaks_on_faces() {
            return false;
        }
        core.publish_verdicts(published);
        row_of(id)
            .and_then(|filter| published.verdicts.holds_back(filter))
            .unwrap_or(false)
    }

    /// How often what the peers declared was searched since the open: what a test of the cost of
    /// a filtered put counts. Read under the lock, uncounted as a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn peer_looks(&self) -> usize {
        self.core.lock().0.session.delivery.counts.peer_looks()
    }

    /// Hand out entity ids from `next` on, none with `None`: how a test reaches the end of the
    /// id space without spending it.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn entity_ids_from(&self, next: Option<EntityId>) {
        tables_mut(&mut self.core.lock().0.session.app).entity_ids_from(next);
    }

    /// Mint key expression ids from `next` on: how a test reaches the wrap of the id space
    /// without spending it. Compiled with the key arena's tests that ask it (`tests::held_keys`),
    /// which a build of the on-use form leaves out.
    #[cfg(all(test, feature = "std", not(wz_on_use)))]
    pub(crate) fn expr_ids_from(&self, next: ExprId) {
        tables_mut(&mut self.core.lock().0.session.app).expr_ids_from(next);
    }

    /// Start the read task on the thread `spawn` makes; idempotent. A system that gives no thread
    /// is answered (`NoThread`), and the task is left not running, so a later start tries again:
    /// zenoh-pico's start answers its task creation's error the same way, and a panic here would
    /// leave the C caller nothing to read on a build that aborts on one.
    #[cfg(feature = "threads")]
    pub(crate) fn start_reader(
        &self,
        spawn: impl FnOnce(ReaderBody<L, C, Abi>) -> Option<(JoinHandle, ThreadId)>,
    ) -> Result<(), ReadTaskStartRefused> {
        let mut reader = lock(&self.reader);
        if let Some(task) = reader.as_ref() {
            if task.thread_id() == Some(os::current()) {
                return Err(ReadTaskStartRefused::CalledFromReadTask);
            }
            return Ok(());
        }
        let Some(engine) = self.hold() else {
            return Ok(());
        };
        // Read under the reader's lock, which every stop moves the run under too.
        let run = self.reader_run.load(Ordering::Acquire);
        let (thread, id) =
            spawn(ReaderBody { engine, run }).ok_or(ReadTaskStartRefused::NoThread)?;
        *reader = Some(ReadTask::Own { thread, id });
        Ok(())
    }

    /// Stop the read task, from a thread that is not it: the library's thread is joined, and a
    /// task of the program's is waited for until its run returns or it is withdrawn.
    #[cfg(feature = "threads")]
    fn stop_reader(&self) -> Result<(), CalledFromReadTask> {
        let (own, stopped) = {
            let mut reader = lock(&self.reader);
            match reader.as_ref() {
                None => return Ok(()),
                Some(task) if task.thread_id() == Some(os::current()) => {
                    return Err(CalledFromReadTask)
                }
                Some(_) => {
                    // The task's run is over: it ends after the step it is in, and a run of the
                    // program's that has not begun begins over.
                    let stopped = self.reader_run.fetch_add(1, Ordering::AcqRel);
                    match reader.take() {
                        Some(ReadTask::Own { thread, .. }) => (Some(thread), stopped),
                        program => {
                            *reader = program;
                            (None, stopped)
                        }
                    }
                }
            }
        };
        // A task still waiting for the reader's seat gives the wait up.
        seat::tell_waiting(&self.core);
        // The step it is in ends now, not at its wait's bound, and the task stands up from the
        // reader's seat: its wait is ended by the session's wake, which every read waits on
        // beside its links.
        if let Some(waker) = &self.reader_wake {
            waker.wake_by_ref();
        }
        match own {
            Some(thread) => thread.join(),
            None => {
                let mut reader = lock(&self.reader);
                while reader.as_ref().and_then(ReadTask::program_run) == Some(stopped) {
                    reader = self.reader_ended.wait(reader);
                }
            }
        }
        Ok(())
    }

    /// The queryables of the session's history caches: the rows its open kept for them, the
    /// share of them the caches take now and the caches' queryables declared. `None` once the
    /// session is closed.
    #[cfg(feature = "queryable")]
    pub fn history_queryables(&self) -> Option<wz_session_core::session_tables::HistoryQueryables> {
        let core = self.live()?;
        Some(tables(&core.0.session.app).history_queryables())
    }

    /// State the share of the rows the open kept for history caches the caches take from now on
    /// (`SessionTables::share_history_queryables`): at most the rows kept, refused past them with
    /// nothing changed.
    #[cfg(feature = "queryable")]
    pub fn share_history_queryables(&self, share: usize) -> Result<(), HistoryShareRefused> {
        let mut core = self.live().ok_or(HistoryShareRefused::Closed)?;
        tables_mut(&mut core.0.session.app)
            .share_history_queryables(share)
            .map_err(|refused| HistoryShareRefused::PastKept {
                reserved: refused.reserved,
            })
    }

    /// Arm the read task for a thread the program makes ([`Self::run_program_reader`]): from
    /// here a stop and a close wait for the run to return, or for the task to be withdrawn
    /// ([`Self::cancel_program_reader`]). [`ProgramTaskRefused::TaskRuns`] while a read task
    /// serves the session already, the library's or one armed; [`ProgramTaskRefused::Closed`]
    /// for a closed session.
    #[cfg(feature = "threads")]
    pub(crate) fn arm_program_reader(&self) -> Result<(), ProgramTaskRefused> {
        if CoopEngine::is_closed(self) {
            return Err(ProgramTaskRefused::Closed);
        }
        let mut reader = lock(&self.reader);
        if reader.is_some() {
            return Err(ProgramTaskRefused::TaskRuns);
        }
        // Read under the reader's lock, which every stop moves the run under too.
        let run = self.reader_run.load(Ordering::Acquire);
        *reader = Some(ReadTask::Armed { run });
        Ok(())
    }

    /// Run the armed read task on the calling thread until it is told to stop or the session
    /// ends. [`ProgramTaskRefused::NotArmed`] for a task not armed, or whose run began already;
    /// [`ProgramTaskRefused::Stopped`] for one stopped, or a session that ended, before the run
    /// began, which runs nothing. Either way the library holds nothing of the thread once this
    /// returns.
    #[cfg(feature = "threads")]
    pub(crate) fn run_program_reader(&self) -> Result<(), ProgramTaskRefused> {
        let run = {
            let mut reader = lock(&self.reader);
            let Some(ReadTask::Armed { run }) = reader.as_ref() else {
                return Err(ProgramTaskRefused::NotArmed);
            };
            let run = *run;
            *reader = Some(ReadTask::Running {
                run,
                id: os::current(),
            });
            run
        };
        let ran = match self.hold() {
            Some(engine) if self.reader_run.load(Ordering::Acquire) == run => {
                ReaderBody { engine, run }.run();
                Ok(())
            }
            _ => Err(ProgramTaskRefused::Stopped),
        };
        let mut reader = lock(&self.reader);
        if reader.as_ref().and_then(ReadTask::program_run) == Some(run) {
            *reader = None;
        }
        self.reader_ended.notify_all();
        ran
    }

    /// Withdraw the armed read task, which no thread of the program's will run: a stop waiting
    /// for it returns. [`ProgramTaskRefused::Begun`] once its run has begun;
    /// [`ProgramTaskRefused::NotArmed`] for no task of the program's.
    #[cfg(feature = "threads")]
    pub(crate) fn cancel_program_reader(&self) -> Result<(), ProgramTaskRefused> {
        let mut reader = lock(&self.reader);
        match reader.as_ref() {
            Some(ReadTask::Armed { .. }) => {
                *reader = None;
                self.reader_ended.notify_all();
                Ok(())
            }
            Some(ReadTask::Running { .. }) => Err(ProgramTaskRefused::Begun),
            _ => Err(ProgramTaskRefused::NotArmed),
        }
    }

    /// Declare the entity `order` names on `keyexpr`, limited to the links of `links`: the port's
    /// declaration of every kind, on every link or on a set (`wz_capi_port::SessionApi::declare_entity_on_wire`
    /// and its twin on a set), each kind's arm handing the one out-of-line declaration its order.
    /// The caller has admitted the set (`Self::refuses_links`).
    // Left to inline into the key step's one body (`wz_capi_port::SessionApi::declare_entity`), whose own
    // match on the door's kind then reaches one arm here.
    #[inline]
    fn declare_on(
        &self,
        keyexpr: &str,
        wire: WireKey,
        links: LinkRestriction,
        retraction: Option<RetractionKey>,
        order: wz_capi_port::EntityOrder<Abi>,
    ) -> Result<Declared<EntityRow>, Declined> {
        use wz_capi_port::EntityOrder as Order;
        match order {
            Order::Subscriber {
                allowed_origin,
                sink,
            } => self.declare_row(
                keyexpr,
                retraction.map_or(Retraction::ById, Retraction::Named),
                links,
                Some(RowOrder::Subscriber {
                    wire,
                    origin: allowed_origin,
                    sink,
                }),
            ),
            #[cfg(feature = "queryable")]
            Order::Queryable {
                complete,
                history,
                allowed_origin,
                sink,
            } => self.declare_row(
                keyexpr,
                retraction.map_or(Retraction::ById, Retraction::Named),
                links,
                Some(RowOrder::Queryable {
                    wire,
                    origin: allowed_origin,
                    complete,
                    history,
                    sink,
                }),
            ),
            // zenoh-pico's token takes the session's next entity id
            // (`vendor/zenoh-pico/src/net/liveliness.c` @ `uint32_t id = _z_get_entity_id(_Z_RC_IN_VAL(zn));`).
            // A token's retraction names its key as its announcement does, and no door lends its
            // key.
            #[cfg(feature = "liveliness")]
            Order::Token => {
                let named = if retraction.is_some() {
                    Retraction::AsAnnounced
                } else {
                    Retraction::ById
                };
                self.declare_row(keyexpr, named, links, Some(RowOrder::Token { wire }))
                    .map(|declared| Declared {
                        id: declared.id,
                        key: KeyView::ABSENT,
                    })
            }
            #[cfg(feature = "liveliness")]
            Order::LivelinessSubscriber { history, sink } => {
                self.declare_liveliness_subscriber(keyexpr, wire, history, links, sink)
            }
            // A kind this build keeps no row of, which another crate of the build turned on in the
            // port: what the order handed goes with the refusal. Without that crate the kind is
            // no variant of the order, and this arm is compiled to nothing.
            _ => Err(Declined::NotBuilt),
        }
    }

    /// Declare a liveliness subscriber on `keyexpr`, asking for the tokens as `wire` names them
    /// on the links of `links`: the port's declaration of the kind
    /// ([`wz_capi_port::SessionApi::declare_entity_on_wire`]), which hands it the tokens the session knows
    /// first with `history`.
    #[cfg(feature = "liveliness")]
    fn declare_liveliness_subscriber(
        &self,
        keyexpr: &str,
        wire: WireKey,
        history: bool,
        links: LinkRestriction,
        sink: Abi::Liveliness,
    ) -> Result<Declared<EntityRow>, Declined> {
        // Its Interest names no key when it ends: its id alone does.
        let declared = self.declare_row(
            keyexpr,
            Retraction::ById,
            links,
            Some(RowOrder::LivelinessSubscriber {
                wire,
                history,
                sink,
            }),
        )?;
        // The row is a liveliness subscriber's, named by its handle's bits.
        let handle: LivelinessSubscriberHandle =
            row_of(row_id_of(declared.id)).ok_or(Declined::Closed)?;
        // With `history`, the subscriber is handed the tokens the session already knows before
        // the peers are asked for the rest, as zenoh-pico's is
        // (`vendor/zenoh-pico/src/net/liveliness.c` @ `_z_liveliness_subscription_trigger_history`):
        // on this thread, one at a time, with the session let go of while each is handed. A token
        // a peer's answer repeats is not handed again: the first declaration of an id wins.
        if history {
            self.hand_history(handle);
            self.planned(|core, legs| core.ask_liveliness_subscriber(handle, legs))
                .ok_or(Declined::Closed)?;
        }
        // A subscriber its own history's callback undeclared names no key, there being no record
        // left to lend one from, so the door binds no loan, as for a subscriber already gone. One
        // that stands is lent the row's text, which does not move while the row stands.
        let lent = self.live().and_then(|guard| {
            let tables = tables(&guard.0.session.app);
            tables
                .liveliness_subscribers()
                .get(handle)
                .map(|row| lent_key(tables, row.key().lent()))
        });
        Ok(Declared {
            id: declared.id,
            key: lent.unwrap_or(KeyView::ABSENT),
        })
    }
}

/// An entity's key, as its row in `tables` keeps it ([`RowKey`]), lent with the declaration the
/// row holds that the key is lent with: that of the entity's own key, or else the one the key is
/// named by. The caller holds the session, and the row `key` was read off stands.
fn lent_key<Abi: EngineCallbacks>(tables: &CoopTables<Abi>, key: RowKey) -> KeyView {
    // SAFETY: the caller's: the row stands, so its text is where it was read.
    let text = unsafe { key.text() };
    // A declaration on a set names the key only on the links of its set, so the program, which
    // may name the key on any link, is lent the text alone.
    match key
        .held
        .and_then(|handle| Some((handle, tables.keyexpr(handle)?)))
        .filter(|(_, row)| link_sets::states_no_set(row.links()))
    {
        // SAFETY: the session's rows lie in its region, in the span lent at its open, or in the
        // rows their table took at its first (`RowPolicy`), none of which moves while the session's
        // state stands; and the entity's row holds the declaration until the entity is retracted.
        Some((handle, row)) => unsafe {
            KeyView::holding(text, handle, row.key(), row.id(), row.head().count())
        },
        None => KeyView::literal(text),
    }
}

// A key's hold and a periodic job's handle name the session by these alone, so the doors that
// reach the engine as its own type make no table of all of its operations for them.
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    wz_capi_port::KeyHolds for CoopEngine<L, C, Abi>
{
    #[inline(never)]
    fn release_keyexpr(&self, row: KeyexprHandle) {
        #[cfg(test)]
        self.takes.holds.fetch_sub(1, Ordering::Relaxed);
        let released = self.planned(|core, legs| {
            // A row that went names nothing, whichever declaration took its slot or its id since.
            core.let_go_of_keyexpr(row, legs);
        });
        // On a session a step ended the hold goes back to the tables alone, the last taking the
        // row, with nothing told ([`Self::unreleased`]), as zenoh-pico unregisters a declaration
        // before it sends its retraction (`vendor/zenoh-pico/src/net/primitives.c` @
        // `z_result_t ret = _z_unregister_resource(zn, rid, NULL);`).
        if released.is_some() {
            return;
        }
        if let Some(mut core) = self.unreleased() {
            let _ = tables_mut(&mut core.0.session.app).undeclare_keyexpr(row);
        }
    }

    #[inline(never)]
    fn retain_keyexpr(&self, row: KeyexprHandle) -> Result<(), HoldRefused> {
        let Some(mut core) = self.live() else {
            return Err(HoldRefused::Gone);
        };
        // One more hold of the row in the session's one table set; nothing goes on the wire.
        let tables = tables_mut(&mut core.0.session.app);
        if tables.retain_keyexpr(row) {
            #[cfg(test)]
            self.takes.holds.fetch_add(1, Ordering::Relaxed);
            Ok(())
        } else if tables.keyexpr(row).is_some() {
            Err(HoldRefused::Full)
        } else {
            Err(HoldRefused::Gone)
        }
    }

    #[inline(never)]
    fn declared_prefix(&self, row: KeyexprHandle, key: &str) -> Option<(ExprId, usize)> {
        let core = self.live()?;
        tables(&core.0.session.app).declared_prefix(row, key)
    }

    // The tally of the holds handed out (`Takes::holds`) counts the ones taken and given back at
    // their rows as it counts the ones the session took and was given back.
    #[cfg(test)]
    fn counted_at_row(&self, change: isize) {
        self.takes.holds.fetch_add(change, Ordering::Relaxed);
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    wz_capi_port::Tickers for CoopEngine<L, C, Abi>
{
    #[cfg(feature = "ticker")]
    fn start_ticker(&self, period_ms: u64, tick: Tick) -> Result<TickerId, Declined> {
        let mut core = self.live().ok_or(Declined::Closed)?;
        let id = self.next_local_id();
        let now_ms = core.0.engine.clock.now_us() / 1000;
        // A job a subscriber's column owns holds the column's place in its row while it stands.
        #[cfg(feature = "advanced")]
        let hold = tick
            .owner()
            .and_then(|owner| column_hold_of(&core.0.session.app, owner));
        #[cfg(not(feature = "advanced"))]
        let hold = JobHold;
        // A table of the build's `MAX_TICKERS` rows, reserved at the open: a start past them is
        // refused as a full table.
        let started = core
            .0
            .engine
            .tickers
            .start(id, period_ms, tick, hold, now_ms);
        // A refused job is let go of with no lock held, as a stopped one is: what it holds may
        // take the session's lock as it goes.
        drop(core);
        match started {
            Ok(()) => Ok(id),
            Err(refused) => {
                drop(refused);
                Err(Declined::TableFull)
            }
        }
    }

    // Out of line, as the table operations below are: every place an entity's periodic job is
    // let go of calls this one body rather than holding the table's walk of its own.
    #[cfg(feature = "ticker")]
    #[inline(never)]
    fn stop_ticker(&self, id: TickerId) {
        // Read whether or not the session closed: a job a close found running keeps its row
        // until its runner lets it go (`Tickers::take_all`).
        let stopped = self.core.lock_called().0.engine.tickers.stop(id);
        match stopped {
            // Let go of with no lock held, as a run's end lets a job go: the job, then its row's
            // hold of the column that owns it.
            wz_session_core::periodic_jobs::Stopped::Taken(tick, _hold) => drop(tick),
            // A run in flight: joined until its runner has let the job go and told so, at once
            // inside its own run or another delivery of the session, where the run's end lets it
            // go.
            wz_session_core::periodic_jobs::Stopped::Running => {
                self.join(&mut || self.core.lock_called().0.engine.tickers.holds(id));
            }
            wz_session_core::periodic_jobs::Stopped::Not => {}
        }
    }
}

// Whether this thread is inside a callback of the session: the one mark its deliveries keep.
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    EngineDeliveries for CoopEngine<L, C, Abi>
{
    fn delivers_here(&self) -> bool {
        self.deliveries.delivers_here()
    }
}

// The operations a door of a C ABI calls on the session's tables are out of line: the engine is
// one type per build, so each is one body the doors call, counted as the engine's, and not a
// copy inside each door.
// The declarations' operations of the session, which the engine's inherent methods of the same
// names carry, so a door that names the engine's type calls them without the trait.
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    CoopEngine<L, C, Abi>
{
    /// Declare an entity on every link ([`SessionApi::declare_entity_on_wire`]).
    // Left to inline into the key step's one body (`wz_capi_port::SessionApi::declare_entity`).
    #[inline]
    pub fn declare_entity_on_wire(
        &self,
        keyexpr: &str,
        wire: WireKey,
        retraction: Option<RetractionKey>,
        order: wz_capi_port::EntityOrder<Abi>,
    ) -> Result<Declared<EntityRow>, Declined> {
        self.declare_on(keyexpr, wire, LinkRestriction::Any, retraction, order)
    }

    /// Declare an entity on a set of links ([`SessionApi::declare_entity_on_link_set`]).
    // A set is honoured where the build keeps sets and the session's policy admits one, and
    // refused by name otherwise, with nothing declared.
    pub fn declare_entity_on_link_set(
        &self,
        keyexpr: &str,
        wire: WireKey,
        links: LinkRestriction,
        retraction: Option<RetractionKey>,
        order: wz_capi_port::EntityOrder<Abi>,
    ) -> Result<Declared<EntityRow>, Declined> {
        if links.is_restricted() && self.refuses_links() {
            return Err(Declined::NotHonoured(
                wz_capi_port::StatementNotHonoured::Links,
            ));
        }
        self.declare_on(keyexpr, wire, links, retraction, order)
    }

    /// The session's [`SessionApi::filter_key_loan`].
    // The filter's row holds the words, standing where it was put until it is undeclared. Out of
    // line: each reader of a publisher's key inlined the hold and the lookup.
    #[inline(never)]
    pub fn filter_key_loan(
        &self,
        id: FilterId,
    ) -> Option<NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>> {
        let handle = row_of(id)?;
        let guard = self.live()?;
        tables(&guard.0.session.app)
            .write_filter(handle)
            .map(|row| row.key_loan())
    }

    /// The session's [`SessionApi::filter_facts`].
    // As `filter_key_loan`. Out of line: a publisher's declaration and its id doors read the facts
    // by this one body.
    #[inline(never)]
    pub fn filter_facts(
        &self,
        id: FilterId,
    ) -> Option<NonNull<[usize; wz_session_core::session_tables::FILTER_FACTS_WORDS]>> {
        let handle = row_of(id)?;
        let guard = self.live()?;
        tables(&guard.0.session.app)
            .write_filter(handle)
            .map(|row| row.facts())
    }

    /// The session's [`SessionApi::filter_schema`].
    // The schema lies where the session keeps its keys, held by the row until it is undeclared.
    // Out of line: every send of a publisher whose encoding has a schema reads it by this body.
    #[inline(never)]
    pub fn filter_schema(&self, id: FilterId) -> Option<wz_capi_port::BytesView> {
        let handle = row_of(id)?;
        let guard = self.live()?;
        tables(&guard.0.session.app)
            .write_filter(handle)
            .and_then(|row| row.schema())
            .map(wz_capi_port::BytesView::of)
    }

    /// The session's [`SessionApi::declare_matching_listener`].
    pub fn declare_matching_listener(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        sink: Abi::Matching,
        // The session's own subscribers count under the `local-subscriber` policy and its own
        // queryables under `local-queryable`, and nothing of its own does otherwise: zenoh-pico's default build
        // (`Z_FEATURE_LOCAL_SUBSCRIBER` and `Z_FEATURE_LOCAL_QUERYABLE` 0) delivers nothing
        // locally.
        count_local: bool,
    ) -> Result<MatchId, Declined> {
        // A build that keeps no filter rows for a listener on a key, or does not hold the plane,
        // refuses it first, with nothing taken. Every refusal lets `sink` go as it returns, before
        // the caller hears of it.
        #[cfg(not(feature = "key-matching-listener"))]
        {
            let _ = (plane, keyexpr, sink, count_local);
            Err(Declined::NotBuilt)
        }
        #[cfg(feature = "key-matching-listener")]
        {
            if !counts(plane) {
                return Err(Declined::NotBuilt);
            }
            // The listener is a row of the session's tables on a write filter of its own, which
            // holds an Interest: a full table, a key the session cannot hold or an Interest it
            // cannot hold or number refuses it before anything is asked, as a listener that could
            // ask no peer would never hear one.
            self.matching_declared(|core| {
                tables_mut(&mut core.session.app).declare_matching_listener_on(
                    plane_of(plane),
                    keyexpr,
                    counts_own(plane, count_local, &core.engine.policy),
                    ListenerRow::listening(sink),
                )
            })
        }
    }

    /// The session's [`SessionApi::declare_matching_listener_in`].
    // An entity that sends or asks the peers alone is told what they declare, and one that sends
    // to both what either does, by the listener on a key. One that sends to its own session alone
    // is told what that session declares, as zenoh's status of it reads that session's
    // subscribers and queryables (`zenoh/src/api/session.rs` @
    // `Locality::SessionLocal => Ok(self.matching_status_local(key_expr, matching_type)),`): a
    // filter of its own that asks the peers nothing, counting what the session delivers to
    // itself (`counts_own`), so nothing where its policy delivers nothing locally.
    #[cfg(feature = "key-matching-listener")]
    pub fn declare_matching_listener_in(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        sink: Abi::Matching,
        locality: Locality,
    ) -> Result<MatchId, Declined> {
        if locality.allows_remote() {
            return self.declare_matching_listener(plane, keyexpr, sink, locality.allows_local());
        }
        if !counts(plane) {
            return Err(Declined::NotBuilt);
        }
        self.matching_declared(|core| {
            tables_mut(&mut core.session.app).declare_local_matching_listener_on(
                plane_of(plane),
                keyexpr,
                counts_own(plane, true, &core.engine.policy),
                ListenerRow::listening(sink),
            )
        })
    }

    /// The session's [`SessionApi::matching_status`].
    // Read as its listener reads it (`Self::declare_matching_listener_in`): the session's own
    // entities, whatever their origin, where `locality` admits them and the session delivers to
    // itself, and what the
    // peers declared to it where `locality` admits them. zenoh's reads its own first and the
    // peers' only where its own match nothing (`zenoh/src/api/session.rs` @
    // `let local_match = self.matching_status_local(key_expr, matching_type);`).
    #[cfg(feature = "key-matching-listener")]
    pub fn matching_status(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        locality: Locality,
    ) -> Option<bool> {
        use wz_session_core::session_tables::PeerDeclarations;
        if !counts(plane) {
            return None;
        }
        let guard = self.live()?;
        let core = &guard.0;
        let own = counts_own(plane, locality.allows_local(), &core.engine.policy)
            && tables(&core.session.app).local_matches(plane_of(plane), keyexpr);
        Some(own || (locality.allows_remote() && core.peers().declares(plane_of(plane), keyexpr)))
    }

    /// The session's [`SessionApi::declare_filter_matching_listener`].
    #[inline(never)]
    pub fn declare_filter_matching_listener(
        &self,
        filter: FilterId,
        sink: Abi::Matching,
    ) -> Result<EntityRow, Declined> {
        let handle = row_of(filter).ok_or(Declined::Closed)?;
        // The listener is a callback of the filter's row, which it reads and goes with, and asks
        // nothing of its own, as zenoh-pico's is a callback of its entity's filter. Its row is
        // named by its handle's word under a listener's tag, so the one undeclaration of every
        // entity retracts it.
        self.matching_declared(|core| {
            tables_mut(&mut core.session.app)
                .declare_matching_listener(handle, ListenerRow::listening(sink))
                .map(|handle| Watching {
                    handle,
                    interest: None,
                })
        })
        .map(EntityRow::of_matching)
    }

    /// The session's [`SessionApi::undeclare_matching_listener`].
    pub fn undeclare_matching_listener(&self, id: MatchId) {
        if let Some(handle) = row_of::<kind::MatchingListener>(id) {
            self.undeclare_row(DeclaredRow::of(handle));
        }
    }

    /// The session's [`SessionApi::declare_write_filter`].
    // Left to inline into the key step's body (`wz_capi_port::SessionApi::declare_filtered`), as
    // `declare_entity_on_wire` is into `wz_capi_port::SessionApi::declare_entity`'s.
    pub fn declare_write_filter(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        wire: &WireKey,
        ask: Option<InterestAsk<'_>>,
        // See `declare_matching_listener`: the session's own subscribers count with
        // `local-subscriber`.
        count_local: bool,
        schema: Option<&[u8]>,
    ) -> Result<Declared<FilterId>, Declined> {
        self.declare_filter_on(
            wz_capi_port::FilterOrder {
                plane,
                keyexpr,
                wire,
                ask,
                count_local,
                schema,
            },
            LinkRestriction::Any,
        )
    }

    /// The session's [`SessionApi::declare_write_filter_on_link_set`].
    // Refused by name where the session honours no set, as an entity's is; else the row keeps the
    // set from its declaration, before its Interest is told to the faces the set admits.
    pub fn declare_write_filter_on_link_set(
        &self,
        filter: wz_capi_port::FilterOrder<'_>,
        links: LinkRestriction,
    ) -> Result<Declared<FilterId>, Declined> {
        if links.is_restricted() && self.refuses_links() {
            return Err(Declined::NotHonoured(
                wz_capi_port::StatementNotHonoured::Links,
            ));
        }
        self.declare_filter_on(filter, links)
    }

    /// The session's [`SessionApi::asks_write_filters_on_link_set`].
    // Every build: one without sets refuses a set at the key's declaration, before anything is
    // declared or told.
    pub fn asks_write_filters_on_link_set(&self) -> bool {
        true
    }

    /// The session's [`SessionApi::write_filter_active`].
    // Out of line: every door that reads a filter's matching status is this one call, which
    // would carry the hold and the peers' answer inlined.
    #[inline(never)]
    pub fn write_filter_active(&self, id: FilterId) -> bool {
        let Some(core) = self.live() else {
            return false;
        };
        Self::filter_active_in(&core.0, id)
    }

    /// The session's [`SessionApi::write_filter_holds_back`].
    pub fn write_filter_holds_back(&self, id: FilterId) -> bool {
        let Some(core) = self.live() else {
            return false;
        };
        Self::holds_back_in(&core.0, self.core.published(), id)
    }

    /// The session's [`SessionApi::undeclare_write_filter`].
    // Out of line: each door that ends a filter calls this one reading of its row.
    #[inline(never)]
    pub fn undeclare_write_filter(&self, id: FilterId) {
        if let Some(handle) = row_of(id) {
            // Its listeners go first, each as an entity's undeclaration lets it go: its callback
            // let go of after the lock and waited for, as zenoh-pico's filter takes its callbacks
            // with it.
            while let Some(Some(listener)) = self.unwatch(handle) {
                self.undeclare_row(DeclaredRow::of(listener));
            }
        }
    }

    /// The session's [`SessionApi::keep_write_filter_plain`].
    #[inline(never)]
    pub fn keep_write_filter_plain(
        &self,
        filter: FilterId,
        plain: Option<(PlainPutParams, KeyexprRef)>,
    ) {
        let Some(core) = self.live() else {
            return;
        };
        if let Some(handle) = row_of(filter) {
            tables(&core.0.session.app).keep_write_filter_plain(handle, plain);
            // The way is written where a dropped put reads it as this hold lets the session go.
            core.0.engine.verdicts_at.set(None);
        }
    }

    /// The session's [`SessionApi::limit_write_filter_links`].
    // A publisher's set, which every write of it that states none of its own is sent by
    // (`Self::put_links`); refused by name where the session honours no set, as an entity's is.
    pub fn limit_write_filter_links(
        &self,
        filter: FilterId,
        links: LinkRestriction,
    ) -> Result<(), Declined> {
        if !links.is_restricted() {
            return Ok(());
        }
        if self.refuses_links() {
            return Err(Declined::NotHonoured(
                wz_capi_port::StatementNotHonoured::Links,
            ));
        }
        let core = self.live().ok_or(Declined::Closed)?;
        let kept = row_of(filter).is_some_and(|handle| {
            tables(&core.0.session.app).limit_write_filter_links(handle, link_sets::of_set(links))
        });
        if kept {
            Ok(())
        } else {
            Err(Declined::Closed)
        }
    }

    /// The session's [`SessionApi::is_closed`].
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// The session's [`SessionApi::next_entity_id`].
    pub fn next_entity_id(&self) -> Option<EntityId> {
        // The session's tables number every entity, open or closed: an id is taken under the lock.
        self.core.lock().0.session.take_entity_id()
    }

    /// The session's [`SessionApi::redeclare`].
    pub fn redeclare(&self) -> Result<usize, wz_capi_port::RedeclareRefusal> {
        #[cfg(wz_plans)]
        let told = self.redeclare_faces();
        #[cfg(not(wz_plans))]
        let told = self.live_on_link(|core, tx| core.redeclare(&mut Legs::now(tx, None)));
        told.ok_or(wz_capi_port::RedeclareRefusal::Closed)
    }

    /// The session's [`SessionApi::redeclare_entity`].
    pub fn redeclare_entity(
        &self,
        row: EntityRow,
    ) -> Result<usize, wz_capi_port::RedeclareRefusal> {
        // Every kind is a row of the one table of entities; a word no row writes names none.
        let Some(declared) = DeclaredRow::from_bits(row.bits()) else {
            return Err(wz_capi_port::RedeclareRefusal::Undeclared);
        };
        self.planned(|core, legs| core.reannounce(declared, legs))
            .unwrap_or(Err(wz_capi_port::RedeclareRefusal::Closed))
    }

    /// The session's [`SessionApi::undeclare_entity`].
    // Out of line: the release of every entity of every ABI over the engine, whatever its kind,
    // is this one body, which reads the row's word once.
    #[inline(never)]
    pub fn undeclare_entity(&self, row: EntityRow) -> wz_capi_port::Retraction {
        // A declaration watch is a row of the watches' own table, named by its id.
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        if let Some(id) = row.as_decl_watch() {
            return wz_capi_port::Retraction::found(self.undeclare_decl_watch(id), || {
                wz_capi_port::SessionApi::is_closed(self)
            });
        }
        // A matching listener is a row of the one table of entities named by its handle's word
        // under a tag of its own, which the port keeps; the word is the handle's 32 bits
        // (`Handle::to_word`), so only those are read, with no range to check.
        if let Some(word) = row.as_matching() {
            return match NonZeroU32::new(word as u32)
                .and_then(Handle::<kind::MatchingListener>::from_bits)
            {
                Some(handle) => self.undeclare_row(DeclaredRow::of(handle)),
                None => wz_capi_port::Retraction::Unknown,
            };
        }
        // Every other kind is a row of the one table of entities, whose kind `undeclare_row` reads
        // off the row: a write filter's row, or a word no row writes, is let be.
        match DeclaredRow::from_bits(row.bits()) {
            Some(row) => self.undeclare_row(row),
            None => wz_capi_port::Retraction::Unknown,
        }
    }

    /// The session's [`SessionApi::defer_let_go`].
    // The session's own list, run where the last delivery in flight returns.
    pub unsafe fn defer_let_go(
        &self,
        node: core::ptr::NonNull<wz_capi_port::DeferredLetGo>,
    ) -> bool {
        // SAFETY: the caller's.
        unsafe { self.deliveries.defer(node) };
        true
    }

    /// The session's [`SessionApi::join_let_gos`].
    // What the session owes on other threads, joined by the one join.
    pub fn join_let_gos(&self) {
        self.join_owed();
    }

    /// The session's [`SessionApi::entity_id_of`].
    pub fn entity_id_of(&self, row: EntityRow) -> Option<EntityId> {
        // Read off the row where it stands: a closed session's rows are gone, as zenoh-pico
        // answers its entities' ids with the null id.
        let declared = DeclaredRow::from_bits(row.bits())?;
        let guard = self.live()?;
        // Every kind is a row of the one table of entities, read by one lookup.
        tables(&guard.0.session.app)
            .entity_of(declared)
            .map(|(id, _)| id)
    }

    /// The session's [`SessionApi::entity_key`].
    pub fn entity_key(&self, row: EntityRow) -> KeyView {
        // Read where the row holds it, as the declaration lent it: the row's text stands where it
        // is while the row does, so the view is answered past the lock.
        let Some(declared) = DeclaredRow::from_bits(row.bits()) else {
            return KeyView::ABSENT;
        };
        let Some(guard) = self.live() else {
            return KeyView::ABSENT;
        };
        let tables = tables(&guard.0.session.app);
        tables
            .entity_key(declared)
            .map_or(KeyView::ABSENT, |key| lent_key(tables, key))
    }

    /// The session's [`SessionApi::entity_key_loan`].
    pub fn entity_key_loan(
        &self,
        row: EntityRow,
    ) -> Option<NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>> {
        // The words lie in the row, which stands where it was put until it is retracted, so they
        // are answered where they lie, with no lock kept past the lookup.
        let declared = DeclaredRow::from_bits(row.bits())?;
        let guard = self.live()?;
        tables(&guard.0.session.app).entity_key_loan(declared)
    }

    /// The session's [`SessionApi::has_transport`].
    pub fn has_transport(&self) -> bool {
        // A session that joined a group holds it, in its row, from its join to the close, so it
        // holds a transport for as long as it is open, read with no take of its lock: the batch
        // doors ask before each step, on the thread of a put that waits for its send. A group
        // whose join is under way holds none yet, which the session's state says.
        #[cfg(feature = "group")]
        if self.joins_groups && self.groups_joined.load(Ordering::Acquire) {
            return !self.closed.load(Ordering::Acquire);
        }
        self.live().is_some_and(|core| {
            core.0.engine.transport.holds_transport(
                &core.0.session.faces,
                #[cfg(feature = "group")]
                core.0.engine.groups.joins(),
            )
        })
    }

    /// The session's [`SessionApi::publish_on_wire_all`].
    #[inline(never)]
    pub fn publish_on_wire_all(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        match self.put_on_links(&PutOn {
            named: PutNamed::Given { keyexpr, wire },
            payload,
            by: PutBy::Options(opts),
            shm: InShm::default(),
        }) {
            FilteredPut::Sent(sent) => sent,
            // A publish no publisher made has no filter to hold it back, and is no plain put.
            FilteredPut::Suppressed | FilteredPut::NotPlain => Ok(0),
        }
    }

    /// The session's [`SessionApi::put_plain_filtered`].
    pub fn put_plain_filtered(
        &self,
        filter: FilterId,
        payload: &[u8],
        params: &PlainPutParams,
    ) -> FilteredPut {
        // Named by the filter's row, whose declaration names the whole key, as a group is sent it
        // too; it rides as the facts it is sent from say.
        self.put_on_links(&PutOn {
            named: PutNamed::Row(filter),
            payload,
            by: PutBy::Plain {
                given: Some(*params),
                rides: wz_capi_port::BareWrite::of_plain(params),
            },
            shm: InShm::default(),
        })
    }

    /// The session's [`SessionApi::publish_filtered`].
    #[inline(never)]
    pub fn publish_filtered(
        &self,
        filter: FilterId,
        payload: &[u8],
        write: FilteredWrite<'_>,
    ) -> FilteredPut {
        // A write with options goes the general way, written from its publisher's plain way where
        // the options leave it a plain put; one that brings nothing of its own goes the plain way
        // its filter's row keeps, riding as its caller says. Either asks its filter under the take
        // its first leg makes.
        let by = match write {
            FilteredWrite::Options(opts) => PutBy::Options(opts),
            FilteredWrite::Bare(rides) => PutBy::Plain { given: None, rides },
        };
        // Named by the filter's row, which keeps the entity's key and its wire form.
        self.put_on_links(&PutOn {
            named: PutNamed::Row(filter),
            payload,
            by,
            shm: InShm::default(),
        })
    }

    /// The session's [`SessionApi::batch_all`].
    /// Each group the session joined takes the step too, and is counted as a link is: a group's
    /// window holds what the session sends on the group, as pico's batch holds what it sends on
    /// its multicast transport, and is written by a flush or a stop on the caller's thread, as a
    /// link's is. Where each face keeps its own send place, a face's window takes the step under a
    /// hold of that face's place alone, as a put's leg is sent, so a step waits behind no send on
    /// another face.
    pub fn batch_all(&self, step: BatchStep) -> usize {
        // Before the faces that are up are read, so that a link brought up after takes the
        // window (`direct`'s `DirectIo::bring_up`).
        if let Some(open) = window_open(step) {
            self.batching.store(open, Ordering::SeqCst);
        }
        // Where each face keeps its own place, the session is taken once, to read which faces are
        // up, and only where one is: each face's step is made with it let go of, and the groups'
        // rows are stepped under their own places, so a session whose one transport is a group
        // takes its lock for no step, as zenoh-pico's batch on a multicast transport takes none
        // of its session's.
        #[cfg(wz_face_places)]
        {
            let mut links = 0usize;
            if self.direct.any_awake() {
                let Some(core) = self.live() else {
                    return 0;
                };
                let take = self.mark_faces_up(&core.0, Reach::every());
                drop(core);
                let _ = self.on_face_legs(
                    false,
                    take,
                    None,
                    &mut |tx: LinkTxOf<'_, C, L>| -> Result<usize, FanoutError> {
                        if tx
                            .alone_wire()
                            .is_some_and(|wire| batch_link::<C, SinkOf<L>>(&wire.actions, step))
                        {
                            links = links.saturating_add(1);
                        }
                        Ok(0)
                    },
                );
            }
            #[cfg(feature = "group")]
            let groups = self.batch_group_rows(step);
            #[cfg(not(feature = "group"))]
            let groups = 0;
            links.saturating_add(groups)
        }
        // The one link's place is taken before the session, as every send on it takes them; the
        // groups' rows after both are let go of, each row's place before the session again.
        #[cfg(not(wz_face_places))]
        {
            let links = self
                .live_on_link(|core, tx| {
                    let links = core
                        .up_wires_at()
                        .filter(|(_, wire)| {
                            send_through(wire, tx, &|actions: &LinkActions<C, SinkOf<L>>| {
                                batch_link(actions, step)
                            }) == Some(true)
                        })
                        .count();
                    let groups = 0;
                    links.saturating_add(groups)
                })
                .unwrap_or(0);
            #[cfg(feature = "group")]
            let groups = self.batch_group_rows(step);
            #[cfg(not(feature = "group"))]
            let groups = 0;
            links.saturating_add(groups)
        }
    }

    /// The session's [`SessionApi::session_zid`].
    pub fn session_zid(&self) -> SessionZid {
        self.zid
    }

    /// The session's [`SessionApi::next_peer`].
    #[inline(never)]
    pub fn next_peer(&self, from: u64) -> Option<(u64, PeerIdentity)> {
        let core = self.live()?;
        // A face's id is its key: faces are numbered as they come and keep their id while they
        // stand. A group's members are not listed here, as the tokio engine lists none:
        // `next_group_member` answers them, whatever role they announced.
        core.0
            .session
            .faces
            .placed()
            .filter(|(_, place)| place.row.id >= from)
            .filter_map(|(_, place)| {
                // What the face's link said of its peer as it came up, read with no lend of it.
                let facts = place.face.facts(place.row)?;
                Some((
                    place.row.id,
                    PeerIdentity {
                        zid: facts.peer?,
                        whatami: facts.whatami?,
                    },
                ))
            })
            .min_by_key(|(id, _)| *id)
    }

    /// The session's [`SessionApi::has_router_peer`].
    #[inline(never)]
    pub fn has_router_peer(&self) -> bool {
        self.live().is_some_and(|core| {
            core.0
                .session
                .faces
                .placed()
                .filter_map(|(_, place)| place.face.facts(place.row))
                .any(|facts| facts.whatami == Some(0))
        })
    }

    /// The session's [`SessionApi::place_lender`].
    pub fn place_lender(&self) -> Option<&dyn PlaceLender> {
        Some(self)
    }

    /// The session's [`SessionApi::keep_abi_value`].
    // The place the open's plan laid out for the value (`HeldPlaces::with_abi_value`), kept once.
    pub unsafe fn keep_abi_value(
        &self,
        layout: core::alloc::Layout,
        drop: unsafe fn(NonNull<u8>),
    ) -> Option<NonNull<u8>> {
        self.abi_value.keep(layout, drop)
    }

    /// The session's [`SessionApi::abi_value`].
    pub fn abi_value(&self) -> Option<NonNull<u8>> {
        self.abi_value.kept()
    }

    /// The session's [`SessionApi::key_of_loan`].
    pub unsafe fn key_of_loan(
        &self,
        words: NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>,
    ) -> KeyView {
        // The row is the one the words lie in, found by their address in the one table of entities.
        let Some(guard) = self.live() else {
            return KeyView::ABSENT;
        };
        let tables = tables(&guard.0.session.app);
        // An entity's words lie in the table of entities, a publisher's or a querier's in its
        // filter's row: each table answers only for words of a row of its own.
        tables
            .key_of_loan(words)
            .map_or(KeyView::ABSENT, |key| lent_key(tables, key))
    }

    /// The session's [`SessionApi::longest_key`].
    pub fn longest_key(&self) -> wz_session_core::limit_binding::Quota {
        self.longest_key
    }

    /// The session's [`SessionApi::admit_declared`].
    // A declaration on a set is a row of its own (`declare_keyexpr_on`), told to the faces and
    // groups of its set alone by the one announcement and replay of every row.
    #[inline(never)]
    // A closed session admits: what follows refuses its declaration as it refuses any.
    pub fn admit_declared(
        &self,
        keyexpr: &str,
        kind: wz_session_core::key_gate::EntityKind,
    ) -> Result<(), Declined> {
        match self.live() {
            Some(mut core) => tables_mut(&mut core.0.session.app)
                .admit_declared(keyexpr, kind)
                .map_err(Declined::from),
            None => Ok(()),
        }
    }

    /// The session's [`SessionApi::acquire_keyexpr_on`].
    pub fn acquire_keyexpr_on(
        &self,
        keyexpr: &str,
        links: LinkRestriction,
    ) -> Result<KeyHold, Declined> {
        if links.is_restricted() && self.refuses_links() {
            return Err(Declined::NotHonoured(
                wz_capi_port::StatementNotHonoured::Links,
            ));
        }
        // The declaration a new key was made in, which a refusal at a plan's write takes back.
        let mut made = None;
        let held = self.planned_whole(|core, legs| -> Result<KeyHold, Declined> {
            // A key the session declared already is held once more; any other takes a row and an
            // id. The table refuses it, before an id is taken or anything is sent, when it is full,
            // when the key cannot be held, or when every id is taken. An id of the shared
            // dictionary names its key in this session's space too, so no key expression is
            // declared under one. One declaration, whatever ids the session shares: the table's
            // declaration is one body for both.
            #[cfg(feature = "shared-key-ids")]
            let shared = core.session.key_ids.as_ref();
            let usable = |id: ExprId| -> bool {
                #[cfg(feature = "shared-key-ids")]
                {
                    shared.is_none_or(|ids| ids.next_free_id(id) == Some(id))
                }
                #[cfg(not(feature = "shared-key-ids"))]
                {
                    let _ = id;
                    true
                }
            };
            let declared = tables_mut(&mut core.session.app).declare_keyexpr_on(
                keyexpr,
                link_sets::of_set(links),
                false,
                usable,
            )?;
            let id = declared.id;
            // A declaration held once more is told no one again. A new one is told each link from
            // its row, as every declaration is; one made while a link is down, that a replay has
            // not reached, or that a link refuses, is told by that link's replay in its turn. It is
            // not made, and nothing of it is sent, when no link could carry it: the outbound key
            // gate judges the key as the tables keep it, so every link would refuse it alike. A
            // link's refusal is that link's, the declaration standing at every other, but a
            // client's one link refusing it fails it whole (`Core::announce`).
            if declared.new {
                // The wire's key gate is the session's judgement, made before any face is told:
                // a key it refuses is not declared, as no face would take it.
                let gate = core.engine.outbound_gate();
                let refused = tables(&core.session.app)
                    .keyexpr(declared.handle)
                    .is_some_and(|row| gate.judge(row.key()).is_err());
                if refused {
                    tables_mut(&mut core.session.app).undeclare_keyexpr(declared.handle);
                    return Err(Declined::ExceedsCapacity);
                }
                if core.announce_whole(DeclaredRow::of(declared.handle), None, legs) {
                    core.take_back_keyexpr(declared.handle, legs);
                    return Err(Declined::ExceedsCapacity);
                }
                made = Some(declared.handle);
            }
            #[cfg(test)]
            self.takes.holds.fetch_add(1, Ordering::Relaxed);
            // SAFETY: the hold just taken keeps the row standing, and the session's rows lie in its
            // region, in the span lent at its open, or in the rows their table took at its first
            // (`RowPolicy`), none of which moves while the session's state stands.
            Ok(unsafe { KeyHold::taken(id, declared.handle).placed_at(declared.count()) })
        });
        let Some((held, refused_at_write)) = held else {
            return Err(Declined::Closed);
        };
        // A client's one link refused the new key at the plan's write, after the lock: it fails
        // whole, as one refused under the lock does, its hold given back as a holder's is, which
        // retracts it where the decision told it unless another hold took it since.
        if let (true, Some(handle), Ok(_)) = (refused_at_write, made, &held) {
            wz_capi_port::KeyHolds::release_keyexpr(self, handle);
            return Err(Declined::ExceedsCapacity);
        }
        held
    }

    /// The session's [`SessionApi::key_arena`].
    pub fn key_arena(&self) -> Option<&dyn SessionKeys> {
        Some(self)
    }

    /// The session's [`SessionDrive::close`].
    pub fn close(&self) {
        // From here on nothing new is declared or asked (`Self::is_closing`), whatever the close
        // still waits for.
        self.closing.store(true, Ordering::Release);
        // Whether the close waits for the calls in flight on other threads, as an undeclaration
        // does (`Self::join`): read before any lock, and not from inside a delivery, whose call
        // may be below on this stack.
        #[cfg(any(
            feature = "query",
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        let joins = self.joins();
        // A hold of the links' places this thread keeps goes first: the read task may wait on a
        // held place, and the close waits for the read task. A hold of another thread is that
        // thread's to let go of.
        #[cfg(wz_transmit_hold)]
        let _ = self.let_go_transmit();
        // The read task stops first, so the close is the last thing the session does. A close
        // from the read task itself stops nothing and leaves the thread to see the session
        // closed.
        #[cfg(feature = "threads")]
        let _ = self.stop_reader();
        self.closed.store(true, Ordering::Release);
        // Each group's session leaves from its row before the groups' faces go with the links,
        // its row's send place held before the session's lock, as every send on the row takes
        // them.
        #[cfg(feature = "group")]
        self.leave_group_rows();
        let mut guard = self.core.lock_called();
        // A session a step ended is closed already, and still holds its row and its links: the
        // close lets them go all the same, whoever said the session closed first.
        if core::mem::replace(&mut guard.0.engine.released, true) {
            return;
        }
        // No handle reaches the session from here on: a key, a query or a token kept past the
        // close finds it closed whatever still holds the engine.
        #[cfg(any(feature = "engine-rows", test))]
        self.reach.clear();
        let core = &mut guard.0;
        // A key the program keeps past the close copies and gives back its hold at its row, with
        // no reach of the session: the row's word is what tells it the session is gone.
        tables(&core.session.app).close_keyexpr_counts();
        core.end_links();
        // The rows of the session's own declarations, its tokens among them, and the callbacks
        // they hold, go after the lock is let go of, one row at a time (`Self::let_go_of_rows`).
        // The watches end with the session; their sinks, and the C contexts they hold, are let go
        // of with no lock held.
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        let watches = self.decl_watches.close(joins);
        // A closed session runs no periodic job, so each ends with it, and what it holds (a place
        // of the session's, which goes back under this lock) is let go of with no lock held.
        #[cfg(feature = "ticker")]
        let jobs = core.engine.tickers.take_all();
        drop(guard);
        // The one link's session goes once no read steps it: here, or at the end of the read
        // whose callback closed the session (`direct`).
        self.let_go_link();
        #[cfg(feature = "ticker")]
        drop(jobs);
        // A sink out for a call on another thread is let go of here after the call returns.
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        for gone in watches {
            gone.let_go(|held| self.join(held));
        }
        // What publishes handed to the session and it never sent goes with it, let go of with no
        // lock held, as a sent leg is.
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        {
            let handed = {
                let mut handed = self.handed();
                self.owed.store(false, Ordering::SeqCst);
                core::mem::take(&mut *handed)
            };
            drop(handed);
        }
        // A get still pending, or ended and not yet handed out, ends with its session as a
        // cancellation ends it: nothing more of it is handed out, and its row is dropped here with
        // no lock held, after a call of it in flight on another thread, as zenoh-pico's close waits
        // for the callbacks in flight; from inside a delivery by the call that ends last, a call the
        // round owes ended unhanded below.
        #[cfg(feature = "query")]
        self.retire_gets_by(GetsEnder::Close, joins);
        self.let_go_of_rows();
        // Last, what the session's rows left owed on other threads: a get its deadline retired
        // whose last call runs, a column's let-go deferred behind a delivery in flight.
        self.join_owed();
    }

    /// The session's [`SessionDrive::start_read_task`].
    #[cfg(feature = "threads")]
    pub fn start_read_task(&self) -> Result<(), ReadTaskStartRefused> {
        self.start_reader(|body| os::spawn(move || body.run()))
    }

    /// The session's [`SessionDrive::start_read_task`].
    // A build of one thread starts none: its rows count their calls for that thread alone
    // (`CoopForm`), and a read task would end them on another.
    #[cfg(not(feature = "threads"))]
    pub fn start_read_task(&self) -> Result<(), ReadTaskStartRefused> {
        Err(ReadTaskStartRefused::NoThread)
    }

    /// The session's [`SessionDrive::stop_read_task`].
    #[cfg(feature = "threads")]
    pub fn stop_read_task(&self) -> Result<(), CalledFromReadTask> {
        self.stop_reader()
    }

    /// The session's [`SessionDrive::stop_read_task`].
    #[cfg(not(feature = "threads"))]
    pub fn stop_read_task(&self) -> Result<(), CalledFromReadTask> {
        Ok(())
    }

    /// The session's [`SessionDrive::read_task_is_running`].
    #[cfg(feature = "threads")]
    pub fn read_task_is_running(&self) -> bool {
        // A task armed for the program's thread serves the session as one running does.
        lock(&self.reader).as_ref().is_some_and(|task| match task {
            ReadTask::Own { thread, .. } => !thread.is_finished(),
            ReadTask::Armed { .. } | ReadTask::Running { .. } => true,
        })
    }

    /// The session's [`SessionDrive::read_task_is_running`].
    #[cfg(not(feature = "threads"))]
    pub fn read_task_is_running(&self) -> bool {
        false
    }

    /// The session's [`SessionDrive::read`].
    pub fn read(&self, _single: bool) -> Result<(), SessionClosed> {
        self.read_within(NO_STEP_BOUND_MS)
    }

    /// The session's [`SessionDrive::send_keep_alive`].
    pub fn send_keep_alive(&self) -> Result<(), SessionClosed> {
        let keep_alive = |actions: &LinkActions<C, SinkOf<L>>| {
            actions.send_keep_alive();
            true
        };
        self.planned_with(Some(&keep_alive), |core, legs| {
            // A link that is down has no lease to keep; the session is not closed.
            let mut entry = None;
            for (at, wire) in core.up_wires_at() {
                let _ = legs.own(at, &wire, &mut entry);
            }
        })
        .ok_or(SessionClosed)
    }

    /// The session's [`SessionDrive::spin_once`].
    pub fn spin_once(&self) -> bool {
        self.read(false).is_ok()
    }

    /// The session's [`SessionDrive::step_once`].
    pub fn step_once(&self, most_ms: u32) -> Result<(), StepRefused> {
        // The task steps the session itself; a step of the program's beside it would be a second
        // reader the program did not choose at the open. A start made while this step runs waits
        // for the reader's seat until the step stands up from it.
        #[cfg(feature = "threads")]
        if CoopEngine::read_task_is_running(self) {
            return Err(StepRefused::ReadTaskRuns);
        }
        self.ask_dials_at_step();
        self.read_within(most_ms).map_err(StepRefused::from)
    }

    /// The session's [`SessionDrive::hold_transmit`].
    #[cfg(wz_transmit_hold)]
    pub fn hold_transmit(&self, hold: bool, most_ms: u32) -> Result<(), TransmitHoldRefused> {
        if hold {
            self.keep_transmit(most_ms)
        } else {
            self.let_go_transmit()
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> SessionApi
    for CoopEngine<L, C, Abi>
{
    type Callbacks = Abi;

    #[inline(always)]
    fn declare_entity_on_wire(
        &self,
        keyexpr: &str,
        wire: WireKey,
        retraction: Option<RetractionKey>,
        order: wz_capi_port::EntityOrder<Abi>,
    ) -> Result<Declared<EntityRow>, Declined> {
        CoopEngine::declare_entity_on_wire(self, keyexpr, wire, retraction, order)
    }

    #[inline(always)]
    fn declare_entity_on_link_set(
        &self,
        keyexpr: &str,
        wire: WireKey,
        links: LinkRestriction,
        retraction: Option<RetractionKey>,
        order: wz_capi_port::EntityOrder<Abi>,
    ) -> Result<Declared<EntityRow>, Declined> {
        CoopEngine::declare_entity_on_link_set(self, keyexpr, wire, links, retraction, order)
    }

    #[inline(always)]
    fn filter_key_loan(
        &self,
        id: FilterId,
    ) -> Option<NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>> {
        CoopEngine::filter_key_loan(self, id)
    }

    #[inline(always)]
    fn filter_facts(
        &self,
        id: FilterId,
    ) -> Option<NonNull<[usize; wz_session_core::session_tables::FILTER_FACTS_WORDS]>> {
        CoopEngine::filter_facts(self, id)
    }

    #[inline(always)]
    fn filter_schema(&self, id: FilterId) -> Option<wz_capi_port::BytesView> {
        CoopEngine::filter_schema(self, id)
    }

    #[inline(always)]
    fn declare_matching_listener(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        sink: Abi::Matching,
        count_local: bool,
    ) -> Result<MatchId, Declined> {
        CoopEngine::declare_matching_listener(self, plane, keyexpr, sink, count_local)
    }

    #[cfg(feature = "key-matching-listener")]
    #[inline(always)]
    fn declare_matching_listener_in(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        sink: Abi::Matching,
        locality: Locality,
    ) -> Result<MatchId, Declined> {
        CoopEngine::declare_matching_listener_in(self, plane, keyexpr, sink, locality)
    }

    #[cfg(feature = "key-matching-listener")]
    #[inline(always)]
    fn matching_status(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        locality: Locality,
    ) -> Option<bool> {
        CoopEngine::matching_status(self, plane, keyexpr, locality)
    }

    #[inline(always)]
    fn declare_filter_matching_listener(
        &self,
        filter: FilterId,
        sink: Abi::Matching,
    ) -> Result<EntityRow, Declined> {
        CoopEngine::declare_filter_matching_listener(self, filter, sink)
    }

    #[inline(always)]
    fn undeclare_matching_listener(&self, id: MatchId) {
        CoopEngine::undeclare_matching_listener(self, id)
    }

    #[inline(always)]
    fn declare_write_filter(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        wire: &WireKey,
        ask: Option<InterestAsk<'_>>,
        count_local: bool,
        schema: Option<&[u8]>,
    ) -> Result<Declared<FilterId>, Declined> {
        CoopEngine::declare_write_filter(self, plane, keyexpr, wire, ask, count_local, schema)
    }

    #[inline(always)]
    fn declare_write_filter_on_link_set(
        &self,
        filter: wz_capi_port::FilterOrder<'_>,
        links: LinkRestriction,
    ) -> Result<Declared<FilterId>, Declined> {
        CoopEngine::declare_write_filter_on_link_set(self, filter, links)
    }

    #[inline(always)]
    fn asks_write_filters_on_link_set(&self) -> bool {
        CoopEngine::asks_write_filters_on_link_set(self)
    }

    #[inline(always)]
    fn write_filter_active(&self, id: FilterId) -> bool {
        CoopEngine::write_filter_active(self, id)
    }

    #[inline(always)]
    fn write_filter_holds_back(&self, id: FilterId) -> bool {
        CoopEngine::write_filter_holds_back(self, id)
    }

    // A build without the answer by link (`filter-links`, over `link-sets`) has none.
    #[cfg(feature = "filter-links")]
    fn write_filter_links(&self, id: FilterId) -> Option<wz_capi_port::FilterLinks> {
        let core = self.live()?;
        Self::filter_links_in(&core.0, self.core.published(), id)
    }

    #[cfg(feature = "set-reads")]
    fn write_filter_link_set(&self, id: FilterId) -> Option<LinkRestriction> {
        let core = self.live()?;
        let row = tables(&core.0.session.app).write_filter(row_of(id)?)?;
        Some(row.links().restriction())
    }

    #[inline(always)]
    fn undeclare_write_filter(&self, id: FilterId) {
        CoopEngine::undeclare_write_filter(self, id)
    }

    #[inline(always)]
    fn keep_write_filter_plain(
        &self,
        filter: FilterId,
        plain: Option<(PlainPutParams, KeyexprRef)>,
    ) {
        CoopEngine::keep_write_filter_plain(self, filter, plain)
    }

    #[inline(always)]
    fn limit_write_filter_links(
        &self,
        filter: FilterId,
        links: LinkRestriction,
    ) -> Result<(), Declined> {
        CoopEngine::limit_write_filter_links(self, filter, links)
    }

    // A publisher addressed to one node, which every write of it that names none of its own goes
    // to alone (`Reach::of_row`) and whose answer and listeners count that node's face alone
    // (`Core::peers`); a build without `publish-target` refuses it by name, as the port does.
    #[cfg(feature = "publish-target")]
    fn address_write_filter(&self, filter: FilterId, node: SessionZid) -> Result<(), Declined> {
        let core = self.live().ok_or(Declined::Closed)?;
        let kept = row_of(filter)
            .is_some_and(|handle| tables(&core.0.session.app).address_write_filter(handle, node));
        if kept {
            Ok(())
        } else {
            Err(Declined::Closed)
        }
    }

    #[inline(always)]
    fn is_closed(&self) -> bool {
        CoopEngine::is_closed(self)
    }

    #[inline(always)]
    fn next_entity_id(&self) -> Option<EntityId> {
        CoopEngine::next_entity_id(self)
    }

    #[inline(always)]
    fn redeclare(&self) -> Result<usize, wz_capi_port::RedeclareRefusal> {
        CoopEngine::redeclare(self)
    }

    #[inline(always)]
    fn redeclare_entity(&self, row: EntityRow) -> Result<usize, wz_capi_port::RedeclareRefusal> {
        CoopEngine::redeclare_entity(self, row)
    }

    #[inline(always)]
    fn undeclare_entity(&self, row: EntityRow) -> wz_capi_port::Retraction {
        CoopEngine::undeclare_entity(self, row)
    }

    #[inline(always)]
    unsafe fn defer_let_go(&self, node: core::ptr::NonNull<wz_capi_port::DeferredLetGo>) -> bool {
        unsafe { CoopEngine::defer_let_go(self, node) }
    }

    #[inline(always)]
    fn join_let_gos(&self) {
        CoopEngine::join_let_gos(self)
    }

    #[inline(always)]
    fn entity_id_of(&self, row: EntityRow) -> Option<EntityId> {
        CoopEngine::entity_id_of(self, row)
    }

    #[inline(always)]
    fn entity_key(&self, row: EntityRow) -> KeyView {
        CoopEngine::entity_key(self, row)
    }

    #[inline(always)]
    fn entity_key_loan(
        &self,
        row: EntityRow,
    ) -> Option<NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>> {
        CoopEngine::entity_key_loan(self, row)
    }

    // Read off the row, which keeps the set only where the build keeps sets (`link-sets`), in a
    // build that reads one back (`set-reads`).
    #[cfg(feature = "set-reads")]
    fn entity_link_set(&self, row: EntityRow) -> Option<LinkRestriction> {
        let declared = DeclaredRow::from_bits(row.bits())?;
        let guard = self.live()?;
        let tables = tables(&guard.0.session.app);
        // `links_of` answers every link for a row that stands no more; that one answers none.
        tables.entity_of(declared)?;
        Some(tables.links_of(declared).restriction())
    }

    // Read off each face's replay, whose order the token's place is counted in, and needs the
    // links numbered (`link-sets`) to name them.
    #[cfg(all(feature = "link-sets", feature = "liveliness"))]
    fn token_state(&self, row: EntityRow) -> Option<wz_capi_port::TokenState> {
        let declared = DeclaredRow::from_bits(row.bits())?;
        let core = self.live()?;
        Self::token_state_in(&core.0, declared)
    }

    #[inline(always)]
    fn has_transport(&self) -> bool {
        CoopEngine::has_transport(self)
    }

    #[inline(always)]
    fn publish_on_wire_all(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        CoopEngine::publish_on_wire_all(self, keyexpr, wire, payload, opts)
    }

    // The faces' tables are told at each step of a link's handshake whether it negotiated shared
    // memory (`registry::ShmStamp`), so the answer needs no link's session lent.
    #[cfg(feature = "transport-shm")]
    fn has_shm_peer(&self) -> bool {
        self.live().is_some_and(|core| {
            core.0.session.faces.placed().any(|(_, place)| {
                place.face.facts(place.row).is_some()
                    && place.row.peer.subscribers().shm_negotiated()
            })
        })
    }

    // The put is decided once, as one of bytes is: each face's leg then sends the buffer's
    // descriptor where its peer reads the buffer and its bytes elsewhere (`LinkLeg::send_shm_to`),
    // and the session's own subscribers are handed the buffer.
    #[cfg(feature = "transport-shm")]
    fn publish_shm_on_wire_all(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        payload: wz_session_core::extshm::ShmSendHandle,
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        match self.put_on_links(&PutOn {
            named: PutNamed::Given { keyexpr, wire },
            payload: payload.bytes(),
            by: PutBy::Options(opts),
            shm: Some(&payload),
        }) {
            FilteredPut::Sent(sent) => sent,
            FilteredPut::Suppressed | FilteredPut::NotPlain => Ok(0),
        }
    }

    // Under `write-filter-scope = link` the querier's get is asked only of the faces and groups
    // whose peers declared a queryable its filter counts, on its filter's key, which is the key the
    // get is asked on; under the other scopes, and for a filter the tables hold no more, as `get`
    // is.
    #[cfg(feature = "query")]
    fn get_through_filter(
        &self,
        filter: FilterId,
        ask: wz_capi_port::GetAsk<'_, '_>,
        token: Option<TokenRef>,
        callback: Abi::Reply,
    ) -> Result<usize, Declined> {
        let filtered = self.live().and_then(|core| {
            if core.0.engine.policy.write_filter_scope() != WriteFilterScope::Link {
                return None;
            }
            Self::filter_row(&core.0, Some(filter)).map(|row| row.plane())
        });
        self.get_on(
            ask,
            RowLinks::ANY,
            filtered,
            #[cfg(feature = "transport-shm")]
            None,
            token,
            callback,
        )
    }

    // A query states its set in its options, so one asked with a set here is refused as the
    // provided answer refuses it, as the tokio engine refuses it; a liveliness snapshot is asked
    // on the set, which is refused by name where the session honours none.
    #[cfg(feature = "query")]
    fn get_on_link_set(
        &self,
        ask: wz_capi_port::GetAsk<'_, '_>,
        links: LinkRestriction,
        token: Option<TokenRef>,
        callback: Abi::Reply,
    ) -> Result<usize, Declined> {
        if matches!(ask.of, wz_capi_port::GetOf::Query(_)) {
            wz_capi_port::LinksNotHonoured::unless_unrestricted(links)?;
            return CoopEngine::get(self, ask, token, callback);
        }
        if links.is_restricted() && self.refuses_links() {
            return Err(Declined::NotHonoured(
                wz_capi_port::StatementNotHonoured::Links,
            ));
        }
        self.get_on(
            ask,
            link_sets::of_set(links),
            None,
            #[cfg(feature = "transport-shm")]
            None,
            token,
            callback,
        )
    }

    #[inline(always)]
    fn put_plain_filtered(
        &self,
        filter: FilterId,
        payload: &[u8],
        params: &PlainPutParams,
    ) -> FilteredPut {
        CoopEngine::put_plain_filtered(self, filter, payload, params)
    }

    #[inline(always)]
    fn publish_filtered(
        &self,
        filter: FilterId,
        payload: &[u8],
        write: FilteredWrite<'_>,
    ) -> FilteredPut {
        CoopEngine::publish_filtered(self, filter, payload, write)
    }

    #[inline(always)]
    fn batch_all(&self, step: BatchStep) -> usize {
        CoopEngine::batch_all(self, step)
    }

    // Each get's row is retired by one of the walks that tell its callback how it ended: the
    // delivery of an answered or timed-out get, a cancellation, the close.
    #[cfg(feature = "query")]
    fn tells_get_ends(&self) -> bool {
        true
    }

    // Each get of the owner ended by the walk the close ends its gets by (`Self::end_gets`); one
    // left to its call's end is let go of by the session's walk of its tables.
    #[cfg(feature = "query")]
    fn cancel_gets_of(&self, owner: wz_capi_port::GetsOwner, wait: bool) {
        self.retire_gets_by(GetsEnder::Owner(owner), wait && self.joins());
        // A get of the owner its deadline or its answer retired before the walk, whose last call
        // or drop still runs on another thread, is out of the tables: waited for as owed.
        if wait {
            self.join_owed();
        }
    }

    #[cfg(feature = "query")]
    fn get(
        &self,
        ask: wz_capi_port::GetAsk<'_, '_>,
        token: Option<TokenRef>,
        callback: Abi::Reply,
    ) -> Result<usize, Declined> {
        CoopEngine::get(self, ask, token, callback)
    }

    // The query's value is the buffer's bytes for every leg that cannot carry the buffer, and each
    // link whose peer reads the buffer is sent its descriptor (`GetSend::send_shm`).
    #[cfg(all(feature = "query", feature = "transport-shm"))]
    fn get_shm_on_wire(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        opts: &QueryOptionsOf<'_>,
        value: wz_session_core::extshm::ShmSendHandle,
        token: Option<TokenRef>,
        callback: Abi::Reply,
    ) -> Result<usize, Declined> {
        let opts = opts.clone().with_payload_lent(value.bytes());
        let ask = wz_capi_port::GetAsk {
            keyexpr,
            wire,
            of: wz_capi_port::GetOf::Query(&opts),
        };
        self.get_on(ask, RowLinks::ANY, None, Some(&value), token, callback)
    }

    // The column is written into the subscriber's row under the session's lock, where the dispatch
    // reads it.
    #[cfg(feature = "advanced")]
    unsafe fn attach_column(
        &self,
        row: EntityRow,
        machine: wz_capi_port::column::Column,
        life: core::ptr::NonNull<wz_capi_port::column::ColumnLife>,
    ) -> Result<(), Declined> {
        let guard = self.live().ok_or(Declined::Closed)?;
        let subscriber = column_row(tables(&guard.0.session.app), row)
            .filter(|subscriber| subscriber.column().is_none())
            .ok_or(Declined::NotBuilt)?;
        // SAFETY: the caller's: no hold of the place was taken, and nothing reaches it before this
        // returns. The deliveries the finisher defers through are the engine's, which outlive the
        // session's rows and jobs (dropped after its state).
        let hold = unsafe {
            wz_capi_port::column::ColumnLife::first_hold(life, column::finisher(&self.deliveries))
        };
        // SAFETY: the session's lock is held, and the row holds no column yet, so no record of
        // this one was staged.
        unsafe { subscriber.attach(machine, hold) };
        Ok(())
    }

    // Walked under the session's lock, what the machine kept of the walk handed as the lock is
    // let go of, one thread at a time; the row is held by a call begun on it meanwhile.
    #[cfg(feature = "advanced")]
    fn walk_column(&self, row: EntityRow, entry: wz_capi_port::column::Entry<'_>) {
        let call = {
            let Some(core) = self.live() else {
                return;
            };
            column_row(tables(&core.0.session.app), row)
                .and_then(RowCallback::begin)
                .map(SubscriberCall::new)
        };
        let Some(call) = call else {
            return;
        };
        self.walk_kept(call.row(), entry, None);
        // A row undeclared while the walk held it is let go of by the call that ends last.
        self.entity_call_ended(call.end());
    }

    #[cfg(feature = "queryable")]
    fn answer_query(
        &self,
        row: wz_capi_port::QueryRow,
        query_key: &str,
        write: &mut dyn FnMut(&mut dyn wz_session_core::query_sink::ReplyOut),
    ) -> Result<(), ReplyError> {
        match self.reply_row(row, query_key, write) {
            // A closed session answers nothing and refuses nothing.
            Ok(()) | Err(None) => Ok(()),
            Err(Some(refused)) => Err(refused),
        }
    }

    #[cfg(feature = "queryable")]
    fn keep_query(
        &self,
        row: wz_capi_port::QueryRow,
    ) -> Result<Option<wz_capi_port::QueryRow>, wz_capi_port::Refusal> {
        self.keep_row(row)
    }

    #[cfg(feature = "queryable")]
    fn release_query(&self, row: wz_capi_port::QueryRow) {
        self.answer(row.generation, row.rid, query::Release::Kept, false);
    }

    #[inline(always)]
    fn session_zid(&self) -> SessionZid {
        CoopEngine::session_zid(self)
    }

    fn now_ms(&self) -> u64 {
        // The session's own clock, which is what its deadlines and its jobs run on. Read under the
        // session's lock, which nothing here holds while a callback runs.
        self.core.lock().0.engine.clock.now_us() / 1000
    }

    #[inline(always)]
    fn next_peer(&self, from: u64) -> Option<(u64, PeerIdentity)> {
        CoopEngine::next_peer(self, from)
    }

    #[inline(always)]
    fn has_router_peer(&self) -> bool {
        CoopEngine::has_router_peer(self)
    }

    #[inline(always)]
    fn place_lender(&self) -> Option<&dyn PlaceLender> {
        CoopEngine::place_lender(self)
    }

    #[inline(always)]
    unsafe fn keep_abi_value(
        &self,
        layout: core::alloc::Layout,
        drop: unsafe fn(NonNull<u8>),
    ) -> Option<NonNull<u8>> {
        unsafe { CoopEngine::keep_abi_value(self, layout, drop) }
    }

    #[inline(always)]
    fn abi_value(&self) -> Option<NonNull<u8>> {
        CoopEngine::abi_value(self)
    }

    // The session's own clock, read with no stamping policy applied, as upstream's
    // `Session::new_timestamp` reads its runtime's.
    #[cfg(feature = "node-clock")]
    fn node_timestamp(&self) -> Option<wz_session_core::sample::TimestampHint> {
        self.node_clock.view().clock_stamp()
    }

    #[cfg(feature = "resource-snapshot")]
    fn message_reading(&self) -> Option<wz_session_core::resource_snapshot::BuildMessageReading> {
        Some(CoopEngine::message_reading(self))
    }

    /// A member's key is the order it came in among every face's peers (`PeerId::arrival`), which
    /// names it while it stands and no member after it goes: a walk reads each member that stands
    /// throughout it once, whatever goes meanwhile.
    #[cfg(feature = "group")]
    #[inline(never)]
    fn next_group_member(&self, from: u64) -> Option<(u64, SessionZid)> {
        let core = self.live()?;
        let faces = &core.0.session.faces;
        // A local of its own, dropped before the guard whose rows it walks.
        let members = core
            .0
            .engine
            .groups
            .placed()
            .flat_map(|(at, _)| faces.peers_of(at))
            .map(|(id, facts)| (id.arrival(), facts.zid))
            .filter(|(key, _)| *key >= from);
        members.min_by_key(|(key, _)| *key)
    }

    /// Send each group the session joined its JOIN now, as the tokio engine's group sends one when
    /// it is asked and zenoh-pico's `zp_send_join` does: by the walk of the face table's group rows,
    /// each through its row's send place, with the session's lock not taken
    /// (`CoopEngine::join_group_rows`). How many groups the transport took a JOIN for, as a put is
    /// accepted: one sent now, or one the socket had no room for, owed to the group's row and sent
    /// on the row's next turn, which the row is marked due for at once. A group whose link is not
    /// open is not counted. A session that has ended is refused, whichever way it ended: its close
    /// and a step that ended it (`Self::end_with_links`) both say so on the session's closed word
    /// before anything of the session goes, read here with the session's lock not taken. One that
    /// ends while its groups are walked is refused too: what it owes a group never leaves.
    #[cfg(feature = "group")]
    fn send_join_on_groups(&self) -> Result<usize, Declined> {
        let ended = || self.closed.load(Ordering::Acquire);
        if ended() {
            return Err(Declined::Closed);
        }
        let asked = self.join_group_rows();
        if ended() {
            return Err(Declined::Closed);
        }
        Ok(asked)
    }

    #[cfg(feature = "connectivity")]
    fn face_snapshots(&self) -> Vec<FaceSnapshot> {
        self.live()
            .map_or_else(Vec::new, |core| core.0.standing_faces(&self.direct))
    }

    // The graph a peer holds is its gossip's, the one region a session of this engine is in.
    #[cfg(feature = "gossip")]
    fn linkstate_regions(&self) -> Vec<(String, String)> {
        self.live()
            .and_then(|core| {
                core.0
                    .engine
                    .gossip
                    .as_ref()
                    .map(|gossip| vec![(String::from("north"), gossip.graph_text())])
            })
            .unwrap_or_default()
    }

    // Read as a Hello names them to a node beside this host, upstream's one list for both.
    #[cfg(all(feature = "admin-space", feature = "listen"))]
    fn listen_locators(&self) -> Vec<String> {
        self.live().map_or_else(Vec::new, |core| {
            crate::advertised::Advertised::of(core.0.engine.transport.links.listening()).remote
        })
    }

    #[cfg(feature = "connectivity")]
    fn face_link_at(&self, at: usize) -> Option<(FaceLinkRow, LinkTexts)> {
        self.live()
            .and_then(|core| core.0.face_link_at(at, &self.direct))
    }

    // Without the connectivity plane the engine keeps no row of its faces, and lists none.
    #[cfg(not(feature = "connectivity"))]
    fn face_link_at(
        &self,
        _at: usize,
    ) -> Option<(
        wz_session_core::face::FaceLinkRow,
        wz_session_core::face::LinkTexts,
    )> {
        None
    }

    #[cfg(feature = "link-facts")]
    fn face_link_facts_at(
        &self,
        at: usize,
    ) -> Option<(FaceLinkRow, LinkTexts, wz_capi_port::LinkFacts)> {
        self.live()
            .and_then(|core| core.0.face_link_facts_at(at, &self.direct))
    }

    // The number a history starts at is read, and its watcher registered, in the span of the core
    // lock the hand-out takes each change out under, so no change falls between the two.
    #[cfg(feature = "connectivity")]
    fn begin_face_history(&self, register: &mut dyn FnMut(u64)) {
        let _core = self.core.lock_called();
        register(self.faces.begin_history());
    }

    // Not `Self::live`: a session a step ended holds the faces it lost, whose departures are still
    // told and which were announced as standing; one its close let go of holds none.
    #[cfg(feature = "connectivity")]
    fn announced_face_link_at(&self, at: usize) -> Option<(FaceLinkRow, LinkTexts)> {
        let guard = self.core.lock_called();
        let core = &guard.0;
        if core.engine.released {
            return None;
        }
        core.announced_face_link_at(at)
    }

    #[cfg(feature = "connectivity")]
    fn end_face_history(&self) {
        self.faces.end_history();
        self.tell_faces();
    }

    // The faces are told a row at a time, as they are written in place: a watcher of snapshots is
    // told each face its rows gather into, gathered in a place of its own.
    #[cfg(feature = "connectivity")]
    fn watch_faces(&self, sink: FaceEventSink) -> Result<u64, Declined> {
        // The snapshots' gathering is a box of its own: the form a program of the heap asks for,
        // which the session's memory lays out no place for.
        let place = wz_capi_port::lodge::Lent::try_boxed().map_err(|_| Declined::NoRoom)?;
        wz_capi_port::SessionApi::watch_face_rows(self, told::SnapshotsOfRows::sink_in(sink, place))
    }

    #[cfg(feature = "connectivity")]
    fn watch_face_rows(&self, sink: FaceRowSink) -> Result<u64, Declined> {
        if wz_capi_port::SessionApi::is_closed(self) {
            return Err(Declined::Closed);
        }
        // A refused sink is let go of here, with the plane's lock let go of.
        self.faces.watch(sink).map_err(|_| Declined::TableFull)
    }

    // Without the plane no face is told, so a watch of the rows is refused as one of the
    // snapshots is: the provided answer would lend a place of the heap to a watcher it then lets
    // go of untold.
    #[cfg(not(feature = "connectivity"))]
    fn watch_face_rows(&self, sink: FaceRowSink) -> Result<u64, Declined> {
        let _ = sink;
        Err(Declined::NotBuilt)
    }

    #[cfg(feature = "connectivity")]
    fn unwatch_faces(&self, id: u64) -> bool {
        self.faces.unwatch(id)
    }

    /// The watch is told first what each link's peer holds now, then what the links' dispatch
    /// holds for it from here on (`decl_watch`): at once when the round takes the catch-up, or by
    /// the next round when it is handed out now, as it is to a watch declared from inside a
    /// callback; where the read steps its one link itself, by this call, or by the delivery a
    /// callback that declares it runs in. A refused sink is let go of with no lock held.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    fn declare_decl_watch(
        &self,
        plane: DeclPlane,
        key: DeclWatchKey<'_>,
        sink: Abi::DeclWatch,
    ) -> Result<EntityRow, Declined> {
        if !decl_watch::hears(plane) {
            return Err(Declined::NotBuilt);
        }
        let Some(mut guard) = self.live() else {
            return Err(Declined::Closed);
        };
        let core = &mut guard.0;
        let session = &mut core.session;
        let added = self
            .decl_watches
            .add(&mut session.app, plane, key, &session.keys, sink);
        let id = match added {
            Ok(id) => id,
            Err((refused, sink)) => {
                drop(guard);
                drop(sink);
                return Err(refused);
            }
        };
        // The catch-up is handed now, before the link is read again; a declare from inside a
        // watch's own call has it handed by the hand-out that call runs in, as the call returns.
        {
            drop(guard);
            self.tell_decl_watches();
        }
        Ok(EntityRow::of_decl_watch(id))
    }

    #[cfg(feature = "shared-key-ids")]
    fn names_keys_by_link(&self) -> bool {
        self.live().is_some_and(|core| {
            core.0.session.key_ids.is_some()
                || core.0.engine.transport.key_forms.departs_from_declared()
        })
    }

    #[cfg(feature = "advanced-cache")]
    fn cache_bytes(&self) -> Option<&dyn wz_capi_port::CacheBytes> {
        Some(self)
    }

    #[cfg(feature = "advanced")]
    fn ext_listeners(&self) -> Option<&wz_session_core::ext_listeners::ExtListenerRows> {
        Some(&self.ext_listeners)
    }

    #[inline(always)]
    unsafe fn key_of_loan(
        &self,
        words: NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>,
    ) -> KeyView {
        unsafe { CoopEngine::key_of_loan(self, words) }
    }

    #[inline(always)]
    fn longest_key(&self) -> wz_session_core::limit_binding::Quota {
        CoopEngine::longest_key(self)
    }

    #[inline(always)]
    fn acquire_keyexpr(&self, keyexpr: &str) -> Result<KeyHold, Declined> {
        CoopEngine::acquire_keyexpr_on(self, keyexpr, LinkRestriction::Any)
    }

    #[inline(always)]
    fn admit_declared(
        &self,
        keyexpr: &str,
        kind: wz_session_core::key_gate::EntityKind,
    ) -> Result<(), Declined> {
        CoopEngine::admit_declared(self, keyexpr, kind)
    }

    #[inline(always)]
    fn acquire_keyexpr_on(
        &self,
        keyexpr: &str,
        links: LinkRestriction,
    ) -> Result<KeyHold, Declined> {
        CoopEngine::acquire_keyexpr_on(self, keyexpr, links)
    }

    #[inline(always)]
    fn key_arena(&self) -> Option<&dyn SessionKeys> {
        CoopEngine::key_arena(self)
    }
}

/// The places the session's arena laid out at its open for the ABI's objects of its entities
/// ([`HeldPlaces::with_entity`]), one for each row the session keeps of a kind, lent and given
/// back under the session's lock, as every table of its arena is.
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> PlaceLender
    for CoopEngine<L, C, Abi>
{
    /// Closed or not: a place is the session's memory and not its state, and the declaration the
    /// place is taken for answers a closed session itself, as it would with a place to spare.
    fn claim_place(&self, kind: EntityKind) -> Option<EntityPlace> {
        self.core.lock().0.engine.places.claim(kind)
    }

    /// Closed or not: the arena the place lies in is the session's until the engine is let go,
    /// which the ABI's object of the entity holds off.
    fn give_back_place(&self, place: EntityPlace) -> Result<(), EntityPlace> {
        self.core.lock().0.engine.places.give_back(place)
    }
}

/// The ring the session keeps for its advanced publishers' caches (`CacheRing`): the span its
/// arena laid out at its open, or its own bytes taken at the caches' first use where the tables
/// take their memory on use, lent under a lock of its own: a cache's put and its queryable's answer take
/// it, from whatever thread, and neither takes the session's lock with it.
#[cfg(feature = "advanced-cache")]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    wz_capi_port::CacheBytes for CoopEngine<L, C, Abi>
{
    /// Closed or not: the ring is the session's memory and not its state, and stands until the
    /// engine is let go, which the caches that hold the engine hold off. A plan of no ring lends
    /// an empty span.
    fn with_cache_bytes(&self, with: &mut dyn FnMut(&mut [u8])) {
        let mut held = self.cache.lock();
        // SAFETY: the ring is lent to this lock alone, which is held for the call, and the arena
        // it may lie in stands while the engine does.
        unsafe { held.with_bytes(with) };
    }
}

/// The keys the C ABI's objects hold, in the session's key arena, all through one body. A closed
/// session makes no key and gives no block back: its close emptied the record, and its arena is
/// given back whole when the engine goes, which a holder's hold on the engine keeps from happening
/// first. So a key shared or let go of after the close takes no lock, and a holder the close itself
/// lets go of, under the lock, does not wait on it.
#[cfg(not(wz_on_use))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> SessionKeys
    for CoopEngine<L, C, Abi>
{
    #[inline(never)]
    fn key(&self, ask: KeyAsk<'_>) -> Result<Option<HeldKey>, KeyNotHeld> {
        let Some(core) = self.live() else {
            return match ask {
                KeyAsk::Hold(_) => Err(KeyNotHeld::Closed),
                // SAFETY: the session is closed, so its arena makes no key and gives no block
                // back, and a release after the close hands nothing to the arena (below).
                KeyAsk::Share(key) => Ok(Some(unsafe { key.uncounted() })),
                KeyAsk::Release(_) => Ok(None),
            };
        };
        let keys = core.keys_locked();
        match ask {
            // A text the arena keeps already, whoever holds it, is that block shared, so a key the
            // session's declarations and the program's objects name alike takes one block.
            KeyAsk::Hold(text) => match keys.shared(text) {
                Ok(key) => Ok(Some(HeldKey::of(key))),
                Err(KeyUnkept::TooLong) => Err(KeyNotHeld::TooLong),
                Err(KeyUnkept::NoRoom) => Err(KeyNotHeld::NoRoom),
            },
            // SAFETY: the key is of the arena whose lock `keys` proves held: the session's.
            KeyAsk::Share(key) => Ok(Some(unsafe { key.share(&keys) })),
            KeyAsk::Release(key) => {
                // SAFETY: as a share.
                unsafe { key.release(&keys) };
                Ok(None)
            }
        }
    }
}

/// The keys the C ABI's objects hold where the session's tables take their memory on use: the
/// session keeps no key arena, so each is a copy of its own, made, shared and let go of with no
/// lock taken, and refused past the session's `MAX_KEYEXPR_BYTES` as the arena refuses it, or as no
/// room when the heap has none. Their bytes are not counted against the session's key budget until
/// a held key is a holder of the key its row keeps (section 4 of
/// `docs/c-abi-migration/heap-native.md`, N3e).
#[cfg(wz_on_use)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> SessionKeys
    for CoopEngine<L, C, Abi>
{
    #[inline(never)]
    fn key(&self, ask: KeyAsk<'_>) -> Result<Option<HeldKey>, KeyNotHeld> {
        match ask {
            KeyAsk::Hold(text) => {
                let kept = match self.live() {
                    Some(core) => core
                        .0
                        .session
                        .keys
                        .budget()
                        .is_some_and(|budget| budget.holds_key(text.len())),
                    None => return Err(KeyNotHeld::Closed),
                };
                if !kept {
                    return Err(KeyNotHeld::TooLong);
                }
                HeldKey::own(text).map(Some).ok_or(KeyNotHeld::NoRoom)
            }
            KeyAsk::Share(key) => HeldKey::own(key.as_str())
                .map(Some)
                .ok_or(KeyNotHeld::NoRoom),
            KeyAsk::Release(key) => {
                // SAFETY: every key this engine hands out is a copy of its own, which its holder
                // lets go of here, once.
                unsafe { key.free_own() };
                Ok(None)
            }
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> SessionDrive
    for CoopEngine<L, C, Abi>
{
    #[inline(always)]
    fn close(&self) {
        CoopEngine::close(self)
    }

    #[inline(always)]
    fn is_closed(&self) -> bool {
        CoopEngine::is_closed(self)
    }

    #[inline(always)]
    fn start_read_task(&self) -> Result<(), ReadTaskStartRefused> {
        CoopEngine::start_read_task(self)
    }

    #[inline(always)]
    fn stop_read_task(&self) -> Result<(), CalledFromReadTask> {
        CoopEngine::stop_read_task(self)
    }

    #[inline(always)]
    fn read_task_is_running(&self) -> bool {
        CoopEngine::read_task_is_running(self)
    }

    #[inline(always)]
    fn read(&self, _single: bool) -> Result<(), SessionClosed> {
        CoopEngine::read(self, _single)
    }

    #[inline(always)]
    fn send_keep_alive(&self) -> Result<(), SessionClosed> {
        CoopEngine::send_keep_alive(self)
    }

    #[inline(always)]
    fn spin_once(&self) -> bool {
        CoopEngine::spin_once(self)
    }

    #[inline(always)]
    fn step_once(&self, most_ms: u32) -> Result<(), StepRefused> {
        CoopEngine::step_once(self, most_ms)
    }

    #[cfg(wz_transmit_hold)]
    #[inline(always)]
    fn hold_transmit(&self, hold: bool, most_ms: u32) -> Result<(), TransmitHoldRefused> {
        CoopEngine::hold_transmit(self, hold, most_ms)
    }

    fn zid(&self) -> [u8; 16] {
        wz_capi_port::SessionApi::zid(self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A cancelled token's link names the one get it was registered for by its row
/// (`CoopEngine::hold_leg`), which is ended whenever the cancel comes (`CoopEngine::cancel_get`),
/// nothing for a get its row's generation no longer names: no walk of the gets.
#[cfg(feature = "query")]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> FanCanceller
    for CoopEngine<L, C, Abi>
{
    fn cancel_fan(&self, key: FanKey) {
        if let Some(get) = row_of(key.row()) {
            self.cancel_get(get);
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    CoopEngine<L, C, Abi>
{
    /// [`SessionDrive::read`] with its wait for input bounded by `most_ms` as well as by the
    /// config's ([`CoopConfig::idle_wait_ms`]): the read task and `zp_read` read with no bound of
    /// their own ([`NO_STEP_BOUND_MS`]), and a step the program makes with the one it gives
    /// ([`SessionDrive::step_once`]).
    // The read steps its faces itself (`direct`).
    fn read_within(&self, most_ms: u32) -> Result<(), SessionClosed> {
        self.read_direct(most_ms)
    }

    /// Sit in the reader's seat for a read that waits at most `most_ms` milliseconds
    /// (`SessionDrive::read`): a read that finds the seat taken answers at once and reads nothing
    /// (`seat::ReaderSeat::sit`), the reader in it reading the links. Where reads lead and follow
    /// each other (`concurrent-reads`, `leader_seat`), a read that waits is a follower while
    /// another leads, and waits for the seat, which the leader leaves once its pass is made, before
    /// it steps what it claimed: it leads the next pass, or answers the close where the session
    /// closed while it waited. A read of no wait (a program's step of no bound) only tries the
    /// seat, so it waits for nothing under whatever its thread holds. `None` where the read does
    /// not sit.
    #[inline(always)]
    fn sit_to_read(
        &self,
        most_ms: u32,
    ) -> Option<seat::Seated<'_, ReaderOwn, CoreLock<L, C, Abi>>> {
        #[cfg(wz_leaders)]
        let seat = if most_ms > 0 {
            self.seat
                .sit_while(&self.core, || !self.closed.load(Ordering::Acquire))
        } else {
            self.seat.sit(&self.core)
        };
        #[cfg(not(wz_leaders))]
        let seat = {
            let _ = most_ms;
            self.seat.sit(&self.core)
        };
        #[cfg(all(test, feature = "threads"))]
        if seat.is_none() {
            self.takes.seat_refusals.fetch_add(1, Ordering::Relaxed);
        }
        seat
    }

    /// What the session's answering of Scouts counted (`scout-answer`): `None` for a session that
    /// answers none, or one that is closed.
    #[cfg(feature = "scout-answer")]
    pub fn scout_answers(&self) -> Option<crate::scout_answer::ScoutAnswerCounts> {
        let core = self.live()?;
        core.0
            .engine
            .scout_answer
            .as_ref()
            .map(crate::scout_answer::ScoutAnswer::counts)
    }

    /// Hold `catalogue` as the session's closed key set: once its open has opened its links, a
    /// session whose `key-set` policy resolved `closed` takes a peer's message, a key a peer
    /// declares, a reply and a local declaration only as the catalogue admits them. Handed to an
    /// assembled engine before [`Self::open_assembled_until`]; the catalogue's arrays stay readable
    /// while the session stands. `false` for a session that holds one already, or is closed: the
    /// one it holds is kept.
    #[cfg(feature = "key-set-closed")]
    pub fn hold_key_set(&self, catalogue: KeyCatalogue<'static>) -> bool {
        let Some(mut core) = self.live() else {
            return false;
        };
        if core.0.engine.key_set.is_some() {
            return false;
        }
        core.0.engine.key_set = Some(catalogue);
        true
    }

    /// The session `engine` holds as the C handle's drive: one of the engine's holders, so the
    /// open makes nothing more for it.
    pub fn into_drive(engine: EngineHold<Self>) -> CoopDrive<L, C, Abi> {
        let handle_place = engine.handle_place;
        CoopDrive {
            engine,
            handle_place,
        }
    }
}

/// The C handle's hold on a session of this engine, kept by value in the handle: the engine is
/// shared with the entities declared on it and with its read task, so the handle holds one of its
/// holders ([`EngineHold`]). Its operations are the port's [`SessionDrive`] of this engine, called by name, so an
/// ABI built over one kind of links reaches its session through no table of functions, and the
/// engine it hands out is the engine's own type.
pub struct CoopDrive<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks = wz_capi_port::PortCallbacks,
> {
    engine: EngineHold<CoopEngine<L, C, Abi>>,
    handle_place: Option<HandlePlace>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    CoopDrive<L, C, Abi>
{
    /// The engine the session's entities keep.
    pub fn engine(&self) -> EngineHold<CoopEngine<L, C, Abi>> {
        self.engine.clone()
    }

    /// The engine, borrowed for the length of one call.
    pub fn engine_ref(&self) -> &CoopEngine<L, C, Abi> {
        &self.engine
    }

    /// The session's own hold of the engine, borrowed for the length of one call: a caller that
    /// keeps the engine clones it where it keeps it, and one that only reaches it counts nothing.
    pub fn engine_hold(&self) -> &EngineHold<CoopEngine<L, C, Abi>> {
        &self.engine
    }

    /// The place the session's arena lent the ABI's handle (`open_made_in`'s `handle`), `None`
    /// for a session opened without one. It stands while the engine does.
    pub fn handle_place(&self) -> Option<HandlePlace> {
        self.handle_place
    }

    /// The session's own zid, zero-padded to 16 bytes ([`wz_capi_port::SessionApi::zid`]).
    pub fn zid(&self) -> [u8; 16] {
        wz_capi_port::SessionApi::zid(self.engine_ref())
    }

    /// [`SessionDrive::close`].
    pub fn close(&self) {
        CoopEngine::close(self.engine_ref())
    }

    /// [`SessionDrive::is_closed`].
    pub fn is_closed(&self) -> bool {
        CoopEngine::is_closed(self.engine_ref())
    }

    /// [`SessionDrive::start_read_task`].
    pub fn start_read_task(&self) -> Result<(), ReadTaskStartRefused> {
        CoopEngine::start_read_task(self.engine_ref())
    }

    /// [`SessionDrive::stop_read_task`].
    pub fn stop_read_task(&self) -> Result<(), CalledFromReadTask> {
        CoopEngine::stop_read_task(self.engine_ref())
    }

    /// [`CoopEngine::history_queryables`].
    #[cfg(feature = "queryable")]
    pub fn history_queryables(&self) -> Option<wz_session_core::session_tables::HistoryQueryables> {
        self.engine_ref().history_queryables()
    }

    /// [`CoopEngine::share_history_queryables`].
    #[cfg(feature = "queryable")]
    pub fn share_history_queryables(&self, share: usize) -> Result<(), HistoryShareRefused> {
        self.engine_ref().share_history_queryables(share)
    }

    /// `CoopEngine::arm_program_reader`.
    #[cfg(feature = "threads")]
    pub fn arm_program_read_task(&self) -> Result<(), ProgramTaskRefused> {
        self.engine_ref().arm_program_reader()
    }

    /// `CoopEngine::run_program_reader`.
    #[cfg(feature = "threads")]
    pub fn run_program_read_task(&self) -> Result<(), ProgramTaskRefused> {
        self.engine_ref().run_program_reader()
    }

    /// `CoopEngine::cancel_program_reader`.
    #[cfg(feature = "threads")]
    pub fn cancel_program_read_task(&self) -> Result<(), ProgramTaskRefused> {
        self.engine_ref().cancel_program_reader()
    }

    /// [`SessionDrive::read_task_is_running`].
    pub fn read_task_is_running(&self) -> bool {
        CoopEngine::read_task_is_running(self.engine_ref())
    }

    /// [`SessionDrive::read`].
    pub fn read(&self, single: bool) -> Result<(), SessionClosed> {
        CoopEngine::read(self.engine_ref(), single)
    }

    /// [`SessionDrive::send_keep_alive`].
    pub fn send_keep_alive(&self) -> Result<(), SessionClosed> {
        CoopEngine::send_keep_alive(self.engine_ref())
    }

    /// [`SessionDrive::spin_once`].
    pub fn spin_once(&self) -> bool {
        CoopEngine::spin_once(self.engine_ref())
    }

    /// [`SessionDrive::step_once`].
    pub fn step_once(&self, most_ms: u32) -> Result<(), StepRefused> {
        CoopEngine::step_once(self.engine_ref(), most_ms)
    }

    /// Open the links of a session whose engine [`CoopEngine::assemble`] built and that was made
    /// a drive with its links not yet opened, as far as `until` says, as
    /// [`CoopEngine::open_assembled_until`] opens them: what the program declared on the session
    /// meanwhile is held by its tables, so each link's first replay carries the whole of it. Called
    /// once, on such a drive alone; a refusal leaves the session to be closed.
    pub fn open_links(&self, until: OpenUntil) -> Result<(), OpenError> {
        self.engine_ref().open_links_until(until)
    }

    /// [`SessionDrive::hold_transmit`].
    pub fn hold_transmit(&self, hold: bool, most_ms: u32) -> Result<(), TransmitHoldRefused> {
        CoopEngine::hold_transmit(self.engine_ref(), hold, most_ms)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Drop
    for CoopDrive<L, C, Abi>
{
    /// The C program let go of its session (zenoh-pico's `z_session_drop`), which closes it: the
    /// read task, which holds the engine too, is stopped and joined, and an entity declared on the
    /// session that outlives it finds it closed.
    fn drop(&mut self) {
        CoopEngine::close(self.engine_ref());
    }
}

/// What the builders of [`IpLinks`](wz_runtime_coop::ip_stack::IpLinks) turn links into: the links
/// `with_tls` makes over a secure channel `S` and those `with_groups` makes joining groups by
/// `J`. An ABI names with it the
/// links it opens its sessions over, and so the engine's type, whatever its build adds to the
/// host's.
pub trait ComposedLinks {
    /// The links `with_tls` makes, which hold the secure channel `S` dials beside the host's
    /// sockets.
    type WithTls<S: wz_runtime_coop::stream_link::StreamDial>;
    /// The links `with_groups` makes.
    type WithGroups<J>;
    /// The links `closed` makes, which their sessions read as the one type they are, every link
    /// of the build with no table between: the stacks wrapping them (a WebSocket, serial or
    /// unixpipe link's) place each link they make as the links' own stream variant. A group's
    /// stage sends through its own driver, not a link of the set, so the set adds no kind for it.
    type Closed;
    /// The place every link of these holds its socket in (`wz_runtime_coop::erased_socket`).
    type Place;
    /// The links `placed_in` makes, holding their sockets in the place `Q` the ABI states for
    /// these, the links beside them and the streams the stacks wrapping them place, so the drivers
    /// of all are one body.
    type PlacedIn<Q>;
}

impl<U, D, L, G, N: wz_runtime_coop::link_cells::CountKind, X, P> ComposedLinks
    for wz_runtime_coop::ip_stack::IpLinks<U, D, L, G, N, X, P>
where
    U: wz_runtime_coop::udp_link::DatagramSocket,
    D: wz_runtime_coop::stream_link::StreamDial,
    G: wz_runtime_coop::group_transport::GroupJoiner,
{
    type WithTls<S: wz_runtime_coop::stream_link::StreamDial> =
        wz_runtime_coop::ip_stack::IpLinks<U, D, S, G, N, X>;
    type WithGroups<J> = wz_runtime_coop::ip_stack::IpLinks<U, D, L, J, N, X, P>;
    type Closed =
        wz_runtime_coop::ip_stack::IpLinks<U, D, L, G, N, wz_runtime_coop::ip_link::NoLink, P>;
    type Place = P;
    type PlacedIn<Q> = wz_runtime_coop::ip_stack::IpLinks<U, D, L, G, N, X, Q>;
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Drop
    for CoopEngine<L, C, Abi>
{
    fn drop(&mut self) {
        // No handle reaches the engine once its last holder let go: its row is vacated before its
        // place is given back, which a session never closed has not done yet.
        #[cfg(any(feature = "engine-rows", test))]
        self.reach.clear();
        // The one link's session holds handles of the state's cells: it goes first (`direct`).
        for face in self.direct.made_mut() {
            face.let_go_owned();
        }
        // The last handle is gone, so no read task holds one: it has stopped, or is about to
        // drop the handle it held. A session never closed is closed now; a closed one has no
        // link left to end.
        self.core.dropping().end_links();
        // The kept publishes' places lie in the session's arena where it lends them, which the
        // state's drop gives back: they are given back first.
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        lock(&self.handed).clear();
        // The held Finals' rows lie in the arena too; the round's calls were ended above.
        #[cfg(feature = "queryable")]
        self.plane.let_go();
        // No task of the session outlives it, though a handle of its set is kept past it (by one
        // of its own tasks, say): each goes here, before `Core`'s fields, what its tasks borrow
        // among them, as the set's last handle would drop them.
        self.core.dropping().engine.local.drop_tasks();
    }
}

#[cfg(all(test, feature = "std", feature = "time-base", unix))]
mod clock_moves_tests {
    use super::*;
    use core::task::Waker;
    use std::sync::Mutex as StdMutex;
    use std::time::{Duration, Instant};
    use wz_runtime_posix::net::PosixWaits;

    /// A program's word as a test tells it: the waker the open watched with, woken by `tell`.
    #[derive(Default)]
    struct Word(StdMutex<Option<Waker>>);

    impl Word {
        fn tell(&self) {
            if let Some(waker) = self.0.lock().unwrap().as_ref() {
                waker.wake_by_ref();
            }
        }
    }

    impl ClockMoves for Word {
        fn watch(&self, waker: Waker) {
            *self.0.lock().unwrap() = Some(waker);
        }
    }

    /// A read on a moved clock that sleeps five seconds to its next dial waits on the stack's
    /// wake in place of the sleep, and the program's word, told from another thread, ends it long
    /// before its bound. Turned red by a sleep the word cannot end, or a wake the word does not
    /// wake.
    #[test]
    fn a_wait_for_the_next_dial_ends_at_the_word_that_the_clock_moved() {
        // Made before the word, so the word's clone of its waker goes first.
        let wake = PosixWaits.wake().expect("the host makes a wake");
        let word = Arc::new(Word::default());
        let moves: ClockMovesWord = word.clone();
        // SAFETY: `moves` and `word` are declared after `wake`, so they let go of the clone
        // first, and the thread that tells the word is joined before the test ends.
        moves.watch(unsafe { wake.waker() });
        let (most, beside) = wake_beside(5_000, true, Some(wake.on()));
        let mut wait = IdleWait::on(beside.into_iter().collect(), most);
        let telling = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            word.tell();
        });
        let started = Instant::now();
        wait.wait(&PosixWaits, |_| panic!("the word made the sleep a wait"));
        let took = started.elapsed();
        telling.join().expect("the thread that tells the word");
        assert!(
            took < Duration::from_millis(2_500),
            "the read waited out its bound instead of the word ({took:?})"
        );
    }

    /// The session's wake joins a read's wait for the whole bound, whether a moved clock's word or
    /// a get wakes it; a moved clock with no wake the stack could make bounds the wait at a look;
    /// a clock that moves by itself and no wake leave the wait as it was. Turned red by a wake
    /// left out of the wait, or a moved clock with no wake that waits on.
    #[test]
    fn the_sessions_wake_joins_a_wait_or_a_moved_clock_bounds_it_at_a_look() {
        let wake = PosixWaits.wake().expect("the host makes a wake");
        assert_eq!(
            wake_beside(9, true, Some(wake.on())),
            (9, Some(LinkWait::input(wake.on())))
        );
        assert_eq!(wake_beside(9, true, None), (1, None), "no wake");
        assert_eq!(
            wake_beside(7, false, Some(wake.on())),
            (7, Some(LinkWait::input(wake.on()))),
            "a clock that moves by itself, the wake a get's"
        );
        assert_eq!(
            wake_beside(7, false, None),
            (7, None),
            "CONTROL: a clock that moves by itself and no wake"
        );
    }
}

#[cfg(test)]
mod row_id_tests {
    //! How the port's ids of write filters and matching listeners name their rows.
    use super::{counts_own, entity_row, plane_of, row_id_of, row_of};
    use core::num::NonZeroU32;
    use wz_capi_port::FilterPlane;
    use wz_session_core::policy::{LocalQueryable, LocalSubscriber, SessionPolicy};
    use wz_session_core::session_tables::{kind, DeclaredRow, Plane, WriteFilterHandle};

    /// A row's id is its handle's bits and names that handle back; an id no handle is made of
    /// names none: zero, and one past a handle's width, whose low bits alone would name a row.
    #[test]
    fn a_rows_id_names_its_handle_and_no_other() {
        let bits = NonZeroU32::new(0x0003_0005).expect("not zero");
        let handle = WriteFilterHandle::from_bits(bits).expect("an index");
        let id = handle.to_word();
        assert_eq!(id, 0x0003_0005);
        assert_eq!(row_of::<kind::WriteFilter>(id), Some(handle));
        assert_eq!(row_of::<kind::WriteFilter>(0u32), None);
        assert_eq!(row_of::<kind::WriteFilter>(id + (1 << 32)), None);
        // The same slot at another generation is another row.
        assert_ne!(row_of::<kind::WriteFilter>(0x0004_0005u32), Some(handle));
    }

    /// The word a declaration answers for a filter's row carries its table above the handle's
    /// bits; the filter's id is those bits alone, and names the handle back.
    #[test]
    fn a_filters_row_word_names_it_by_its_handles_id() {
        let bits = NonZeroU32::new(0x0003_0005).expect("not zero");
        let handle = WriteFilterHandle::from_bits(bits).expect("an index");
        let word = entity_row(DeclaredRow::of(handle));
        assert_ne!(word.bits(), handle.to_word());
        assert_eq!(u64::from(row_id_of(word)), handle.to_word());
        assert_eq!(row_of::<kind::WriteFilter>(row_id_of(word)), Some(handle));
    }

    /// A plane of the port is the tables' plane of the same kind, a querier's need of complete
    /// queryables kept.
    #[test]
    fn a_ports_plane_is_the_tables_plane_of_its_kind() {
        assert_eq!(plane_of(FilterPlane::Subscribers), Plane::Subscribers);
        for complete_required in [false, true] {
            assert_eq!(
                plane_of(FilterPlane::Queryables { complete_required }),
                Plane::Queryables { complete_required }
            );
        }
    }

    /// The session's own entities count only for a filter or a listener that asked them to, and
    /// only where the session delivers to them locally: its subscribers and its queryables in a
    /// build carrying each while its policy turns `local-subscriber` and `local-queryable` on,
    /// none with the policies off as upstream's; never for one that did not ask. Turned red by a
    /// count of the session's own entities read off the build alone, or by one the policy turned
    /// on that no longer counts them.
    #[test]
    fn the_sessions_own_entities_count_only_where_asked_and_delivered() {
        let querier = FilterPlane::Queryables {
            complete_required: false,
        };
        let mut upstream = SessionPolicy::defaults();
        upstream
            .select_local_subscriber(LocalSubscriber::Off)
            .expect("every build admits local-subscriber off");
        upstream
            .select_local_queryable(LocalQueryable::Off)
            .expect("every build admits local-queryable off");
        assert!(!counts_own(FilterPlane::Subscribers, false, &upstream));
        assert!(!counts_own(querier, false, &upstream));
        assert!(
            !counts_own(FilterPlane::Subscribers, true, &upstream),
            "with the policy off no subscriber of the session counts, whatever the build"
        );
        assert!(
            !counts_own(querier, true, &upstream),
            "with the policy off no queryable of the session counts, whatever the build"
        );
        #[cfg(feature = "local-subscriber")]
        {
            let mut delivering = upstream;
            delivering
                .select_local_subscriber(LocalSubscriber::On)
                .expect("a build carrying local-subscriber admits it on");
            assert!(
                counts_own(FilterPlane::Subscribers, true, &delivering),
                "with the policy on the session's own subscribers count"
            );
            assert!(
                !counts_own(FilterPlane::Subscribers, false, &delivering),
                "CONTROL: only for one that asked"
            );
        }
        #[cfg(feature = "local-queryable")]
        {
            let mut asking = upstream;
            asking
                .select_local_queryable(LocalQueryable::On)
                .expect("a build carrying local-queryable admits it on");
            assert!(
                counts_own(querier, true, &asking),
                "with the policy on the session's own queryables count"
            );
            assert!(
                !counts_own(querier, false, &asking),
                "CONTROL: only for one that asked"
            );
        }
    }
}

#[cfg(all(test, any(feature = "query", feature = "liveliness-get")))]
mod leg_deadline_tests {
    //! Where a get's leg ends on the session's clock.
    use super::leg_deadline_ms;

    /// A leg's deadline is its timeout past the asking millisecond rounded up, at the clock's
    /// last microsecond too.
    ///
    /// # Control
    ///
    /// Reading the clock as `now_us / 1000`, rounded down, reds the first assertion.
    #[test]
    fn a_legs_deadline_rounds_up_at_every_reading_of_the_clock() {
        assert_eq!(leg_deadline_ms(1_001, 5), 7, "1.001 ms rounds up to 2");
        assert_eq!(leg_deadline_ms(2_000, 0), 2, "a whole millisecond stays");
        assert_eq!(
            leg_deadline_ms(u64::MAX, u32::MAX),
            18_446_744_073_709_552 + 4_294_967_295
        );
    }
}

#[cfg(test)]
mod leg_outcome_tests {
    //! What a publish's leg answers for each way its send ended.
    use super::leg_outcome;
    use wz_session_core::send_wire_error::SendWireError;

    /// A send the link refused for want of a slot is a failed send, where a link that is down is
    /// skipped and a sent frame is sent. Turned red by a `leg_outcome` that answers the refusal
    /// as it answers a link that is down (`Ok(0)`), which a blocking put reads as sent.
    #[cfg(feature = "tx-lend-only")]
    #[test]
    fn a_frame_the_link_lent_no_slot_for_is_a_failed_send() {
        use wz_capi_port::FanoutError;
        use wz_session_core::link::LinkDropCause;
        assert_eq!(
            leg_outcome(Err(SendWireError::LinkRefused(LinkDropCause::NoTxSlot))),
            Err(FanoutError::ExceedsCapacity)
        );
        assert_eq!(
            leg_outcome(Err(SendWireError::LinkRefused(LinkDropCause::WriterGone))),
            Ok(0),
            "CONTROL: a link whose writer is gone is down, and skipped"
        );
    }

    /// A sent frame and a link that is not there are no failure of the publish.
    #[test]
    fn a_sent_frame_and_a_link_that_is_down_are_no_failure() {
        assert_eq!(leg_outcome(Ok(())), Ok(0));
        assert_eq!(leg_outcome(Err(SendWireError::TransportUnavailable)), Ok(0));
    }

    /// A message its link took nothing of within the deadline, the session kept, fails the
    /// publish: it is not a link that is down. Turned red by an expiry read through the publish
    /// error, which folds it into the transport not taking it and answers it as sent.
    #[test]
    fn a_message_expired_on_a_link_that_is_up_fails_the_publish() {
        assert_eq!(
            leg_outcome(Err(SendWireError::Expired)),
            Err(wz_capi_port::FanoutError::Expired)
        );
    }
}

#[cfg(test)]
mod sending_on_tests {
    //! The mark of who holds the session, as a publish and each of its sends make and let go of it.
    use super::{Holder, SendingOn};

    /// A droppable put is judged on each group's row alone, as on each face: a group's send is
    /// marked at its row's place, a send's mark; the group's leg behind a send on its own row is
    /// refused, and behind a send on another row, a face's or another group's, it tries the
    /// session again (CONTROL); the take that decides a put, made at the deciding place, tries the
    /// session again behind a send on any row. Turned red by a room rule that refuses a leg
    /// behind another row's send, or refuses the deciding take behind a group's.
    #[cfg(all(feature = "group", wz_face_places))]
    #[test]
    fn a_droppable_put_is_judged_on_each_group_row_alone() {
        use wz_session_core::face_send::Room;
        let group_mark = super::mark_of_place(2);
        assert_eq!(
            Holder::of_mark(group_mark),
            Holder::Sending(group_mark),
            "a group's row is marked as a send"
        );
        let group_send = Holder::Sending(group_mark);
        let face_send = Holder::Sending(super::mark_of_place(1));
        let other_group_send = Holder::Sending(super::mark_of_place(3));
        let group_leg = Some(2);
        assert!(
            matches!(face_send.room::<()>(group_leg), Room::Free),
            "CONTROL: behind a send on a face the group's leg tries the session again"
        );
        assert!(
            matches!(other_group_send.room::<()>(group_leg), Room::Free),
            "behind another group's send the group's leg tries the session again"
        );
        assert!(
            matches!(group_send.room::<()>(group_leg), Room::Held(_)),
            "behind a send on its own row the group's leg is refused"
        );
        assert!(
            matches!(
                group_send.room::<()>(Some(super::direct::DECIDING)),
                Room::Free
            ),
            "the take that decides a put tries the session again behind a group's send"
        );
    }
    use core::sync::atomic::Ordering;
    use portable_atomic::AtomicU64;

    /// A send inside a publish marks its face and puts the publish's mark back as it ends, and the
    /// publish puts back the mark it found: no send leaves its mark behind.
    ///
    /// # Control
    ///
    /// Keeping the new place as the mark to put back in `SendingOn::enter` reds the assertion
    /// made once the send has ended.
    #[test]
    fn a_send_puts_back_the_mark_it_found() {
        let mark = AtomicU64::new(Holder::Step.mark());
        {
            let _publishing = SendingOn::enter(&mark, Holder::Publish);
            assert_eq!(
                Holder::of_mark(mark.load(Ordering::Relaxed)),
                Holder::Publish
            );
            {
                let _sending = SendingOn::enter(&mark, Holder::Sending(3));
                assert_eq!(mark.load(Ordering::Relaxed), 3);
            }
            assert_eq!(
                Holder::of_mark(mark.load(Ordering::Relaxed)),
                Holder::Publish,
                "the send has ended"
            );
        }
        assert_eq!(Holder::of_mark(mark.load(Ordering::Relaxed)), Holder::Step);
    }
}

#[cfg(all(test, feature = "connectivity"))]
mod up_facts_tests {
    //! What a face's record keeps of its link as it came up, read without a lend of the link.
    use super::UpFacts;
    use alloc::string::String;
    use wz_session_core::face::{
        EndNames, FaceLinkRow, FaceSnapshot, LinkSnapshot, LinkTexts, SnapshotFacts,
    };

    /// The facts of a face whose peer is `zid`, its row naming `links` links.
    fn facts(zid: u8, links: usize) -> UpFacts {
        facts_and_texts(zid, links).0
    }

    /// [`facts`], with the texts its row names.
    fn facts_and_texts(zid: u8, links: usize) -> (UpFacts, LinkTexts) {
        let face = FaceSnapshot {
            zid: [zid; 16],
            whatami: 1,
            is_qos: true,
            is_multicast: false,
            is_shm: false,
            links: alloc::vec![LinkSnapshot::unicast("tls/a:1", "tls/b:2", None, 512)],
        };
        let (mut row, texts) = FaceLinkRow::of_snapshot(&face, 0).expect("the face's one link");
        row.links = links;
        let facts = UpFacts {
            peer: None,
            whatami: None,
            #[cfg(any(feature = "gossip", feature = "admin-space"))]
            remote_bound: None,
            #[cfg(any(wz_initial_final, feature = "link-facts"))]
            peer_hat: None,
            #[cfg(all(feature = "link-facts", feature = "listen"))]
            accepted: false,
            #[cfg(feature = "queryable")]
            generation: 0,
            ended: false,
            row: Some(row),
            names: EndNames::default(),
        };
        (facts, texts)
    }

    /// A face whose row names its link stands with that row; the row of a face alone, which
    /// names no link, and no row at all stand for nothing. Turned red by a standing row that
    /// keeps the row of a face alone, which `face_link_at` would hand out as a link with no ends.
    #[test]
    fn only_a_row_that_names_its_link_stands() {
        let up = facts(7, 1);
        assert_eq!(up.standing_row().map(|row| row.zid), Some([7; 16]));
        let (alone, texts) = facts_and_texts(7, 0);
        assert!(alone.standing_row().is_none(), "a face alone");
        assert_eq!(
            alone
                .snapshot(&SnapshotFacts::default(), &texts)
                .map(|face| face.links.len()),
            Some(0),
            "a face alone stands with no link, as its snapshot read off the link did"
        );
        let none = UpFacts {
            row: None,
            ..facts(7, 1)
        };
        assert!(none.standing_row().is_none(), "a half-open face");
        assert!(
            none.snapshot(&SnapshotFacts::default(), &texts).is_none(),
            "a half-open face"
        );
    }

    /// The snapshot of a face read from its facts carries what its link says beyond its row: the
    /// band and the class its QoS extension negotiated, the name on the peer's certificate and
    /// the NICs. Turned red by a snapshot built from the row alone (`LinkSnapshot::of_row`),
    /// which reads each of them as not known.
    #[test]
    fn a_snapshot_from_the_facts_keeps_what_the_link_said_beyond_its_row() {
        let said = SnapshotFacts {
            interfaces: Some(alloc::vec![String::from("eth0")]),
            cert_common_name: Some(String::from("router.example")),
            priorities: Some((2, 5)),
            reliable: Some(false),
        };
        let (up, texts) = facts_and_texts(3, 1);
        let face = up.snapshot(&said, &texts).expect("a face that stands");
        assert_eq!(face.zid, [3; 16]);
        assert!(face.is_qos);
        let links = face.links.as_slice();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].priorities, said.priorities);
        assert_eq!(links[0].reliable, said.reliable);
        assert_eq!(links[0].cert_common_name, said.cert_common_name);
        assert_eq!(links[0].interfaces, said.interfaces);
        assert_eq!(links[0].dst, "tls/b:2");
        assert_eq!(links[0].mtu, 512);
    }

    /// Facts whose link's session a step was seen to end stand for nothing, and are kept for the
    /// loss to be told by. Turned red by a `standing` that reads past `ended`, under which a
    /// face would stand after its session ended.
    #[test]
    fn facts_of_an_ended_session_no_longer_stand() {
        let mut up = facts(4, 1);
        assert!(up.standing().is_some());
        up.ended = true;
        assert!(up.standing().is_none(), "its session ended");
        assert!(up.row.is_some(), "kept for the loss");
    }
}

#[cfg(test)]
mod face_ended_tests {
    use super::face_ended;

    /// A face that stands ends once its session is read no longer established, and only then: an
    /// established session keeps it standing, and a face that does not stand is not ended again.
    /// Turned red by a `face_ended` that ends a face whose session is established, or reads an
    /// established session as ended.
    #[test]
    fn a_standing_face_ends_once_its_session_is_no_longer_established() {
        assert!(
            !face_ended(true, true),
            "CONTROL: an established session stands"
        );
        assert!(
            face_ended(true, false),
            "a session no longer established ends its face"
        );
        assert!(
            !face_ended(false, false),
            "a face that does not stand has nothing to end"
        );
        assert!(
            !face_ended(false, true),
            "nor one whose session is not yet read up"
        );
    }
}

#[cfg(all(test, feature = "query"))]
mod face_took_tests {
    use super::{face_took, FaceTook};
    use core::cell::Cell;

    /// A send to a face whose link ends before it or in it is passed over where the session passes
    /// over ended links, and refused where it does not; a link seen ended before is sent nothing
    /// there, and a send the link took is taken whatever ended after it. The CONTROLS are a send
    /// taken and one refused on a link that stays. Turned red by a link that ends in the send read
    /// as a refusal in a session that passes over it, by one passed over in a session that does
    /// not, or by a send made to a link seen ended.
    #[test]
    fn a_link_that_ends_before_or_in_the_send_is_passed_over_where_the_session_does() {
        for passes_ended in [true, false] {
            assert_eq!(
                face_took(passes_ended, || false, || true),
                FaceTook::Sent,
                "CONTROL: a send taken ({passes_ended})"
            );
            assert_eq!(
                face_took(passes_ended, || false, || false),
                FaceTook::Refused,
                "CONTROL: a refusal on a link that stays ({passes_ended})"
            );
            let ended = Cell::new(false);
            let ends_in_it = || {
                ended.set(true);
                false
            };
            let expected = if passes_ended {
                FaceTook::Ended
            } else {
                FaceTook::Refused
            };
            assert_eq!(
                face_took(passes_ended, || ended.get(), ends_in_it),
                expected,
                "a link that ends in the send ({passes_ended})"
            );
            let ended = Cell::new(false);
            let taken_then_ends = || {
                ended.set(true);
                true
            };
            assert_eq!(
                face_took(passes_ended, || ended.get(), taken_then_ends),
                FaceTook::Sent,
                "a send taken before its link ended ({passes_ended})"
            );
        }
        let sent = Cell::new(false);
        let send = || {
            sent.set(true);
            false
        };
        assert_eq!(face_took(true, || true, send), FaceTook::Ended);
        assert!(!sent.get(), "a link seen ended is sent nothing");
        let sent = Cell::new(false);
        let send = || {
            sent.set(true);
            false
        };
        assert_eq!(face_took(false, || true, send), FaceTook::Refused);
        assert!(sent.get(), "a session that answers the refusal sends");
    }
}

#[cfg(all(test, not(wz_face_places)))]
mod asked_tests {
    use super::{Answer, Asked};

    /// The first leg of a put to hold the session answers it, and a later leg that finds otherwise
    /// (its filter's row gone meanwhile) changes nothing of that answer, so the caller is not sent
    /// to the general publish for a put the faces before were sent. Turned red by an answer a
    /// later leg overwrites.
    #[test]
    fn the_first_leg_answers_the_put() {
        let asked = Asked::new();
        assert!(asked.first(), "no leg answered yet");
        asked.answer_first(Answer::Through("k"));
        asked.answer_first(Answer::NotPlain);
        assert_eq!(asked.answer.get(), Some(Answer::Through("k")));
        assert!(!asked.first());
    }

    /// A put its first leg held back or found not plain stops every leg after it, whatever a later
    /// leg finds; one no leg answered yet, or one sent, stops none. Turned red by a leg that sends
    /// after the put was answered so, or that sends nothing after it was sent.
    #[test]
    fn a_put_answered_unsent_stops_the_legs_after_it() {
        let asked = Asked::new();
        assert!(!asked.stops(), "CONTROL: no leg answered yet");
        asked.answer_first(Answer::Through("k"));
        assert!(!asked.stops(), "the legs after a sent put send it");
        for answer in [Answer::HeldBack, Answer::NotPlain] {
            let asked = Asked::new();
            asked.answer_first(answer);
            assert!(asked.stops(), "{answer:?} stops the legs after it");
            asked.answer_first(Answer::Through("k"));
            assert_eq!(asked.answer.get(), Some(answer));
        }
    }
}

#[cfg(all(test, feature = "std", feature = "threads"))]
mod session_monitor_tests {
    use super::*;
    use core::mem::MaybeUninit;
    use std::boxed::Box;
    use std::time::{Duration, Instant};
    use std::vec::Vec;

    /// The session's lock of the test's own, its value the order the holds came in, and the
    /// condition paired with it.
    struct Monitor {
        lock: SessionMutex<Vec<&'static str>>,
        changed: os::monitor::Condvar,
    }

    /// A monitor nobody holds or waits on, made where it stays as the session's is
    /// (`CoreLock::init_lock_at`).
    fn monitor() -> &'static Monitor {
        let place: &'static mut MaybeUninit<Monitor> = Box::leak(Box::new(MaybeUninit::uninit()));
        let at = place.as_mut_ptr();
        // SAFETY: `at` is a leaked place of a `Monitor`, never moved; each field is made there
        // once, the lock's value written before the lock is reached.
        unsafe {
            os::monitor::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).changed)));
            <SessionMutex<Vec<&'static str>>>::init_lock_at(NonNull::new_unchecked(addr_of_mut!(
                (*at).lock
            )))
            .as_ptr()
            .write(Vec::new());
            place.assume_init_ref()
        }
    }

    /// A flag of the test's own that outlives the threads that read it.
    fn flag() -> &'static AtomicBool {
        Box::leak(Box::new(AtomicBool::new(false)))
    }

    /// A take that waits while the holder lets the session go and takes it again at once, in a
    /// loop as the read task's steps or a program's puts do, is handed the lock at a release made
    /// once it sleeps, and does not wait for the loop to end. The take as one call
    /// (`CoreLock::lock_called`) and the take in line (`CoreLock::lock`) are the one take of the
    /// lock. The CONTROL is the waiter started before the loop. Turned red by a release that frees
    /// the word with a take asleep on it: the holder, still running, takes the lock back every
    /// round, and the waiter holds it only once the loop has ended.
    #[test]
    fn a_take_as_one_call_waits_its_turn_as_a_take_in_line_does() {
        const ROUNDS: usize = 400;
        let monitor = monitor();
        let started = flag();
        let mut held = monitor.lock.lock();
        let waiter = std::thread::spawn(move || {
            started.store(true, Ordering::SeqCst);
            monitor.lock.lock().push("waiter");
        });
        let since = Instant::now();
        while !started.load(Ordering::SeqCst) {
            assert!(
                since.elapsed() < Duration::from_secs(5),
                "CONTROL: the waiter started"
            );
            std::thread::yield_now();
        }
        for _ in 0..ROUNDS {
            held.push("holder");
            std::thread::sleep(Duration::from_millis(1));
            drop(held);
            held = monitor.lock.lock();
        }
        drop(held);
        waiter.join().expect("the waiter ran");
        let order = monitor.lock.lock();
        let at = order
            .iter()
            .position(|by| *by == "waiter")
            .expect("the waiter held the lock");
        assert!(
            at < ROUNDS,
            "the waiter held the lock only once the loop had ended"
        );
    }

    /// A hold that waits on the condition paired with the session's lock lets the lock go while it
    /// waits: a second thread takes the lock meanwhile, changes what the waiter waits for and tells
    /// it, and the waiter holds the lock again with the change. The CONTROL is the waiter holding
    /// the lock on its way to the wait before the second thread tries it. Turned red by a wait that
    /// keeps the lock: the second thread's try never takes it, which its bound reads.
    #[test]
    fn a_wait_on_the_session_lets_the_lock_go() {
        let monitor = monitor();
        let waiting = flag();
        let waiter = std::thread::spawn(move || {
            let mut held = monitor.lock.lock();
            waiting.store(true, Ordering::SeqCst);
            while held.is_empty() {
                held = monitor.changed.wait(held);
            }
            held.push("waiter");
        });
        let since = Instant::now();
        while !waiting.load(Ordering::SeqCst) {
            assert!(
                since.elapsed() < Duration::from_secs(5),
                "CONTROL: the waiter holds the lock on its way to the wait"
            );
            std::thread::yield_now();
        }
        let since = Instant::now();
        let mut held = loop {
            if let Some(held) = monitor.lock.try_lock() {
                break held;
            }
            assert!(
                since.elapsed() < Duration::from_secs(5),
                "the waiter's wait let the lock go"
            );
            std::thread::yield_now();
        };
        held.push("teller");
        monitor.changed.notify_all();
        drop(held);
        waiter.join().expect("the waiter ran");
        assert_eq!(*monitor.lock.lock(), ["teller", "waiter"]);
    }
}
