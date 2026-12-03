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
#[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
use crate::arena::HandedTable;
#[cfg(feature = "runtime-plan")]
use crate::arena::OpenPlan;
// The place the arena lends the engine: none where the engine lies in an allocation of its own.
#[cfg(not(wz_on_use))]
use crate::arena::EnginePlace;
use crate::arena::{
    ArenaMemory, ArenaPlan, ArenaRefused, ArenaRegion, DroppedOn, EntityKind, EntityPlace,
    EntityPlaces, HandlePlace, HeldPlaces, LinkCells, OpenPlaces, OpenRegion, OpenRegions,
    OpenStorage, PlanFrom, PlanShape, RegionSet, ShapeRegion, TransportTables,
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
use crate::form::{
    LinkCount, LockForm, SessionLock, SharedCount, StateGuard, StateLock, UnderCoreLock,
};
#[cfg(wz_round)]
use crate::round::RoundGate;
#[cfg(all(wz_round, wz_lent))]
use crate::round::RoundRows;
#[cfg(wz_round)]
use crate::round::{Round, RoundCounts};
use crate::RowPolicy;
use wz_runtime_coop::kept::Shared;
use wz_runtime_coop::kept::SharedClaim;
#[cfg(any(
    wz_lent,
    all(
        not(wz_round),
        any(feature = "listen", feature = "group"),
        not(wz_on_use)
    )
))]
use wz_session_core::bounded::Arena;
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::KeyUnkept;
use wz_session_core::bounded::LendRefused;
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::TableLender;
use wz_session_core::caps;
use wz_session_core::face_table::FaceKind;
use wz_session_core::filter_verdicts::FilterVerdicts;
#[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
use wz_session_core::filter_verdicts::FilterWays;
#[cfg(all(feature = "liveliness", wz_round))]
use wz_session_core::key_arena::KeyRef;
#[cfg(not(wz_on_use))]
use wz_session_core::key_arena::{KeySpace, KeysLocked};
#[cfg(feature = "key-set-closed")]
use wz_session_core::key_catalogue::KeyCatalogue;
#[cfg(feature = "key-set-closed")]
use wz_session_core::key_gate::KeyGate;
use wz_session_core::placed::{Placed, PlacedRef};
#[cfg(not(wz_round))]
use wz_session_core::reassembly_dispatch::ChainPeers;
#[cfg(all(not(wz_round), feature = "group"))]
use wz_session_core::reassembly_dispatch::FacePeers;
#[cfg(all(wz_round, feature = "listen"))]
use wz_session_core::reassembly_dispatch::ManyPeers;
#[cfg(not(any(
    all(wz_round, feature = "listen"),
    all(not(wz_round), feature = "group")
)))]
use wz_session_core::reassembly_dispatch::OnePeer;
use wz_session_core::reply_acceptance::ReplyKeyDialect;
use wz_session_core::round::RowReleases;
use wz_session_core::row_callback::{RowCallback, ThreadForm};
#[cfg(feature = "local-queryable")]
use wz_session_core::session_state::LocalRequests;
use wz_session_core::session_state::{MatchingRead, SessionParts};
use wz_session_core::session_tables::{
    kind, DeclaredRow, DeclaredTable, EntityAsk, FilterInterest, InterestKind, InterestName,
    KeyexprHandle, KeyexprRef, MatchingListenerHandle, Plane, Refused, Retraction, RowCallbacks,
    RowKey, SessionTables, WatchedRow, Watching, WriteFilterHandle,
};
// A subscriber's handle is named here only by the round's delivery of a sample.
#[cfg(wz_round)]
use wz_session_core::session_tables::SubscriberHandle;
use wz_session_core::slot_map::Handle;

// The operating system the engine runs on: its mutex, its threads and its sleep are `std`'s on a
// host and the kernel's on an MCU (`docs/upstream-parity.md` section 5a, E1).
#[cfg(all(feature = "listen", wz_round))]
use crate::admission_gate::AdmissionGate;
use wz_capi_port::EntityRow;
use wz_capi_port::{
    BatchStep, CalledFromReadTask, Declared, EngineDeliveries, FanoutError, FilterId, FilterPlane,
    FilteredPut, FilteredWrite, HoldRefused, KeyAnchor, KeyHold, KeyView, MatchId, MatchingSink,
    PeerIdentity, PlaceLender, ReadTaskStartRefused, SessionClosed, SessionDrive, SessionEngine,
    StepRefused, SubscriberSink, TransmitHoldRefused, WireKey,
};
use wz_capi_port::{HeldKey, KeyAsk, KeyNotHeld, SessionKeys};
use wz_platform::os::{self, Mutex, MutexGuard};
#[cfg(feature = "threads")]
use wz_platform::os::{JoinHandle, ThreadId};
// The port's refusal of a declaration, named apart from this crate's refusal of an endpoint.
use wz_capi_port::Refusal as Declined;
#[cfg(feature = "ticker")]
use wz_capi_port::{Tick, TickerId};
use wz_runtime_coop::executor::SpawnRefusal;
#[cfg(wz_round)]
use wz_runtime_coop::faces::DialAnswer;
#[cfg(not(wz_round))]
use wz_runtime_coop::faces::DialNamed;
#[cfg(feature = "listen")]
use wz_runtime_coop::faces::OwingWaits;
// A face's link where the read steps the one link itself is a handle on the link's place, read
// through the trait alone; the session's own wire answers the same calls itself.
#[cfg(not(wz_round))]
use wz_runtime_coop::faces::FaceWire;
use wz_runtime_coop::faces::{
    DialEndpoint, EndpointTexts, FacePlaces, FaceRecord, FaceSession, IdleWait, LendsSession, Link,
    LinkSupervisor, WaitRoom, DIAL_LOOK_MS,
};
// A link's gates and its actions lie in cells of the session's tables where the round holds the
// links back; the direct read places neither.
use wz_runtime_coop::link_cells::CellRef;
#[cfg(wz_round)]
use wz_runtime_coop::link_cells::{CellOwner, CellRc};
use wz_runtime_coop::reassembly_rx::{session_reassembly, ChainStore};
#[cfg(wz_round)]
use wz_runtime_coop::session_drive::router_session_task_bytes;
#[cfg(feature = "group")]
use wz_runtime_coop::session_drive::HoldsLink;
#[cfg(any(feature = "time-base", all(feature = "threads", feature = "query")))]
use wz_runtime_coop::session_drive::LinkWait;
#[cfg(any(feature = "time-base", all(feature = "threads", feature = "query")))]
use wz_runtime_coop::session_drive::StackWake;
use wz_runtime_coop::session_drive::{
    DynLink, DynSink, OpenedLink, SessionDatagramLink, SessionLinks, SessionRole, SharedPump,
};
use wz_runtime_coop::session_drive::{LinkWaits, WaitOn};
use wz_runtime_coop::session_runtime::{SessionEntropy, SessionHandle};
use wz_runtime_coop::sync::Lend;
use wz_runtime_coop::sync::{HoldRank, RankHeld};
// The cell a link's actions are placed in with their two halves, laid out where the arena holds
// the links' cells and the links run as tasks.
#[cfg(all(wz_round, not(wz_on_use)))]
use wz_runtime_coop::transport::ActionsCell;
#[cfg(wz_round)]
use wz_runtime_coop::transport::OpenedAs;
pub use wz_runtime_coop::transport::{EndpointAt, EndpointRefusal, Refusal};
use wz_runtime_coop::transport::{
    LinkCalls, TransportFaces, TransportRefusal, TransportSession, WireMaking,
};
// The groups' rows are walked by their field where a lend of the face table stands beside them.
#[cfg(all(feature = "group", wz_round))]
use wz_runtime_coop::transport::GroupRows;
#[cfg(not(wz_on_use))]
use wz_runtime_coop::RuntimePlace;
use wz_runtime_coop::{ClockSource, CoopLocalSet, CoopRuntime, CoopTime, RuntimeForm, RuntimeRows};
#[cfg(any(
    all(test, feature = "std"),
    all(feature = "advanced-cache", not(wz_on_use))
))]
use wz_session_core::byte_cells::LentByteCells;
use wz_session_core::close_reason::CloseReason;
use wz_session_core::declare_form::{InterestAsk, InterestForm, RetractionKey};
use wz_session_core::driver_loop::{EventSink, IterationEvent};
use wz_session_core::entropy::EntropySource;
use wz_session_core::face_send::{
    self, mark_of_place, Behind, FaceSend, Holder, PublishRun, FIRST_FACE,
};
// A pass over the faces sends a put's fan-out under the session, which a build that sends each
// face's leg alone does not make (`CoopEngine::put_on_faces`).
#[cfg(not(wz_face_places))]
use wz_session_core::face_send::Pass;
// What follows a send: a build whose faces' legs are each sent alone reads it only where a send
// may stop for an outbound slot (`listen`).
#[cfg(any(feature = "listen", not(wz_face_places)))]
use wz_session_core::face_send::Then;
#[cfg(all(feature = "listen", feature = "tx-probe"))]
use wz_session_core::face_send::{after_probe, AfterProbe, ProbeAnswer};
#[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
use wz_session_core::face_send::{place_of_mark, DropSet};
#[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
use wz_session_core::handed::HandedLimits;
use wz_session_core::interest_build::InterestKinds;
use wz_session_core::lent_push;
use wz_session_core::limits::SessionLimits;
#[cfg(feature = "link-admission")]
use wz_session_core::link_admission::{LinkAdmission, LinkBook, LinkRegistry};
pub use wz_session_core::link_life::OpenRetry;
#[cfg(any(feature = "listen", feature = "group"))]
use wz_session_core::link_life::RetryPace;
#[cfg(wz_round)]
use wz_session_core::link_life::{
    carry, look, Effects, LinkPhase, Refused as HandshakeRefusal, SessionEnded,
};
use wz_session_core::link_life::{LinkInput, LinkIo, LinkRole, LinkTimes, UnicastLink};
use wz_session_core::locality::Locality;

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
#[cfg(all(feature = "listen", feature = "tx-probe"))]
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
#[cfg(any(wz_round, feature = "liveliness", feature = "queryable"))]
use wz_session_core::sink::RowAccess;
use wz_session_core::sink::SampleRef;
#[cfg(wz_round)]
use wz_session_core::sink::{FanOut, SampleDelivery, SampleView};
use wz_session_core::sn::sn_resolution_admitted;
use wz_session_core::step_lend::LendCell;
#[cfg(wz_round)]
use wz_session_core::step_lend::StepLend;
use wz_session_core::timestamp_visibility::exposed_by;
use wz_session_core::unicast_rx::RouterLend;
use wz_session_core::wire_id::{EntityId, ExprId};
use wz_session_core::WhatAmI;
#[cfg(feature = "queryable")]
use {
    query::{CoopHolder, Onward, QueryPlane, QueryableRow},
    wz_capi_port::QueryableSink,
    wz_session_core::query::QueryResponder,
    wz_session_core::query_sink::ReplyError,
    wz_session_core::query_sink::{ProvenQuery, QueryView},
    wz_session_core::reply_stage::ReplyParts,
    wz_session_core::session_tables::QueryableHandle,
};

#[cfg(feature = "local-queryable")]
use wz_session_core::reply_stage::ReplyStage;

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
use group::{GroupFace, GroupJoining, GroupPut};
// The task form hands an operation the group's send part by its type (`through_group`), whose
// answers are reached through the trait.
#[cfg(all(feature = "group", feature = "queryable", wz_round))]
use group::GroupPush;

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
#[cfg(not(wz_round))]
mod direct;
// The delivery of a lent Push such a read makes, one subscriber at a time (`pinned`).
#[cfg(not(wz_round))]
mod pinned;
#[cfg(all(feature = "query", not(wz_round)))]
mod replies;
// The delivery of a peer's query such a read makes, one queryable at a time (`queries`).
#[cfg(all(feature = "queryable", not(wz_round)))]
mod queries;

mod registry;
// Which faces an entity's set of links reaches, and the slot each face is numbered by.
mod link_sets;
// Which faces and groups a write or a get goes to, by its set of links and its write filter.
mod filter_scope;
#[cfg(not(any(wz_lent, wz_on_use)))]
use crate::region::RegionField;
#[cfg(not(any(wz_lent, wz_on_use)))]
use crate::region::{RegionBlock, StateRegion};
use filter_scope::{FilterMatch, Reach};
#[cfg(not(any(wz_lent, wz_on_use)))]
pub(crate) use registry::placed::{RegistryRegion, REGISTRY_REGION_LINES};
// The values the state owns and its tasks reach by handles, as fields of the region.
#[cfg(not(wz_lent))]
mod state_places;
#[cfg(all(feature = "query", wz_lent))]
pub(crate) use registry::leg_bytes;
#[cfg(all(feature = "group", wz_on_use))]
use registry::FacePeerRows;
#[cfg(wz_round)]
use registry::Registered;
#[cfg(wz_lent)]
use registry::RegistryRows;
#[cfg(all(feature = "group", wz_lent))]
pub(crate) use registry::FACE_PEER_ROW_BYTES;
#[cfg(feature = "local-queryable")]
use registry::LOCAL_FACE;
#[cfg(wz_lent)]
pub(crate) use registry::{registry_bytes, set_peer_bytes};
// The face table's trait: how a dispatch, a get's legs and a link's tables reach each face's row.
use registry::FaceSets;
use registry::{App, AppHold, Dispatch, FaceId, FaceTable, HeldFace, Peers, DIAL_FACE};
#[cfg(all(feature = "queryable", not(wz_lent)))]
use state_places::PlacedTables;
#[cfg(not(wz_lent))]
pub(crate) use state_places::StatePlaces;
#[cfg(wz_on_use)]
use state_places::{OwnBlock, OwnPlaced};
// The one block an on-use open asks its memory for, whose size a refused open names.
#[cfg(wz_on_use)]
pub(crate) use state_places::OwnState;

/// The state the places of the session's own values and the store of its keys lie in where the
/// open lends neither from its arena: the region at the head of the arena's block where the build
/// fixes the session's shape, which holds the registry too, or a state of the session's own the
/// allocator gives where its tables take their memory on use.
#[cfg(not(any(wz_lent, wz_on_use)))]
type StateLayout<Rec> = StateRegion<Rec>;
/// See the form of a build without `tables-on-use`.
#[cfg(wz_on_use)]
type StateLayout<Rec> = OwnState<Rec>;
/// What holds that state and drops it in place after every owner written in it: the region's
/// block, whose memory its arena gives back, or the state's own allocation, which it gives back.
#[cfg(not(any(wz_lent, wz_on_use)))]
type StateHold<Rec> = RegionBlock<StateRegion<Rec>>;
/// See the form of a build without `tables-on-use`.
#[cfg(wz_on_use)]
type StateHold<Rec> = OwnBlock<OwnState<Rec>>;

/// How the session's state holds its application's half: by value where the open lent its tables
/// from the arena or where they take their memory at their first row, or by the handle of the field
/// of the session's region the build laid it out in (`crate::region`), which drops it in place.
#[cfg(any(wz_lent, wz_on_use))]
type AppStore = AppHold;
#[cfg(not(any(wz_lent, wz_on_use)))]
type AppStore = RegionField<AppHold>;

/// How the session's state holds the program's watches of what the peers declare: their handle
/// where the build has them, nothing where it has not.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
type DeclWatchesOf = DeclWatches;
#[cfg(not(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
)))]
type DeclWatchesOf = NoDeclWatches;

/// The declaration watches of a build that has none: nothing is held, and a dispatch tells
/// nothing.
#[cfg(not(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
)))]
struct NoDeclWatches;

/// How the session's state holds the legs of its gets (`SessionParts::Gets`): by value where the
/// open lends or counts them, by the handle of its region's field where the build lays them out
/// there, nothing where the session asks no get.
#[cfg(all(feature = "query", any(wz_lent, wz_on_use)))]
type GetsStore = registry::Legs;
#[cfg(all(feature = "query", not(any(wz_lent, wz_on_use))))]
type GetsStore = RegionField<registry::Legs>;
#[cfg(not(feature = "query"))]
type GetsStore = NoGets;

/// The gets' part of a session that asks no get: no leg is held.
#[cfg(not(feature = "query"))]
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
use replay::{Replay, Retract, SendTo, TurnEnd};

#[cfg(feature = "listen")]
mod faces_added;

mod transport;
use transport::TransportState;

#[cfg(feature = "ticker")]
mod ticker;
#[cfg(feature = "ticker")]
use ticker::Tickers;
use wz_session_core::replay_pacing::ReplayPacing;

#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
mod decl_watch;
#[cfg(all(
    any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ),
    wz_round
))]
pub(crate) use decl_watch::WatchCall;
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use {
    decl_watch::DeclWatches,
    wz_capi_port::{DeclPlane, DeclWatchId, DeclWatchKey, DeclWatchSink},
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
use wz_session_core::query::QueryEnvelope;

#[cfg(feature = "liveliness-get")]
use wz_session_core::query_options::DEFAULT_QUERY_TIMEOUT_MS;

#[cfg(feature = "liveliness")]
mod liveliness;
#[cfg(feature = "liveliness")]
pub(crate) use liveliness::{LivelinessCall, LivelinessRow};
#[cfg(feature = "liveliness")]
use {
    registry::HistoryCursor,
    wz_capi_port::LivelinessSink,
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
    wz_capi_port::cancellation::{CancellableFan, FanCanceller, FanKey},
    wz_capi_port::ReplyCallback,
    wz_session_core::query_options::QueryOptionsOf,
    wz_session_core::registry_error::RegisterError,
    wz_session_core::reply_acceptance::ReplyAcceptance,
    wz_session_core::reply_sink::{DeadlineTold, ReplyView},
    wz_session_core::session_tables::{GetEnd, GetKind, PendingGetAsk, PendingGetHandle},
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
    /// dialled besides the dial role's ([`DialSet::Every`]) are not all reached (pico's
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
    /// How many inbound links may be in their handshake at once; one that arrives past it is
    /// closed unread. At most the session's `MAX_ACCEPT_PENDING` (zenoh's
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
    /// The multicast groups the session joins, each a face of its own beside its links, joined
    /// before anything is dialled: what each advertises and what the session tells it of its
    /// declarations is the ABI's (`wz_capi_port::group`). A session that dials nothing and joins
    /// a group is open once the group is joined (`group`; a build without it refuses a group
    /// with [`OpenError::Group`]).
    pub groups: Vec<wz_capi_port::group::GroupJoin>,
    /// What tells a read that the session's clock moved on, for a clock the program moves (a time
    /// base it supplies): the open has it wake a wake of the links' stack, which a read waits on
    /// beside its links and in place of a sleep to its next dial, so the program's word ends the
    /// wait. `None` for a clock that moves by itself, whose waits the wall bounds. Always `None`
    /// in a build without `time-base`, whose [`ClockMovesWord`] has no value.
    pub clock_moves: Option<ClockMovesWord>,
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
            limits,
            initial_interest,
            reply_keys,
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
            limits,
            initial_interest,
            reply_keys,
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
    /// How many of the session's links are up.
    pub faces_up: usize,
    /// How many writes were refused for want of a link since the last report
    /// ([`CoopEngine::write_unlinked`]).
    pub writes_not_sent: u32,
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

/// What a read of a session waits on beside its links, and the longest it then waits of `most`:
/// the session's wake (`wake`, `Core::wake`), which the program's word that the clock moved on
/// and a get that lowered the bookkeeping's due wake, for as long as the links' wait. Where the
/// clock is one the program moves (`moves`) and the stack could make no wake, a look, after
/// which the step reads the clock again; a clock that moves by itself and no wake leave the wait
/// as it was.
#[cfg(any(feature = "time-base", all(feature = "threads", feature = "query")))]
fn wake_beside(most: u32, moves: bool, wake: Option<&StackWake>) -> (u32, Option<LinkWait>) {
    match wake {
        Some(wake) => (most, Some(LinkWait::input(wake.on))),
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
    all(wz_round, any(feature = "listen", feature = "group"))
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
    /// What a link states apart from the session cannot open under the session's width: an
    /// origin that states no width of its own past the session's ring (`link-settings`). Nothing
    /// was reserved, bound, joined or dialled.
    #[cfg(feature = "link-settings")]
    LinkSettings(wz_session_core::link_settings::LinkSettingsRefused),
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

/// The ABI's one value the engine keeps for its life ([`SessionEngine::keep_abi_value`]): the place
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

/// What the open lent the engine apart from the session's state ([`CoopEngine::assemble`]): the
/// place of the ABI's handle, the places of the publishes kept for the session's other faces,
/// which a publish reaches with the session held by another, and the ring of the advanced
/// publishers' caches, which the engine locks apart from the state. The faces' read slots, where
/// their table is lent, are handed beside it ([`CoopEngine::engine_of`]): they are the only part
/// of the type of the links, and a build whose table is its one row inline names none.
struct LentApart {
    /// The Router of the dial role's link, which the read steps itself (`direct`), where its row
    /// lies inline in the engine's place; a table of the arena's rows makes each row's own.
    #[cfg(all(not(wz_round), not(any(feature = "listen", feature = "group"))))]
    router: SessionReassembly,
    handle_place: Option<HandlePlace>,
    abi_value: AbiValue,
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    handed: HandedTable,
    #[cfg(feature = "advanced-cache")]
    cache: CacheRing,
}

/// What the arena of a session lends it at its open ([`lend_session`]), or, where the tables take
/// their memory on use, what the open makes of the plan's counts with no arena. The arena is the
/// last field, so a value of this let go of whole lets every table lent from it go first. `Rec` is
/// the engine's record of each face, which the table of faces holds beside each face's row.
struct SessionLent<Rec: 'static> {
    /// The transport's tables, held as they were lent: taken apart here, they would be moved
    /// once into the open's frame and once more into this value.
    transport: TransportTables,
    /// The Router of the round's links, or of the dial role's where its row lies inline.
    #[cfg(any(wz_round, not(any(feature = "listen", feature = "group"))))]
    router: SessionReassembly,
    /// The rows of the faces' read slots and send places the plan laid out, the dial role's
    /// first (`ArenaPlan::lay_direct_faces`), which the open lends and makes.
    #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
    face_rows: usize,
    /// How many replies each group's session queues while another holder has its row's send
    /// place, and the bytes of each (`ArenaPlan::group_replies`), which the open's table of groups
    /// is made with.
    #[cfg(all(feature = "group", not(wz_round)))]
    group_replies: (usize, usize),
    keys: KeyStore,
    /// The session's table of its faces: before the other parts, as the session's state lets them
    /// go, as its rows read the keys the application's half holds.
    faces: FaceTable<Rec>,
    /// Before the other parts but the faces' table, as the session's state lets them go.
    app: AppStore,
    /// What the faces' departures count, which the session's state keeps beside the faces' records.
    departed: registry::Departed,
    /// The program's watches of what the peers declare, which the session's state keeps beside its
    /// watchers.
    decl_watches: DeclWatchesOf,
    /// Where each dispatch hands what the application's rows match: handles of the plane and the
    /// round, before both, so it goes before them.
    delivery: RoundDelivery,
    /// The legs of the session's gets, lent from the arena, counted, or the handle of the region's
    /// field, which the session's state holds as its gets' part.
    gets: GetsStore,
    /// Reached by each dispatch through the delivery's handle, which counts nothing.
    #[cfg(feature = "queryable")]
    plane: Placed<QueryPlane>,
    handle_place: Option<HandlePlace>,
    /// The allocation of the handle's place where the tables take their memory on use, which the
    /// session's state holds (`Core`).
    #[cfg(wz_on_use)]
    handle_block: Option<OwnHandle>,
    places: EntityPlaces,
    /// The place of the ABI's one value the engine keeps for its life, none until the ABI keeps
    /// one ([`SessionEngine::keep_abi_value`]).
    abi_value: AbiValue,
    /// The links the plan holds buffers for: the rows of the session's link admission, and the gates
    /// of its gate table where the tables take their memory on use.
    #[cfg(any(feature = "link-admission", all(wz_round, wz_on_use)))]
    links: usize,
    /// Whether the outbound slots the links share are fewer than the links.
    #[cfg(feature = "listen")]
    tx_pool_short: bool,
    /// The ring the advanced publishers' caches keep their samples in: a span of the arena, none
    /// for a plan of none, or the session's own where the tables take their memory on use.
    #[cfg(feature = "advanced-cache")]
    cache: CacheRing,
    /// The places of the faces' rooms, a row for each set of face tables (`LinkRooms::init_at`).
    room_places: RoomPlaces,
    /// The places the session lends its registry and its Router in for a step, in the arena.
    steps: StepPlaces<Rec>,
    /// The session's round of deliveries, which lies in the arena: after the delivery and the
    /// declaration watches, which hold handles of it, and before the arena. A build that puts
    /// nothing in the round (`wz_round`) places none.
    #[cfg(wz_round)]
    samples: Placed<Round>,
    /// The span the session's runtime is placed in, and the count of the arena it is kept by,
    /// where the arena holds it: a session whose tables take their memory on use makes its runtime
    /// of the allocator.
    #[cfg(not(wz_on_use))]
    runtime: RuntimePlace,
    /// The place the session's engine is written at, and the count of the arena it is kept by;
    /// none where the engine lies in an allocation of its own (`SharedClaim`).
    #[cfg(not(wz_on_use))]
    engine: EnginePlace,
    /// The state the places of the session's own values and its keys lie in (`StateHold`): the
    /// region, which holds the registry too, or the session's own state where the tables take
    /// their memory on use. After the registry, which its handle drops in place where it lies in the
    /// region, and every table that keeps a key there.
    #[cfg(not(wz_lent))]
    state: StateHold<Rec>,
    #[cfg(not(wz_on_use))]
    arena: SessionArena,
}

/// The rows and slots of the session's udp ports, which the lend hands back apart from the lend the
/// open holds where it lies ([`lend_session`]): the links take them before the open's last refusal,
/// the heap's book of them, so the lend a refusal lets go of holds none.
#[cfg(feature = "udp-listen")]
type PortsLent = <crate::LinkCount as wz_runtime_coop::link_cells::CountKind>::Ports;

/// The open's hold of its lend where [`lend_session`] wrote it, in the open's frame: the lend is
/// read there, and let go of there, whole, by any refusal of the open after the lend. No part of it
/// leaves it before the open's last refusal but the runtime's place, which has nothing to drop;
/// then the hold is given up ([`Self::let_go`]) and each part is read out of where it lies into the
/// part of the engine that keeps it, so the lend is never copied whole.
struct LentHold<'f, Rec: 'static> {
    at: NonNull<SessionLent<Rec>>,
    _lent: core::marker::PhantomData<&'f mut SessionLent<Rec>>,
}

impl<'f, Rec: 'static> LentHold<'f, Rec> {
    /// The hold of the lend in `lent`.
    ///
    /// # Safety
    /// `lent` holds a whole lend, which nothing else drops.
    unsafe fn written(lent: &'f mut core::mem::MaybeUninit<SessionLent<Rec>>) -> Self {
        Self {
            at: NonNull::from(lent).cast(),
            _lent: core::marker::PhantomData,
        }
    }

    /// The lend, where it lies.
    fn lend(&mut self) -> &mut SessionLent<Rec> {
        // SAFETY: the hold holds a whole lend (`Self::written`), reached through it alone.
        unsafe { self.at.as_mut() }
    }

    /// The lend, the hold given up: nothing drops it from here, and the caller reads each of its
    /// parts out of it once, or lets go of the part where it lies.
    fn let_go(self) -> &'f mut SessionLent<Rec> {
        let at = core::mem::ManuallyDrop::new(self).at;
        // SAFETY: as `Self::lend`; the hold is gone, so this is the one way to the lend.
        unsafe { &mut *at.as_ptr() }
    }
}

impl<Rec: 'static> Drop for LentHold<'_, Rec> {
    fn drop(&mut self) {
        // SAFETY: the hold holds a whole lend that nothing else drops, let go of here once, where
        // it lies: its fields in their order, the registry before the plane and the round, the
        // arena last.
        unsafe { core::ptr::drop_in_place(self.at.as_ptr()) };
    }
}

// The runtime's place is a span of the arena and the count the arena keeps for it, with nothing to
// drop: read out of the lend before the open's last refusal (`CoopEngine::assemble`), it leaves
// nothing a refusal's drop of the lend lets go of twice.
#[cfg(not(wz_on_use))]
const _: () = assert!(!core::mem::needs_drop::<RuntimePlace>());

/// The plain tables of a session's state, lent by an open's one lender
/// (`SessionRows::lent_from`): the ends of its legs and their callbacks, and the Finals its
/// queryables hold, where the arena lends them
/// (`wz_lent`; a region holds them otherwise, `StatePlaces::tables`), and the ring of the
/// advanced publishers' caches. None where the tables take their memory on use, whose open lends
/// nothing.
#[cfg(not(wz_on_use))]
struct StateTables {
    /// The rows of the queries the queryables' plane answers, one for each query held at once
    /// (`query::FinalHolds`).
    #[cfg(all(feature = "queryable", wz_lent))]
    held_finals: query::HeldFinals<wz_session_core::bounded::Lent>,
    /// What a reply to each query a program keeps is built from (`query::Kept`), a row for each
    /// query held at once.
    #[cfg(all(feature = "queryable", wz_lent))]
    kept_answers: query::KeptRows<wz_session_core::bounded::Lent>,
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
        #[cfg(not(any(
            all(feature = "queryable", wz_lent),
            all(feature = "advanced-cache", not(wz_on_use))
        )))]
        let _ = lend;
        StateTables {
            #[cfg(all(feature = "queryable", wz_lent))]
            held_finals: lend.table(self.held_queries()),
            #[cfg(all(feature = "queryable", wz_lent))]
            kept_answers: lend.table(self.held_queries()),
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
/// was lent before a refusal goes back with the arena. Out of line and generic over the engine's
/// record of a face `Rec` alone, which the table of faces and the region hold beside each face's
/// row: one body for every source the open is made over. The plan is made and read here, so the
/// open's frame never holds or moves it: what the state is sized by is handed back with the tables.
/// What was lent is written in `lent`, the place the open keeps it in, field by field from the
/// local each part was made in, and the parts the arena lends their rows by their maker where the
/// lend keeps them (`PartsAt::init`), the last of the lend's refusals: a refusal leaves nothing
/// written there.
#[inline(never)]
fn lend_session<Rec: 'static>(
    lent: &mut core::mem::MaybeUninit<SessionLent<Rec>>,
    #[cfg(feature = "udp-listen")] ports_at: &mut core::mem::MaybeUninit<PortsLent>,
    from: &OpenFrom<'_>,
    memory: &'static dyn ArenaMemory,
    config: &CoopConfig<Counted>,
    #[cfg(any(wz_round, not(any(feature = "listen", feature = "group"))))] policy: &SessionPolicy,
) -> Result<(), ArenaRefused> {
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
    let OpenPlaces {
        #[cfg(not(wz_on_use))]
            runtime: runtime_bytes,
        #[cfg(not(wz_on_use))]
            engine: engine_bytes,
        // The engine lies in an allocation of its own the open claimed (`SharedClaim`).
        #[cfg(wz_on_use)]
            engine: _,
    } = from.places();
    // Where the tables take their memory on use no arena is reserved: the plan's counts size each
    // table, which takes its memory at its first row, and the one block the open reserves of
    // `memory` is the session's state, below.
    #[cfg(wz_lent)]
    let mut arena = SessionArena::reserve(plan, memory)?;
    // The registry and the key arena lie in the region the build lays out, the head of the one
    // block the open reserves, zeroed, the arena of what it sizes at run time after it: the
    // session's tables are the region's fields, placed over their rows by one walk.
    #[cfg(not(any(wz_lent, wz_on_use)))]
    let (mut arena, state) = SessionArena::reserve_after::<StateRegion<Rec>>(plan, memory)?;
    // SAFETY: the head is a zeroed `StateRegion` this open alone reaches; the arena gives the
    // block back only after its last holder, and the region's block is dropped before the arena
    // wherever both are held (here, being made after it, then `SessionLent` and `Core`, whose
    // arena is their last field).
    #[cfg(not(any(wz_lent, wz_on_use)))]
    let state = unsafe { RegionBlock::<StateRegion<Rec>>::within(state) };
    // Where the tables take their memory on use, the places of the state's own values and the key
    // budget lie in a state of the session's own, a zeroed block of the open's memory, the one
    // block it reserves.
    #[cfg(wz_on_use)]
    let state = OwnBlock::<OwnState<Rec>>::take(memory)?;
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
    // The key arena is the arena's where the open lends the registry from it, and the region's
    // otherwise, beside the registry whose tables keep their keys there.
    #[cfg(wz_lent)]
    let keys = lend.keys(
        plan.session().key_bytes(),
        config.limits.max_keyexpr_bytes_held(),
    );
    #[cfg(not(wz_on_use))]
    let StateTables {
        #[cfg(all(feature = "queryable", wz_lent))]
        held_finals,
        #[cfg(all(feature = "queryable", wz_lent))]
        kept_answers,
        #[cfg(all(feature = "advanced-cache", not(wz_on_use)))]
        cache,
    } = plan.session().lent_from(&mut lend);
    #[cfg(not(wz_on_use))]
    let PlaceTables {
        handle,
        entities: places,
        abi_value,
    } = plan.places().lent_from(&mut lend, plan.entities());
    // Where the tables take their memory on use the ABI's places are laid out in no row: each is
    // an allocation of its own, taken as it is claimed or lent, the handle's at the open.
    #[cfg(wz_on_use)]
    let places = EntityPlaces::counted(plan.places(), plan.entities());
    #[cfg(wz_lent)]
    let room_places: RoomPlaces = lend.table(plan.peers().sets());
    #[cfg(wz_lent)]
    let keys = lend.finish_keys(keys).map_err(ArenaRefused::Lend)?;
    #[cfg(not(any(wz_lent, wz_on_use)))]
    lend.finish().map_err(ArenaRefused::Lend)?;
    // SAFETY: the block is a zeroed state (`StateLayout`) this open alone reaches; it neither moves
    // nor goes back before the registry and every key of it are let go of, being held after them
    // by what this hands back and then by the session's state.
    #[cfg(not(wz_lent))]
    let keys = unsafe { StateLayout::place(state.as_ptr(), resolve_limits(config)) };
    // The plane, the round, the step places, the queryables' plane and the plain tables' rows lie
    // in the region where the build fixes the session's shape, each in a field of it no other owner
    // reaches; where its tables take their memory on use, the same values lie in the session's own
    // state, and the plain tables and the round's take their rows at their first row instead.
    // SAFETY: the state was placed above, and nothing reaches its places' fields but this open,
    // which writes each once; the block is held after every owner written in it (`SessionLent`,
    // then `Core`), and neither moves nor goes back before them.
    #[cfg(not(wz_lent))]
    let region_places = unsafe { StateLayout::places_at(state.as_ptr()) };
    // SAFETY: as above, for the plain tables' fields: each table is held by the plane or the
    // state it is moved into, both dropped before the block.
    #[cfg(all(feature = "queryable", not(any(wz_lent, wz_on_use))))]
    let tables = unsafe { StatePlaces::tables(region_places, plan.session()) };
    // Where the tables take their memory on use, each plain table is counted as the plan counts
    // its rows and takes them at its first row, none of them in the state.
    #[cfg(all(feature = "queryable", wz_on_use))]
    let tables = PlacedTables::counted(plan.session());
    #[cfg(all(feature = "queryable", not(wz_lent)))]
    let PlacedTables {
        #[cfg(feature = "queryable")]
        held_finals,
        #[cfg(feature = "queryable")]
        kept_answers,
    } = tables;
    // SAFETY: as above, for the rooms' places: the table is held by the rooms, which the session's
    // state drops before the block.
    #[cfg(not(any(wz_lent, wz_on_use)))]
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
    #[cfg(any(wz_round, not(any(feature = "listen", feature = "group"))))]
    let router = chain_router(policy, &transport.reassembly);
    #[cfg(all(wz_round, wz_lent))]
    let round_rows =
        RoundRows::lent(arena.arena_mut(), plan.round()).map_err(ArenaRefused::Lend)?;
    // The round lies beside its tables, owned by the session's state and reached by handles that
    // count nothing.
    #[cfg(all(wz_round, wz_lent))]
    let mut samples =
        Round::placed_over(arena.arena_mut(), round_rows).map_err(ArenaRefused::Lend)?;
    // SAFETY: as above, for the round's field and the field of its tables' rows.
    #[cfg(all(wz_round, not(wz_lent)))]
    let mut samples = unsafe { StatePlaces::round(region_places, plan.round()) };
    // No handle of the round is taken yet: it reads the keys a peer's aliases keep in the
    // session's key arena where they lie.
    #[cfg(wz_round)]
    {
        let round = samples.get_mut();
        // A key a peer's alias keeps in the key arena is read where it lies; a key of the on-use
        // policy is its row's own allocation, which the round copies, as it copies every key it is
        // not told the place of.
        #[cfg(not(wz_on_use))]
        round.reads_keys_in(keys);
        #[cfg(wz_on_use)]
        let _ = round;
    }
    #[cfg(wz_lent)]
    let steps = StepPlaces::placed_in(arena.arena_mut()).map_err(ArenaRefused::Lend)?;
    // SAFETY: as above, for the step places' fields.
    #[cfg(not(wz_lent))]
    let steps = unsafe { StatePlaces::steps(region_places) };
    // The queries the session's queryables are asked wait for their callbacks here, and the
    // Finals of them are held here, in rows the plan counts.
    #[cfg(feature = "queryable")]
    let final_holds = query::FinalHolds::keeping(held_finals, query::Kept::over(kept_answers));
    // SAFETY: the arena hands a place aligned for the plane and valid for writes of one, where it
    // stays.
    #[cfg(all(feature = "queryable", wz_lent))]
    let plane = unsafe {
        arena
            .arena_mut()
            .place_with(|at| QueryPlane::init_at(NonNull::new_unchecked(at), final_holds))
    }
    .map_err(ArenaRefused::Lend)?;
    // SAFETY: as above, for the queryables' field.
    #[cfg(all(feature = "queryable", not(wz_lent)))]
    let plane = unsafe { StatePlaces::queries(region_places, final_holds) };
    let delivery = RoundDelivery {
        // SAFETY: the delivery and the watches hold the handle, each dropped before the round's
        // owner wherever both are held (`SessionLent`, and the session's state, whose round is its
        // last field); the owner changes the round no more.
        #[cfg(wz_round)]
        round: unsafe { samples.share() },
        // SAFETY: the delivery is dropped before the plane wherever both are held: in
        // `SessionLent` and in the session's state, which hold the plane in a field after it.
        #[cfg(feature = "queryable")]
        plane: unsafe { plane.share() },
        #[cfg(all(feature = "advanced", wz_round))]
        now_ms: 0,
        #[cfg(all(feature = "advanced", wz_round))]
        columns: 0,
        #[cfg(test)]
        counts: registry::DispatchCounts::default(),
    };
    // The program's watches of what the peers declare: their events wait in the session's round
    // where the build keeps one; a read that hands each record out as it reads it hands them out
    // itself. Refused when the limits admit more watches than the build.
    #[cfg(all(
        any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ),
        wz_round
    ))]
    let decl_watches =
        DeclWatches::under(resolve_limits(config), &delivery.round).map_err(ArenaRefused::Lend)?;
    #[cfg(all(
        any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ),
        not(wz_round)
    ))]
    let decl_watches = DeclWatches::under(resolve_limits(config)).map_err(ArenaRefused::Lend)?;
    #[cfg(not(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )))]
    let decl_watches = NoDeclWatches;
    // The runtime's place and the engine's, lent before the state's parts: from them on nothing of
    // the lend refuses, so the parts, written where the lend keeps them, are let go of there by
    // their maker alone (`PartsAt::init`). Every span an arena lends starts on one alignment, so
    // the order they are lent in moves none of the bytes the plan counts.
    #[cfg(not(wz_on_use))]
    let runtime = arena
        .runtime_place(runtime_bytes)
        .map_err(ArenaRefused::Lend)?;
    #[cfg(not(wz_on_use))]
    let engine = arena
        .engine_place(engine_bytes)
        .map_err(ArenaRefused::Lend)?;
    // The session's table of its faces, with what makes each face's row: where the open lends the
    // tables, the parts' maker lends it below; an allocation of each place's own made at its first
    // face where the tables take their memory on use; or the region's places.
    #[cfg(wz_on_use)]
    let face_places = wz_session_core::face_table::Allocated::counted(plan.peers().sets())
        .ok_or_else(|| {
            heap_refused(plan.peers().sets().saturating_mul(core::mem::size_of::<
                Option<NonNull<registry::FacePlace<Rec>>>,
            >()))
        })?;
    // The groups' members take their rows at the first member, as many as the plan counts.
    #[cfg(all(wz_on_use, feature = "group"))]
    let faces = FaceTable::made_with(
        face_places,
        registry::Sets::counted(keys, &plan.peers(), resolve_limits(config)),
        FacePeerRows::counted(plan.face_peer_rows()),
    );
    #[cfg(all(wz_on_use, not(feature = "group")))]
    let faces = FaceTable::made_by(
        face_places,
        registry::Sets::counted(keys, &plan.peers(), resolve_limits(config)),
    );
    // SAFETY: the region was written and placed by `StateRegion::place` above, its places are
    // reached by the table alone, and the block is held after the table (`SessionLent`, then
    // `Core`).
    #[cfg(not(any(wz_lent, wz_on_use)))]
    let faces = unsafe { RegistryRegion::faces(StateRegion::registry_at(state.as_ptr())) };
    let at = lent.as_mut_ptr();
    // The application's tables, lent from the rows the plan counts for them: the session's
    // one table set among them, which holds its subscribers and its queryables. The application's
    // half and the state's other parts are written where the lend keeps them, never in this frame.
    // SAFETY: `at` is the place the open keeps the lend in, aligned and valid for writes of one and
    // reached by nothing but this body, so the fields of the two are too; the arena and the key
    // arena their tables are lent from stand until after they are let go of (the lend holds the
    // arena in a field after theirs, and the open's state after the lend).
    #[cfg(wz_lent)]
    let registered = unsafe {
        registry::PartsAt {
            app: NonNull::new_unchecked(addr_of_mut!((*at).app)),
            #[cfg(feature = "query")]
            gets: NonNull::new_unchecked(addr_of_mut!((*at).gets)),
            departed: NonNull::new_unchecked(addr_of_mut!((*at).departed)),
            faces: NonNull::new_unchecked(addr_of_mut!((*at).faces)),
        }
        .init(
            resolve_limits(config),
            arena.arena_mut(),
            keys,
            RegistryRows {
                app: plan.tables(),
                gets: plan.gets(),
                peers: plan.peers(),
                #[cfg(feature = "group")]
                members: plan.face_peer_rows(),
            },
        )
    };
    #[cfg(wz_lent)]
    registered.map_err(ArenaRefused::Lend)?;
    // The application's tables are the region's, placed above (`RegistryRegion`).
    // SAFETY: the region was written and placed by `StateRegion::place` above and nothing reaches
    // its application's half yet; the block is held after the handle (`SessionLent`, then `Core`).
    #[cfg(not(any(wz_lent, wz_on_use)))]
    let app = unsafe {
        RegistryRegion::bind(
            StateRegion::registry_at(state.as_ptr()),
            resolve_limits(config),
            &plan.tables(),
        )
    };
    // SAFETY: as the half's; the region's legs are the state's gets' part, handed once.
    #[cfg(all(feature = "query", not(any(wz_lent, wz_on_use))))]
    let gets = unsafe { RegistryRegion::gets(StateRegion::registry_at(state.as_ptr())) };
    // The application's tables and the faces', made by value and counted from the rows the plan
    // counts for them, none taking a row before its first, their keys counted against the state's
    // budget; the session's one table set holds its tokens as rows, as above.
    #[cfg(wz_on_use)]
    let app = AppHold::counted(keys, plan.tables(), resolve_limits(config))?;
    #[cfg(not(wz_lent))]
    let departed = registry::Departed::new();
    // The legs of the session's gets, each relation taking its memory at its first leg.
    #[cfg(all(feature = "query", wz_on_use))]
    let gets = registry::counted_legs(plan.gets().legs());
    #[cfg(not(feature = "query"))]
    let gets = NoGets;
    // SAFETY: as above, `at` is the lend's place, valid for writes of each of its fields: nothing
    // refuses from here, and each field but those the parts' maker wrote above where the lend
    // lends them is written once, below, from the local it was made in.
    unsafe {
        addr_of_mut!((*at).transport).write(transport);
        #[cfg(any(wz_round, not(any(feature = "listen", feature = "group"))))]
        addr_of_mut!((*at).router).write(router);
        #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
        addr_of_mut!((*at).face_rows).write(plan.peers().sets());
        #[cfg(all(feature = "group", not(wz_round)))]
        addr_of_mut!((*at).group_replies).write(plan.group_replies());
        addr_of_mut!((*at).keys).write(keys);
        #[cfg(not(wz_lent))]
        addr_of_mut!((*at).faces).write(faces);
        #[cfg(not(wz_lent))]
        addr_of_mut!((*at).app).write(app);
        #[cfg(not(wz_lent))]
        addr_of_mut!((*at).departed).write(departed);
        addr_of_mut!((*at).decl_watches).write(decl_watches);
        addr_of_mut!((*at).delivery).write(delivery);
        // Where the open lends the legs of the gets, the parts' maker wrote them where the lend
        // keeps them, above.
        #[cfg(not(all(feature = "query", wz_lent)))]
        addr_of_mut!((*at).gets).write(gets);
        #[cfg(feature = "queryable")]
        addr_of_mut!((*at).plane).write(plane);
        addr_of_mut!((*at).handle_place).write(handle_place);
        #[cfg(wz_on_use)]
        addr_of_mut!((*at).handle_block).write(handle_block);
        addr_of_mut!((*at).places).write(places);
        addr_of_mut!((*at).abi_value).write(abi_value);
        #[cfg(any(feature = "link-admission", all(wz_round, wz_on_use)))]
        addr_of_mut!((*at).links).write(plan.links());
        #[cfg(feature = "listen")]
        addr_of_mut!((*at).tx_pool_short).write(plan.tx_pool_short());
        #[cfg(feature = "advanced-cache")]
        addr_of_mut!((*at).cache).write(cache);
        addr_of_mut!((*at).room_places).write(room_places);
        addr_of_mut!((*at).steps).write(steps);
        #[cfg(wz_round)]
        addr_of_mut!((*at).samples).write(samples);
        #[cfg(not(wz_on_use))]
        addr_of_mut!((*at).runtime).write(runtime);
        #[cfg(not(wz_on_use))]
        addr_of_mut!((*at).engine).write(engine);
        #[cfg(not(wz_lent))]
        addr_of_mut!((*at).state).write(state);
        #[cfg(not(wz_on_use))]
        addr_of_mut!((*at).arena).write(arena);
    }
    #[cfg(feature = "udp-listen")]
    ports_at.write(ports);
    // Each field of the lend is written above, one statement each, or by the parts' maker: a
    // field added and not there fails this pattern.
    let _every_field_is_written = |lent: &SessionLent<Rec>| {
        let SessionLent {
            transport: _,
            #[cfg(any(wz_round, not(any(feature = "listen", feature = "group"))))]
                router: _,
            #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
                face_rows: _,
            #[cfg(all(feature = "group", not(wz_round)))]
                group_replies: _,
            keys: _,
            faces: _,
            app: _,
            departed: _,
            decl_watches: _,
            delivery: _,
            gets: _,
            #[cfg(feature = "queryable")]
                plane: _,
            handle_place: _,
            #[cfg(wz_on_use)]
                handle_block: _,
            places: _,
            abi_value: _,
            #[cfg(any(feature = "link-admission", all(wz_round, wz_on_use)))]
                links: _,
            #[cfg(feature = "listen")]
                tx_pool_short: _,
            #[cfg(feature = "advanced-cache")]
                cache: _,
            room_places: _,
            steps: _,
            #[cfg(wz_round)]
                samples: _,
            #[cfg(not(wz_on_use))]
                runtime: _,
            #[cfg(not(wz_on_use))]
                engine: _,
            #[cfg(not(wz_lent))]
                state: _,
            #[cfg(not(wz_on_use))]
                arena: _,
        } = lent;
    };
    Ok(())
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
pub struct CoopEngine<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> {
    /// The session's faces as the read steps them, apart from the session's state, so that a
    /// callback a link's records reach takes the state while the link lends them
    /// (`direct`). Before `core`: dropped first, as a link's session holds handles of the
    /// state's cells.
    #[cfg(not(wz_round))]
    direct: direct::DirectRows<L, C>,
    /// The reading of the session's clock, in microseconds, its millisecond clock counts from: what
    /// a row's due word, in the links' milliseconds, is read on (`direct`'s
    /// `DirectFace::wait_due_us`).
    #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
    epoch_us: u64,
    /// The last mark an operation's hold of the faces was given (`direct`'s `next_mark`).
    #[cfg(wz_face_places)]
    hold_marks: core::sync::atomic::AtomicUsize,
    /// How many times a face's link came up, counted under the session's lock as the life brings
    /// it up (`direct`'s `bring_up`): an operation's hold reads it before it walks the faces and
    /// again under the session's lock, and walks them again when a face came up between
    /// (`direct`'s `hold_faces`).
    #[cfg(wz_face_places)]
    faces_brought_up: AtomicU64,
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
        not(wz_round),
        test,
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    groups_told: core::sync::atomic::AtomicUsize,
    /// Whether the session's config names a group, each joined at the open or the open refused
    /// (`Core::join_groups`): a session that joined none writes a put on no group's row and
    /// steps no group at a read, so in a build with groups it costs what it costs in one without.
    #[cfg(all(not(wz_round), feature = "group"))]
    joins_groups: bool,
    /// Whether a group of the session is joined (`GroupRecord::joined`), as the last turn of a
    /// group's row that changed what the row reaches left it (`CoopEngine::group_turn`): what
    /// the session's transport is read by with no take of its lock (`Self::has_transport`).
    /// False until the open's first turn of the groups.
    #[cfg(all(not(wz_round), feature = "group"))]
    groups_joined: AtomicBool,
    /// Whether a read waited in a group's receive since the groups' inputs were last named to a
    /// wait over the session's links again (`CoopEngine::rest_groups_on_their_input`): what a
    /// read that waits over those links owes first.
    #[cfg(all(not(wz_round), feature = "group"))]
    groups_rest_owed: AtomicBool,
    /// Whether the program's batch window is open (`zp_batch_start` until `zp_batch_stop`): a
    /// link the read brings up while it is opens its own window first, as zenoh-pico's window is
    /// its transport's, through which every peer the transport takes later sends
    /// (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @ `uint8_t _batch_state;`).
    /// Apart from the session's lock, so that a step on a session no link of which is up takes
    /// it not once; written before the step reads which faces are up, under that lock, so a link
    /// either is among them or is brought up after the write and reads it.
    #[cfg(not(wz_round))]
    batching: AtomicBool,
    core: CoreLock<L, C>,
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
    #[cfg(all(feature = "interest-answer", not(wz_round)))]
    answers_link_interests: bool,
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
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    handed: Mutex<HandedTable>,
    /// Whether `handed` holds a leg, written under its lock: a publish that reads it clear takes
    /// no lock for the queue, which is otherwise two lock round trips on every put of a stream for
    /// what is almost always nothing. A publish that reads it stale leaves the leg to the next
    /// holder, as one that took the queue a moment before the leg was handed does; a read step
    /// always looks under the lock ([`Self::send_handed_now`]).
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    owed: AtomicBool,
    /// Whether the last read's step left a link holding input it had already taken from its stack
    /// (a batch behind the one it read, the rest of a datagram the lane had no room for), or a
    /// group with a datagram its next step reads: the next read steps at once, with no wait to
    /// work out under the session's lock, since that wait would be none. Written by the step, under
    /// the lock; a stale `true` costs one step that finds nothing, after which the read waits.
    #[cfg(wz_round)]
    input_held: AtomicBool,
    /// Whether a write is refused while no link is up, and how many were since the last take: the
    /// state of a session opened with [`OpenUntil::DialBegun`] ([`CoopEngine::write_unlinked`]).
    unlinked_writes: UnlinkedWrites,
    /// Where a read waits behind the read that holds the session's buffer of waits. Only a build
    /// with a read task beside the program's calls has two reads at once.
    #[cfg(feature = "threads")]
    hand_back: HandBack,
    /// How many handed legs of each priority are held at most: as many as the session's queue
    /// holds batches of that priority (`TxQueueConf::sizes`), which is as many as a face whose
    /// queue were its own would take before a droppable message found no room on it.
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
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
    /// What the session delivered under the lock, handed out after it: the records for its
    /// callbacks, in the order they arrived, in the session's round of deliveries
    /// (`crate::round`). A change of a matching status takes no record's room: it is owed in the
    /// listener's row (`SessionTables::take_owed_matching`). A handle of the round the session's
    /// state owns, used last in the engine's drop, before `core` is dropped. None in a build that
    /// puts nothing in the round (`wz_round`).
    #[cfg(wz_round)]
    samples: PlacedRef<Round>,
    /// What a walk's end of a call leaves the session to let go of, where nothing is put in the
    /// round: each walk ends its own calls (`pinned`, `queries`) and lets their rows go itself, so
    /// no row is marked and only the drops under way are counted.
    #[cfg(not(wz_round))]
    releases: RowReleases,
    /// Whether a read of the matching listeners found a change since a walk of their rows last
    /// found none owed, written under the session's lock: a delivery that reads it clear takes no
    /// lock to look for one.
    matching_owed: AtomicBool,
    /// The queries waiting for their callbacks and the Finals held for them (`query`).
    #[cfg(feature = "queryable")]
    plane: PlacedRef<QueryPlane>,
    /// Whether a get its answer or its deadline ended may be still to hand out, written under the
    /// session's lock where the tables said so (`SessionTables::owes_ended_get`): a delivery that
    /// reads it clear takes no lock to look for one.
    #[cfg(feature = "query")]
    gets_ended: AtomicBool,
    /// How often the application changed what the faces' kept Interests reconcile with (a
    /// subscriber declared or undeclared), moved under the session's lock and read without it: a
    /// read settles a face after a run of Pushes only where it moved since the face last settled
    /// (`direct::FaceRecords::settled`), so a run whose callbacks changed nothing of the kind takes
    /// no lock after it.
    #[cfg(all(wz_interest_future, not(wz_round)))]
    settle_owed: core::sync::atomic::AtomicU32,
    /// What the session's watchers of its faces are owed, and who they are (`connectivity`).
    #[cfg(feature = "connectivity")]
    faces: PlacedRef<FacePlane>,
    /// The program's watches of what the peers declare and what is owed to them, shared with the
    /// registry whose observers stage it (`decl_watch`).
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    decl_watches: DeclWatches,
    zid: SessionZid,
    /// The longest key a row of the session holds, its `MAX_KEYEXPR_BYTES` as the open resolved
    /// it, kept apart from the state so a declaration refuses a longer key without the lock.
    longest_key: wz_session_core::limit_binding::Quota,
    closed: AtomicBool,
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
    /// The ABI's one value the engine keeps for its life ([`SessionEngine::keep_abi_value`]),
    /// after `core`, so its drop runs after the session's state, the watchers of its faces among
    /// it, has gone.
    abi_value: AbiValue,
    /// The ring the session's advanced publishers' caches keep their samples in, under a lock of
    /// its own, which nothing that holds the session's lock takes ([`wz_capi_port::CacheBytes`]).
    #[cfg(feature = "advanced-cache")]
    cache: Mutex<CacheRing>,
    /// The listener rows the session holds for the advanced subscribers' sample-miss listeners
    /// (`SessionEngine::ext_listeners`): the rows of the engine's place alone, as many as the
    /// subscribers hold listeners, so a declaration past them is refused and none allocates.
    #[cfg(feature = "advanced")]
    ext_listeners: wz_capi_port::ext_listeners::ExtListenerRows,
    /// The takes of the session's locks on a message's paths, which the tests count.
    #[cfg(test)]
    pub(crate) takes: Takes,
    /// The row of the process's table the engine is reached through without being held
    /// ([`EngineHandle`]), taken out at the session's close.
    #[cfg(any(feature = "engine-rows", test))]
    reach: ReachEngine<Self>,
}

/// The bound of a read's wait for input that leaves the config's (`CoopConfig::idle_wait_ms`) the
/// only one: the read task's and `zp_read`'s, which the program bounds by no step of its own.
const NO_STEP_BOUND_MS: u32 = u32::MAX;

/// What a step of the session came to ([`CoopEngine::step`]).
#[cfg(wz_round)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stepped {
    /// The session ended.
    Closed,
    /// The step read records of what a link took from its stack, which holds more of it, and
    /// left the links, the clock and the gets as they stood: the step that reads the last of it
    /// moves them.
    Read,
    /// The step ran to its end at this reading of the session's clock, in microseconds, and moved
    /// the links on by it when they owed a move.
    Moved(u64),
}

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
    #[cfg(all(feature = "app-transport", feature = "listen", not(wz_round)))]
    pub(crate) fn on_group_join_answered(hook: impl FnMut(usize) + 'static) -> Unhook {
        GROUP_JOIN_ANSWERED.with(|held| *held.borrow_mut() = Some(Box::new(hook)));
        Unhook
    }

    /// The session read the stack's answer that it joined the group in config row `row`, and
    /// has built nothing on the join yet (`Core::group_joining`).
    pub(crate) fn group_join_answered(row: usize) {
        GROUP_JOIN_ANSWERED.with(|held| {
            if let Some(hook) = held.borrow_mut().as_mut() {
                hook(row);
            }
        });
    }

    /// Takes the hook of `on_group_join_answered` off this thread as it drops, the test's end by
    /// a panic included.
    #[cfg(all(feature = "app-transport", feature = "listen", not(wz_round)))]
    pub(crate) struct Unhook;

    #[cfg(all(feature = "app-transport", feature = "listen", not(wz_round)))]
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
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    pub(crate) handed: core::sync::atomic::AtomicUsize,
    /// The turns a droppable publish spun on a held session before it tried the session again.
    pub(crate) spins: core::sync::atomic::AtomicUsize,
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
    #[cfg(all(not(wz_round), feature = "group"))]
    pub(crate) group_places_held: core::sync::atomic::AtomicUsize,
    /// The steps of a group's session that owe its beacon, each of which waited for the group's
    /// row's send place for its own sends before it took the session (`direct`).
    #[cfg(all(not(wz_round), feature = "group"))]
    pub(crate) group_step_waits: core::sync::atomic::AtomicUsize,
    /// The leaves of a group's session, each of which waited for the group's row's send place for
    /// its stop's own sends before it took the session (`direct`).
    #[cfg(all(not(wz_round), feature = "group"))]
    pub(crate) group_leave_waits: core::sync::atomic::AtomicUsize,
    /// The ends of a group's session a read took the group's row's send place for, before the
    /// session, to let the session's link go and read the end (`direct`).
    #[cfg(all(not(wz_round), feature = "group"))]
    pub(crate) group_end_waits: core::sync::atomic::AtomicUsize,
    /// The sends on a face of a plain put written from the head its publisher's plain way made.
    pub(crate) planned: core::sync::atomic::AtomicUsize,
    /// The plain puts of a write filter's own way written from its plan, with nothing asked again.
    pub(crate) plans: core::sync::atomic::AtomicUsize,
    /// The keys the session's tables named for a plain put through a write filter.
    pub(crate) namings: core::sync::atomic::AtomicUsize,
    /// The walks of the tables for rows whose last call ended, made only when a call the round
    /// ended said one may wait.
    #[cfg(wz_round)]
    pub(crate) walks: core::sync::atomic::AtomicUsize,
    /// The takes of input by the pump of the one link the read steps itself that read a unit
    /// (`direct`).
    #[cfg(not(wz_round))]
    pub(crate) pump_reads: core::sync::atomic::AtomicUsize,
    /// The received samples a walk handed to its subscribers one row at a time (`pinned`), each
    /// counted once however many rows it reached.
    #[cfg(not(wz_round))]
    pub(crate) pinned_samples: core::sync::atomic::AtomicUsize,
    /// Of the samples handed one row at a time, those read where their frame lies.
    #[cfg(not(wz_round))]
    pub(crate) pinned_lent: core::sync::atomic::AtomicUsize,
    /// The reads that found the one link holding input it had already taken from its stack, and
    /// so worked out no wait (`direct`).
    #[cfg(not(wz_round))]
    pub(crate) held_input_reads: core::sync::atomic::AtomicUsize,
    /// The turns of a face a read or the open made, each a look at the face's life where it is due
    /// and a step of its pump (`direct`).
    #[cfg(not(wz_round))]
    pub(crate) face_turns: core::sync::atomic::AtomicUsize,
    /// The looks at a face's life a turn made after its step, each where the step moved the link
    /// (its session established, its pump ended) or the life's time came (`direct`).
    #[cfg(not(wz_round))]
    pub(crate) walk_looks: core::sync::atomic::AtomicUsize,
    /// The steps of a group's session made at a reading of the clock of their own, no read's
    /// reading handed to them (`direct`).
    #[cfg(all(not(wz_round), feature = "group"))]
    pub(crate) group_steps_own_clock: core::sync::atomic::AtomicUsize,
    /// The groups' rows whose input a read named to its wait over the session's links again after
    /// a read waited in a group's receive (`direct`).
    #[cfg(all(not(wz_round), feature = "group"))]
    pub(crate) group_inputs_rested: core::sync::atomic::AtomicUsize,
    /// The events of a group's step handed with the lock the step is made under let go of: those
    /// a plane reads (`direct`). A step holds that lock only where other threads reach the session.
    #[cfg(all(not(wz_round), feature = "group", feature = "threads"))]
    pub(crate) group_events_let_go: core::sync::atomic::AtomicUsize,
    /// The records of a group's step handed with the lock the step is made under let go of and
    /// taken again for the record's own hand: every kind but a Push (`direct`).
    #[cfg(all(not(wz_round), feature = "group", feature = "threads"))]
    pub(crate) group_records_let_go: core::sync::atomic::AtomicUsize,
    /// The ends of a group's frames made with the lock the step is made under let go of: those
    /// that owe a drain (`direct`).
    #[cfg(all(not(wz_round), feature = "group", feature = "threads"))]
    pub(crate) group_frame_ends_let_go: core::sync::atomic::AtomicUsize,
    /// The tries of a face's read slot a read made (`direct`): before its wait, and to turn the
    /// face, or once for both where the read holds the slot across its wait.
    #[cfg(not(wz_round))]
    pub(crate) read_slot_takes: core::sync::atomic::AtomicUsize,
    /// The turns of a face whose look held every face's send place for a turn of its replay
    /// (`direct`).
    #[cfg(not(wz_round))]
    pub(crate) replay_holds: core::sync::atomic::AtomicUsize,
    /// The deliveries entered (`CoopEngine::deliver`): a read enters one, after every face and
    /// group it stepped (`direct`).
    #[cfg(not(wz_round))]
    pub(crate) delivers: core::sync::atomic::AtomicUsize,
    /// Of those, the deliveries that found something owed and entered (`CoopEngine::deliver`).
    #[cfg(not(wz_round))]
    pub(crate) deliveries_entered: core::sync::atomic::AtomicUsize,
    /// The records the read handed, by kind (`RecordKind`, at its place among the kinds), each
    /// through its kind's one entry (`direct`).
    #[cfg(not(wz_round))]
    pub(crate) record_hands: [core::sync::atomic::AtomicUsize; direct::RECORD_KINDS],
    /// The most takes of the session's lock one record's hand made, by kind as
    /// [`Self::record_hands`] counts them, what the read hands out after the record apart
    /// (`direct`).
    #[cfg(not(wz_round))]
    pub(crate) record_holds: [core::sync::atomic::AtomicUsize; direct::RECORD_KINDS],
    /// Set by a test so that every read finds the one link holding input, whatever the link holds
    /// (`direct`): a stream that never lets the read wait, made without a peer that sends one.
    #[cfg(not(wz_round))]
    pub(crate) input_held: core::sync::atomic::AtomicBool,
    /// The peers' replies the read handed to the get each answers itself (`replies`).
    #[cfg(all(feature = "query", not(wz_round)))]
    pub(crate) pinned_replies: core::sync::atomic::AtomicUsize,
    /// The peers' queries the read handed to a queryable itself (`queries`), one for each
    /// queryable a query reached.
    #[cfg(all(feature = "queryable", not(wz_round)))]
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
    /// The publishes that began to wait for an outbound slot (`CoopEngine::wait_for_slots` and
    /// its form for a leg sent alone): what waits now is these less [`Self::slot_waits_ended`].
    #[cfg(feature = "listen")]
    pub(crate) slot_waits_begun: core::sync::atomic::AtomicUsize,
    /// The publishes that stopped waiting for an outbound slot, counted once each has sent or
    /// given up.
    #[cfg(feature = "listen")]
    pub(crate) slot_waits_ended: core::sync::atomic::AtomicUsize,
    /// The waits such a publish came back from: each ended by a link's room or input, or by its
    /// bound.
    #[cfg(feature = "listen")]
    pub(crate) slot_wakes: core::sync::atomic::AtomicUsize,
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
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(crate) quiet_waits_begun: core::sync::atomic::AtomicUsize,
    /// The waits of a quiet pass that came back, whatever ended them.
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(crate) quiet_waits_ended: core::sync::atomic::AtomicUsize,
    /// The bound, in milliseconds, of the last wait a quiet pass began.
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(crate) quiet_wait_bound_ms: core::sync::atomic::AtomicUsize,
    /// The waits a quiet pass began bounded at nothing: a look the whole read makes again, which
    /// a read task between two batches makes only where it spins (`direct`'s `kept_wait_ms`).
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(crate) quiet_zero_waits: core::sync::atomic::AtomicUsize,
    /// The reads made behind the read that led the session's reads, served by its passes
    /// (`direct`'s `turn_rows`, `HandBack`): a form that keeps the round has no such read.
    #[cfg(all(feature = "threads", not(wz_round)))]
    pub(crate) behind_reads: core::sync::atomic::AtomicUsize,
    /// Of the waits behind another read, those a hand-back or a pass's end ended, not their
    /// bound.
    #[cfg(all(feature = "threads", not(wz_round)))]
    pub(crate) behind_woken: core::sync::atomic::AtomicUsize,
    /// The waits of a quiet pass that found an entry ready.
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(crate) quiet_ends_ready: core::sync::atomic::AtomicUsize,
    /// The waits of a quiet pass that ended at their bound, finding nothing ready.
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(crate) quiet_ends_at_deadline: core::sync::atomic::AtomicUsize,
    /// The faces a read stepped with no look (`direct`, `CoopEngine::row_turn`).
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(crate) quiet_steps: core::sync::atomic::AtomicUsize,
    /// The waits the read task made on its kept set, with nothing gathered under the session's
    /// lock (`direct`, `CoopEngine::pass_on_kept`).
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(crate) kept_waits: core::sync::atomic::AtomicUsize,
    /// The faces' send places an operation's hold tried (`direct`, `CoopEngine::hold_faces`).
    #[cfg(wz_face_places)]
    pub(crate) place_keeps: core::sync::atomic::AtomicUsize,
    /// The walks of the faces an operation's hold made again, a face having come up between its
    /// walk and its take of the session's lock (`direct`, `CoopEngine::hold_faces`).
    #[cfg(wz_face_places)]
    pub(crate) faces_walked_again: core::sync::atomic::AtomicUsize,
    /// What a test runs once, on the operation's thread, after an operation's hold walked the
    /// faces and before it takes the session's lock: where a face that comes up falls between the
    /// two (`direct`, `CoopEngine::hold_faces`).
    #[cfg(all(feature = "std", wz_face_places))]
    pub(crate) after_faces_walked: AfterBringUp,
    /// The waits a pass of the pump gathered under the session's lock (`direct`,
    /// `CoopEngine::pump_wait`).
    #[cfg(not(wz_round))]
    pub(crate) pass_gathers: core::sync::atomic::AtomicUsize,
    /// The readings of the faces' dues a pass of the pump made for its wait (`direct`,
    /// `CoopEngine::pass_wait_due`).
    #[cfg(not(wz_round))]
    pub(crate) pass_wait_dues: core::sync::atomic::AtomicUsize,
    /// The looks that found a face not quiet, by the first term of the judgment it failed
    /// (`direct::NotQuiet`, its place in `NotQuiet::ALL`).
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(crate) not_quiet: [core::sync::atomic::AtomicUsize; direct::NotQuiet::ALL.len()],
    /// The KeepAlives the faces' links sent, each when its timer found a tick the line was silent
    /// in (`direct`).
    #[cfg(not(wz_round))]
    pub(crate) keep_alives: core::sync::atomic::AtomicUsize,
    /// What a test runs once, on the read's thread, after a look that brought the one link up and
    /// before the replay's first lap: where an operation of another thread falls once the look
    /// lets go of the session's lock (`direct`).
    #[cfg(all(feature = "std", not(wz_round)))]
    pub(crate) after_bring_up: AfterBringUp,
    /// The handshakes a placement owed its made link, the last link's actions still placed in the
    /// face's row (`direct`).
    #[cfg(all(feature = "threads", not(wz_round)))]
    pub(crate) handshakes_owed: core::sync::atomic::AtomicUsize,
    /// Of the handshakes owed, those a look begun once the last link's actions went (`direct`).
    #[cfg(all(feature = "threads", not(wz_round)))]
    pub(crate) owed_handshakes_begun: core::sync::atomic::AtomicUsize,
    /// What a test runs once, on the read's thread, before a turn of a face pays a change of the
    /// face's send place its look owed it, a pay that waits for a send holding the place: where a
    /// test that holds the place learns, with no clock, that the read reached that wait
    /// (`direct`).
    #[cfg(all(feature = "std", feature = "threads", not(wz_round)))]
    pub(crate) before_owed_pay: AfterBringUp,
    /// Why a face's link session ended, as each read saw it: a verdict of its lease that was not
    /// `WithinLease`, an outcome of its loop other than a side effect, a pump whose bookkeeping
    /// ended it. What a test that loses a link names in its failure, the first few kept.
    #[cfg(all(
        feature = "std",
        not(wz_round),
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
    not(wz_round),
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
    not(wz_round),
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
    not(wz_round),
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
    not(wz_round),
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
    not(wz_round),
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
    not(wz_round),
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
    not(wz_round),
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
    not(wz_round),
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
#[cfg(all(test, feature = "std", not(wz_round)))]
pub(crate) type AfterBringUp = std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>;

#[cfg(test)]
impl Takes {
    /// Note why a face's link session ended (`link_ends`), the first [`LINK_ENDS_KEPT`] kept.
    #[cfg(all(
        feature = "std",
        not(wz_round),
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
        not(wz_round),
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
    #[cfg(all(feature = "std", not(wz_round)))]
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

    /// Run, once, what a test set to run after an operation's hold walked the faces
    /// (`after_faces_walked`), taken out before it runs, as [`Self::brought_up`] does.
    #[cfg(all(feature = "std", wz_face_places))]
    fn faces_walked(&self) {
        let hook = self
            .after_faces_walked
            .lock()
            .ok()
            .and_then(|mut hook| hook.take());
        if let Some(hook) = hook {
            hook();
        }
    }

    /// Run, once, what a test set to run before a turn pays an owed change of a face's send place
    /// (`before_owed_pay`), taken out before it runs, as [`Self::brought_up`] does.
    #[cfg(all(feature = "std", feature = "threads", not(wz_round)))]
    fn before_owed_pay(&self) {
        let hook = self
            .before_owed_pay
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
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    fn quiet_wait_of(&self, wait: &IdleWait) -> bool {
        let ms = match wait {
            IdleWait::Input { ms, .. } | IdleWait::Sleep(ms) | IdleWait::Behind(ms) => *ms,
            IdleWait::None => 0,
        };
        self.quiet_wait_bound(ms);
        true
    }

    /// Note the wait a quiet pass is about to make, for at most `ms` milliseconds.
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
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
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    fn quiet_waited(&self, wait: &IdleWait) {
        self.quiet_wait_ended(!wait.found().is_empty());
    }

    /// Note that a quiet pass's wait came back, at an entry it `found` ready or at its bound.
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    fn quiet_wait_ended(&self, found: bool) {
        let ended = if found {
            &self.quiet_ends_ready
        } else {
            &self.quiet_ends_at_deadline
        };
        ended.fetch_add(1, Ordering::Relaxed);
        self.quiet_waits_ended.fetch_add(1, Ordering::Release);
    }

    /// Count a look that found a face not quiet by the term it failed, `why`.
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    fn not_quiet(&self, why: direct::NotQuiet) {
        self.not_quiet[why as usize].fetch_add(1, Ordering::Relaxed);
    }

    /// The looks that found a face not quiet, each term that failed with its count, what a
    /// stalled test of the read task on a host's links prints (`tests::listen_host`, `std`).
    #[cfg(all(
        feature = "std",
        not(wz_round),
        feature = "threads",
        feature = "listen",
        feature = "query",
        feature = "queryable"
    ))]
    pub(crate) fn not_quiet_named(&self) -> alloc::string::String {
        direct::NotQuiet::ALL
            .iter()
            .zip(&self.not_quiet)
            .filter_map(|(why, count)| {
                let count = count.load(Ordering::SeqCst);
                (count != 0).then(|| alloc::format!("{why:?} {count}, "))
            })
            .collect()
    }

    /// Count the wait a read is about to make.
    fn wait(&self, wait: &IdleWait) {
        let counter = match wait {
            IdleWait::Input { .. } => &self.polls,
            IdleWait::None | IdleWait::Sleep(_) | IdleWait::Behind(_) => return,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// Where a read that found another read leading the session's reads, holding the session's buffer
/// of waits ([`IdleWait::Behind`]), waits behind it, as a follower: for the buffer to be handed
/// back, and, where the read steps its faces itself, for each pass the leader ends holding the
/// buffer still, which served what the follower asked (`direct`). Woken, a read of the round steps
/// and its next wait is on the links; a read of the faces returns, its read made by the leader's
/// pass. So no read gathers a second copy of the waits, and a read task behind a program's read
/// does not sleep out its bound while what arrives after that read waits for it.
#[cfg(feature = "threads")]
struct HandBack {
    /// The reads waiting here now: a hand-back with none takes no lock.
    behind: core::sync::atomic::AtomicUsize,
    /// How many times the buffer was handed back to a read waiting here, under the lock its wait
    /// is made with, so that a hand-back before the wait begins ends it at once.
    handed: Mutex<u64>,
    back: os::Condvar,
}

#[cfg(feature = "threads")]
impl HandBack {
    /// A hand-back no read waits at, made in `at` with its lock and condition variable made where
    /// they stay: a kernel's objects are not moved once made, so neither is built by value.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The hand-back is not moved from `at` until it is dropped there.
    unsafe fn init_at(at: NonNull<Self>) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            addr_of_mut!((*at).behind).write(core::sync::atomic::AtomicUsize::new(0));
            os::mutex_in(
                NonNull::new_unchecked(addr_of_mut!((*at).handed)),
                |handed| handed.write(0),
            );
            os::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).back)));
        }
    }

    /// Count in a read that waits here, under the session's lock, which a hand-back is made
    /// under too: the count of hand-backs it waits to see move.
    fn enter(&self) -> u64 {
        self.behind.fetch_add(1, Ordering::SeqCst);
        *lock(&self.handed)
    }

    /// Wait, with nothing of the session held, for a hand-back after `seen`, for at most `ms`
    /// milliseconds. A wake that comes early ends it as well: the read steps, and looks again.
    /// Whether a hand-back ended it, rather than its bound. Out of line: a read waits behind
    /// another only where two read at once.
    #[inline(never)]
    fn wait(&self, seen: u64, ms: u32) -> bool {
        let handed = lock(&self.handed);
        let handed = if *handed == seen {
            self.back.wait_timeout_ms(handed, u64::from(ms)).0
        } else {
            handed
        };
        let woken = *handed != seen;
        drop(handed);
        self.behind.fetch_sub(1, Ordering::SeqCst);
        woken
    }

    /// The buffer was handed back, or the read holding it ended a pass: wake every read waiting
    /// behind it. A hand-back is made under the session's lock, which a read counts itself in under
    /// (`Self::enter`), so none misses it; a pass's end is not, and a read counted in as a pass
    /// ends is woken by the end of the next.
    #[inline(always)]
    fn handed_back(&self) {
        if self.behind.load(Ordering::SeqCst) != 0 {
            self.wake_behind();
        }
    }

    /// Wake every read counted in behind (`Self::handed_back`): out of line, as a read waits
    /// behind another only where two read at once.
    #[cold]
    #[inline(never)]
    fn wake_behind(&self) {
        let mut handed = lock(&self.handed);
        *handed = handed.wrapping_add(1);
        drop(handed);
        self.back.notify_all();
    }
}

/// The session state no other thread may touch while one does; see the module doc.
struct Confined<T>(T);

/// The order in which takes of the session's lock that had to wait take it, where other threads
/// take it too (`threads`). The lock itself lets a released hold go to whichever thread takes it
/// first (`wz_host_sync::RawLock`), and the thread that let it go is running while the one its
/// release woke is not: a thread that takes the lock again at once (a loop of puts, each a hold of
/// the session) took it back every time, and a read that waited behind it waited for as long as
/// the loop ran, its peer's keep-alives unread until its lease ran out. So a take that finds the
/// lock held is counted here and waits for its turn, in the order the takes came; while any take
/// waits, no take goes to the lock past it, the try of the thread that let it go included, and
/// the take whose turn it is waits for the lock alone. A take that finds it free with nobody
/// waiting takes it at once, as before. The lock is left as every other of the library is: only
/// the session's takes keep turns, so no lock's release is reserved for a thread that has not taken
/// it yet.
#[cfg(feature = "threads")]
struct SessionTurns {
    /// The takes that wait for the session's lock now, their turn come or not.
    waiting: core::sync::atomic::AtomicU32,
    /// The turn the next take that waits is given.
    next: core::sync::atomic::AtomicU32,
    /// The turn that may wait for the lock now.
    serving: Mutex<u32>,
    turned: os::Condvar,
}

/// How long a take waits for its turn before it looks again: a guard against a missed wake, never
/// what orders the turns.
#[cfg(feature = "threads")]
const TURN_LOOK_MS: u64 = 10;

#[cfg(feature = "threads")]
impl SessionTurns {
    /// Turns no take waits in, made in `at` with its lock and condition variable made where they
    /// stay, as [`HandBack::init_at`] makes its own.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The turns are not moved from `at` until they are dropped there.
    unsafe fn init_at(at: NonNull<Self>) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            addr_of_mut!((*at).waiting).write(core::sync::atomic::AtomicU32::new(0));
            addr_of_mut!((*at).next).write(core::sync::atomic::AtomicU32::new(0));
            os::mutex_in(
                NonNull::new_unchecked(addr_of_mut!((*at).serving)),
                |serving| serving.write(0),
            );
            os::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).turned)));
        }
    }
}

/// A take's turn, passed on as it drops: the next turn served, the takes waiting for theirs woken,
/// and this take no longer counted as waiting. Passed on as well where the take unwinds, so no
/// turn is left unserved.
#[cfg(feature = "threads")]
struct Turn<'a>(&'a SessionTurns);

#[cfg(feature = "threads")]
impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let turns = self.0;
        {
            let mut serving = lock(&turns.serving);
            *serving = serving.wrapping_add(1);
        }
        turns.turned.notify_all();
        turns.waiting.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The session's lock with the turns its waiting takes keep ([`SessionTurns`]), where other
/// threads take it.
struct InTurns<S> {
    lock: S,
    #[cfg(feature = "threads")]
    turns: SessionTurns,
}

#[cfg(feature = "threads")]
impl<T> InTurns<Mutex<T>> {
    /// A hold of the lock: taken in line while no take waits and the lock is free, and otherwise,
    /// or where it finds the lock held, in this take's turn ([`Self::take_in_turn`]). The guard
    /// that call hands back is made again where the lock lies ([`os::Mutex::lock_by`]): the site
    /// this is in line at reaches the state at a place it knows, and carries the wait as one call,
    /// as a take of the lock alone carries the lock's own wait.
    #[inline]
    fn take(&self) -> MutexGuard<'_, T> {
        match self.try_take() {
            Some(held) => held,
            // SAFETY: `take_in_turn` hands back the guard of its take of `self.lock`.
            None => unsafe { self.lock.lock_by(|| self.take_in_turn()) },
        }
    }

    /// [`Self::take`] as one call at the site: the try, its branch and the wait in one body, the
    /// guard it hands back made again where the lock lies as [`Self::take`] makes it.
    #[inline]
    fn take_called(&self) -> MutexGuard<'_, T> {
        // SAFETY: `take_in_one_body` hands back the guard of its take of `self.lock`.
        unsafe { self.lock.lock_by(|| self.take_in_one_body()) }
    }

    /// [`Self::take`], whole, in one body.
    #[inline(never)]
    fn take_in_one_body(&self) -> MutexGuard<'_, T> {
        self.take()
    }

    /// A hold of the lock taken now, without waiting: none while a take waits for its turn, as a
    /// try past it would be the take it waits behind.
    #[inline]
    fn try_take(&self) -> Option<MutexGuard<'_, T>> {
        if self.turns.waiting.load(Ordering::SeqCst) != 0 {
            return None;
        }
        self.lock.try_lock()
    }

    /// The lock taken once this take's turn came: counted as waiting once its turn is given, so a
    /// take that sees it waiting is given a later turn, and the turn passed on once the lock is
    /// held. Out of line, and the turn with it ([`Turn`]), as a take waits only where another
    /// thread holds the session.
    #[cold]
    #[inline(never)]
    fn take_in_turn(&self) -> MutexGuard<'_, T> {
        let turns = &self.turns;
        // The turn is given first: a take that sees this one waiting goes behind it.
        let ticket = turns.next.fetch_add(1, Ordering::SeqCst);
        turns.waiting.fetch_add(1, Ordering::SeqCst);
        let turn = Turn(turns);
        let mut serving = lock(&turns.serving);
        while *serving != ticket {
            serving = turns.turned.wait_timeout_ms(serving, TURN_LOOK_MS).0;
        }
        drop(serving);
        let held = lock(&self.lock);
        drop(turn);
        held
    }
}

/// The session's state behind its one lock. Every hold of it goes through here, and tells the
/// session's key arena, or its key budget, that the lock is held for as long as it is
/// ([`KeySpace::guard_by_owner_lock`](wz_session_core::key_arena::KeySpace::guard_by_owner_lock)):
/// the counts of the session's keys are touched only under this lock, so a key let go of after the
/// lock (a row taken out of a table and dropped outside it) fails a debug build at once instead of
/// racing a reader that holds the lock.
/// Beside the lock, the verdict of each of the session's write filters, and where a dropped put is
/// handed to the next holder each filter's plain way, which every hold that moved what they are
/// read off writes as it lets go (`Core::publish_verdicts`) and a put that finds the session held
/// reads with nothing of it held (`CoopEngine::dropped_filter`). Where a read task reads the
/// faces on the kept set of its waits, the session's own due (`direct::SessionDue`): one word as a
/// face row's due is, which every hold writes as it lets go and the read task reads with nothing
/// of the session held.
struct CoreLock<L: CoopLinks + 'static, C: ClockSource + 'static> {
    lock: InTurns<StateLock<Confined<Core<L, C>>>>,
    verdicts: FilterVerdicts,
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    ways: FilterWays,
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    due: direct::SessionDue<L, C>,
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> CoreLock<L, C> {
    /// The lock made in `at`, nobody holding it, and the place of the state it guards handed back,
    /// for the open to write a whole `Core` in where it stays, part by part
    /// ([`LockForm::init_lock_at`]); its key arena is then guarded by the lock
    /// ([`Self::guard_keys`]).
    ///
    /// # Safety
    /// As for [`LockForm::init_lock_at`], of a `Self`.
    unsafe fn init_lock_at(
        at: NonNull<Self>,
        #[cfg(all(
            not(wz_round),
            feature = "threads",
            any(feature = "listen", feature = "group")
        ))]
        due: direct::SessionDue<L, C>,
    ) -> NonNull<Core<L, C>> {
        // SAFETY: the caller's contract, for each field; the state lies inside the lock's cell,
        // so its place is not null.
        unsafe {
            #[cfg(all(
                not(wz_round),
                feature = "threads",
                any(feature = "listen", feature = "group")
            ))]
            core::ptr::addr_of_mut!((*at.as_ptr()).due).write(due);
            core::ptr::addr_of_mut!((*at.as_ptr()).verdicts).write(FilterVerdicts::new());
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            core::ptr::addr_of_mut!((*at.as_ptr()).ways).write(FilterWays::new());
            #[cfg(feature = "threads")]
            SessionTurns::init_at(NonNull::new_unchecked(core::ptr::addr_of_mut!(
                (*at.as_ptr()).lock.turns
            )));
            let cell = <CoopForm as LockForm>::init_lock_at(NonNull::new_unchecked(
                core::ptr::addr_of_mut!((*at.as_ptr()).lock.lock),
            ));
            NonNull::new_unchecked(core::ptr::addr_of_mut!((*cell.as_ptr()).0))
        }
    }

    /// The key arena of `core`, the state written in the lock that lies at `at`, guarded by that
    /// lock from now on: named by the address each hold marks its thread with (`Self::lock`).
    fn guard_keys(at: NonNull<Self>, core: &Core<L, C>) {
        core.session
            .keys
            .guard_by_owner_lock(at.as_ptr().cast_const().cast(), session_held_here);
    }

    /// The session's lock, taken in line: a take of a free lock nobody waits for is the lock's
    /// own try at the site, and a take that waits is one call. For the paths a message takes (a
    /// program's call through [`CoopEngine::live`], a read's steps and its deliveries).
    fn lock(&self) -> CoreGuard<'_, L, C> {
        self.hold(|lock| {
            #[cfg(feature = "threads")]
            {
                lock.take()
            }
            #[cfg(not(feature = "threads"))]
            {
                <CoopForm as LockForm>::lock(&lock.lock)
            }
        })
    }

    /// [`Self::lock`] as one call at the site, the try and its branch in the call's body, for a
    /// site off the paths a message takes (an open, a close, an undeclaration's wait), as the
    /// host's lock takes a lock of many such sites (`Mutex::lock_called`). Where every call runs
    /// on one thread the take is the flag's, in line as [`Self::lock`]'s is.
    fn lock_called(&self) -> CoreGuard<'_, L, C> {
        self.hold(|lock| {
            #[cfg(feature = "threads")]
            {
                lock.take_called()
            }
            #[cfg(not(feature = "threads"))]
            {
                <CoopForm as LockForm>::lock(&lock.lock)
            }
        })
    }

    /// The hold of the lock `take` takes, the thread marked as taking it before the take, so a
    /// take on the thread that holds the lock already fails a debug build instead of waiting on
    /// itself.
    #[inline(always)]
    fn hold<'a>(
        &'a self,
        take: impl FnOnce(
            &'a InTurns<StateLock<Confined<Core<L, C>>>>,
        ) -> StateGuard<'a, Confined<Core<L, C>>>,
    ) -> CoreGuard<'a, L, C> {
        let held = wz_platform::sync::SessionHeld::enter(core::ptr::from_ref(self).cast());
        let rank = crate::form::rank_waited(HoldRank::Session);
        CoreGuard::taken(
            take(&self.lock),
            held,
            rank,
            self.published(),
            #[cfg(all(
                not(wz_round),
                feature = "threads",
                any(feature = "listen", feature = "group")
            ))]
            &self.due,
        )
    }

    fn try_lock(&self) -> Option<CoreGuard<'_, L, C>> {
        #[cfg(feature = "threads")]
        let guard = self.lock.try_take()?;
        #[cfg(not(feature = "threads"))]
        let guard = <CoopForm as LockForm>::try_lock(&self.lock.lock)?;
        let held = wz_platform::sync::SessionHeld::enter(core::ptr::from_ref(self).cast());
        Some(CoreGuard::taken(
            guard,
            held,
            crate::form::rank_tried(HoldRank::Session),
            self.published(),
            #[cfg(all(
                not(wz_round),
                feature = "threads",
                any(feature = "listen", feature = "group")
            ))]
            &self.due,
        ))
    }

    /// What a hold writes of the filters as it lets go, beside the lock.
    fn published(&self) -> Published<'_> {
        Published {
            verdicts: &self.verdicts,
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            ways: &self.ways,
        }
    }

    /// The state with no lock, the engine being let go of: the key arena is its owner's alone for
    /// the rest of the engine's drop, which drops every row that keeps a key on whichever thread
    /// let go of the engine last.
    fn dropping(&mut self) -> &mut Core<L, C> {
        let core = &mut <CoopForm as LockForm>::get_mut(&mut self.lock.lock).0;
        core.session.keys.owner_alone();
        core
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
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    ways: &'a FilterWays,
}

/// A hold of [`CoreLock`]: the key arena is marked held from its taking to its drop.
struct CoreGuard<'a, L: CoopLinks + 'static, C: ClockSource + 'static> {
    guard: StateGuard<'a, Confined<Core<L, C>>>,
    // The thread's mark of the hold, which a debug build reads: a second take of this lock on
    // this thread, or a C ABI's place given back under it, fails there instead of waiting.
    _held: wz_platform::sync::SessionHeld,
    // The last of the session's locks (`HoldRank::Session`): a read waits for it inside its face's
    // slot and its lend of the face's place, so under it a face's slot and place are only tried,
    // never waited on, and the mark fails a debug build on such a wait.
    _rank: RankHeld,
    /// What the hold writes of the write filters as it lets go.
    published: Published<'a>,
    /// The session's due the hold writes as it lets go.
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    due: &'a direct::SessionDue<L, C>,
}

impl<'a, L: CoopLinks + 'static, C: ClockSource + 'static> CoreGuard<'a, L, C> {
    /// The proof that this hold holds the lock that guards the session's key arena, for as long as
    /// the hold is borrowed: what a key an object of the C ABI holds apart is shared and let go of
    /// through, and nothing else makes one.
    #[cfg(not(wz_on_use))]
    fn keys_locked(&self) -> KeysLocked<'_> {
        // SAFETY: this guard holds the session's lock from its taking to its drop, the lock that
        // guards the arena (`CoreLock::guard_keys`), and the proof borrows the guard.
        unsafe { KeysLocked::vouched(&self.guard.0.session.keys) }
    }

    fn taken(
        guard: StateGuard<'a, Confined<Core<L, C>>>,
        held: wz_platform::sync::SessionHeld,
        rank: RankHeld,
        published: Published<'a>,
        #[cfg(all(
            not(wz_round),
            feature = "threads",
            any(feature = "listen", feature = "group")
        ))]
        due: &'a direct::SessionDue<L, C>,
    ) -> Self {
        guard.0.session.keys.owner_lock_taken();
        Self {
            guard,
            _held: held,
            _rank: rank,
            published,
            #[cfg(all(
                not(wz_round),
                feature = "threads",
                any(feature = "listen", feature = "group")
            ))]
            due,
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> Deref for CoreGuard<'_, L, C> {
    type Target = Confined<Core<L, C>>;

    fn deref(&self) -> &Confined<Core<L, C>> {
        &self.guard
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> DerefMut for CoreGuard<'_, L, C> {
    fn deref_mut(&mut self) -> &mut Confined<Core<L, C>> {
        &mut self.guard
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> Drop for CoreGuard<'_, L, C> {
    // Out of line: every hold of the session is let go through it, and each writes the filters'
    // verdicts when what they are read off moved.
    #[inline(never)]
    fn drop(&mut self) {
        // Before the lock is let go of, so a put that finds the session held by a later holder
        // reads at least what this hold left.
        self.guard.0.publish_verdicts(self.published);
        // Written by every hold, whatever it changed: a word only some holds wrote would be stale
        // after the others, and a stale word skips a due. Written before the lock is let go of, so
        // a read of the word after a hold reads at least what that hold left.
        #[cfg(all(
            not(wz_round),
            feature = "threads",
            any(feature = "listen", feature = "group")
        ))]
        self.due.leave(&self.guard.0);
        // Before the lock is let go of, which the guard's own drop does after this body.
        self.guard.0.session.keys.owner_lock_released();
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
        all(wz_round, any(feature = "listen", feature = "group"))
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

/// The places of the table of rooms, one for each set of face tables the open lent
/// (`crate::arena::ArenaPart::RoomPlaces`), lent from the session's arena or laid in its region
/// (`StatePlaces::rooms`), so of the lent policy whichever policy the registry's rows are of.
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

/// The bytes of one place of the table of rooms, as the plan lays the places out where the arena
/// lends them.
#[cfg(wz_lent)]
pub(crate) const ROOM_PLACE_BYTES: usize = core::mem::size_of::<Option<RoomPlace>>();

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
    /// What a wait for the face's room waits on, which only the held-conduit wait asks.
    #[cfg(feature = "tx-held-wait")]
    on: WaitOn,
    /// The table's mark when the face took the place.
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    since: u64,
}

/// What a droppable publish that found the session held is told of the faces it would be sent
/// to, the faces that took no bytes named by their places in the table of rooms: what the face's
/// send value reads into what the publish does ([`face_send::Room::behind`]).
pub(crate) type Room = face_send::Room<DroppedOn>;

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
        #[cfg(not(feature = "tx-held-wait"))]
        let _ = on;
        if place.is_some() {
            #[cfg(feature = "tx-held-wait")]
            if let Some(held) = place.as_mut() {
                held.on = on;
            }
            return;
        }
        *place = Some(RoomPlace {
            #[cfg(feature = "tx-held-wait")]
            on,
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            since: mark,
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

    /// The set of place `at` alone, as the table stands now: every face when no face holds the
    /// place, since a publish dropped on a face no place names is dropped on all.
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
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
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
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
    /// answers either profile as pico's, with no face asked. Asked by the read that steps each
    /// face itself (`direct`), which a build that keeps the round has not, where a face's send
    /// place is held apart from the session's lock: a build whose faces share that lock as their
    /// one place (`wz_one_send_place`) finds none held.
    #[cfg(not(any(wz_round, wz_one_send_place)))]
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

/// Whether a publish's first fan-out sends without waiting for an outbound slot: one that may not
/// be dropped, on a session whose links share fewer outbound slots than they are
/// (`tx_pool_short`), under the session's `tx-probe` policy (`on`), in a build with the probe
/// stage (`tx-probe`). Off, as by default, each face is sent by the caller's own send, which
/// waits for its slot with the session held, as zenoh-pico's peer writes each of its sockets in
/// turn under its one transmit lock.
#[cfg(all(feature = "listen", feature = "tx-probe"))]
const fn probes(droppable: bool, tx_pool_short: bool, on: bool) -> bool {
    on && !droppable && tx_pool_short
}

/// `probes` in a build without the probe stage, whose policy is off whatever is stated: no
/// fan-out probes.
#[cfg(all(feature = "listen", not(feature = "tx-probe")))]
const fn probes(_droppable: bool, _tx_pool_short: bool, _on: bool) -> bool {
    false
}

#[cfg(all(test, feature = "listen"))]
mod probe_tests {
    use super::probes;

    /// With the probe stage and the session's `tx-probe` policy on, a publish that may not be
    /// dropped probes the faces of a short pool; one that may be, or one on a pool of a slot for
    /// each link, does not. Off, as zenoh-pico's peer, none probes. Turned red by a droppable
    /// publish that probes, a blocking one on a short pool that does not, or a probe the policy
    /// did not turn on.
    #[cfg(feature = "tx-probe")]
    #[test]
    fn a_blocking_publish_probes_a_short_pool_only_under_its_policy() {
        assert!(probes(false, true, true));
        assert!(!probes(true, true, true));
        assert!(!probes(false, false, true));
        assert!(!probes(true, false, true));
        for droppable in [false, true] {
            for short in [false, true] {
                assert!(!probes(droppable, short, false), "{droppable} {short}");
            }
        }
    }

    /// Without the probe stage no fan-out probes, short pool or not, whatever the policy: every
    /// face is sent by the caller's own send, as zenoh-pico's peer sends each of its transports in
    /// turn. Turned red by `probes` answering `true` in this build.
    #[cfg(not(feature = "tx-probe"))]
    #[test]
    fn without_the_probe_stage_no_fan_out_probes() {
        for droppable in [false, true] {
            for short in [false, true] {
                for on in [false, true] {
                    assert!(!probes(droppable, short, on), "{droppable} {short} {on}");
                }
            }
        }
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
    /// A publish no publisher made (`SessionEngine::publish_on_wire_all`): its key, and how its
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
    /// (`SessionEngine::limit_write_filter_links`), which a put that states no set of its own goes
    /// by (`link_sets::of_put`): every link for a put no filter names.
    links: RowLinks,
    /// The one node its publisher is addressed to, as the filter's row keeps it
    /// (`SessionEngine::address_write_filter`), which a put that names no node of its own goes to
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

/// One put of the session as its sender hands it (`CoopEngine::put_on_links`).
#[derive(Clone, Copy)]
struct PutOn<'a> {
    /// How its key is named, and by which write filter, if any.
    named: PutNamed<'a>,
    payload: &'a [u8],
    by: PutBy<'a>,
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
    /// The key the plan's row keeps, as the plan names it, and its text.
    Planned(NamedKey<'r>, &'r str),
    /// The key's text and wire form, which the leg names in the session's tables.
    Named(PutKey<'r>),
}

impl<'r> LegKey<'r> {
    /// The key's text: what the put is answered with as it goes (`Answer::Through`).
    fn keyexpr(&self) -> &'r str {
        match self {
            Self::Planned(_, keyexpr) => keyexpr,
            Self::Named(key) => key.keyexpr,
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

/// What a publish that found no outbound slot for its put sends again after each wait
/// (`CoopEngine::wait_for_slots`): the one thing its two waits differ in, so one loop serves both.
#[cfg(feature = "listen")]
enum Again<'a, 'p, C: ClockSource + 'static, D: ?Sized + DynSink> {
    /// The fan-out of `put` from the face it stopped at, under the session, through `tx`, what
    /// the publish holds of the faces. A build that sends each face's leg alone makes none.
    #[cfg(not(wz_face_places))]
    Fan {
        put: &'a Publication<'p>,
        tx: LinkTx<'a, C, D>,
    },
    /// One face's leg over `alone`, the one wire that face's held send place holds, with nothing
    /// of the session held (`CoopEngine::send_leg_alone`); `place` is the face's mark.
    #[cfg(not(wz_round))]
    Alone {
        leg: &'a LinkLeg<'p>,
        alone: &'a Wire<C, D>,
        place: u64,
    },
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
    /// The faces and groups the put goes to (`filter_scope`): a face or a group it does not reach
    /// is not sent it. Where each face's leg is sent apart, the take that decides a put marks the
    /// faces it reaches (`CoopEngine::put_on_faces`), and no leg carries it.
    #[cfg(not(wz_face_places))]
    reach: Reach<'a>,
}

/// What one link's send of a put came to ([`LinkLeg::send_to`]).
struct LegSent {
    /// What the send means for the publish ([`leg_outcome`]).
    outcome: Result<usize, FanoutError>,
    /// The link had no outbound slot for a send that may not wait: the fan-out stops at its face.
    stop: bool,
    /// Whether the link was sent the head its publisher's plan wrote.
    #[cfg(test)]
    planned: bool,
}

impl LegSent {
    /// A send that does not wait, ended before the head was asked for.
    #[cfg(all(feature = "listen", feature = "tx-probe"))]
    fn of(outcome: Result<usize, FanoutError>, stop: bool) -> Self {
        Self {
            outcome,
            stop,
            #[cfg(test)]
            planned: false,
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
    /// sending it as the put's own send would wait for room, the wait the retry replaces.
    #[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
    fn offer_to<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
    ) -> (Result<usize, FanoutError>, Option<Offered>) {
        let (key, parts) = self.push_on(actions);
        match actions.offer_push_qos(key, parts, self.send) {
            Some(Ok(Probed::Sent)) => (Ok(0), Some(Offered::Took)),
            Some(Ok(Probed::NoRoom)) => (Ok(0), Some(Offered::NoRoom)),
            Some(Ok(Probed::Chain)) => (Err(FanoutError::RetriedChain), None),
            Some(Err(error)) => (leg_outcome(Err(error)), None),
            None => self.offer_owned(actions, key),
        }
    }

    /// [`Self::offer_to`] for a put its link does not take from its parts (a kind or metadata a
    /// build without the lent publication writes only as the owned message, a session that
    /// rewrites the keys it originates): the owned message offered without waiting
    /// (`SessionLinkActions::try_send_network_message_qos`), each pass building it again, since an
    /// offer the link had no room for drops what it was handed.
    #[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
    fn offer_owned<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        key: NamedKey<'_>,
    ) -> (Result<usize, FanoutError>, Option<Offered>) {
        use wz_session_core::session_actions::Unsent;
        let msg = match self.owned_push(key) {
            Ok(msg) => msg,
            Err(refused) => return (Err(refused), None),
        };
        let wz_session_core::session_actions::SendAs {
            reliable,
            express,
            priority,
        } = self.send;
        match actions.try_send_network_message_qos(msg, reliable, express, priority) {
            Ok(()) => (Ok(0), Some(Offered::Took)),
            Err(Unsent::NoRoom(_)) => (Ok(0), Some(Offered::NoRoom)),
            Err(Unsent::Chain(_)) => (Err(FanoutError::RetriedChain), None),
            Err(Unsent::Failed(error)) => (leg_outcome(Err(error)), None),
        }
    }

    /// The owned Push of the put on `key`, the message a link that does not take the put from
    /// its parts is sent. A build none of whose sends declines the parts links no owned builder,
    /// and answers the refusal of a put no face could carry.
    fn owned_push(&self, key: NamedKey<'_>) -> Result<NetworkMessage, FanoutError> {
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
        push.map(|push| NetworkMessage::Push(Box::new(push)))
            .map_err(|_| FanoutError::ExceedsCapacity)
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
            #[cfg(not(wz_face_places))]
                reach: _,
        } = *self;
        #[cfg(not(all(feature = "listen", feature = "tx-probe")))]
        let _ = how;
        let mut outcome = Ok(0);
        let (key, parts) = self.push_on(actions);
        // A send that may not wait is told apart from one whose link has room: one with none
        // ends the fan-out at this face, and a chain of fragments, which such a send does not
        // begin, is sent as the caller's own send.
        #[cfg(all(feature = "listen", feature = "tx-probe"))]
        if how == FaceSend::Probe {
            let answer = match actions.try_send_push_qos(key, parts, send) {
                Some(Ok(Probed::NoRoom)) => ProbeAnswer::NoRoom,
                Some(Ok(Probed::Sent)) => ProbeAnswer::Sent,
                Some(Err(error)) => {
                    let sent = leg_outcome(Err(error));
                    if sent.is_err() {
                        outcome = sent;
                    }
                    ProbeAnswer::Failed
                }
                Some(Ok(Probed::Chain)) | None => ProbeAnswer::Chain,
            };
            match after_probe(answer) {
                AfterProbe::StopHere => return LegSent::of(outcome, true),
                AfterProbe::Next => return LegSent::of(outcome, false),
                AfterProbe::SendAsOwn => {}
            }
        }
        let sent = if let Some(lent) = actions.send_push_qos(key, parts, send) {
            leg_outcome(lent)
        } else {
            let wz_session_core::session_actions::SendAs {
                reliable,
                express,
                priority,
            } = send;
            self.owned_push(key).and_then(|push| {
                leg_outcome(actions.send_network_message_qos(push, reliable, express, priority))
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
#[cfg(not(any(wz_round, wz_face_places)))]
#[inline(always)]
fn publish_through<L: CoopLinks + 'static, C: ClockSource + 'static>(
    wire: &direct::DirectWire<L, C>,
    tx: LinkTxOf<'_, C, L>,
    leg: &LinkLeg<'_>,
    how: FaceSend,
) -> Option<LegSent> {
    match tx.held_wire(wire) {
        Some(held) => held.map(|held| leg.send_to(&held.actions, how)),
        None => publish_on(wire, leg, how),
    }
}

/// Send `leg` over the link `wire` holds as `how` says, through the face's record, which the
/// session's lock alone reaches where each record holds its link ([`publish_on`]).
#[cfg(wz_round)]
#[inline(always)]
fn publish_through<C: ClockSource + 'static, D: ?Sized + DynSink>(
    wire: &impl LendsSession<Session = LinkSession<C, D>>,
    _tx: LinkTx<'_, C, D>,
    leg: &LinkLeg<'_>,
    how: FaceSend,
) -> Option<LegSent> {
    publish_on(wire, leg, how)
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
enum ToPublish<'a, L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// The session, held for the publish.
    Live(LiveCore<'a, L, C>),
    /// The session is closed.
    Closed,
    /// The publish may be dropped, and found the session held by a send that waits on `faces`:
    /// it is dropped on them, and the caller is told when `told` (the pico profile). A build of
    /// the dial face alone names no face: the one it holds is the one the publish is dropped on.
    DroppedOn {
        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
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
// (`LendsSession::try_session`, the send of `send_on` among them), each of which runs its closure on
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
/// choice of lock reaches every stack the engine is built over. In a build that joins groups a
/// stack also holds a group's driver as one of its links (`CoopLinks::hold_group`).
pub trait CoopLinks: FormLinks {
    /// `driver`, a group's, held as a link of these links in a cell of the heap: the sink of the
    /// type the links' sessions send through, which the group's stage sends through, and the driver
    /// as the stage reads it, on the one cell. `None` when the heap refuses the cell.
    ///
    /// # Safety
    ///
    /// The driver's reference, and every copy of it, is read only while the owner lives
    /// (`HoldsLink::hold`'s contract).
    #[cfg(feature = "group")]
    unsafe fn hold_group(
        driver: group::FaceDriver<GroupOf<Self>>,
    ) -> Option<group::HeldGroup<SinkOf<Self>, GroupOf<Self>>>;
}

#[cfg(not(feature = "group"))]
impl<L: FormLinks + ?Sized> CoopLinks for L {}

/// The stacks the engine's form opens its links over: each link held by one owner, the link's
/// sink, and read by references that count nothing. Where the read steps each link in its face's
/// row, the row lets it go in one known order (`direct::DirectParts`); where each link runs as a
/// task, the link's end owns it and ends the task first (`RoundEnd`).
pub trait FormLinks: SessionLinks<LinkCount> {}

impl<L: SessionLinks<LinkCount> + ?Sized> FormLinks for L {}

/// A stack whose sink holds a group's driver beside its links: a closed set over the driver as the
/// kind it adds (`ComposedLinks::Closed`), or the driver's table where the set is open.
#[cfg(feature = "group")]
impl<L: FormLinks + ?Sized> CoopLinks for L
where
    SinkOf<L>: HoldsLink<group::FaceDriver<GroupOf<L>>, LinkCount>,
{
    unsafe fn hold_group(
        driver: group::FaceDriver<GroupOf<L>>,
    ) -> Option<group::HeldGroup<SinkOf<L>, GroupOf<L>>> {
        // SAFETY: this function's contract is `hold`'s.
        unsafe { <SinkOf<L> as HoldsLink<group::FaceDriver<GroupOf<L>>, LinkCount>>::hold(driver) }
    }
}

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
) -> wz_runtime_coop::sync::OwnerHeld<u8, UnderCoreLock> {
    held
}

/// What the rows of the session's one table set hold of a program: the engine's whole record of
/// each of its subscribers and queryables. The engine's kinds move onto the tables one at a time
/// (`docs/c-abi-l3-tables.md`, section 6), and a kind not moved yet, or one the build has not, is
/// lent no rows of them.
pub(crate) struct CoopRows;

impl RowCallbacks for CoopRows {
    type Subscriber = SubscriberRow;
    #[cfg(feature = "queryable")]
    type Queryable = QueryableRow;
    // A row of the one table of entities is no queryable's: the kind takes no room and no arm of
    // it is compiled.
    #[cfg(not(feature = "queryable"))]
    type Queryable = core::convert::Infallible;
    #[cfg(feature = "liveliness")]
    type LivelinessSubscriber = LivelinessRow;
    // A row of the subscribers' one table is a subscriber's alone: the other kind takes no room
    // and no arm of it is compiled.
    #[cfg(not(feature = "liveliness"))]
    type LivelinessSubscriber = core::convert::Infallible;
    type Matching = MatchingCall;
    #[cfg(feature = "query")]
    type Reply = ReplyRow;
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
}

/// A matching listener's callback as its row holds it. A change of the listener's status is found
/// under the session's lock and owed in the row; the delivery after the
/// lock takes the callback out of the row, calls it and puts it back, so no call reads the row and
/// the row is let go of as soon as it is undeclared, its callback by the thread that called it when
/// it was out. `None` while it is out for a call.
pub(crate) struct MatchingCall {
    sink: Option<MatchingSink>,
}

/// What the tables answer a matching listener's declaration: the row and the Interest it opened,
/// or the refusal, which hands its callback back.
type MatchingDeclared = Result<Watching<kind::MatchingListener>, Refused<MatchingCall>>;

impl RowCallback for MatchingCall {
    type Call = core::convert::Infallible;

    const READS_ROW_IN_PLACE: bool = false;

    fn begin(&self) -> Option<core::convert::Infallible> {
        None
    }

    unsafe fn end(call: core::convert::Infallible) -> bool {
        match call {}
    }

    // A row whose callback is out for a call is kept retired until the call returns and lets it
    // go (`owed_matching`), so its undeclaration can wait for that, as an entity's does.
    fn retire(&self) -> bool {
        self.sink.is_some()
    }

    fn drained(&self) -> bool {
        self.sink.is_some()
    }
}

/// The id the port names a write filter or a matching listener by: the bits of its row's handle,
/// whose generation tells the id of an undeclared row from the row that took its slot since.
fn row_id<K>(handle: Handle<K>) -> u64 {
    u64::from(handle.to_bits().get())
}

/// The row `id` names, as [`row_id`] or [`row_id_of`] made it; `None` for an id no handle is
/// made of.
fn row_of<K>(id: impl Into<u64>) -> Option<Handle<K>> {
    Handle::from_bits(NonZeroU32::new(u32::try_from(id.into()).ok()?)?)
}

/// The row the port names an entity of the session's tables of declarations by: the row's word,
/// its table and its handle, generation and all ([`DeclaredRow::to_bits`]).
fn entity_row(row: DeclaredRow) -> EntityRow {
    EntityRow::from_bits(row.to_bits())
}

/// The bits of the handle of the row `row` names, as [`row_id`] makes them, where
/// [`DeclaredRow::to_bits`] puts them: the id a write filter is named by, which fits the 32 bits
/// of a [`FilterId`]. Read off a row whose table the caller knows, so its kind's handle is
/// [`row_of`] the id; `0`, which names no row, for a word of no row.
fn row_id_of(row: EntityRow) -> FilterId {
    DeclaredRow::from_bits(row.bits()).map_or(0, |row| row.row.get())
}

/// What the links are told when the entity `id` of a row of `table` is undeclared, its key named
/// as `names` says: its kind's retraction, a liveliness subscriber's being its Interest's Final.
/// Nothing for a table that keeps no entity.
fn retraction_of(
    table: DeclaredTable,
    id: EntityId,
    names: Option<(ExprId, &str)>,
) -> Option<Retract<'_>> {
    if table == DeclaredTable::LivelinessSubscribers {
        return Some(Retract::Interest(u64::from(id)));
    }
    replay::entity_kind(table).map(|kind| Retract::Entity { kind, id, names })
}

/// What the program hands a declaration of an entity besides its key: its kind, its key as the
/// wire names it, and what the kind's row keeps ([`CoopEngine::declare_row`]). An
/// entity's row keeps what its key keeps alive; a write filter's key stays the program's.
enum RowOrder<'w> {
    /// A subscriber taking what `origin` admits.
    Subscriber {
        wire: WireKey,
        origin: Locality,
        sink: SubscriberSink,
    },
    /// A queryable answering what `origin` admits, `complete` or not, a history cache's with
    /// `history`.
    #[cfg(feature = "queryable")]
    Queryable {
        wire: WireKey,
        origin: Locality,
        complete: bool,
        history: bool,
        sink: QueryableSink,
    },
    /// A liveliness token.
    #[cfg(feature = "liveliness")]
    Token { wire: WireKey },
    /// A liveliness subscriber, handed the tokens alive now with `history`.
    #[cfg(feature = "liveliness")]
    LivelinessSubscriber {
        wire: WireKey,
        history: bool,
        sink: LivelinessSink,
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

impl RowOrder<'_> {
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

/// The session's one table set, its rows lent from the session's arena: the application's tables
/// (`AppHold`), read through [`tables`].
pub(crate) type CoopTables = SessionTables<CoopRows, RowPolicy>;

/// A get's row of the session's tables, as its retirement hands it back.
#[cfg(feature = "query")]
pub(crate) type CoopGet = wz_session_core::session_tables::PendingGet<CoopRows, RowPolicy>;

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
/// held back gone with it, and its legs forgotten on every face. Its handle and how its row left:
/// taken, its key let go of here under the session's lock and its callback handed back to drop with no lock held, or kept until
/// the call that runs ends. `None` once the walk is through: the cursor moves past every get it
/// reads, so a walk the caller carries across its holds of the session ends.
#[cfg(feature = "query")]
fn cancel_next_get<Rec: 'static>(
    hand: Dispatch<'_, Rec>,
    cursor: &mut usize,
    picks: impl Fn(&ReplyRow) -> bool,
    end: wz_capi_port::GetOutcome,
) -> Option<(PendingGetHandle, Removal<ReplyRow>)> {
    let (handle, retired) =
        tables_mut(&mut hand.state.app)
            .retire_next_get_of(cursor, picks, |row: &ReplyRow| row.cancel_as(end))?;
    hand.state
        .gets
        .forget(handle, &mut hand.state.faces as &mut dyn FaceSets);
    Some((handle, retired.map(CoopGet::into_callback)))
}

/// End the get `get` names under the hold `hand` is, as [`cancel_next_get`] ends each it reads:
/// marked cancelled, retired and its legs forgotten on every face. How its row left, or `None`
/// for a handle that names no live get.
#[cfg(feature = "query")]
fn cancel_get_in<Rec: 'static>(
    hand: Dispatch<'_, Rec>,
    get: PendingGetHandle,
) -> Option<Removal<ReplyRow>> {
    let retired = tables_mut(&mut hand.state.app).cancel_get(get, |row: &ReplyRow| {
        row.cancel_as(wz_capi_port::GetOutcome::Cancelled)
    })?;
    hand.state
        .gets
        .forget(get, &mut hand.state.faces as &mut dyn FaceSets);
    Some(retired.map(CoopGet::into_callback))
}

/// The session's one table set, read where the application's half keeps it: the application's
/// tables are the session's tables, so a declaration and the dispatch that reads it hold one
/// record.
fn tables(app: &App) -> &CoopTables {
    &app.tables
}

/// [`tables`], to write.
fn tables_mut(app: &mut App) -> &mut CoopTables {
    &mut app.tables
}

/// The session's registry as the tasks of its links and groups reach it: lent to them for the
/// length of each pass of the session's tasks ([`Core::run_tasks`], and a group's wait for room in
/// a publish), and the session state's own value between, read and written by `&` and `&mut`.
#[cfg(wz_round)]
type RegistryLend<Rec> = StepLend<Registered<Rec>, PlacedRef<LendCell<Registered<Rec>>>>;

/// Whose chains a reassembly Router of the session holds. Where the read steps each face's pump
/// itself (no `wz_round`), each face has a Router of its own, lent to that face's pump alone
/// (`direct::LinkRx`): a link's face holds its one peer's chains, and a group's face its
/// members', each a peer of the face keyed by its row in the group's dispatcher
/// (`multicast_chain_key`), staged in the session's chain buffers under the session's one bound
/// as a link's are. So a build that joins groups keys every face's chains by peer, a link's face
/// holding its one peer's chains under no key (`FacePeers`), and one that joins none keys a chain
/// by its channel alone. Where the faces' links run as tasks of one set (`wz_round`), they share
/// the session's one Router, which keys each chain by its peer once the session takes faces
/// beside the dial role's (`listen`); a group's chains lie there in the group's own Router, never
/// in these.
#[cfg(all(wz_round, feature = "listen"))]
type RouterPeers = ManyPeers;
#[cfg(all(not(wz_round), feature = "group"))]
type RouterPeers = FacePeers;
#[cfg(not(any(
    all(wz_round, feature = "listen"),
    all(not(wz_round), feature = "group")
)))]
type RouterPeers = OnePeer;

// A Router each face holds alone keys its chains by peer exactly where a face may be a group's,
// whose members are its peers.
#[cfg(all(not(wz_round), feature = "group"))]
const _: () = assert!(<RouterPeers as ChainPeers>::KEYED);
#[cfg(all(not(wz_round), not(feature = "group")))]
const _: () = assert!(!<RouterPeers as ChainPeers>::KEYED);
// And it is one link's alone wherever its face is a link's: the link's receive reads no zid for a
// chain, and a lost link's chains are those of the empty key (`DirectIo::lose`).
#[cfg(not(wz_round))]
const _: () = assert!(!<RouterPeers as ChainPeers>::LINK_KEYED);

/// A reassembly Router of the session, holding the chains of the peers `RouterPeers` says, staged
/// as the storage of the session's tables stages them (`ChainStore`).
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
fn chain_router(policy: &SessionPolicy, chains: &ChainSource) -> SessionReassembly {
    session_reassembly(policy, <crate::StatePolicy as ChainStore>::chains(chains))
}

/// The handle on the place the session lends its reassembly Router in to its links' receives for
/// the length of each pass of its tasks: a cell in the session's arena (`StepPlaces`).
type RouterPlace = PlacedRef<LendCell<SessionReassembly>>;

/// The bytes of the place the session lends its registry in ([`RegistryLend`]): a pointer to the
/// session's state, whose bytes no engine's record of a face changes (`StepPlaces::placed_in`
/// holds the build's record to it).
#[cfg(all(wz_lent, wz_round))]
pub(crate) const REGISTRY_LEND_BYTES: usize = core::mem::size_of::<LendCell<Registered<()>>>();

/// The bytes of the place the session lends its reassembly Router in ([`RouterPlace`]).
#[cfg(wz_lent)]
pub(crate) const ROUTER_LEND_BYTES: usize = core::mem::size_of::<LendCell<SessionReassembly>>();

/// The places the session lends its registry and its reassembly Router in for a pass of its
/// tasks, each in the session's arena, or in its region where the build fixes its shape
/// (`StatePlaces::steps`), and reached through handles that count nothing: owned by [`Core`],
/// after every holder of a handle of them. `Rec` is the engine's record of each face, which the
/// registry's table of faces holds.
struct StepPlaces<Rec: 'static> {
    #[cfg(wz_round)]
    registry: Placed<LendCell<Registered<Rec>>>,
    router: Placed<LendCell<SessionReassembly>>,
    /// A form that lends no link the registry keeps nothing of the record.
    #[cfg(not(wz_round))]
    record: core::marker::PhantomData<fn() -> Rec>,
}

impl<Rec: 'static> StepPlaces<Rec> {
    /// Both places, nothing lent in either, placed in `arena`. Refused past what it has left.
    #[cfg(wz_lent)]
    fn placed_in(arena: &mut Arena) -> Result<Self, LendRefused> {
        // The plan lays the registry's place out at the bytes of a lend of no record.
        #[cfg(wz_round)]
        const {
            assert!(core::mem::size_of::<LendCell<Registered<Rec>>>() == REGISTRY_LEND_BYTES)
        };
        Ok(Self {
            #[cfg(wz_round)]
            registry: arena.place(core::cell::Cell::new(None))?,
            router: arena.place(core::cell::Cell::new(None))?,
            #[cfg(not(wz_round))]
            record: core::marker::PhantomData,
        })
    }
}

/// The session's state, held: what [`CoopEngine::live`] hands a caller that may act on it. As it
/// lets go, the round of deliveries it wrote is sealed (`Round::seal`), so what the session wrote
/// under its lock is handed out by the delivery that follows; a build that puts nothing in the
/// round (`wz_round`) seals none.
struct LiveCore<'a, L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// Let go in the hold's own drop, after the seal, so that no caller holds a copy of the lock's
    /// release beside the call to it.
    core: core::mem::ManuallyDrop<CoreGuard<'a, L, C>>,
    #[cfg(wz_round)]
    lane: &'a Round,
}

impl<'a, L: CoopLinks + 'static, C: ClockSource + 'static> LiveCore<'a, L, C> {
    /// The hold `core`, a take of the session's lock its maker made itself, as an operation's
    /// hold: a group's step hands the hold it is made under to a member's Push. A build that
    /// keeps the round seals it at each hold's end and makes its holds by `CoopEngine::live`.
    #[cfg(all(not(wz_round), feature = "group", feature = "threads"))]
    fn of(core: CoreGuard<'a, L, C>) -> Self {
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

impl<L: CoopLinks + 'static, C: ClockSource + 'static> Deref for LiveCore<'_, L, C> {
    type Target = Confined<Core<L, C>>;

    fn deref(&self) -> &Confined<Core<L, C>> {
        &self.core
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> DerefMut for LiveCore<'_, L, C> {
    fn deref_mut(&mut self) -> &mut Confined<Core<L, C>> {
        &mut self.core
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> Drop for LiveCore<'_, L, C> {
    // Out of line, as `CoopEngine::live` is: every operation lets the session go through it, the
    // round sealed and the lock let go in this one body.
    #[inline(never)]
    fn drop(&mut self) {
        #[cfg(wz_round)]
        // SAFETY: the session's lock is held: `core` is let go below, after the seal.
        unsafe {
            self.lane.seal()
        };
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
/// ([`CoopEngine::arm_program_reader`], [`CoopEngine::run_program_reader`],
/// [`CoopEngine::cancel_program_reader`]).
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
pub(crate) struct ReaderBody<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> {
    engine: EngineHold<CoopEngine<L, C>>,
    run: usize,
}

#[cfg(feature = "threads")]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> ReaderBody<L, C> {
    /// Step the session until the task is told to stop or the session ends.
    pub(crate) fn run(self) {
        // Each step blocks in the read of the session's links, so the loop waits there and spins
        // nowhere; it ends once the engine starts another run or the session's read fails.
        while self.engine.reader_run.load(Ordering::Acquire) == self.run {
            #[cfg(wz_round)]
            let read = self.engine.read(false);
            // A read task's read is no callback's: a face another thread's read holds is waited
            // behind, not read as nothing (`direct`).
            #[cfg(not(wz_round))]
            let read = self.engine.read_on_task();
            if read.is_err() {
                break;
            }
        }
    }
}

/// What a move of the links left settled ([`Core::move_links`]): every face up or waiting for a
/// time, no port to ask and no group. The links are moved again once a face's link ended, a face
/// or a port was changed through the faces' table (`moves`, its count after the move), or a face
/// is due (`due_us`, the earliest of a replay's next turn and a wait to dial again).
#[cfg(wz_round)]
#[derive(Clone, Copy)]
struct LinksSettled {
    moves: u32,
    due_us: u64,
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
/// asked). The rest of what the due is read off (the session's wake, a clock the program moves,
/// the epoch) is fixed at the open. Equal at two holds, the due read at the first is the due at the
/// second (`Core::left_due_ms`).
#[cfg(all(
    not(wz_round),
    feature = "threads",
    any(feature = "listen", feature = "group")
))]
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
}

/// The session's state under its one lock, in the layers that own it: the driver's tasks, clock,
/// policy and arena stay here beside the ABI's places, what the links carry is the transport's
/// ([`TransportState`]) and what the session declared and asked is the session's
/// ([`SessionState`]). Each layer is reached through its own field, so it moves out whole.
struct Core<L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// The session's tasks, and the runtime their cells and timers lie in, which the set holds.
    local: CoopLocalSet<C>,
    clock: C,
    /// What the session's links carry: the links, their cells and reassembly, and what each
    /// handshake announces. Dropped before `session`, so a link is let go of before the tables
    /// and keys its declarations name.
    transport: TransportState<L, C>,
    /// What the session declared and asked, and the round its deliveries go through.
    session: SessionState<FaceRec<C, L>>,
    /// Where the session's registry is lent to the dispatch of its links and groups for the length
    /// of a pass of its tasks: the one way a task reaches it.
    #[cfg(wz_round)]
    registry_lend: RegistryLend<FaceRec<C, L>>,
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
    /// The session's wake, made by the links' stack at the open, which every read waits on beside
    /// its links: a get asked from another thread that lowered the bookkeeping's due wakes it
    /// (`Ledger::owe_leg_due`, in a build with `threads` and `query`), and so does the program's
    /// word that the clock moved on (`CoopConfig::clock_moves`). None on a stack that makes no
    /// wake, and in a build with neither where the clock moves by itself. Held for the session: a
    /// wait names it by value.
    #[cfg(any(feature = "time-base", all(feature = "threads", feature = "query")))]
    wake: Option<StackWake>,
    /// The pool of the links' receive buffers, which a Push read where its frame lies is found in,
    /// so a subscriber that keeps its payload takes a share of the buffer (`Core::payload_cell`).
    /// None where the links take their buffers on use. Held only by the form that hands a lent
    /// Push to its subscribers one at a time (`pinned`), the one that names the buffer.
    #[cfg(all(not(wz_round), not(wz_on_use)))]
    rx_shares: Option<wz_session_core::byte_cells::CountedByteCells<crate::arena::LinkCellFlag>>,
    /// The session's one entropy source, which every draw of the session goes through: its zid,
    /// the cookie key of each dial and, through each link's handshake binding (a handle on it,
    /// cloned per link), the cookie nonce and challenges of each handshake it accepts.
    entropy: SessionEntropy<SharedCount>,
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
    /// Whether the program's batch window is open (`zp_batch_start` until `zp_batch_stop`),
    /// written under the session's lock by [`SessionEngine::batch_all`]: a link brought up while
    /// it is opens its own window first, as zenoh-pico's window is its transport's, through which
    /// every peer the transport takes later sends
    /// (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @ `uint8_t _batch_state;`).
    #[cfg(wz_round)]
    batching: bool,
    /// What the joins of the groups had received when they were replaced by a join again or let go
    /// of at the close (`resource-snapshot`), so the session's reading never falls when one ends.
    #[cfg(all(feature = "resource-snapshot", feature = "group"))]
    retired_groups: wz_session_core::resource_snapshot::BuildReceiveLedger,
    /// The pace every join of a group waits with (its tasks, its clock, its stack's waits), made
    /// once at the open: each join holds a count of it.
    #[cfg(feature = "group")]
    group_pace: alloc::rc::Rc<dyn group::Pace>,
    /// The links as the last move left them, when it left them settled ([`Self::move_links`]).
    #[cfg(wz_round)]
    links_settled: Option<LinksSettled>,
    /// When the step's bookkeeping is owed next ([`Self::owes_bookkeeping`]).
    ledger: Ledger,
    /// What the write filters' verdicts were last published at ([`Self::publish_verdicts`]),
    /// `None` before the first and after a filter's plain way was kept: a hold that moved none
    /// of it publishes nothing.
    verdicts_at: core::cell::Cell<Option<VerdictInputs>>,
    /// Where the endpoints the session dials besides its dial role's settled one stand
    /// ([`DialSet::Every`]).
    #[cfg(feature = "listen")]
    besides: faces_added::Besides,
    /// The session's own due as the last hold that read it left it, with what it was read off
    /// (`Self::left_due_ms`): a hold that changed none of that leaves the same due unread again.
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    due_left: core::cell::Cell<Option<(DueInputs, u64)>>,
    /// How often the session's own due was read (`Self::quiet_due_ms`), which the tests count.
    #[cfg(all(
        test,
        all(
            not(wz_round),
            feature = "threads",
            any(feature = "listen", feature = "group")
        )
    ))]
    due_readings: core::cell::Cell<usize>,
    /// How often the step's bookkeeping ran (`CoopEngine::service`), which the tests count.
    #[cfg(test)]
    services: core::cell::Cell<usize>,
    /// How often a read's wait and its step read the session's clock ([`Self::now_us`]), which the
    /// tests count.
    #[cfg(test)]
    clock_reads: core::cell::Cell<usize>,
    /// How often the links were moved on, which the tests count: each pass over the faces
    /// (`poll_links`), or each look at the life of the one link a read steps itself (`direct`).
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
    /// How many steps in a row read a group's datagram and moved nothing, up to
    /// the deploy `GROUP_READS_PER_MOVE` limit (`CoopEngine::step`).
    #[cfg(all(feature = "group", wz_round))]
    group_reads: usize,
    /// How many places for a group's session the rows of the read slots' table made
    /// (`CoopEngine::group_turn`), which a test of a group of one thread joined again counts.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        not(feature = "threads")
    ))]
    group_places_made: usize,
    /// How often a pass of the session's tasks read the clock to wake its timers
    /// ([`Self::run_tasks`]), which the tests count. Kept where the tests that read it build
    /// (`std`): a build whose read steps its one link itself makes no pass to read it otherwise.
    #[cfg(all(test, feature = "std"))]
    task_clock_reads: core::cell::Cell<usize>,
    /// The periodic jobs the program started on the session ([`wz_capi_port::Tickers::start_ticker`]).
    #[cfg(feature = "ticker")]
    tickers: Tickers,
    /// The time the session measures on: each link's actions and task are given it, so what one
    /// link sets a deadline by and another reads it by (the Router's chains among them) are on one
    /// epoch, whenever each link came up.
    session_time: CoopTime<C>,
    /// The places the ABI keeps its objects of the session's entities in, lent from the arena at
    /// the open ([`HeldPlaces`]), or each taken of the allocator as it is claimed where the tables
    /// take their memory on use, and to the ABI under this lock ([`PlaceLender::claim_place`]).
    places: EntityPlaces,
    /// The allocation of the place of the ABI's handle where the tables take their memory on use:
    /// it stands while the engine does, as the arena's place does. Held for its drop alone.
    #[cfg(wz_on_use)]
    _handle: Option<OwnHandle>,
    /// The places the session lends its registry and its Router in for a pass of its tasks: after
    /// every holder of a handle of them (the transport, the tasks, `registry_lend`). Held for its
    /// owner's drop alone: the session reaches the places through those handles.
    _steps: StepPlaces<FaceRec<C, L>>,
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
    /// The gates of the session's gate table where the tables take their memory on use
    /// (`TransportState::row_gates`): a field after the transport's and the state's, so every
    /// link that holds a place on a gate goes before them.
    #[cfg(all(wz_round, wz_on_use))]
    _row_gates: wz_session_core::row_link::HeapGates<
        <SessionLock as wz_runtime_coop::sync::LockKind>::Word,
    >,
    /// What the Routers of the faces past the dial role's stage their chains as: where the tables
    /// take their memory on use, a face's read slot is made at its place's first face or its
    /// group's join (`direct`'s `make_face_row`), its Router over this, as the open made every
    /// face's Router over the chains in a build that lends the slots.
    #[cfg(all(wz_on_use, any(feature = "listen", feature = "group"), not(wz_round)))]
    face_chains: ChainSource,
    /// The state the places of the session's own values and its keys lie in (`StateHold`): the
    /// region, which holds its registry too (`crate::region`), or the session's own state where
    /// its tables take their memory on use. After the session's state, whose handle of the registry
    /// drops it in place, and every table that keeps a key in it. Held for its owner's drop alone:
    /// the session reaches the state through those handles.
    #[cfg(not(wz_lent))]
    _state: StateHold<FaceRec<C, L>>,
    /// The memory the open reserved for what the session's limits size (`crate::arena`). Last,
    /// so every table lent from it is dropped before it gives its memory back. None where the
    /// tables take their memory on use.
    #[cfg(not(wz_on_use))]
    arena: SessionArena,
}

/// The session's part of [`Core`]: the tables of what it declared and asked, over every link, in
/// the parts this engine keeps ([`CoopSession`]).
type SessionState<Rec> = wz_session_core::session_state::SessionState<CoopSession<Rec>>;

/// The engine's record of each face as the face's place of the session's table of faces holds it
/// beside the face's row (`SessionParts::Faces`): the face's link and its dial's row, or none
/// while the place holds a row and no face.
type FaceRec<C, L> =
    wz_runtime_coop::faces::TablePlace<Face<C, L>, <L as SessionLinks<LinkCount>>::Dial>;

/// Each face's node, read off what its link said of its peer as it came up (`Face::facts`): what
/// a write filter addressed to one node counts the faces by (`Core::peers`).
#[cfg(feature = "publish-target")]
impl<C: ClockSource + 'static, L: CoopLinks + 'static> registry::FaceNodes
    for FaceTable<FaceRec<C, L>>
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
#[cfg(all(feature = "link-peer", not(wz_round)))]
fn link_peer_of<C: ClockSource + 'static, L: CoopLinks + 'static>(
    faces: &FaceTable<FaceRec<C, L>>,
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
struct CoopSession<Rec>(
    core::convert::Infallible,
    core::marker::PhantomData<fn() -> Rec>,
);

impl<Rec: 'static> SessionParts for CoopSession<Rec> {
    type App = AppStore;
    type Faces = FaceTable<Rec>;
    type Departed = registry::Departed;
    type Callbacks = CoopRows;
    type Storage = RowPolicy;
    type Keys = KeyStore;
    /// Where a face coming up or going down is reported (`connectivity`).
    #[cfg(feature = "connectivity")]
    type Watchers = Placed<FacePlane>;
    #[cfg(not(feature = "connectivity"))]
    type Watchers = ();
    type DeclWatches = DeclWatchesOf;
    type Delivery = RoundDelivery;
    /// The tables hold each plane's write filters to its own bound: nothing is kept apart.
    type Entities = ();
    #[cfg(feature = "queryable")]
    type Queryables = Placed<QueryPlane>;
    #[cfg(not(feature = "queryable"))]
    type Queryables = ();
    /// A get is a row of the session's tables; the legs it is asked by on each face are kept apart.
    type Gets = GetsStore;
    /// Asked by every link's gate before it reads a record (`crate::round::RoundGate`): owned
    /// here, in the session's arena, and reached by the gates through handles of it.
    #[cfg(wz_round)]
    type Lane = Placed<Round>;
    /// A build that puts nothing in the round (`wz_round`) places none, and its gates ask none.
    #[cfg(not(wz_round))]
    type Lane = ();
    #[cfg(feature = "shared-key-ids")]
    type KeyIds = Option<SharedKeyIds>;
    #[cfg(not(feature = "shared-key-ids"))]
    type KeyIds = ();
    #[cfg(feature = "local-queryable")]
    type LocalRequests = LocalRequests;
    #[cfg(not(feature = "local-queryable"))]
    type LocalRequests = ();

    fn tables(app: &AppStore) -> &CoopTables {
        tables(app)
    }

    fn tables_mut(app: &mut AppStore) -> &mut CoopTables {
        tables_mut(app)
    }
}

/// One face of the session as its link machine keeps it: the link it holds and where the telling of
/// the session's declarations to that link's peer stands (`replay`). Its row of the session core
/// lies in the session's table of faces at the same place (`registry::FaceTable`).
struct Face<C: ClockSource + 'static, L: CoopLinks + 'static> {
    link: Link<FaceLink<C, L>, L::Dial>,
    replay: Replay,
    /// What the link said of its peer when it came up, while it is up (`bring_up`).
    facts: Option<UpFacts>,
    /// Why the last endpoint the face's life tried came to no link, the endpoint named by its row:
    /// what the session ends with when the life ends it. Kept with the life, under the session's
    /// lock; a build whose links are tasks keeps the refusal its pass ends with apart (`RoundIo`).
    #[cfg(not(wz_round))]
    refusal: Option<TransportRefusal>,
    /// Whether the life brought the link up since the read last told it the replay's first turn
    /// (`CoopEngine::turn_replay`).
    #[cfg(not(wz_round))]
    brought_up: bool,
    /// The link the face's last dial made until its handshake is begun, with what the dial named
    /// of the endpoint it reached beside its life's row: nothing in a build without `listen`,
    /// whose endpoint is the life's row alone. Let go of with the face's links
    /// (`Core::end_links`) or with the record.
    #[cfg(not(wz_round))]
    opened: Option<(OpenedLink<L::Pump, LinkCount>, DialNamed)>,
    /// Whether the link in `opened` is owed its handshake: its placing found the last link's
    /// actions still placed in the row, held by parts the face's send place is owed a change of,
    /// and the look after the place is paid begins it (`CoopEngine::look_input`).
    #[cfg(all(not(wz_round), feature = "threads"))]
    handshake_owed: bool,
    /// The names of the ends of the face's link its rows name, the face's table of texts: taken
    /// from its facts as its link comes up, and kept with the face's place, so a departure untold
    /// is told with the names its row names (`told`).
    #[cfg(feature = "connectivity")]
    names: EndNames,
    /// What the end of the face's link would owe if it were let go of inside its own task's pass,
    /// paid after each pass (`run_tasks_at`): declared after the link, so it outlives the end
    /// that may write it.
    #[cfg(wz_round)]
    owed: wz_runtime_coop::faces::OwedSlot<RoundOwners<C, SinkOf<L>>>,
}

impl<C: ClockSource + 'static, L: CoopLinks + 'static> Face<C, L> {
    /// Build the record of a face that holds `link` in `place`, which is overwritten without
    /// dropping what it held, and lend it: nothing told of its link yet. The face's row is made
    /// apart, at the same place of the session's table of faces (`registry::make_place`).
    ///
    /// # Safety
    /// Nothing else reaches `place`.
    unsafe fn build_in(
        place: &mut core::mem::MaybeUninit<Self>,
        link: Link<FaceLink<C, L>, L::Dial>,
    ) -> &mut Self {
        let at = place.as_mut_ptr();
        // A field added to the face and not written below would be read uninitialised. This names
        // every field with no `..`, so adding one without naming it here (and so without writing
        // it below) does not compile.
        let _every_field_is_written = |face: &Self| {
            let Self {
                link: _,
                replay: _,
                facts: _,
                #[cfg(not(wz_round))]
                    refusal: _,
                #[cfg(not(wz_round))]
                    brought_up: _,
                #[cfg(not(wz_round))]
                    opened: _,
                #[cfg(all(not(wz_round), feature = "threads"))]
                    handshake_owed: _,
                #[cfg(feature = "connectivity")]
                    names: _,
                #[cfg(wz_round)]
                    owed: _,
            } = face;
        };
        // SAFETY: `at` is valid for writes of a `Self`, and each field is written once through a
        // pointer to it. The list above names every field, so the face is whole when it is lent,
        // for as long as `place` is.
        unsafe {
            core::ptr::addr_of_mut!((*at).link).write(link);
            core::ptr::addr_of_mut!((*at).replay).write(Replay::idle());
            core::ptr::addr_of_mut!((*at).facts).write(None);
            #[cfg(not(wz_round))]
            core::ptr::addr_of_mut!((*at).refusal).write(None);
            #[cfg(not(wz_round))]
            core::ptr::addr_of_mut!((*at).brought_up).write(false);
            #[cfg(not(wz_round))]
            core::ptr::addr_of_mut!((*at).opened).write(None);
            #[cfg(all(not(wz_round), feature = "threads"))]
            core::ptr::addr_of_mut!((*at).handshake_owed).write(false);
            #[cfg(wz_round)]
            core::ptr::addr_of_mut!((*at).owed).write(wz_runtime_coop::faces::OwedSlot::new());
            #[cfg(feature = "connectivity")]
            core::ptr::addr_of_mut!((*at).names).write(EndNames::default());
            &mut *at
        }
    }

    /// Let go of the link the face's last dial made, with any handshake owed it.
    #[cfg(not(wz_round))]
    fn let_go_opened(&mut self) {
        self.opened = None;
        #[cfg(feature = "threads")]
        {
            self.handshake_owed = false;
        }
    }

    /// What the face's link said of its peer when it came up, while the link is up and its
    /// session stands: what is read of a face that stands. The record holds the link's session
    /// here, under the session's lock with the reader, so whether it stands is read off it as it
    /// is asked, and no pass of the links' tasks walks the faces to mark it.
    #[cfg(wz_round)]
    fn facts(&self, row: &registry::RowHold) -> Option<&UpFacts> {
        let wire = self.up(row)?;
        self.facts.as_ref()?.standing_while(wire.established())
    }

    /// What the face's link said of its peer when it came up, while the link is up and its
    /// session stands: what is read of a face that stands. The read that steps the one link
    /// itself marks a session it saw end as it looks (`Core::end_closed_facts`), as the session
    /// lies in a place that read may hold.
    #[cfg(not(wz_round))]
    fn facts(&self, row: &registry::RowHold) -> Option<&UpFacts> {
        self.facts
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
    /// Whether the link's peer and this session meet as the peer hat's two north-bound peers
    /// (`SessionLinkActions::meets_remote_as_peer_hat`), `None` for a peer whose role never
    /// arrived: what decides whether the link's replay is ended with the `DeclareFinal` of the
    /// initial interest, which a build that listens or answers Interests sends, and whether the
    /// peer's own initial declarations end with one (`wz_capi_port::LinkFacts::synced`).
    #[cfg(any(wz_interest_answer, feature = "listen", feature = "link-facts"))]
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
    /// What `session`, whose handshake completed, says of its peer, read in place: the record
    /// holds the session itself where each link runs as a task.
    #[cfg(wz_round)]
    fn of<C: ClockSource + 'static, D: ?Sized + DynSink>(session: &LinkSession<C, D>) -> Self {
        let facts = Self::of_actions(&*session.actions);
        #[cfg(feature = "queryable")]
        {
            facts.under(session.generation)
        }
        #[cfg(not(feature = "queryable"))]
        {
            facts
        }
    }

    /// What `actions`, a link's whose handshake completed, say of its peer, through whichever
    /// handle on them the caller holds; the link's generation is the caller's to add
    /// (`Self::under`).
    fn of_actions<C: ClockSource + 'static, D: ?Sized + DynSink>(
        actions: &LinkActions<C, D>,
    ) -> Self {
        #[cfg(feature = "connectivity")]
        let mut names = EndNames::default();
        #[cfg(feature = "connectivity")]
        let row = FaceLinkRow::first_of_actions(actions, &mut names);
        Self {
            peer: actions.peer_session_zid(),
            whatami: actions.peer_whatami_wire(),
            #[cfg(any(wz_interest_answer, feature = "listen", feature = "link-facts"))]
            peer_hat: actions.meets_remote_as_peer_hat(),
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

    /// [`Self::standing`], for a link whose session is `established` as it is read.
    #[cfg(wz_round)]
    fn standing_while(&self, established: bool) -> Option<&Self> {
        self.standing().filter(|_| established)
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

impl<C: ClockSource + 'static, L: CoopLinks + 'static> FaceRecord<LinkCount> for Face<C, L> {
    type Wire = FaceLink<C, L>;
    type Pump = L::Pump;
    type Dial = L::Dial;
    type Row = registry::RowHold;
    type Told = registry::Told;

    fn id(&self, row: &registry::RowHold) -> Option<FaceId> {
        Some(row.id)
    }

    fn link(&self) -> &Link<FaceLink<C, L>, L::Dial> {
        &self.link
    }

    fn link_mut(&mut self) -> &mut Link<FaceLink<C, L>, L::Dial> {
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

#[cfg(feature = "group")]
impl<C: ClockSource + 'static, L: CoopLinks + 'static> Face<C, L> {
    /// Build in `place` the record of a group's face: no link of the faces'. Its row's life is a
    /// taken face's over no endpoint, `Idle` for as long as the record stands, since no step gives
    /// it an input (`TransportState::face_step`). The group is held apart from the record, in its
    /// row of the table of groups (`group::GroupTable::hold`).
    ///
    /// # Safety
    /// As [`Self::build_in`]'s.
    unsafe fn group_in(place: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        // SAFETY: the caller's contract.
        unsafe { Self::build_in(place, Link::Idle) }
    }
}

// Its one caller adds a face taken beside the dial role's (`faces_added`).
#[cfg(feature = "listen")]
impl<C: ClockSource + 'static, L: CoopLinks> Face<C, L> {
    /// Build the record of the face that holds `link` in `place`, the free place of the faces'
    /// table it keeps ([`VacantPlace::fill`]), and lend it, as `Self::build_in` builds a face.
    ///
    /// # Safety
    /// As [`Self::build_in`]'s.
    ///
    /// [`VacantPlace::fill`]: wz_runtime_coop::faces::VacantPlace::fill
    unsafe fn make_in(
        place: &mut core::mem::MaybeUninit<Self>,
        link: Link<FaceLink<C, L>, L::Dial>,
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
    }
}

/// One link's half of the session: the actions that send over it. The task that runs the link,
/// the link itself and its owner's waits for it are the driver's (`Wire`).
struct LinkSession<C: ClockSource + 'static, D: ?Sized + DynSink> {
    actions: LinkHandle<C, D>,
    /// The link's gates, whose admission is granted when the face is brought up (`bring_up`);
    /// until then the link gives the session nothing past its handshake, so the watchers hear the
    /// face come up before anything its link carried. A session of several links tells them what
    /// each wait found in the link's stack (`input_seen`).
    #[cfg(all(any(feature = "listen", feature = "group"), wz_round))]
    gate: HeldGate<C, D>,
    /// The link's generation, which the queries it carries are answered under (`query`). Read
    /// where the link's session is read in place (`UpFacts::of`); the read that steps it itself
    /// reads its records' (`direct`).
    #[cfg(all(feature = "queryable", wz_round))]
    generation: u64,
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

    fn end(&self) {
        self.actions.send_close_with_reason(CloseReason::Generic);
    }

    fn close_reason(&self) -> Option<CloseReason> {
        self.actions.close_reason()
    }

    fn end_cause(&self) -> wz_session_core::link::LinkCause {
        self.actions.end_cause()
    }

    // What a wait found is the round's to know, which steps the links as tasks of one set: a read
    // that steps each face where it lies reads what it waited for at once.
    #[cfg(all(any(feature = "listen", feature = "group"), wz_round))]
    fn input_seen(&self, ready: bool) {
        self.gate.input_seen(ready);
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
#[cfg(not(wz_round))]
type Wire<C, D> = wz_runtime_coop::faces::Wire<LinkSession<C, D>, FaceEnd, LinkCount>;
/// See the read's form; a link that runs as a task ends with its task, which its end owns the
/// link and its gates beyond (`RoundEnd`).
#[cfg(wz_round)]
type Wire<C, D> = wz_runtime_coop::faces::Wire<LinkSession<C, D>, RoundEnd<C, D>, LinkCount>;

/// What the end of a link that runs as a task owns, dropped in this order after the task: what
/// keeps its gates' cell (`GateKeeper`), as the gates read the link, then the link's hold, its
/// owner with the gate its actions send through.
#[cfg(wz_round)]
type RoundOwners<C, D> = (
    GateKeeper<C, D>,
    wz_runtime_coop::session_runtime::GatedHold<
        D,
        LinkCount,
        <SessionLock as wz_runtime_coop::sync::LockKind>::Word,
    >,
);

/// The end of a link that runs as a task: its task, ended before what it owns goes
/// (`HeldTaskEnd`).
#[cfg(wz_round)]
type RoundEnd<C, D> = wz_runtime_coop::faces::HeldTaskEnd<RoundOwners<C, D>>;

/// [`Wire`] of a link of the stack `L`.
type WireOf<C, L> = Wire<C, SinkOf<L>>;

/// [`LinkTx`] of the links of the stack `L`.
type LinkTxOf<'a, C, L> = LinkTx<'a, C, SinkOf<L>>;

/// Hand `tell` the send part of `group` as `tx`, what an operation holds of the faces' places,
/// reaches it where the read steps each face itself: through the group's row's send place
/// (`direct::FaceTx::tell_group`), behind the hold's table of the faces it keeps, which names no
/// stack's type.
#[cfg(all(feature = "group", not(wz_round)))]
fn through_group<L: CoopLinks + 'static, C: ClockSource + 'static>(
    group: &GroupFace<SinkOf<L>, C, GroupOf<L>>,
    tx: LinkTxOf<'_, C, L>,
    tell: impl FnOnce(&dyn group::GroupPush),
) {
    tx.tell_group(group.at(), tell);
}

/// Hand `tell` the send part of `group` where each face's session is a task, which keeps no
/// row's place: as the group's join holds it, of its own type.
#[cfg(all(feature = "group", wz_round))]
fn through_group<L: CoopLinks + 'static, C: ClockSource + 'static>(
    group: &GroupFace<SinkOf<L>, C, GroupOf<L>>,
    tx: LinkTxOf<'_, C, L>,
    tell: impl FnOnce(&group::GroupTx<SinkOf<L>, C, GroupOf<L>>),
) {
    let _ = tx;
    tell(&group.send_tx());
}

/// What an operation that holds a face's send place sends through under the session's lock,
/// taken inside that place (`CoopEngine::live_on_link`): the face held and its wire, while the
/// place holds one; every other face is reached by a try of its own place.
#[cfg(not(wz_round))]
type LinkTx<'a, C, D> = direct::FaceTx<'a, C, D>;

/// What an operation sends through where each face's record holds its link: nothing beside the
/// record, which the session's lock alone reaches. That form goes with the record that holds a
/// link, and this with it.
#[cfg(wz_round)]
type LinkTx<'a, C, D> = core::marker::PhantomData<&'a Wire<C, D>>;

/// What a face holds of its link while the link is up or in its handshake: the link's session
/// itself where each link runs as a task, or a handle on the face's place that holds the session
/// apart from the session's state where the read steps the one link itself (`direct`). Every
/// send of the session on a face lends the link's session through it (`send_on`).
trait HeldLink<C: ClockSource + 'static>: CoopLinks {
    /// The link as the face holds it.
    type Wire: LendsSession<Session = LinkSession<C, SinkOf<Self>>>;
}

impl<C: ClockSource + 'static, L: CoopLinks + 'static> HeldLink<C> for L {
    #[cfg(wz_round)]
    type Wire = WireOf<C, L>;
    #[cfg(not(wz_round))]
    type Wire = direct::DirectWire<L, C>;
}

/// The link a face of a session over `L` holds (`HeldLink`).
type FaceLink<C, L> = <L as HeldLink<C>>::Wire;

/// A lend of a face's link that found it held. Never so where the read steps the faces itself: an
/// operation holds the place of every face that is up before the session's lock, walking the faces
/// again when one came up between its walk and its take of the lock
/// (`CoopEngine::live_on_link`), and no face comes up while it holds the lock, so it sends on no
/// face it tries; where the faces share the session's lock as their one place
/// (`wz_one_send_place`), it tries every face's place on the one thread of the form, which holds
/// none of them while it holds the session. A debug build of either fails on it; a release build
/// owes the send's debt, as any other form does.
#[inline(always)]
fn found_held<U>(lent: &Lend<U>) {
    #[cfg(not(wz_round))]
    debug_assert!(
        !matches!(lent, Lend::Held),
        "a send on a face's link found it held"
    );
    #[cfg(wz_round)]
    let _ = lent;
}

/// Send `send` over the link `wire` holds, where each face's record holds its link: the link's
/// session is lent to it in place, under the session's lock with the caller
/// ([`LendsSession::try_session`]). `send` reads the session's state it was made under, its
/// tables among them, on the calling thread the lend runs it on, and keeps no handle on a cell of
/// the link or of the session, so it is carried into the lend as that thread's own
/// (`OnThisThread`). `Some` with whether the link took it; `None` while the link holds no
/// session. A step of the link that answers yes or no (a batch's, or how the link names a key) is
/// lent through it too.
// Out of line and over `dyn`: one body lends a link for every send of the session.
#[inline(never)]
fn send_on<C: ClockSource + 'static, D: ?Sized + DynSink>(
    wire: &impl LendsSession<Session = LinkSession<C, D>>,
    send: &dyn SendTo<C, D>,
) -> Option<bool> {
    let send = OnThisThread(send);
    let lent = wire.try_session(move |session| send.get().send_to(&session.actions));
    found_held(&lent);
    match lent {
        Lend::Lent(took) => Some(took),
        Lend::Held | Lend::Empty => None,
    }
}

/// How the session of a face's link ends where the read steps the one link itself: as the read's
/// last step of it said (`direct`). A link that runs as a task ends with it (`RoundEnd`).
#[cfg(not(wz_round))]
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

#[cfg(all(feature = "advanced", feature = "liveliness"))]
impl PlainShown for column::TiedShown {}

/// What a liveliness subscriber's callback is shown: where the build holds columns, the hold of the
/// column its row is tied to as a side row ([`wz_capi_port::SessionEngine::tie_to_column`]).
#[cfg(all(feature = "advanced", feature = "liveliness"))]
pub(crate) type LivelinessShown = column::TiedShown;
/// A build without columns shows a liveliness subscriber's callback nothing.
#[cfg(all(not(feature = "advanced"), feature = "liveliness"))]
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
pub(crate) type SubscriberRow = LatchedRow<SubscriberSink, SubscriberShown>;

impl SubscriberRow {
    /// A subscriber keeping `anchor`, handing what it hears to `sink`, the timestamp shown when
    /// `expose`.
    // Out of line: measured smaller apart from the declaration that builds the row.
    #[inline(never)]
    pub(crate) fn new(anchor: KeyAnchor, sink: SubscriberSink, expose: bool) -> Self {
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
        // A row whose callbacks share a machine is handed its samples by the machine's walk alone,
        // which the column hands on itself.
        #[cfg(feature = "advanced")]
        if let Some(column) = self.column() {
            // SAFETY: no lock of the session is held as a call is made, the column stays attached
            // while its row stands, and the sample is the one the walk handed.
            unsafe { column.hand_out(wz_capi_port::column::Handed::Entry(sample)) };
            return;
        }
        self.sink.call_ref(sample, self.exposes());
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

impl<S, A, K> RowCallback for LatchedRow<S, A, K> {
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
        self.latch.retire()
    }

    #[inline]
    fn drained(&self) -> bool {
        self.latch.drained()
    }
}

/// A call of a subscriber's callback the session began under its lock and a delivery makes after
/// it: where its row lies, and nothing else, since the row whose last call it ends is found by its
/// latch and not by a handle. Neither copied nor dropped unended: each is ended once
/// ([`Self::end`]), or its row would keep its slot for good.
#[must_use = "a call is ended, or its row is never let go of"]
pub(crate) struct SubscriberCall {
    call: RowCall<SubscriberSink, SubscriberShown>,
}

impl SubscriberCall {
    /// `call`, begun on a subscriber's row.
    pub(crate) fn new(call: RowCall<SubscriberSink, SubscriberShown>) -> Self {
        Self { call }
    }

    /// Hand `sample` to the row's callback, unless the subscriber was undeclared since the call
    /// was begun: a call the round or a plane owes is made at a time of its own after the lock that
    /// began it, so an undeclaration made meanwhile says the program wants nothing more of it.
    #[cfg(any(wz_round, feature = "queryable"))]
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
    #[cfg(any(not(wz_round), feature = "local-subscriber"))]
    #[inline]
    pub(crate) fn hand_pinned(&self, sample: &SampleRef<'_>) {
        // SAFETY: the row lies where the call began until its last call ended, and this one has
        // not; nothing writes a row's sink or its timestamp choice after it is declared.
        unsafe { self.call.0.as_ref() }.hand(sample);
    }

    /// Hand on what the machine the row holds as its column staged, unless the subscriber was
    /// undeclared since the call was begun, as a sample is ([`Self::hand`]).
    #[cfg(all(feature = "advanced", wz_round))]
    pub(crate) fn hand_out(&self, out: &wz_capi_port::column::ColumnOut) {
        // SAFETY: the row lies where the call began until its last call ended, and this one has
        // not; nothing writes a row's column after it is attached, before any record is staged.
        let row = unsafe { self.call.0.as_ref() };
        if row.latch.retired() {
            return;
        }
        if let Some(column) = row.column() {
            // SAFETY: no lock of the session is held as a call is made, and `out` was staged by
            // a walk of this column.
            unsafe { column.hand_out(wz_capi_port::column::Handed::Out(out)) };
        }
    }

    /// The row the call was begun on, which stands until the call ends: a pinned call of a row
    /// whose callbacks share a machine is walked through the row's column, not handed the sample.
    #[cfg(all(feature = "advanced", not(wz_round)))]
    pub(crate) fn row(&self) -> &SubscriberRow {
        // SAFETY: the row lies where the call began until its last call ended, and this one has
        // not.
        unsafe { self.call.0.as_ref() }
    }

    /// End the call: `true` when it was the last call of an undeclared subscriber, whose row the
    /// session's walk of its tables then lets go of (`SessionTables::release_drained_subscriber`).
    #[inline]
    pub(crate) fn end(self) -> bool {
        // SAFETY: the row lies where the call began (the tables never move a row, asserted above)
        // and keeps its slot until its last call ended, which this one is not yet; a call ends with
        // no lock held (asserted above).
        unsafe { <SubscriberRow as RowCallback>::end(self.call) }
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
pub(crate) struct RoundDelivery {
    #[cfg(wz_round)]
    round: PlacedRef<Round>,
    /// The session's clock as the step that dispatches now read it under the session's lock, or a
    /// local put where a subscriber's machine is attached ([`Self::columns`]): the time a column
    /// walked at dispatch is walked at.
    #[cfg(all(feature = "advanced", wz_round))]
    now_ms: u64,
    /// How many columns the session's subscribers were given since its open.
    #[cfg(all(feature = "advanced", wz_round))]
    columns: usize,
    #[cfg(feature = "queryable")]
    plane: PlacedRef<QueryPlane>,
    /// What the tests count of the dispatches that borrow the delivery.
    #[cfg(test)]
    counts: registry::DispatchCounts,
}

impl RoundDelivery {
    /// Hold `reply` in the round for the call admission began, under the session's lock: the
    /// round hands it to the get's callback as it is emptied, and ends the call then, or at once
    /// when it refuses the reply.
    #[cfg(all(feature = "query", wz_round))]
    fn offer_reply(
        &self,
        call: Option<GetCall>,
        reply: &dyn wz_session_core::reply_sink::ReplyView,
    ) {
        if let Some(call) = call {
            // SAFETY: a dispatch is made under the session's lock alone.
            unsafe { self.round.offer_reply(call, reply) };
        }
    }
}

// The read that hands each record out as it is read hands every sample out itself, one subscriber
// at a time (`pinned`): only a build whose read runs beside the program's calls offers the round
// a sample.
#[cfg(wz_round)]
impl SampleDelivery<SubscriberRow, SubscriberHandle> for RoundDelivery {
    fn deliver(
        &mut self,
        id: SubscriberHandle,
        row: RowAccess<'_, SubscriberRow>,
        sample: &dyn SampleView,
        turn: FanOut,
    ) {
        self.deliver_ref(id, row, &SampleRef::of(sample), turn);
    }

    fn deliver_ref(
        &mut self,
        _id: SubscriberHandle,
        row: RowAccess<'_, SubscriberRow>,
        sample: &SampleRef<'_>,
        turn: FanOut,
    ) {
        // The row is read where it lies, shared with the calls of it a delivery makes on another
        // thread. One past the most calls one latch counts is handed nothing; an undeclared one is
        // in no lookup, so no dispatch reaches it.
        // A row whose callbacks share a machine is walked through it here, under the lock, and
        // what the walk hands on is held as calls of the row; what the round has no room for is
        // the machine's to keep, and the round is owed it.
        #[cfg(feature = "advanced")]
        if let Some(machine) = row.row().column() {
            // A later row of the fan-out writes the sample's record itself, whatever the walk
            // hands of it.
            if turn.is_first() {
                // SAFETY: as below.
                unsafe { self.round.begin_fan_out() };
            }
            let mut staged = column::RoundStaged::new(&self.round, row.row(), Some(sample));
            // SAFETY: the session's tables are dispatched under the session's lock, which
            // serializes the walks of every column; the column stays attached while its row does.
            unsafe {
                machine.walk(
                    wz_capi_port::column::Entry::Sample(sample),
                    self.now_ms,
                    &mut staged,
                );
            };
            if staged.owed {
                self.round.owe(wz_session_core::round::Owing::Columns, true);
            }
            return;
        }
        let Some(call) = RowCallback::begin(row.row()) else {
            return;
        };
        // SAFETY: the session's tables are dispatched under the session's lock, which only `Core`
        // holds, as the round's writer must.
        unsafe {
            self.round
                .offer_sample_ref(SubscriberCall::new(call), sample, turn.is_first())
        };
    }
}

// The delivery traits are the rows': each names the context its row is told through, here the
// session's round of deliveries and its query plane.
#[cfg(all(feature = "liveliness", wz_round))]
impl
    wz_session_core::declare::liveliness_subscriber::LivelinessDelivered<
        RoundDelivery,
        LivelinessSubscriberHandle,
    > for LivelinessRow
{
    fn tell(
        cx: &mut RoundDelivery,
        id: LivelinessSubscriberHandle,
        row: RowAccess<'_, LivelinessRow>,
        sample: LivelinessSample<'_>,
    ) {
        Self::tell_held(cx, id, row, sample, None);
    }

    fn tell_held(
        cx: &mut RoundDelivery,
        _id: LivelinessSubscriberHandle,
        row: RowAccess<'_, LivelinessRow>,
        sample: LivelinessSample<'_>,
        held: Option<&KeyRef>,
    ) {
        // As a subscriber's sample: the row is read where it lies, and one past the most calls
        // its latch counts is handed nothing.
        let Some(call) = RowCallback::begin(row.row()) else {
            return;
        };
        // SAFETY: the session's tables are dispatched under the session's lock, which only `Core`
        // holds, as the round's writer must.
        unsafe {
            cx.round
                .offer_liveliness(LivelinessCall::new(call), &sample, held)
        };
    }
}

/// A read that steps its one link itself hands each peer token to the liveliness subscribers it
/// reaches itself, one row at a time with the session let go of (`TakenAhead::tokens`), so no
/// plane tells a row a token: the observer's sinks name a delivery all the same.
#[cfg(all(feature = "liveliness", not(wz_round)))]
impl
    wz_session_core::declare::liveliness_subscriber::LivelinessDelivered<
        RoundDelivery,
        LivelinessSubscriberHandle,
    > for LivelinessRow
{
    fn tell(
        _cx: &mut RoundDelivery,
        _id: LivelinessSubscriberHandle,
        _row: RowAccess<'_, LivelinessRow>,
        _sample: LivelinessSample<'_>,
    ) {
    }
}

#[cfg(feature = "queryable")]
impl wz_session_core::query::QueryDelivered<RoundDelivery, QueryableHandle> for QueryableRow {
    fn ask(
        cx: &mut RoundDelivery,
        _id: QueryableHandle,
        row: RowAccess<'_, QueryableRow>,
        query: &ProvenQuery<'_>,
        _responder: &mut QueryResponder<'_>,
    ) {
        // The callback is the program's and never runs under the session's lock: the query is
        // held for it with a call begun on its row, read where it lies, and the replies it makes
        // go out through a responder of the plane's own.
        // SAFETY: the session's tables are dispatched under the session's lock, which only `Core`
        // holds, as the plane's arrival asks.
        #[cfg(wz_round)]
        unsafe {
            cx.plane
                .arrive(&cx.round, || QueryableCall::begin(row.row()), query)
        };
        // A read that steps its one link itself hands each query of the link to the queryables
        // (`queries`), so only the session's own get is asked here, which hands the calls its
        // queryables begin its own view.
        #[cfg(not(wz_round))]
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
    match wz_capi_port::wire_on_link(actions.key_wire_on_link(keyexpr)) {
        Some(made) if made.is_literal() => f(0, Some(keyexpr)),
        Some(made) => {
            let (mapping_id, suffix) = made.names_in(keyexpr);
            f(mapping_id, suffix)
        }
        None => f(abi.0, abi.1),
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
/// not lent. The send through the held place neither waits nor is owed.
#[cfg(not(wz_round))]
fn send_through<L: CoopLinks + 'static, C: ClockSource + 'static>(
    wire: &direct::DirectWire<L, C>,
    tx: LinkTxOf<'_, C, L>,
    send: &dyn SendTo<C, SinkOf<L>>,
) -> Option<bool> {
    match tx.held_wire(wire) {
        Some(held) => held.map(|held| send.send_to(&held.actions)),
        None => send_on(wire, send),
    }
}

/// Send `send` over the link `wire` holds, through the face's record, which the session's lock
/// alone reaches where each record holds its link ([`send_on`]).
#[cfg(wz_round)]
fn send_through<C: ClockSource + 'static, D: ?Sized + DynSink>(
    wire: &impl LendsSession<Session = LinkSession<C, D>>,
    _tx: LinkTx<'_, C, D>,
    send: &dyn SendTo<C, D>,
) -> Option<bool> {
    send_on(wire, send)
}

/// `f` on the actions of the face whose record holds `wire`, reached as [`send_through`]
/// reaches it: what a send reads of the link before it is made (an id the link allocates).
/// `None` while the face's place holds no wire, or is not lent.
#[cfg(all(feature = "liveliness-get", not(wz_round)))]
fn lend_through<L: CoopLinks + 'static, C: ClockSource + 'static, U: Send>(
    wire: &direct::DirectWire<L, C>,
    tx: LinkTxOf<'_, C, L>,
    f: impl FnOnce(&LinkActions<C, SinkOf<L>>) -> U + Send,
) -> Option<U> {
    match tx.held_wire(wire) {
        Some(held) => held.map(|held| f(&*held.actions)),
        None => lend_actions(wire, f),
    }
}

/// `f` on the actions of the link `wire` holds, through the face's record, which the session's
/// lock alone reaches where each record holds its link ([`lend_actions`]).
#[cfg(all(feature = "liveliness-get", wz_round))]
fn lend_through<C: ClockSource + 'static, D: ?Sized + DynSink, U: Send>(
    wire: &impl LendsSession<Session = LinkSession<C, D>>,
    _tx: LinkTx<'_, C, D>,
    f: impl FnOnce(&LinkActions<C, D>) -> U + Send,
) -> Option<U> {
    lend_actions(wire, f)
}

/// What one turn of a get's walk of the faces did, read once the link's place and the session's
/// lock are let go.
#[cfg(feature = "query")]
enum LegTurn {
    /// No face is left to ask.
    Done,
    /// The face was not asked, or its leg was not counted: a leg held and not issued went with
    /// its entry, which stood down from the get.
    Skipped,
    /// The leg was issued.
    Issued,
}

/// `f` on the actions of the link `wire` holds, lent by a try of its session that waits for
/// nothing ([`LendsSession::try_session`]): what a send reads of the link before it is made (an
/// id the link allocates). `None` while the link is not lent.
#[cfg(any(
    feature = "liveliness-get",
    feature = "transport-stats",
    all(test, feature = "std")
))]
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
fn filter_rank(tables: &CoopTables, handle: WriteFilterHandle) -> Option<usize> {
    let filters = tables.write_filters();
    if !ReplayPacing::REACHABLE {
        return filters.get(handle).map(|_| 0);
    }
    filters.rank_of(handle)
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
struct LegAsk<'a> {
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
    callback: Option<ReplyCallback>,
    /// The get's row, begun at its first leg with one leg of its own, the asker's. For a get no
    /// token can cancel, the get's last leg takes it where the hold that holds it knows it is the
    /// last (`CoopEngine::hold_leg`), or it ends in the hold that finds no leg left to issue
    /// (`CoopEngine::end_asker_in`), naming none after either: written where the caller reads it
    /// on every way out of the issue, to end the asker's leg the issue left standing
    /// (`CoopEngine::get`).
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

/// Where one leg of a get is held pending (`CoopEngine::hold_leg`): in the table of `face` (a
/// link's, a group's, or the session's own, `LOCAL_FACE`) under the id `rid` makes, owed `finals`
/// Finals. `last` is whether it is the get's last leg, which the hold that holds it knows, and
/// which takes the asker's own leg.
#[cfg(feature = "query")]
struct LegEntry {
    face: FaceId,
    rid: LegRid,
    finals: u32,
    last: bool,
}

/// The request id a leg is held under (`CoopEngine::hold_leg`).
#[cfg(feature = "query")]
enum LegRid {
    /// The get's own (`session_tables::request_of`), which every leg to a peer carries: a peer's
    /// answer names the get's row in the tables, as zenoh-pico keeps one id a pending query in the
    /// session, and no face or group keeps a counter of its own for it.
    OfGet,
    /// An id taken before the leg is held, which it is held under as it is: the session's own,
    /// which its held Final was taken under, or a snapshot's Interest id, which the face's link
    /// allocated.
    #[cfg(any(feature = "local-queryable", feature = "liveliness-get"))]
    Taken(wz_session_core::wire_id::RequestId),
}

#[cfg(feature = "query")]
impl LegRid {
    /// The id of a leg of the get `get` names.
    fn of(self, get: PendingGetHandle) -> wz_session_core::wire_id::RequestId {
        match self {
            Self::OfGet => wz_session_core::session_tables::request_of(get),
            #[cfg(any(feature = "local-queryable", feature = "liveliness-get"))]
            Self::Taken(rid) => rid,
        }
    }
}

/// A leg of the get `get` of `kind` held on face `face` whose request or Interest did not go
/// out: it goes from the session's legs, and its count on the row of `get` with it. That count is
/// the asker's own where the leg was the get's last, which then ends the get; any other leaves the
/// asker's own leg keeping the get standing.
#[cfg(feature = "query")]
fn forget_unsent_leg<Rec: 'static>(
    hand: Dispatch<'_, Rec>,
    kind: GetKind,
    face: FaceId,
    get: PendingGetHandle,
) {
    let forgot =
        hand.state
            .gets
            .forget_on(kind, &mut hand.state.faces as &mut dyn FaceSets, face, get)
            > 0;
    if forgot {
        let _ = tables_mut(&mut hand.state.app).end_leg(get);
    }
}

/// What came of holding a leg of a get pending (`CoopEngine::hold_leg`).
#[cfg(feature = "query")]
enum LegHeld {
    /// Held under `rid`, owed its Finals, a leg of the get `get` names: its request may go out,
    /// under that id.
    Held {
        rid: wz_session_core::wire_id::RequestId,
        get: PendingGetHandle,
    },
    /// The table is no longer the session's, or the get's asker ended: the leg is asked of nobody.
    Gone,
    /// No row of the table, or of the plane's callbacks or ends, was free: nothing was minted or
    /// held for the leg.
    NoRoom,
    /// The tables refused to begin the get, `table_full` when for want of a row: no leg is held,
    /// and the get's row, its callback in it, is handed back to drop with no lock held.
    Refused { table_full: bool, row: ReplyRow },
}

/// The engine's mutex, held until the guard drops; one poisoned by a panic is recovered, since
/// every critical section here leaves its value consistent ([`os::Mutex::lock`]).
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock()
}

/// The port's mutex, as the lock the session core's planes keep their state under and the queues
/// the deliveries drain sit behind: the planes' of the engine's calls (`PlaneCalls::Queues`, every
/// build that names them, `crate::calls`) and the faces' watchers (`connectivity`).
#[cfg(any(wz_round, feature = "queryable", feature = "connectivity"))]
pub(crate) enum CoopLocks {}

#[cfg(any(wz_round, feature = "queryable", feature = "connectivity"))]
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
    any(wz_round, feature = "queryable", feature = "connectivity")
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
#[cfg(not(wz_round))]
fn face_ended(stands: bool, established: bool) -> bool {
    stands && !established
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

/// The lane told, while a link's record is dispatched, that what is offered waited for room
/// ([`Round::offering_gated`]), and told otherwise again when the dispatch is done, or
/// unwinds. Only a debug build checks the gate's bound by it; it is told without the lane's lock,
/// so a debug build's dispatch takes the lock as often as a release build's.
#[cfg(all(debug_assertions, wz_round))]
struct Gated<'a>(&'a Round);

#[cfg(all(debug_assertions, wz_round))]
impl<'a> Gated<'a> {
    fn over(lane: &'a Round) -> Self {
        lane.offering_gated(true);
        Self(lane)
    }
}

#[cfg(all(debug_assertions, wz_round))]
impl Drop for Gated<'_> {
    fn drop(&mut self) {
        self.0.offering_gated(false);
    }
}

/// What a dispatch that finds the session's registry not lent says: every pass of the session's
/// tasks lends it, so a task stepped outside one is a fault of the engine.
#[cfg(wz_round)]
const UNLENT: &str = "a task of the session dispatched outside a pass that lends its registry";

/// Whether `event` is a peer's Interest lent where its frame lies, which a link drops unread where
/// the session core answers Interests (a group's, `wz_interest_answer`) and the link does not
/// answer its peer's (`FaceDispatch::drops_interests`), as zenoh-pico's unicast session answers
/// none (`vendor/zenoh-pico/src/session/interest.c` @ `// Nothing to do on unicast`).
#[cfg(all(wz_round, wz_interest_answer))]
fn lent_interest(event: &wz_session_core::driver_loop::IterationEvent<'_, '_>) -> bool {
    matches!(
        event,
        wz_session_core::driver_loop::IterationEvent::InPlace(record) if record.interest().is_some()
    )
}

/// The Push `event` is when it is one lent where its frame lies: what the subscribers' plane alone
/// reads, so a link's dispatch hands it there by its kind and to no other plane
/// (`Dispatch::dispatch_push`).
#[cfg(wz_round)]
fn lent_push<'e, 'a, 'f>(
    event: &'e wz_session_core::driver_loop::IterationEvent<'a, 'f>,
) -> Option<&'e wz_session_core::driver_loop::InPlaceRecord<'a, 'f>> {
    match event {
        wz_session_core::driver_loop::IterationEvent::InPlace(record)
            if record.push().is_some() =>
        {
            Some(record)
        }
        _ => None,
    }
}

/// Whether `event` is a Response or a ResponseFinal lent where its frame lies: what the pending
/// gets alone read, so a link's dispatch hands it there and to no other plane
/// (`Dispatch::dispatch_reply`), as zenoh-pico's dispatch picks a reply's handler by the
/// message's kind (`vendor/zenoh-pico/src/session/rx.c` @ `case _Z_N_RESPONSE_FINAL:`).
#[cfg(all(feature = "query", wz_round))]
fn lent_reply<'e, 'a, 'f>(
    event: &'e wz_session_core::driver_loop::IterationEvent<'a, 'f>,
) -> Option<&'e wz_session_core::driver_loop::InPlaceRecord<'a, 'f>> {
    match event {
        wz_session_core::driver_loop::IterationEvent::InPlace(record) if record.is_reply() => {
            Some(record)
        }
        _ => None,
    }
}

/// The `on_event` of a link's session: the registry's dispatch for the face the link serves. A
/// value of a type that can be named, so the task the link's session runs as can be
/// (`RouterSessionTask`), and the runtime reserves its cells at the open in the bytes that task
/// takes (`link_task_bytes`).
///
/// With `queryable` the session answers queries outside its lock: the `ResponseFinal`s the
/// dispatch owes are held back for the queries a callback is still to answer, and everything else
/// it staged (the replies of a queryable that answers in place, declare replies, get prunes) goes
/// out at once. Without it everything the dispatch staged goes out at once.
#[cfg(wz_round)]
pub(crate) struct FaceDispatch<C: ClockSource + 'static, D: ?Sized + DynSink, Rec: 'static> {
    /// The session's registry, lent for each pass of the session's tasks: its table of faces
    /// holds the engine's record `Rec` of each face.
    registry: RegistryLend<Rec>,
    /// The face the link serves, its set found by its place for every frame and not looked for.
    face: HeldFace,
    actions: LinkHandle<C, D>,
    #[cfg(feature = "queryable")]
    plane: PlacedRef<QueryPlane>,
    /// The link's generation, which the queries it carries are answered under.
    #[cfg(feature = "queryable")]
    generation: u64,
    /// The session's round of deliveries: told where a rejoined message lies while its records are
    /// dispatched, and, in a debug build, that what is offered waited for room (`Gated`).
    lane: PlacedRef<Round>,
    /// What one record of the link takes of the round, asked before each further record of a
    /// datagram ([`EventSink::takes_another`]) as the link's gate asks it before each datagram.
    room: crate::round::ReadRoom,
    /// The link's admission, which its gate is granted through: a link not admitted gives the
    /// session nothing past its handshake, the rest of a datagram included.
    #[cfg(feature = "listen")]
    admission: PlacedRef<crate::admission_gate::Admission>,
    /// Whether Pushes were dispatched whose drains are still owed ([`EventSink::end_records`]).
    after_pushes: bool,
    /// Whether the link answers its peer's Interest, as the session's `interest-answer` policy
    /// says.
    #[cfg(feature = "interest-answer")]
    answers_interests: bool,
}

#[cfg(wz_round)]
impl<C: ClockSource + 'static, D: ?Sized + DynSink, Rec: 'static> FaceDispatch<C, D, Rec> {
    /// Whether the link drops its peer's Interest unread (`lent_interest`), as zenoh-pico's unicast
    /// session answers none: in a build without this crate's `interest-answer`, or with the
    /// session's policy of that name off.
    #[cfg(wz_interest_answer)]
    fn drops_interests(&self) -> bool {
        #[cfg(feature = "interest-answer")]
        {
            !self.answers_interests
        }
        #[cfg(not(feature = "interest-answer"))]
        {
            true
        }
    }

    /// Whether the link's input reaches the session: it is admitted, or its handshake is still
    /// under way.
    #[cfg(feature = "listen")]
    fn admitted(&self) -> bool {
        !self.admission.shuts(|| self.actions.handshake_completed())
    }

    /// A session that does not listen takes no link but its dial's, which no admission holds back.
    #[cfg(not(feature = "listen"))]
    fn admitted(&self) -> bool {
        true
    }
}

#[cfg(wz_round)]
impl<C: ClockSource + 'static, D: ?Sized + DynSink, Rec: 'static> EventSink
    for FaceDispatch<C, D, Rec>
{
    #[cfg(feature = "queryable")]
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        // A message dropped for want of a chain buffer is the session's count, kept in its round,
        // which outlives the link that dropped it.
        if matches!(
            event,
            IterationEvent::ReassemblyDropped(
                wz_session_core::driver_loop::ReassemblyDropReason::PoolExhausted
            )
        ) {
            self.lane.count_chain_refused();
        }
        // A link that answers no Interest drops one unread (`lent_interest`).
        #[cfg(wz_interest_answer)]
        if self.drops_interests() && lent_interest(&event) {
            return;
        }
        let face = self.face;
        // A Push is no query and no declaration: it is handed to the subscribers alone, and what
        // follows a record (the drains, the Finals owed) is put off to the end of its run.
        if let Some(record) = lent_push(&event) {
            #[cfg(debug_assertions)]
            let _gated = Gated::over(&self.lane);
            let dispatched = self.registry.with(|lent| {
                lent.parts().dispatch_push(face, record);
            });
            debug_assert!(dispatched.is_some(), "{UNLENT}");
            self.after_pushes = true;
            return;
        }
        // A Response or a ResponseFinal is read by the pending gets alone: it is handed to them by
        // its kind, as a Push is to the subscribers, and stages nothing for the face's peer, so it
        // owes no drain.
        #[cfg(feature = "query")]
        if let Some(record) = lent_reply(&event) {
            #[cfg(debug_assertions)]
            let _gated = Gated::over(&self.lane);
            let dispatched = self.registry.with(|lent| {
                lent.parts().dispatch_reply(face, record);
            });
            debug_assert!(dispatched.is_some(), "{UNLENT}");
            return;
        }
        // What the Pushes before this record put off is done before it, as it was after each.
        #[cfg(all(test, feature = "std", feature = "queryable"))]
        if self.after_pushes {
            let _ = self.registry.with(|lent| {
                lent.parts()
                    .state
                    .delivery
                    .counts
                    .count_drain_within_frame()
            });
        }
        self.end_records();
        #[cfg(debug_assertions)]
        let _gated = Gated::over(&self.lane);
        let actions = &*self.actions;
        let plane = &self.plane;
        let generation = self.generation;
        let dispatched = self.registry.with(|lent| {
            let mut hand = lent.parts();
            // The queries this frame carries arrive on this face's link, whichever was
            // dialled last.
            plane.set_arriving(generation);
            // A query by an id of the shared dictionary is kept, so its replies mirror its key
            // form.
            #[cfg(feature = "shared-key-ids")]
            actions.note_requests(&event);
            // What the declaration watches are told of this frame is this link's peer's.
            #[cfg(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            hand.hear_decl_link(|| actions.peer_session_zid());
            // A record is handed by its kind, an event that is no record to the planes; a query
            // arrives at its row of the plane, which keeps what it owes of its Final.
            match event {
                IterationEvent::InPlace(record) => {
                    hand.dispatch_record(face, &record);
                    hand.dispatch_query_record(
                        face,
                        &record,
                        &mut plane.arrivals(generation, face.at()),
                    );
                }
                event => hand.dispatch_event(face, event),
            }
            // The Finals the dispatch owes leave after the replies it staged.
            hand.flush_pending_replies(face, actions);
            plane.end_arrivals(generation, |rid, qos| actions.send_response_final(rid, qos));
        });
        debug_assert!(dispatched.is_some(), "{UNLENT}");
    }

    #[cfg(not(feature = "queryable"))]
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        // A message dropped for want of a chain buffer is the session's count, kept in its round,
        // which outlives the link that dropped it.
        if matches!(
            event,
            IterationEvent::ReassemblyDropped(
                wz_session_core::driver_loop::ReassemblyDropReason::PoolExhausted
            )
        ) {
            self.lane.count_chain_refused();
        }
        // A link that answers no Interest drops one unread (`lent_interest`).
        #[cfg(wz_interest_answer)]
        if self.drops_interests() && lent_interest(&event) {
            return;
        }
        let face = self.face;
        // A Push is no query and no declaration: it is handed to the subscribers alone, and what
        // follows a record (the drains) is put off to the end of its run.
        if let Some(record) = lent_push(&event) {
            #[cfg(debug_assertions)]
            let _gated = Gated::over(&self.lane);
            let dispatched = self.registry.with(|lent| {
                lent.parts().dispatch_push(face, record);
            });
            debug_assert!(dispatched.is_some(), "{UNLENT}");
            self.after_pushes = true;
            return;
        }
        // A Response or a ResponseFinal is read by the pending gets alone: it is handed to them by
        // its kind, as a Push is to the subscribers, and stages nothing for the face's peer, so it
        // owes no drain.
        #[cfg(feature = "query")]
        if let Some(record) = lent_reply(&event) {
            #[cfg(debug_assertions)]
            let _gated = Gated::over(&self.lane);
            let dispatched = self.registry.with(|lent| {
                lent.parts().dispatch_reply(face, record);
            });
            debug_assert!(dispatched.is_some(), "{UNLENT}");
            return;
        }
        // What the Pushes before this record put off is done before it, as it was after each.
        #[cfg(all(test, feature = "std", feature = "queryable"))]
        if self.after_pushes {
            let _ = self.registry.with(|lent| {
                lent.parts()
                    .state
                    .delivery
                    .counts
                    .count_drain_within_frame()
            });
        }
        self.end_records();
        #[cfg(debug_assertions)]
        let _gated = Gated::over(&self.lane);
        let actions = &*self.actions;
        let dispatched = self.registry.with(|lent| {
            let mut hand = lent.parts();
            // What the declaration watches are told of this frame is this link's peer's.
            #[cfg(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            hand.hear_decl_link(|| actions.peer_session_zid());
            // A record is handed by its kind, an event that is no record to the planes; what
            // either staged is drained after it, the `Final`s with the rest.
            match event {
                IterationEvent::InPlace(record) => {
                    hand.dispatch_record(face, &record);
                    hand.drain_after(face, actions);
                }
                event => hand.dispatch(face, event, actions),
            }
        });
        debug_assert!(dispatched.is_some(), "{UNLENT}");
    }

    /// Another record of the datagram is read while the round has the room of one, nothing owed
    /// comes before it, and the link is admitted: the session's answer for the face, which its
    /// gates give before each datagram.
    fn takes_another(&mut self) -> bool {
        // SAFETY: a link's records are dispatched by the session's step, under the session's lock.
        let room = unsafe { crate::round::takes_a_record(&self.lane, self.room) };
        room && self.admitted()
    }

    /// The drains a run of Pushes put off ([`Dispatch::settle`]), once for the run: at the
    /// end of the frame, or before the first record of it that is not a Push.
    fn end_records(&mut self) {
        if !core::mem::take(&mut self.after_pushes) {
            return;
        }
        let face = self.face;
        let actions = &*self.actions;
        let dispatched = self
            .registry
            .with(|lent| lent.parts().settle(face, actions));
        debug_assert!(dispatched.is_some(), "{UNLENT}");
    }

    /// A rejoined message's records are read where its chain's buffer lies, which the round keeps
    /// for as long as it holds them.
    fn lend_rejoined(&mut self, message: &wz_session_core::byte_cells::KeptBytes) {
        // SAFETY: a link's records are dispatched by the session's step, under the session's lock.
        unsafe { self.lane.lend_rejoined(message) };
    }

    fn end_rejoined(&mut self, message: wz_session_core::byte_cells::KeptBytes) {
        // SAFETY: as `lend_rejoined`.
        unsafe { self.lane.end_rejoined(message) };
    }
}

/// The gates a link's pump runs behind where the round holds the links back, for a session on the
/// clock `C`, which the session places in the link's cell of its table
/// (`TransportState::gate_cells`): the round's, and with `listen` the admission's under it, which
/// carries the clock. Where the read hands each record out as it is read, the link is its own gate
/// and no gate is placed (`LinkCalls::gate`).
#[cfg(wz_round)]
trait LinkGates<D: ?Sized> {
    /// The gates.
    type Gate;
}

#[cfg(wz_round)]
impl<C: ClockSource + 'static, D: ?Sized + DynSink> LinkGates<D> for C {
    #[cfg(feature = "listen")]
    type Gate = RoundGate<AdmissionGate<RoundLink, C, SessionLock, D>>;
    #[cfg(not(feature = "listen"))]
    type Gate = RoundGate<RoundLink>;
}

/// The gates of a link of a session on the clock `C` whose actions send through it as `D`
/// ([`LinkGates`]).
#[cfg(wz_round)]
type LinkGate<C, D> = <C as LinkGates<D>>::Gate;

/// The link the round's gates read, behind the table of the session's link, by a reference on it:
/// one type of gate for every stack.
#[cfg(wz_round)]
type RoundLink = CellRef<dyn SessionDatagramLink, LinkCount>;

/// The gates of a link as its session and its pump hold them (`LinkCalls::Gate`): a reference on
/// their cell of the session's table, where the round holds the link back. Where nothing does, the
/// link's own reference is its gate, with no cell between.
#[cfg(wz_round)]
type HeldGate<C, D> = CellRef<LinkGate<C, D>, LinkCount>;

/// What keeps the cell of a link's gates: its owner, which the link's end lets go of after the
/// task (`RoundOwners`).
#[cfg(wz_round)]
type GateKeeper<C, D> = CellOwner<LinkGate<C, D>, LinkCount>;

/// Where a link's gates are placed where they hold the link back (`TransportState::gate_cells`).
type GateCells = <LinkCount as wz_runtime_coop::link_cells::CountKind>::Cells;

/// The bytes of each link's cells a session over `links` on the clock `C` lays out: a cell for
/// each link's driver as large as the largest the links open, and, where its links run as tasks,
/// one for its gates and one for its actions with the two halves they hold beside them
/// (`ActionsCell`). None where the tables take
/// their memory on use, whose links' parts are made on the heap ([`LinkCount`]).
#[cfg(all(not(wz_on_use), wz_round))]
pub(crate) fn link_cells<C: ClockSource + 'static, L: CoopLinks>(links: &L) -> LinkCells<usize> {
    cells_of::<C, SinkOf<L>>(links.link_cell_bytes())
}

/// See the task form's: the cells are the drivers' alone, whatever the clock.
#[cfg(all(not(wz_on_use), not(wz_round)))]
pub(crate) fn link_cells<L: CoopLinks>(links: &L) -> LinkCells<usize> {
    cells_of(links.link_cell_bytes())
}

/// The bytes of each link's cells a session on the clock `C` whose actions send as `D` lays
/// out where each link runs as a task of one set, a cell of `driver` bytes for each link's driver
/// among them: a `const fn`, as a region laid out when the build is compiled reads them off the
/// links' type (`SessionLinks::LINK_CELL_BYTES`). A link's gates lie in a cell of their own and its
/// actions and their halves in another, each counted as the links are; the gate its sends resolve
/// it through lies in the session's gate table (`TransportState::row_gates`).
#[cfg(all(not(wz_on_use), wz_round))]
pub(crate) const fn cells_of<C: ClockSource + 'static, D: ?Sized + DynSink>(
    driver: usize,
) -> LinkCells<usize> {
    LinkCells {
        driver,
        gate: CellRc::<LinkGate<C, D>, LinkCount>::cell_bytes_of(),
        actions: CellRc::<ActionsCell<LinkRuntime<C, D>, CoopTime<C>>, LinkCount>::cell_bytes_of(),
    }
}

/// The bytes of each link's cells a session lays out where the read steps each face's link itself:
/// a cell of `driver` bytes for each link's driver, and no table besides, whatever the clock and
/// the sink. The link is its own gate (`LinkCalls::gate`), placed in no cell, and its actions lie
/// in the face's row (`direct::ActionsRoom`).
#[cfg(all(not(wz_on_use), not(wz_round)))]
pub(crate) const fn cells_of(driver: usize) -> LinkCells<usize> {
    LinkCells {
        driver,
        gate: 0,
        actions: 0,
    }
}

/// What an open lays out after the rows its limits size ([`lay_out_open`]), which the session's
/// config does not count: what its links and its runtime are made of, and the places the ABI holds.
pub(crate) struct OpenHolds<'h> {
    /// The bytes of each link's cells, where the arena holds them: a session whose tables take
    /// their memory on use makes each link's parts on the heap, and its plan lays out no cell.
    #[cfg(not(wz_on_use))]
    pub(crate) cells: LinkCells<usize>,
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
    /// The place the session's engine lies in.
    pub(crate) engine: usize,
    /// The places of the planes the session's state owns.
    pub(crate) planes: SessionPlanes,
    /// The place of the admission the links of a session that listens ask ([`Admission`]),
    /// where the arena holds it: a session whose tables take their memory on use holds it in an
    /// allocation of its own.
    #[cfg(all(feature = "link-admission", not(wz_on_use)))]
    pub(crate) admission: usize,
    /// The read slot and send place of one face (`direct`), a row of the faces' table where the
    /// arena holds it: a session whose tables take their memory on use makes each face's at its
    /// place's first face.
    #[cfg(all(not(wz_round), not(wz_on_use)))]
    pub(crate) direct_face: usize,
    /// The row of one group the session joins (`group`), a row of the table of groups where the
    /// arena holds it: a session whose tables take their memory on use takes the table of the
    /// allocator at its open.
    #[cfg(all(feature = "group", not(wz_on_use)))]
    pub(crate) group_row: usize,
    /// The head of one reply a group's session queues while another holder has its row's send
    /// place (`group`, where the read steps each group's session itself), a row of the table of
    /// them where the arena holds it.
    #[cfg(all(feature = "group", not(wz_round), not(wz_on_use)))]
    pub(crate) group_reply: usize,
    /// The place of one face of the session's table of faces, the face's row, its told column and
    /// the engine's record of it, a row of the table where the arena lends it
    /// (`ArenaPlan::lay_face_rows`): a session of the region's form lays its places out in its
    /// region, and one whose tables take their memory on use takes each of the allocator.
    #[cfg(wz_lent)]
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
    /// The bytes of the runtime's span and of the engine's place the plan lays out.
    fn places(&self) -> OpenPlaces {
        match self {
            Self::Region(region) => region.places(),
            #[cfg(any(feature = "runtime-plan", test))]
            Self::Config(holds) => OpenPlaces {
                #[cfg(not(wz_on_use))]
                runtime: holds.runtime,
                engine: holds.engine,
            },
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

/// The bytes of the place of each plane a session's state owns, which its tasks and its engine
/// reach by handles that count nothing, each where its feature is ([`ArenaPlan::lay_planes`]).
#[derive(Clone, Copy)]
pub(crate) struct SessionPlanes {
    /// The queryables' plane (`QueryPlane`), in the arena where the open lays it out.
    #[cfg(all(feature = "queryable", wz_lent))]
    pub(crate) queries: usize,
    /// The plane of the watchers of the faces (`FacePlane`), in the arena where the open lays it out.
    #[cfg(all(feature = "connectivity", wz_lent))]
    pub(crate) faces: usize,
}

impl SessionPlanes {
    /// This build's planes.
    pub(crate) const OF_BUILD: Self = Self {
        #[cfg(all(feature = "queryable", wz_lent))]
        queries: core::mem::size_of::<QueryPlane>(),
        #[cfg(all(feature = "connectivity", wz_lent))]
        faces: core::mem::size_of::<FacePlane>(),
    };
}

/// Lay out on `plan`, the rows an open's limits size ([`ArenaPlan::count`]), the cells
/// `holds.cells` sizes for each link, the faces' rooms, the ABI's places and then the span the
/// session's runtime is placed in, the place its engine lies in and the places of its planes,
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
    // An engine in an allocation of its own (`SharedClaim`) takes no place of the arena.
    #[cfg(not(wz_on_use))]
    plan.lay_engine(holds.engine);
    plan.lay_planes(holds.planes);
    // The admission and the faces' read slots of a session whose tables take their memory on use
    // lie in allocations of their own and take no place of the arena.
    #[cfg(all(feature = "link-admission", not(wz_on_use)))]
    plan.lay_admission(holds.admission);
    #[cfg(all(not(wz_round), not(wz_on_use)))]
    plan.lay_direct_faces(holds.direct_face);
    #[cfg(all(feature = "group", not(wz_on_use)))]
    plan.lay_group_rows(holds.group_row);
    #[cfg(all(feature = "group", not(wz_round), not(wz_on_use)))]
    plan.lay_group_replies(holds.group_reply);
    #[cfg(wz_lent)]
    plan.lay_face_rows(holds.face_row);
    // Each hold keeps its refusal in the plan, the first one kept, so the plan is asked once,
    // after them all, and answers what the first refused hold would have.
    plan.settled()
}

/// The bytes of the task a link's session runs as on this engine: `RouterSessionTask` over the
/// link as its gates hand it to the task (`RoundLink`, the form's handle on the gates' cell), the
/// place the session lends its one reassembly Router in and `FaceDispatch`.
/// What each cell the open reserves for a link holds, so a link's session is never refused a cell
/// for its size. Taken for actions that send through the link behind its table: the task holds its
/// actions by a handle of one word whatever the type they send through, and a handle on a sink
/// behind a table is at least as large as one on a sink of its own type, so the cell holds the task
/// of any stack's link. What owns the link is its end's, not the task's (`RoundEnd`). The dispatch
/// holds the registry by a handle, whose bytes no engine's record of a face changes, so the task
/// is sized with a record of none.
#[cfg(wz_round)]
pub(crate) const fn link_task_bytes<C: ClockSource + 'static>() -> usize {
    router_session_task_bytes::<
        C,
        RoundLink,
        RouterLend<SessionReassembly, RouterPlace>,
        RouterLend<SessionReassembly, RouterPlace>,
        FaceDispatch<C, dyn wz_session_core::link::BoxedLinkDriver, ()>,
        SessionLock,
        dyn wz_session_core::link::BoxedLinkDriver,
    >()
}

#[cfg(all(test, wz_round))]
mod link_task_bytes_tests {
    use super::*;

    /// The cell the open reserves for a link's task holds the task its gates spawn: the size is
    /// computed from the very type the round's gates hand the task (`LinkCalls::gated_link`), with
    /// the record of an engine's face, and equals what [`link_task_bytes`] reserves. Turned red by
    /// a bound that names another pump than the one the gates hand the task (a counted handle where
    /// the form's handles are owned references), which leaves every link's spawn refused as too
    /// large, or by a dispatch whose bytes the record changes.
    #[test]
    fn the_cell_reserved_for_a_links_task_holds_the_task_its_gates_spawn() {
        type Clock = wz_runtime_posix::PosixClock;
        type Sink = dyn wz_session_core::link::BoxedLinkDriver;
        type Record = FaceRec<Clock, crate::tests::PosixLinks>;
        fn bytes_of_task_over<L: SessionDatagramLink + 'static>(
            _gated: fn(&HeldGate<Clock, Sink>) -> L,
        ) -> usize {
            router_session_task_bytes::<
                Clock,
                L,
                RouterLend<SessionReassembly, RouterPlace>,
                RouterLend<SessionReassembly, RouterPlace>,
                FaceDispatch<Clock, Sink, Record>,
                SessionLock,
                Sink,
            >()
        }
        let gated = <LinkMaking<'static, Record> as LinkCalls<
            Clock,
            SessionLock,
            dyn SessionDatagramLink,
            Sink,
        >>::gated_link;
        assert_eq!(bytes_of_task_over(gated), link_task_bytes::<Clock>());
    }
}

#[cfg(all(test, not(wz_on_use)))]
mod link_cells_tests {
    use super::*;

    /// The bytes a link's gate path places for the link, read off what owns its gates
    /// (`LinkCalls::GateOwner`): the cell an owner keeps, or none where nothing is owned.
    trait PlacedBytes {
        const BYTES: usize;
    }

    impl PlacedBytes for () {
        const BYTES: usize = 0;
    }

    impl<T, N: wz_runtime_coop::link_cells::CountKind> PlacedBytes
        for wz_runtime_coop::link_cells::CellOwner<T, N>
    {
        const BYTES: usize = wz_runtime_coop::link_cells::CellRc::<T, N>::cell_bytes_of();
    }

    /// The table of gates a session lays out holds, for each link, a cell of the size its gate
    /// path places, and is no table where that path places nothing: read off the type that owns
    /// the gates (`LinkCalls::GateOwner`), the cell the round's gates are placed in, or nothing
    /// where the link is its own gate. Turned red by a table sized from a type the gate path does
    /// not place (a handle on the link where the link is its own gate), or a cell sized with
    /// other flags than those the gate is placed with.
    #[test]
    fn the_table_of_gates_holds_what_the_gate_path_places() {
        type Clock = wz_runtime_posix::PosixClock;
        type Sink = dyn wz_session_core::link::BoxedLinkDriver;
        type Owner = <LinkMaking<'static, ()> as LinkCalls<
            Clock,
            SessionLock,
            dyn SessionDatagramLink,
            Sink,
        >>::GateOwner;
        #[cfg(wz_round)]
        let laid = cells_of::<Clock, Sink>(64);
        #[cfg(not(wz_round))]
        let laid = cells_of(64);
        assert_eq!(laid.gate, <Owner as PlacedBytes>::BYTES);
    }
}

/// The waits a read of a session `config` opens makes at once, reserved at its open so that none
/// grows after it: the link of each face the session may hold (the dial role's and each one
/// `max_faces` admits, accepted or attached after the open), each port, each group, and the
/// session's wake waited on beside them (`Core::wake`).
pub(crate) fn read_wait_room(config: &CoopConfig<impl EndpointList>) -> usize {
    config
        .max_faces
        .saturating_add(2)
        .saturating_add(config.listen.count())
        .saturating_add(config.groups.len())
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

/// What a session's runtime reserves when the session opens (`Self::runtime`), from the build's
/// limits and the faces its config admits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RuntimeTables {
    /// Reserved at once: a task cell for each face the session may hold at once (the dial role's
    /// when it dials, and each `max_faces` admits, a link in its handshake among them: a link
    /// taken off a port past them is closed before it has a task), in the bytes a link's session task takes
    /// (`link_task_bytes`), and `RUNTIME_TIMERS` deadlines.
    pub(crate) rows: RuntimeRows,
    /// The cells the open may add, one for each group it joins where each group's session is a
    /// task (`wz_round`): a group's task is a future no type names, so its cell takes the bytes
    /// the task has when the open spawns it. Where the read steps each group's session itself it
    /// adds none ([`Self::form`]).
    pub(crate) groups: usize,
}

impl RuntimeTables {
    /// The tables of a session `config` opens, its task cells together at most the build's
    /// `MAX_TASKS`: the groups' first, as a session that cannot join a group it was told to does
    /// not open, then the links', so a face past them is refused as one past `max_faces` is.
    #[cfg(wz_round)]
    pub(crate) fn of<C: ClockSource + 'static>(config: &CoopConfig<impl EndpointList>) -> Self {
        Self::of_counts::<C>(
            config.groups.len(),
            crate::arena::dials(config),
            config.max_faces,
        )
    }

    /// [`Self::of`] for a config of `shape`, the numbers a region was laid out for
    /// (`ArenaRegion::shape`): a `const fn`, so a region laid out when the build is compiled holds
    /// the runtime's span. A config the region admits that dials no endpoint where the shape dials
    /// some, while it listens or joins a group, takes no cell for a dial the region holds one for.
    /// A region of a session whose tables take their memory on use holds no span of the runtime.
    #[cfg(all(wz_round, not(wz_on_use)))]
    pub(crate) const fn of_shape<C: ClockSource + 'static>(
        shape: &crate::arena::PlanShape,
    ) -> Self {
        Self::of_counts::<C>(
            shape.groups,
            crate::arena::dials_of(shape.dials, shape.listens, shape.groups),
            shape.max_faces,
        )
    }

    /// The tables of a session that joins `groups` groups, dials when `dials` and admits
    /// `max_faces` faces besides: the groups' cells first, then the links'.
    #[cfg(wz_round)]
    const fn of_counts<C: ClockSource + 'static>(
        groups: usize,
        dials: bool,
        max_faces: usize,
    ) -> Self {
        let groups = if groups < caps::MAX_TASKS {
            groups
        } else {
            caps::MAX_TASKS
        };
        let links = (dials as usize).saturating_add(max_faces);
        let room = caps::MAX_TASKS.saturating_sub(groups);
        let links = if links < room { links } else { room };
        Self::holding(groups, links, link_task_bytes::<C>())
    }

    /// The tables of a session `config` opens whose read steps every face itself (`direct`): no
    /// link runs as a task, as each face's session lies in the engine, so no cell is reserved for
    /// one and the clock's type sizes nothing here.
    #[cfg(not(wz_round))]
    pub(crate) fn of(config: &CoopConfig<impl EndpointList>) -> Self {
        Self::of_groups(config.groups.len())
    }

    /// [`Self::of`] for a config of `shape`, the numbers a region was laid out for
    /// (`ArenaRegion::shape`): a `const fn`, so a region laid out when the build is compiled holds
    /// the runtime's span. A region of a session whose tables take their memory on use holds no
    /// span of the runtime.
    #[cfg(all(not(wz_round), not(wz_on_use)))]
    pub(crate) const fn of_shape(shape: &crate::arena::PlanShape) -> Self {
        Self::of_groups(shape.groups)
    }

    /// The tables of a session that joins `groups` groups, whose links run as no task.
    #[cfg(not(wz_round))]
    const fn of_groups(groups: usize) -> Self {
        let groups = if groups < caps::MAX_TASKS {
            groups
        } else {
            caps::MAX_TASKS
        };
        Self::holding(groups, 0, 0)
    }

    /// The tables of `groups` groups' cells and `links` links' cells of `task_bytes` each.
    const fn holding(groups: usize, links: usize, task_bytes: usize) -> Self {
        Self {
            rows: RuntimeRows {
                tasks: links,
                task_bytes,
                timers: RUNTIME_TIMERS,
            },
            groups,
        }
    }

    /// The runtime these tables are reserved for. A build whose read steps every face and every
    /// group itself (`direct`) spawns no task, whether it dials, listens, joins groups or reads on
    /// a thread beside the program's calls, and its runtime holds no cell
    /// (`RuntimeForm::Taskless`), which links no pass over a cell at all. Where each link runs as
    /// a task (`wz_round`), a build that joins groups reserves the links' cells and holds a bare
    /// cell for each group, given the bytes the group's task needs when the open spawns it, and
    /// sealed once the open is over (`open_links`); a build that joins none reserves every cell
    /// for a link, and its runtime takes no memory after it is made: a config that names a group
    /// is refused by name there, so the groups' cells are none; where it takes no face beside its
    /// dial role's, its runtime hosts that one link's task and is made for one
    /// (`CoopRuntime::try_reserved_for_one`), which links no walk of a table of many cells.
    ///
    /// The runtime is placed in `place`, the span of the session's arena the open lent it
    /// ([`Self::placed_bytes`]), with the session's local set: nothing of them is of the heap.
    /// `None` for a span short of it.
    #[cfg(not(wz_on_use))]
    pub(crate) fn runtime<C: ClockSource>(
        self,
        clock: C,
        place: RuntimePlace,
    ) -> Option<(CoopRuntime<C>, CoopLocalSet<C>)> {
        CoopRuntime::placed(clock, self.rows(), Self::form(self.groups), place)
    }

    /// The runtime of a session whose tables take their memory on use, and its local set, of the
    /// allocator, in the form the other forms place in a span of their arena (`Self::runtime`):
    /// the arena lays out no span for it. `None` when the allocator has no room for them.
    #[cfg(wz_on_use)]
    pub(crate) fn made<C: ClockSource>(
        self,
        clock: C,
    ) -> Option<(CoopRuntime<C>, CoopLocalSet<C>)> {
        CoopRuntime::try_formed(clock, self.rows(), Self::form(self.groups))
    }

    /// The bytes of the span of the session's arena [`Self::runtime`] places the runtime in;
    /// `None` past the address space.
    #[cfg(not(wz_on_use))]
    pub(crate) const fn placed_bytes<C: ClockSource>(self) -> Option<usize> {
        match CoopRuntime::<C>::placed_layout(self.rows(), Self::form(self.groups)) {
            Some(span) => Some(span.size()),
            None => None,
        }
    }

    /// The rows the runtime is made with. The timers are stated as the constant they are, so the
    /// making of the timer table is that of the build's count alone; a build that joins no group
    /// adds no cell while its open lasts, and reserves the groups' with the links' (none, as a
    /// config that names a group is refused by name there).
    const fn rows(self) -> RuntimeRows {
        let tasks = if cfg!(feature = "group") {
            self.rows.tasks
        } else {
            self.rows.tasks.saturating_add(self.groups)
        };
        RuntimeRows {
            tasks,
            timers: RUNTIME_TIMERS,
            ..self.rows
        }
    }

    /// The table of the build's runtime, a constant of the build: no cell where the read steps
    /// every face and every group where it lies (`direct`); else, where each link runs as a task
    /// (`wz_round`), cells added while the open lasts for the `groups` it joins (`group`), whose
    /// sessions are tasks there, every cell reserved (`listen`) or the one cell of the dial
    /// role's link. The direct read takes each connection off its ports itself (`accept_links`)
    /// and builds and steps each group's session in its row of the read slots' table
    /// (`group::GroupPump`), so a session that listens or joins groups spawns no task either,
    /// and a table of many cells would link its walks for a table no task is placed in.
    pub(crate) const fn form(groups: usize) -> RuntimeForm {
        if cfg!(not(wz_round)) {
            RuntimeForm::Taskless
        } else if cfg!(feature = "group") {
            RuntimeForm::Opening { added: groups }
        } else if cfg!(feature = "listen") {
            RuntimeForm::Reserved
        } else {
            RuntimeForm::ForOne
        }
    }
}

/// The session's part in the making of each of its links' sessions (`LinkCalls`): what its tables
/// are told of a link, the gates it puts the link behind, and what the link's task hands its reads
/// to.
struct LinkMaking<'a, Rec: 'static> {
    /// The session's state, which a link's dispatch reads its plane from (`queryable`), its shared
    /// key ids from and its round's lane from: none of them read in a build without them.
    #[cfg(any(feature = "queryable", feature = "shared-key-ids", wz_round))]
    session: &'a mut SessionState<Rec>,
    /// The session's borrow held by its lifetime alone, in a build where no field reads it.
    #[cfg(not(any(feature = "queryable", feature = "shared-key-ids", wz_round)))]
    session: core::marker::PhantomData<&'a mut SessionState<Rec>>,
    /// The face whose link is made, by its place and id: what the link's records are dispatched
    /// to, its set found in its record by the face table.
    face: HeldFace,
    /// Whether the link was handed the key ids every node shares, which the face's tables are to
    /// read too: the maker's caller tells the face's set so once the link is made
    /// (`Core::link_tables`).
    #[cfg(feature = "shared-key-ids")]
    reads_key_ids: bool,
    /// Where the registry is lent to each link's dispatch (`Core::registry_lend`).
    #[cfg(wz_round)]
    registry_lend: &'a RegistryLend<Rec>,
    /// The limits the session was opened with: what a link's gate (the room of the round it
    /// reads into) and its shared key ids are sized by. A read that hands each record out as it
    /// is read gates nothing, so only its shared key ids read them.
    #[cfg(any(wz_round, feature = "shared-key-ids"))]
    limits: &'a SessionLimits,
    /// Whether the link answers its peer's Interest, as the session's `interest-answer` policy
    /// says: told the link's dispatch (`FaceDispatch::drops_interests`).
    #[cfg(all(wz_round, feature = "interest-answer"))]
    answers_interests: bool,
}

impl<Rec: 'static> LinkMaking<'_, Rec> {
    /// What the session's tables are told of the link whose actions are `actions`, made with the
    /// key-wire form `key_form` (`LinkCalls::link_made`).
    fn tell_made<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &mut self,
        actions: &LinkHandle<C, D>,
        key_form: Option<KeyWireForm>,
    ) {
        // The session keeps its declarations in its one table set and names each key it sends
        // itself, so the link keeps none and reads none; what the peer sends by the session's
        // ids is read from the same tables, which the dispatch of every face reads. What the
        // face's own set is told of the link (the answer to a query its tables cannot resolve, the
        // shared key ids) its maker's caller tells it, in the face's record (`Core::link_tables`).
        actions.keep_no_keyexprs();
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

    /// What the link's records are dispatched with and what its face keeps of it
    /// (`LinkCalls::wire_parts`) where each link runs as a task: its actions and its gates. The
    /// registry is lent to the task's dispatch for each pass.
    #[cfg(wz_round)]
    fn link_parts<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: LinkHandle<C, D>,
        gate: &HeldGate<C, D>,
    ) -> (FaceDispatch<C, D, Rec>, LinkSession<C, D>) {
        #[cfg(feature = "queryable")]
        let generation = self.session.plane.next_generation();
        let dispatch = FaceDispatch {
            registry: self.registry_lend.clone(),
            // The face's record holds its set before its link is made.
            face: self.face,
            actions: actions.clone(),
            // SAFETY: as the round's handle below: the dispatch is held by the link's session,
            // dropped before the session's state, which owns the plane.
            #[cfg(feature = "queryable")]
            plane: unsafe { self.session.plane.share() },
            #[cfg(feature = "queryable")]
            generation,
            // SAFETY: the dispatch is held by the link's session, which the session's transport
            // holds, dropped before its state (`Core`'s fields), whose round's owner changes it no
            // more.
            lane: unsafe { self.session.lane.share() },
            // The room the link's gate is told (`Self::gate`).
            room: crate::round::read_room::<
                { caps::MAX_SUBSCRIPTIONS },
                { caps::MAX_LIVELINESS_SUBSCRIPTIONS },
            >(self.limits),
            // SAFETY: the admission lies in the link's cell of gates, which the link's task holds a
            // counted handle on (its pump, `Self::gated_link`) for as long as it holds the
            // dispatch, and no `&mut` of the gates is taken: they are reached through the
            // cell's shared handles alone.
            #[cfg(feature = "listen")]
            admission: unsafe { PlacedRef::of_place(NonNull::from(gate.pump().admission())) },
            after_pushes: false,
            #[cfg(feature = "interest-answer")]
            answers_interests: self.answers_interests,
        };
        // The wire keeps a handle on the gates to admit the link through them, and to tell them
        // what each wait found in the link's stack.
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let _ = gate;
        (
            dispatch,
            LinkSession {
                actions,
                #[cfg(any(feature = "listen", feature = "group"))]
                gate: *gate,
                #[cfg(feature = "queryable")]
                generation,
            },
        )
    }

    /// See the task form's: the read that steps the link itself reaches the registry under the
    /// session's lock for each record (`direct`), and the link holds no gates.
    #[cfg(not(wz_round))]
    fn link_parts<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: LinkHandle<C, D>,
    ) -> (direct::LinkRecords<C, D>, LinkSession<C, D>) {
        let dispatch = direct::FaceRecords {
            // The face's record holds its set before its link is made.
            face: self.face,
            actions: actions.clone(),
            // SAFETY: the records are held beside the link's session in the engine's face, which
            // lets them go before the session's state, which owns the plane.
            #[cfg(feature = "queryable")]
            plane: unsafe { self.session.plane.share() },
            #[cfg(feature = "queryable")]
            generation: self.session.plane.next_generation(),
            after_pushes: false,
            #[cfg(wz_interest_future)]
            settled: 0,
        };
        (dispatch, LinkSession { actions })
    }
}

/// The round's gates are one type for every stack, so they read the link behind its table, and
/// a task's link is counted (`FormLinks`).
#[cfg(wz_round)]
impl<C: ClockSource + 'static, L: ?Sized + DynLink, D: ?Sized + DynSink, Rec: 'static>
    LinkCalls<C, SessionLock, L, D> for LinkMaking<'_, Rec>
{
    type Gate = HeldGate<C, D>;
    // What keeps the gates' cell, which the link's end holds; the task and the session's half
    // hold references on it.
    type GateOwner = GateKeeper<C, D>;
    type Link = dyn SessionDatagramLink;
    type Dispatch = FaceDispatch<C, D, Rec>;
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
        actions: &LinkHandle<C, D>,
        cells: &GateCells,
    ) -> Option<(GateKeeper<C, D>, HeldGate<C, D>)> {
        // The round's gates are one type for every stack, so they read the link behind its table.
        let pump = L::ref_into_dyn(pump);
        // The session is handed a record of a link only while its round of deliveries has the room
        // one record can take (decision Q4), and with `listen` only once the engine admitted it:
        // the link gives the session nothing between its handshake and the face table's decision
        // (`admit`), so a link that is refused has put nothing in the tables.
        let record_room = crate::round::read_room::<
            { caps::MAX_SUBSCRIPTIONS },
            { caps::MAX_LIVELINESS_SUBSCRIPTIONS },
        >(self.limits);
        #[cfg(feature = "listen")]
        let pump = AdmissionGate::new(pump, actions.clone());
        #[cfg(not(feature = "listen"))]
        let _ = actions;
        // SAFETY: a link is made under the session's lock, and its gate asked by the step alone;
        // the gate is held by the link's cells, which the session's transport holds, dropped
        // before its state (`Core`'s fields), whose round's owner changes it no more.
        let gate = unsafe { RoundGate::new(pump, self.session.lane.share(), record_room) };
        // Placed just now, the cell's one handle is its owner, as a link's is.
        let placed = CellRc::<_, LinkCount>::in_cells_of(cells, gate).ok()?;
        let owner = CellOwner::of_only(placed).ok()?;
        // SAFETY: the reference goes to the link's pump, which the link's task runs, and to its
        // session half; the owner goes to the link's end (`RoundOwners`), which `Wire` drops after
        // the session half and which lets the owner go only after the task has ended.
        let gate = unsafe { owner.reference() };
        Some((owner, gate))
    }

    // The gates' cell, read as the link it gates.
    fn gated_link(gate: &HeldGate<C, D>) -> RoundLink {
        <LinkGate<C, D> as DynLink>::ref_into_dyn(*gate)
    }

    fn wire_parts(
        &self,
        _face: FaceId,
        actions: LinkHandle<C, D>,
        gate: &Self::Gate,
    ) -> (Self::Dispatch, LinkSession<C, D>) {
        self.link_parts(actions, gate)
    }
}

/// Each record is handed out as it is read, so nothing holds the link back: the link is its own
/// gate, read as the stack's links are, by a reference on it, and takes no cell of the gates.
#[cfg(not(wz_round))]
impl<C: ClockSource + 'static, L: ?Sized + DynLink, D: ?Sized + DynSink, Rec: 'static>
    LinkCalls<C, SessionLock, L, D> for LinkMaking<'_, Rec>
{
    type Gate = CellRef<L, LinkCount>;
    // The link is its own gate: nothing else to own.
    type GateOwner = ();
    type Link = L;
    type Dispatch = direct::LinkRecords<C, D>;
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
        _cells: &GateCells,
    ) -> Option<((), CellRef<L, LinkCount>)> {
        Some(((), pump))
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

/// The session ends, for the reason the caller's `last` was left holding: what the moves of the
/// links answer (`Core::poll_links`, `Core::carry_out`). The reason is the walk's refusal, a
/// value of a few words that names the endpoint by its row, written where the caller keeps it
/// and made the open's when the session ends with it (`walk_ended`).
#[cfg(wz_round)]
struct SessionEnds;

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

/// The dial of a face as its step read it: the answer of the dial, kept for the handshake the
/// face's life asks for next, and the endpoint it dialled, which names the reason a refusal
/// leaves. One value, so what a step read is carried through the arms of its life's effects
/// (`Core::carry_out`) whole; a step that read no dial carries [`Self::none`].
#[cfg(wz_round)]
struct ReadDial<P: SharedPump<LinkCount>> {
    answer: DialAnswer<P, LinkCount>,
    dialled: Option<DialEndpoint>,
}

#[cfg(wz_round)]
impl<P: SharedPump<LinkCount>> ReadDial<P> {
    /// No dial read: no answer and no endpoint.
    fn none() -> Self {
        Self {
            answer: None,
            dialled: None,
        }
    }
}

/// What a look at a face's life does that is its engine form's own ([`FaceLook`]): the dial and
/// the link it made, what the form holds of a link that goes, and where it keeps why the last
/// endpoint came to no link. Each is handed the session under its lock and the face's place.
trait FaceIo<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> {
    /// Keep why `endpoint` came to no link for the face at `at`, `why`: what the session ends
    /// with when the life ends it.
    fn keep_refusal(
        &mut self,
        core: &mut Core<L, C>,
        at: usize,
        endpoint: EndpointAt,
        why: Refusal,
    );

    /// Let go of the link of the face at `at` whose handshake ended, the face's record of it set
    /// idle.
    fn end_link(&mut self, core: &mut Core<L, C>, at: usize);

    /// What the lost link of the face at `at` takes with it.
    fn lose(&mut self, core: &mut Core<L, C>, at: usize);

    /// Bring the link of the face at `at` up, its handshake told completed at `now_us`.
    fn bring_up(&mut self, core: &mut Core<L, C>, at: usize, now_us: u64);

    /// Take the face at `at` out, its link gone.
    #[cfg(feature = "listen")]
    fn take_out(&mut self, core: &mut Core<L, C>, at: usize);

    /// Begin the handshake of the link the last dial of the face at `at` made: what the life is
    /// told of it.
    fn begin_handshake(&mut self, core: &mut Core<L, C>, at: usize) -> LinkInput;

    /// Dial the endpoint of `row` for the face at `at`: what the dial came to at once.
    fn dial(&mut self, core: &mut Core<L, C>, at: usize, row: usize) -> LinkInput;
}

/// What a look at the life of the face at `at` holds while it carries out the life's effects
/// (`link_life::look`, `link_life::carry`): the session under its lock, and the I/O of the
/// engine's form, `io`. The one carrier of every form: what the forms do alike (the life, the
/// clock, a dial given up, the refusal a handshake's end or a loss leaves, the departure) is done
/// here, the rest by `io`.
struct FaceLook<'a, L: CoopLinks + 'static, C: ClockSource + 'static, I> {
    core: &'a mut Core<L, C>,
    at: usize,
    io: I,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, I: FaceIo<L, C>> LinkIo
    for FaceLook<'_, L, C, I>
{
    const TAKES_FACES: bool = cfg!(feature = "listen");

    fn life(&mut self) -> Option<&mut UnicastLink> {
        self.core
            .session
            .faces
            .get_mut(self.at)
            .map(|place| &mut place.row.life)
    }

    fn now_us(&mut self) -> u64 {
        self.core.now_us()
    }

    /// A dial the life gave up on before the network answered it is its endpoint's refusal for
    /// want of an answer in time, as a build whose links are tasks names it.
    fn give_up_dial(&mut self, row: usize) {
        if let Some(endpoint) =
            self.core
                .transport
                .links
                .end_dial(&mut self.core.session.faces, self.at, row)
        {
            self.io.keep_refusal(
                self.core,
                self.at,
                EndpointAt::from(&endpoint),
                Refusal::NoAnswerInTime,
            );
        }
    }

    /// Why the handshake ended is read off its link before the link goes.
    fn end_handshake(&mut self, row: usize) {
        let why = self
            .core
            .transport
            .end_handshake(&self.core.session.faces, self.at);
        self.io
            .keep_refusal(self.core, self.at, EndpointAt::Dial(row), why);
        self.io.end_link(self.core, self.at);
    }

    fn lose(&mut self, ends_session: bool) {
        self.io.lose(self.core, self.at);
        if ends_session {
            self.io
                .keep_refusal(self.core, self.at, EndpointAt::Unnamed, Refusal::LinkLost);
        }
    }

    fn bring_up(&mut self, now_us: u64) {
        self.io.bring_up(self.core, self.at, now_us);
    }

    fn take_out(&mut self) {
        #[cfg(feature = "listen")]
        self.io.take_out(self.core, self.at);
    }

    fn begin_handshake(&mut self) -> LinkInput {
        self.io.begin_handshake(self.core, self.at)
    }

    fn dial(&mut self, row: usize) -> LinkInput {
        self.io.dial(self.core, self.at, row)
    }

    /// The departure the loss held is told by the hand-out after the read or the step, which the
    /// life's next look reads.
    #[cfg(feature = "connectivity")]
    fn departure(&mut self) -> LinkInput {
        self.core
            .session
            .faces
            .place(self.at)
            .map_or(LinkInput::DepartureTold, |place| {
                place.face.read_departure(place.row, place.told)
            })
    }
}

/// The I/O of a pass over the faces ([`FaceIo`]): the face's number `id`, its dial as the step
/// read it, and the refusal the pass ends with.
#[cfg(wz_round)]
struct RoundIo<'a, L: CoopLinks + 'static> {
    id: FaceId,
    read: &'a mut ReadDial<L::Pump>,
    last: &'a mut Option<TransportRefusal>,
}

#[cfg(wz_round)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> FaceIo<L, C> for RoundIo<'_, L> {
    fn keep_refusal(
        &mut self,
        _core: &mut Core<L, C>,
        _at: usize,
        endpoint: EndpointAt,
        why: Refusal,
    ) {
        *self.last = Some(TransportRefusal::unreachable(endpoint, why));
    }

    /// The link's task, told to stop, ends in the pass of the tasks before its link goes.
    fn end_link(&mut self, core: &mut Core<L, C>, at: usize) {
        core.run_tasks();
        core.transport
            .links
            .put_link(&mut core.session.faces, at, Link::Idle);
    }

    /// zenoh-pico's client reopens whatever ended its link: a lease that ran out, a read that
    /// failed, a Close from the router (`vendor/zenoh-pico/src/transport/unicast/read.c` @
    /// `return _zp_unicast_failed_result(ztu, executor);`).
    fn lose(&mut self, core: &mut Core<L, C>, at: usize) {
        core.lose_face_link(at, self.id, wz_session_core::link::LinkCause::UNSTATED);
    }

    /// The face table decides whether the node is held already.
    fn bring_up(&mut self, core: &mut Core<L, C>, at: usize, now_us: u64) {
        core.bring_up(at, now_us);
    }

    /// A session whose table holds the dial role's face alone has no face taken beside it
    /// (`FacePlaces::TAKES`).
    #[cfg(feature = "listen")]
    fn take_out(&mut self, core: &mut Core<L, C>, at: usize) {
        if <registry::FaceTable<FaceRec<C, L>> as FacePlaces<Face<C, L>, LinkCount>>::TAKES {
            core.remove_face(at);
        }
    }

    fn begin_handshake(&mut self, core: &mut Core<L, C>, at: usize) -> LinkInput {
        core.begin_handshake(at, self.id, self.read, self.last)
    }

    fn dial(&mut self, core: &mut Core<L, C>, at: usize, row: usize) -> LinkInput {
        core.dial_endpoint(at, row, self.read, self.last)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> Core<L, C> {
    /// What a dispatch of a face is handed of the session ([`Dispatch`]): its state and its face
    /// table, each borrowed for the dispatch.
    fn hand(&mut self) -> Dispatch<'_, FaceRec<C, L>> {
        Dispatch::over(&mut self.session)
    }

    /// Whether the session holds a group the write filters do not ask, which is sent a write
    /// whatever a filter says (`CoopEngine::holds_back_in`).
    fn filters_left_unasked(&self) -> bool {
        #[cfg(feature = "group")]
        if self
            .transport
            .groups()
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
        if self.verdicts_at.get() == Some(inputs) {
            return;
        }
        self.verdicts_at.set(Some(inputs));
        let rows = tables.kept_write_filters();
        let scoped = self.policy.write_filter_scope() != WriteFilterScope::Off;
        let peers = self.peers();
        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
        published.ways.publish(rows);
        // A group is no one node's link, so one the filters do not ask lets no write of a filter
        // addressed to a node through.
        published.verdicts.publish(rows, |row| {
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
    fn passes_ended_links(&self) -> bool {
        self.config.whatami != WhatAmI::Client
    }
}

/// How one face took a declaration's or a get leg's send ([`face_took`]).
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

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> Core<L, C> {
    /// The first place past the dial role's no face holds a row at, where the next face taken
    /// beside it goes, a group's among them: none where every place is held, and none in a table
    /// of the dial role's face alone.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn free_place(&self) -> Option<usize> {
        let faces = &self.session.faces;
        (1..faces.places()).find(|at| faces.kind(*at).is_none())
    }

    /// Run a session over `opened` as face `face`, in `role`: the handshake begun, its task
    /// spawned on the session's local set and stepped once so that an initiator's InitSyn is sent
    /// now and not after the wait of the next read. The link is the same whichever end opened
    /// it; the role is the handshake's alone. [`TransportRefusal::EntropyUnavailable`] when the
    /// platform gives no cookie key for the attempt.
    #[cfg(wz_round)]
    fn open_wire(
        &mut self,
        face: HeldFace,
        opened: OpenedLink<L::Pump, LinkCount>,
        role: SessionRole,
        endpoint: Option<&DialEndpoint>,
    ) -> Result<WireOf<C, L>, TransportRefusal> {
        let wire = self.start_wire(face, opened, role, endpoint)?;
        self.run_tasks();
        Ok(wire)
    }

    /// [`Self::open_wire`] up to the first step of the task: the link's session, its gates and its
    /// task made, and the task spawned. Never inlined, for the stack: what is built here (the
    /// session's parameters moved into its actions, the gates over the link, the task's closure)
    /// lies in this frame alone, which has returned before the task first runs, so the frame of
    /// the caller the session's first steps run under (a dial, a face's poll) holds only the wire
    /// handed back.
    #[cfg(wz_round)]
    #[inline(never)]
    fn start_wire(
        &mut self,
        face: HeldFace,
        opened: OpenedLink<L::Pump, LinkCount>,
        role: SessionRole,
        endpoint: Option<&DialEndpoint>,
    ) -> Result<WireOf<C, L>, TransportRefusal> {
        let params = self.link_params()?;
        // A face held has its record, whose slot the link's end owes into: reached where the
        // record lies, in the face's place, which the table's store holds apart from the
        // session's state the link's making borrows.
        let Some(owed) = self
            .session
            .faces
            .face(face.at())
            .map(|record| NonNull::from(&record.owed))
        else {
            return Err(TransportRefusal::NoTask(SpawnRefusal::NoTaskCell));
        };
        // The link's session is the transport's to make; what the session's tables keep of the
        // link, its gates and what its task hands its reads to are the session's (`LinkMaking`).
        let mut calls = LinkMaking {
            session: &mut self.session,
            face,
            #[cfg(feature = "shared-key-ids")]
            reads_key_ids: false,
            registry_lend: &self.registry_lend,
            limits: resolve_limits(&self.config),
            #[cfg(feature = "interest-answer")]
            answers_interests: self.policy.interest_answer(),
        };
        // SAFETY: the slot lies in the face's record, which stays in its row of the face table
        // longer than the face's link, and is paid after each pass (`run_tasks_at`); no borrow of
        // the session's state reaches the place it lies in.
        let made = unsafe {
            self.transport.make_wire(
                &mut calls,
                opened,
                OpenedAs {
                    face: face.id(),
                    role,
                    endpoint,
                },
                WireMaking {
                    params,
                    local: &self.local,
                    entropy: &mut self.entropy,
                    clock: &self.session_time,
                    timeouts: self.config.timeouts,
                },
                owed.as_ref(),
            )
        };
        #[cfg(feature = "shared-key-ids")]
        let reads_key_ids = calls.reads_key_ids;
        #[cfg(not(feature = "shared-key-ids"))]
        let reads_key_ids = false;
        if made.is_ok() {
            self.link_tables(face, reads_key_ids);
        }
        made
    }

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

    /// Install the session's gate ([`Self::key_gate`]) on its tables, where a peer's message, a
    /// key it declares and a local declaration are judged, and on the replies of its own
    /// queryables; each face is given it as its link comes up (`Self::link_tables`). Before the
    /// first link is opened, so nothing reaches the session past a gate it has not.
    #[cfg(feature = "key-set-closed")]
    fn install_key_gates(&mut self) {
        let gate = self.key_gate();
        tables_mut(&mut self.session.app).set_key_gate(gate);
        #[cfg(feature = "local-queryable")]
        self.session.gets.own.replies.set_key_gate(gate);
    }

    /// Tell the session's tables whether they keep a row of each subscriber Interest a peer asks,
    /// as the session's `interest-future` policy says; off, as zenoh-pico's multicast answer, an
    /// Interest is answered by subscription and nothing of it is kept. A session whose links
    /// answer (`interest-answer` on) keeps them whatever `interest-future` says, as a link's answer
    /// keeps what it is asked: an AGGREGATE Interest (a client's write filter) is answered under
    /// its own key, and a later subscription is told a FUTURE one as its answer. Before the first
    /// link is opened, so no peer asks one first.
    #[cfg(wz_interest_future)]
    fn keep_peer_interests(&mut self) {
        let keeps = self.policy.interest_future() || self.policy.interest_answer();
        tables_mut(&mut self.session.app).keep_interests(keeps);
    }

    /// Tell the set of face `face`, in its record, what each link it is opened over states: the
    /// answer its session gives a query of its peer whose key its tables cannot resolve, the
    /// session's policy, and, where the link was handed them (`reads_key_ids`), the key ids every
    /// node shares, which its tables read from then on. Before the link carries anything.
    fn link_tables(&mut self, face: HeldFace, reads_key_ids: bool) {
        let answer = self.policy.query_unanswerable_final();
        let reply_keys = self.config.reply_keys;
        #[cfg(all(feature = "key-set-closed", feature = "query"))]
        let gate = self.key_gate();
        if let Some(set) = self.session.faces.set_mut(face) {
            set.answer_unresolved_with(answer);
            set.read_reply_keys_in(reply_keys);
            #[cfg(all(feature = "key-set-closed", feature = "query"))]
            set.replies.set_key_gate(gate);
            #[cfg(feature = "shared-key-ids")]
            if let (true, Some(ids)) = (reads_key_ids, &self.session.key_ids) {
                set.read_shared_key_ids(ids.clone());
            }
        }
        // What the peers declared is read again under the ids the face's tables read now.
        if reads_key_ids {
            self.session.matching.wrote();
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
        };
        Ok(params)
    }

    /// The times the life of each of the session's links is counted in: asked of a face taken
    /// beside the dial role's, which only this build holds.
    #[cfg(feature = "listen")]
    fn link_times(&self) -> LinkTimes {
        link_times(&self.config)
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
            let persistence = self.config.persistence;
            let mut kept = false;
            let mut passed = None;
            for row in 0..self.transport.endpoints.listens() {
                let listened = self.listen_retrying(
                    |refused| {
                        matches!(refused, TransportRefusal::Listen(why) if matches!(why.why, Refusal::Link(_)))
                    },
                    |core| core.transport.listen_row(row),
                );
                match listened {
                    Ok(()) => kept = true,
                    Err(why) if persistence.listen_required => return Err(why.into()),
                    Err(why) => passed = Some(why),
                }
            }
            let opens_else = self.transport.endpoints.dials() > 0 || !self.config.groups.is_empty();
            match passed {
                Some(why) if !self.goes_on_without(None, kept || opens_else) => Err(why.into()),
                _ => Ok(()),
            }
        }
        #[cfg(not(feature = "listen"))]
        {
            self.transport.listen_on_config()?;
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
        let mut pace = RetryPace::from(self.config.persistence.listen, 0);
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

    /// Have the dial role's face rest where no endpoint answers its open, for a session that holds
    /// a port the open kept and is not told to fail on its endpoints to dial
    /// (`UnicastLink::rest_when_unreached`), and answer whether an end of its walk is then the
    /// open's partial connectivity (`dial_refusal`): a port listens and the session is told to
    /// fail. A port whose open is still under way does not listen yet, so it makes no partial
    /// connectivity; the rest it gives the face holds while the port may still listen, and a
    /// refusal of the port that leaves the session none ends the rest (`Self::judge_ports`).
    fn rest_or_require(&mut self) -> bool {
        #[cfg(feature = "listen")]
        {
            let links = &self.transport.links;
            if !links.listens() {
                return false;
            }
            if self.config.persistence.connect_required {
                return links.ports_listening();
            }
            if let Some(place) = self.session.faces.get_mut(0) {
                place.row.life.rest_when_unreached();
            }
            false
        }
        #[cfg(not(feature = "listen"))]
        {
            false
        }
    }

    /// Whether an open told to reach every endpoint it dials reached fewer
    /// (`Self::besides_short`); a build without `listen` dials no face besides the dial role's.
    /// The direct read's open asks it of the faces it dialled besides (`open_besides`).
    #[cfg(wz_round)]
    fn open_short(&self) -> bool {
        #[cfg(feature = "listen")]
        {
            self.besides_short()
        }
        #[cfg(not(feature = "listen"))]
        {
            false
        }
    }

    /// Dial the session's endpoint at `row` for the face at `at`, and say what came of it as the
    /// input of the face's life. A dial the network has not answered yet is left under way in the
    /// face and asked at the steps that follow, so no dial is waited for while the session is
    /// held; one answered at once with a link has it kept in `read`, with its endpoint, for the
    /// handshake the life asks for next. A refusal is kept in `last`, with no text. A dial names
    /// its endpoint by its row of the session's endpoint texts, which holds the text.
    #[cfg(wz_round)]
    fn dial_endpoint(
        &mut self,
        at: usize,
        row: usize,
        read: &mut ReadDial<L::Pump>,
        last: &mut Option<TransportRefusal>,
    ) -> LinkInput {
        match self.transport.dial_row(&mut self.session.faces, at, row) {
            Err(why) => {
                *last = Some(TransportRefusal::unreachable(EndpointAt::Dial(row), why));
                LinkInput::DialRefused
            }
            // Put in the face where it was asked (`LinkSupervisor::ask_dial`).
            Ok(None) => LinkInput::DialPending,
            Ok(Some(Ok(opened))) => {
                read.answer = Some(Ok(opened));
                read.dialled = Some(DialEndpoint::Listed(row));
                LinkInput::DialMade
            }
            Ok(Some(Err(refused))) => {
                *last = Some(TransportRefusal::unreachable(
                    EndpointAt::Dial(row),
                    Refusal::Link(refused),
                ));
                LinkInput::DialRefused
            }
        }
    }

    /// Begin the handshake of the link the dial of the face at `at`, numbered `id`, made: the
    /// link and the endpoint it came from, as `read` holds them. The face holds the link from then on,
    /// and the input of its life says whether the handshake began; why it did not is kept in
    /// `last`. A task refused is not the endpoint's (the next one would be refused the same),
    /// and no cookie key for the attempt is not a reason any endpoint can pass.
    #[cfg(wz_round)]
    fn begin_handshake(
        &mut self,
        at: usize,
        id: FaceId,
        read: &mut ReadDial<L::Pump>,
        last: &mut Option<TransportRefusal>,
    ) -> LinkInput {
        let endpoint = read.dialled.take();
        let Some(answered) = read.answer.take() else {
            return LinkInput::HandshakeRefused(HandshakeRefusal::Endpoint);
        };
        let opened = self
            .transport
            .dialled(endpoint.as_ref(), answered)
            .and_then(|opened| {
                self.open_wire(
                    HeldFace::new(at, id),
                    opened,
                    SessionRole::Initiator,
                    endpoint.as_ref(),
                )
            });
        match opened {
            Ok(wire) => {
                self.transport
                    .links
                    .put_link(&mut self.session.faces, at, Link::Wire(wire));
                LinkInput::HandshakeBegun
            }
            Err(refused) => {
                let why = match refused {
                    TransportRefusal::EntropyUnavailable => HandshakeRefusal::Fatal,
                    TransportRefusal::NoTask(_) => HandshakeRefusal::Task,
                    _ => HandshakeRefusal::Endpoint,
                };
                *last = Some(refused);
                LinkInput::HandshakeRefused(why)
            }
        }
    }

    /// Move the links on as [`Self::poll_links`] does, unless the last move left them settled and
    /// nothing that moves them came since: no face's link ended, no face or port was changed
    /// through the faces' table, and no face is due by `now_us` ([`LinksSettled`]). A session
    /// whose links are all up, and stay so, then looks at each face's task alone, one load a face,
    /// and turns no face's life, replay or dial until one of those comes. `Err` as
    /// [`Self::poll_links`], the reason in `last`.
    #[cfg(wz_round)]
    fn move_links(
        &mut self,
        redial_ms: Option<u64>,
        now_us: u64,
        last: &mut Option<TransportRefusal>,
    ) -> Result<(), SessionEnds> {
        let moves = self.transport.links.moves();
        if self.links_settled.is_some_and(|settled| {
            settled.moves == moves
                && now_us < settled.due_us
                && !self
                    .session
                    .faces
                    .faces()
                    .any(|face| face.link.wire().is_some_and(|wire| wire.finished()))
        }) {
            return Ok(());
        }
        self.links_settled = None;
        self.poll_links(redial_ms, now_us, last)?;
        self.links_settled = self.links_settle();
        Ok(())
    }

    /// What the links are settled at after a move: `None` while a face dials, is in its
    /// handshake or stands by for a node, while a face's link ended, while a port is to be asked
    /// for a connection, or while the session holds a group, each of which a step moves on by
    /// what it reads and not by a time or a change counted.
    #[cfg(wz_round)]
    fn links_settle(&self) -> Option<LinksSettled> {
        #[cfg(feature = "group")]
        if self.transport.joins_groups() {
            return None;
        }
        let links = &self.transport.links;
        #[cfg(feature = "listen")]
        if links.ports_to_ask() {
            return None;
        }
        let mut due_us = u64::MAX;
        for (_, place) in self.session.faces.placed() {
            let face = place.face;
            let phase = place.row.life.phase();
            let at_us = match phase {
                LinkPhase::Up if face.link.wire().is_some_and(|wire| wire.finished()) => {
                    return None
                }
                LinkPhase::Up => face.replay.next_turn_ms().map(|ms| ms.saturating_mul(1000)),
                LinkPhase::Backoff { until_us } => Some(until_us),
                LinkPhase::Idle | LinkPhase::Closed => None,
                // A dial, a handshake, a stand-by, or a lost link's departure untold where the
                // session core holds one: a wildcard, as that variant follows the session core's
                // `face-departures`, which no `cfg` of this crate reads.
                _ => return None,
            };
            if let Some(at_us) = at_us {
                due_us = due_us.min(at_us);
            }
        }
        // A port refused after the open is listened on again at its time.
        #[cfg(feature = "listen")]
        if let Some(at_us) = links.ports_again_us() {
            due_us = due_us.min(at_us);
        }
        Some(LinksSettled {
            moves: links.moves(),
            due_us,
        })
    }

    /// The counts of the changes the step's bookkeeping follows, as they stand.
    fn seen(&self) -> Seen {
        Seen {
            moves: self.transport.links.moves(),
            written: self.session.matching.written(),
        }
    }

    /// Whether the step's bookkeeping has anything to do at `now_us`: the ledger's deadline
    /// passed or a count it follows moved, the Router holds a chain past its deadline, or a face's
    /// link ended. The Router's chains and a link's end come with the input the step's tasks
    /// read, so they are read as they stand and not kept in the ledger.
    #[cfg(wz_round)]
    fn owes_bookkeeping(&self, now_us: u64) -> bool {
        self.ledger.owes(now_us, self.seen())
            || self.session_time.ms_at(now_us) >= self.transport.router.due_ms()
            || self
                .session
                .faces
                .faces()
                .any(|face| face.link.wire().is_some_and(|wire| wire.finished()))
    }

    /// Settle the ledger after the bookkeeping ran: due at the earliest of the links' due time
    /// and the gets' deadlines, and owed at once while the links are not settled, which a step
    /// moves on by what it reads.
    fn settle_ledger(&mut self) {
        // The tables keep the earliest deadline of a standing get, a snapshot's among them, read
        // with no walk.
        #[cfg(feature = "query")]
        let gets_due_ms = self.session.next_get_deadline_ms().unwrap_or(u64::MAX);
        #[cfg(wz_round)]
        let (links_due_us, unsettled) = (
            self.links_settled
                .map_or(u64::MAX, |settled| settled.due_us),
            self.links_settled.is_none(),
        );
        // A face's own deadlines are its look's and its step's, which each read makes at them
        // (`direct`); the links owe the bookkeeping only the next turn of a replay a link owes
        // its peer, which only the bookkeeping takes. A face's due held here would be the one its
        // look saw before its step moved it, and would owe the bookkeeping at the next look.
        #[cfg(not(wz_round))]
        let (links_due_us, unsettled) = (
            self.session
                .faces
                .faces()
                .filter_map(|face| face.replay.next_turn_ms())
                .min()
                .map_or(u64::MAX, |turn_ms| turn_ms.saturating_mul(1000)),
            false,
        );
        let seen = self.seen();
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

    /// Move every face's link on, after the session was stepped, against the step's reading of the
    /// clock, `now_us`; see [`Self::poll_face`]. `redial_ms` is the wait of a group whose link
    /// was lost. `Err` when the session ends, which only the dial role's face can bring about,
    /// the reason in `last`.
    #[cfg(wz_round)]
    fn poll_links(
        &mut self,
        redial_ms: Option<u64>,
        now_us: u64,
        last: &mut Option<TransportRefusal>,
    ) -> Result<(), SessionEnds> {
        #[cfg(test)]
        self.link_polls.set(self.link_polls.get() + 1);
        // Each link's stack is read at the next step, whatever a wait found there since the last
        // move: a run of steps without a wait passes over a link no longer than this.
        #[cfg(any(feature = "listen", feature = "group"))]
        self.transport.links.links_moved(&self.session.faces);
        // The connections that arrived come first, so their handshakes are moved on in this pass.
        #[cfg(feature = "listen")]
        self.accept_links(last)?;
        // A group whose link was lost is let go of, and joined again when its time comes.
        #[cfg(feature = "group")]
        self.poll_groups(redial_ms);
        #[cfg(not(feature = "group"))]
        let _ = redial_ms;
        // From the last face to the first: a face that is gone is removed, which moves none of the
        // ones before it.
        for at in (0..self.session.faces.places()).rev() {
            self.poll_face(at, now_us, last)?;
        }
        // The endpoints besides the one the dial role's face settled on in this pass are dialled
        // now, each a face the next pass moves on.
        #[cfg(feature = "listen")]
        self.dial_besides(|_, _| true, |_| {});
        Ok(())
    }

    /// Move the link of the face at `at` on. A link that is up goes on with the telling when a
    /// turn of it is due (`replay`), or ends when the replay is given up on a send the link
    /// refused, and is then lost as any other link is. What became of the link, and what the
    /// session does about it, is the face's life's to say ([`UnicastLink`]): the transport reads
    /// the link into the life's input, and the session carries out what the life asks for
    /// ([`Self::carry_out`]). `Err` when the session ends, the reason left in `last`.
    #[cfg(wz_round)]
    fn poll_face(
        &mut self,
        at: usize,
        now_us: u64,
        last: &mut Option<TransportRefusal>,
    ) -> Result<(), SessionEnds> {
        let now_ms = now_us / 1000;
        let Some((id, up)) = self.session.faces.place(at).map(|place| {
            let up = place
                .face
                .up(place.row)
                .is_some_and(|wire| ReplayPacing::REACHABLE && !wire.finished());
            (place.row.id, up)
        }) else {
            return Ok(());
        };
        // A link that is up goes on telling its peer what the session holds, when a turn is due.
        // A turn the replay is given up on (a refused send, at once without a pace or when the
        // pace says so) ends the link here, with no Close, as
        // zenoh-pico clears a transport its reopen could not send its declarations over
        // (`vendor/zenoh-pico/src/net/session.c` @ `_z_transport_clear(&s->_tp);`); the driver
        // then finds it lost, so the dial role's face dials again and tells everything over the
        // next link, and any other face goes.
        // A build that reaches no pace told the peer everything when the link came up.
        if up && self.replay_turn(at, now_ms, core::marker::PhantomData) == TurnEnd::EndsLink {
            self.transport.links.abort_link(&self.session.faces, at);
            self.run_tasks();
        }
        let mut read = ReadDial::none();
        let step = self.transport.face_step(
            &mut self.session.faces,
            at,
            id,
            now_us,
            &mut read.answer,
            &mut read.dialled,
        );
        if step.effects.is_empty() {
            return Ok(());
        }
        self.carry_out(at, step.effects, &mut read, now_us, last)
    }

    /// Give the life of the face at `at` the input `input` at `now_us` and carry out what it
    /// asks for (`link_life::look`), through what a pass over the faces holds of its link with no
    /// dial read (`FaceLook`, `RoundIo`). `Err` as [`Self::carry_out`], the reason in `last`.
    #[cfg(wz_round)]
    fn give_face(
        &mut self,
        at: usize,
        input: LinkInput,
        now_us: u64,
        last: &mut Option<TransportRefusal>,
    ) -> Result<(), SessionEnds> {
        let Some(id) = self.session.faces.get(at).map(|place| place.row.id) else {
            return Ok(());
        };
        *last = None;
        let mut read = ReadDial::none();
        let mut face_look = FaceLook {
            core: self,
            at,
            io: RoundIo {
                id,
                read: &mut read,
                last,
            },
        };
        // The round reads each face's wake off its life when it plans its wait
        // (`LinkSupervisor::idle_wait`), so the answer's is not kept here.
        look(&mut face_look, input, now_us)
            .map(|_wake_us| ())
            .map_err(|SessionEnded| SessionEnds)
    }

    /// Carry out what the life of the face at `at` asks for (`effects`) with what a pass over the
    /// faces holds of its link (`FaceLook`, `RoundIo`, `link_life::carry`). `read` holds the
    /// face's dial as the step read it ([`ReadDial`]). `Err` when the session ends, the reason the
    /// last endpoint tried gave left in `last`, which every arm writes rather than hands back.
    #[cfg(wz_round)]
    fn carry_out(
        &mut self,
        at: usize,
        effects: Effects,
        read: &mut ReadDial<L::Pump>,
        now_us: u64,
        last: &mut Option<TransportRefusal>,
    ) -> Result<(), SessionEnds> {
        let Some(id) = self.session.faces.get(at).map(|place| place.row.id) else {
            return Ok(());
        };
        *last = None;
        // The dial the step read the refusal of is over, and its endpoint names the reason; one
        // the life gave up on with no answer read is given up by the look
        // (`FaceLook::give_up_dial`).
        if matches!(read.answer, Some(Err(_))) {
            if let Some(Err(refused)) = read.answer.take() {
                *last = Some(TransportRefusal::unreachable(
                    EndpointAt::of_dial(read.dialled.take().as_ref()),
                    Refusal::Link(refused),
                ));
            }
        }
        let mut face_look = FaceLook {
            core: self,
            at,
            io: RoundIo { id, read, last },
        };
        // As in `Self::give_face`, the answer's wake is not kept.
        carry(&mut face_look, effects, now_us)
            .map(|_wake_us| ())
            .map_err(|SessionEnded| SessionEnds)
    }

    /// What a lost link of the face at `at`, numbered `id`, takes with it: its peer's chains,
    /// its room, what its peer declared, and the face's watchers are told it went, for `told`
    /// when the caller read why off the link's session, else for what the row or the link says.
    fn lose_face_link(&mut self, at: usize, id: FaceId, told: wz_session_core::link::LinkCause) {
        #[cfg(not(feature = "connectivity"))]
        let _ = told;
        // The face is read before its facts go: what it was is what a watcher is told, its row
        // moved out of the facts, which go below, into the face's place, held untold there and
        // handed out once the session is let go of. Read whether or not the link's session was
        // seen to end before the loss.
        #[cfg(feature = "connectivity")]
        if self.session.faces_watched() {
            let SessionState {
                faces, watchers, ..
            } = &mut self.session;
            if let Some(place) = self.transport.links.place_mut(faces, at) {
                // Why the link went: what the caller read off the link's session, else what the
                // read that saw its session end told the row (`Self::end_closed_facts`), else
                // read off the link's session as it goes. A session can note why its link ended
                // while it still counts as established, so the row may hold no cause yet.
                let ending = if told.is_stated() {
                    told
                } else {
                    place.face.link().wire().map_or(
                        wz_session_core::link::LinkCause::UNSTATED,
                        FaceSession::end_cause,
                    )
                };
                if let Some(mut row) = place.face.facts.as_mut().and_then(|facts| facts.row.take())
                {
                    if told.is_stated() || !row.cause.is_stated() {
                        row.cause = ending;
                    }
                    watchers.went(&mut place.told.untold, row);
                }
            }
        }
        let facts = self
            .session
            .faces
            .face(at)
            .and_then(|face| face.facts.as_ref());
        // The lost peer's chains end with its link: the next link's fragments would be spliced
        // onto them.
        if let Some(zid) = facts.and_then(|facts| facts.peer) {
            self.transport.end_peer_chains(&zid);
        }
        self.transport
            .links
            .put_link(&mut self.session.faces, at, Link::Idle);
        // What the lost link's peer was told went with it: the next link's peer holds nothing.
        if let Some(face) = self.transport.links.face_mut(&mut self.session.faces, at) {
            face.replay.discard();
            face.facts = None;
        }
        self.rooms.forget(at);
        self.lose_link(id);
    }

    /// Read the face at `at` as one that no longer stands (`UpFacts`) once its link's session is
    /// no longer `established`, as the face's own read, which steps the link, reads it off its
    /// own handle on the link's actions: called by that read under the session's lock and before
    /// it lets go of it, so a face stands for a reader of the session exactly while its link's
    /// session does, and the look lends nothing of the face's send place, which a send may hold.
    /// Its facts stay until the loss is taken, which is told by them.
    #[cfg(not(wz_round))]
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
            .transport
            .links
            .face_mut(&mut self.session.faces, at)
            .and_then(|face| face.facts.as_mut())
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
    /// next pass over the faces takes it as lost (`poll_face`). `tx` is what the caller holds
    /// of the one link, taken with its place before the session's lock
    /// (`CoopEngine::live_on_link`), through which that link is told.
    fn redeclare(&mut self, tx: LinkTxOf<'_, C, L>) -> usize {
        let now_ms = self.clock.now_us() / 1000;
        let places = self.session.faces.places();
        (0..places)
            .filter(|&at| self.redeclare_on(at, now_ms, tx))
            .count()
    }

    /// Tell the peer of the face at `at` everything the session holds again (`redeclare`),
    /// through `tx`: whether it was told, which a place with no face, or a face whose link is not
    /// up, is not.
    fn redeclare_on(&mut self, at: usize, now_ms: u64, tx: LinkTxOf<'_, C, L>) -> bool {
        let up = self
            .session
            .faces
            .place(at)
            .is_some_and(|place| place.face.up(place.row).is_some());
        if !up {
            return false;
        }
        match self.begin_replay(at, now_ms, tx) {
            TurnEnd::Kept => true,
            TurnEnd::EndsLink => {
                if let Some(wire) = self
                    .session
                    .faces
                    .place(at)
                    .and_then(|place| place.face.up(place.row))
                {
                    wire.abort();
                }
                false
            }
        }
    }

    /// Send each face's peer what the application's declaration or undeclaration of a subscriber
    /// owes its Interests ([`Dispatch::settle`]) now: the reconcile that stages it otherwise runs
    /// at the next event of the link's session, a record or a keep-alive, up to a keep-alive
    /// interval later, and not at all while the program does not step the session.
    ///
    /// `tx` is what the caller holds of a face, taken with its place before the session's lock
    /// (`CoopEngine::live_on_link`), through which that face is settled.
    #[cfg(wz_interest_answer)]
    fn settle_faces(&mut self, tx: LinkTxOf<'_, C, L>) {
        // A build that does not answer its links' Interests dropped each unread
        // (`lent_interest`), so no link holds one to settle; nor does a link of a build that
        // answers under the session's policy off.
        #[cfg(feature = "interest-answer")]
        self.settle_links(tx);
        #[cfg(not(feature = "interest-answer"))]
        let _ = tx;
        // What a group's records owe its members is sent through its stage at once, by the drain
        // a read settles every face's records by: where the read steps each face itself, a group's
        // sink is handed as the one type the read answers a face's records through, so the drain
        // is one body for links and groups.
        #[cfg(feature = "group")]
        for (_, group) in wz_runtime_coop::transport::GroupRows::placed(&self.transport.groups)
            .filter(|(_, group)| !group.has_ended())
        {
            #[cfg(not(wz_round))]
            let replies =
                &wz_session_core::response_sink::FaceSink::<&LinkActions<C, SinkOf<L>>, _>::Group(
                    group.replies(),
                );
            #[cfg(wz_round)]
            let replies = group.replies();
            Dispatch::over(&mut self.session)
                .settle(HeldFace::new(group.at(), group.id()), replies);
            // What the settle queued, finding the group's row's send place held by this operation,
            // is sent through that hold.
            #[cfg(not(wz_round))]
            through_group::<L, C>(group, tx, |push| group.send_queued(push));
        }
    }

    /// The links' part of [`Self::settle_faces`]: out of line, so a build that answers no link's
    /// Interest is seen by its symbols to link none of it.
    #[cfg(all(wz_interest_answer, feature = "interest-answer"))]
    #[inline(never)]
    fn settle_links(&mut self, tx: LinkTxOf<'_, C, L>) {
        #[cfg(wz_round)]
        let _ = tx;
        for at in 0..self.session.faces.places() {
            // The face's link, read off its record while its row, a field of the same place, is
            // written: the place borrowed once, its fields apart.
            let Some(place) = self.session.faces.place_mut(at) else {
                continue;
            };
            if place.row.life.phase() != wz_session_core::link_life::LinkPhase::Up {
                continue;
            }
            let Some(wire) = place.face.link.wire() else {
                continue;
            };
            let app: &mut App = &mut self.session.app;
            let delivery: &mut RoundDelivery = &mut self.session.delivery;
            let carried = OnThisThread((&mut **place.row, app, delivery));
            let settle = move |actions: &LinkActions<C, SinkOf<L>>| {
                let (set, app, delivery) = carried.get();
                registry::settle_set(app, delivery, set, actions);
            };
            // The face whose place the caller holds is settled through the wire it holds.
            #[cfg(not(wz_round))]
            if let Some(held) = tx.held_wire(wire) {
                if let Some(link) = held {
                    settle(&link.actions);
                }
                continue;
            }
            // A link another holder has now is settled at its next event.
            let _ = wire.try_session(move |session| settle(&session.actions));
        }
    }

    /// [`Self::bring_up_with`] where the face's record holds its link's session itself: what the
    /// link says of its peer is read off it in place.
    #[cfg(wz_round)]
    fn bring_up(&mut self, at: usize, now_us: u64) {
        let batching = self.batching;
        let facts = match self
            .session
            .faces
            .face(at)
            .and_then(|face| face.link.wire())
            .map(|wire| {
                wire.try_session(|session| {
                    // Before its replay is sent, so the window holds that too.
                    if batching {
                        batch_link(&session.actions, BatchStep::Start);
                    }
                    UpFacts::of(session)
                })
            }) {
            Some(Lend::Lent(facts)) => facts,
            _ => return,
        };
        self.bring_up_with(at, now_us, facts);
    }

    /// The face at `at`, whose handshake completed, holds its link up, its peer as `facts` says:
    /// what the session holds is
    /// declared over it from here on, and the watchers of the faces are told it came up. The link
    /// was admitted in its handshake (`install_link_admission`), so a link that got this far is
    /// the session's link to its node, and no other link to the node is kept beside it. A first
    /// turn the replay is given up on ends the link at once, and the next pass over the faces
    /// takes it as lost (`poll_face`). Where the read steps the link itself, it reads `facts`
    /// off its own handle on the link's actions, so nothing of the face's send place is lent.
    fn bring_up_with(&mut self, at: usize, now_us: u64, facts: UpFacts) {
        let Some(face) = self.session.faces.face(at) else {
            return;
        };
        let Some(wire) = face.link.wire() else {
            return;
        };
        // The work form's task reads nothing of an accepted link before its admission is granted;
        // a read that steps each face where it lies is given the face once it is admitted.
        #[cfg(all(feature = "listen", wz_round))]
        wire.gate.pump().grant();
        // A publish goes to the links that are up, so theirs are the rooms it asks.
        if let Some(on) = wire.room_wait() {
            self.rooms.hold(at, on);
        }
        // A face whose row its watchers are told by: its arrival is held untold below, and told
        // with the row its facts keep.
        #[cfg(feature = "connectivity")]
        let told = facts.row.is_some() && self.session.faces_watched();
        #[cfg(any(wz_interest_answer, feature = "listen"))]
        let peer_hat = facts.peer_hat;
        if let Some(face) = self.transport.links.face_mut(&mut self.session.faces, at) {
            // The names the row names are the face's from here on, kept with its place.
            #[cfg(feature = "connectivity")]
            let facts = facts.names_into(&mut face.names);
            face.facts = Some(facts);
        }
        // The link is now one the session's sends go through: what was planned over the links
        // before it no longer holds (`LinkSupervisor::generation`).
        self.transport.links.establish(&self.session.faces, at);
        // What an open told to reach every endpoint it dials reads (`Self::besides_short`).
        #[cfg(feature = "listen")]
        self.note_besides_up(at);
        #[cfg(any(wz_interest_answer, feature = "listen"))]
        self.owe_link_initial_final(at, peer_hat);
        #[cfg(wz_round)]
        if self.begin_replay(at, now_us / 1000, core::marker::PhantomData) == TurnEnd::EndsLink {
            self.transport.links.abort_link(&self.session.faces, at);
        }
        // The one link's first turn goes through its wire, which the read takes with the link's
        // place once the look that brought it up has let go of the session's lock
        // (`CoopEngine::turn_replay`).
        #[cfg(not(wz_round))]
        self.start_replay(at, now_us / 1000);
        #[cfg(feature = "connectivity")]
        if told {
            let SessionState {
                faces, watchers, ..
            } = &mut self.session;
            if let Some(place) = faces.get_mut(at) {
                watchers.came(&mut place.told.untold);
            }
        }
    }

    /// Join every group the config lists, each a face of its own whose session is a task of the
    /// session's local set, stepped once here so that its first JOIN leaves now. A group the
    /// network joins no group for, or whose session ended at its first step (its link did not
    /// open), is joined again at the pace of the open's persistence while the network refuses it
    /// (`Self::listen_retrying`), then judged as a port the open could not listen on
    /// (`Self::goes_on_without`): passed over, or [`OpenError::Group`] for it; a build without
    /// `group` answers every group so.
    fn join_groups(
        &mut self,
        mut make_row: impl FnMut(&Self, usize) -> Result<(), OpenError>,
    ) -> Result<(), OpenError> {
        #[cfg(not(feature = "group"))]
        let _ = &mut make_row;
        #[cfg(feature = "group")]
        for at in 0..self.config.groups.len() {
            // The open counts a set of tables and a receive buffer for each group up to the
            // build's task cells (`MAX_TASKS`), and a task cell too where each group's session is
            // a task (`wz_round`), so a group past them is refused as its spawn would be there,
            // before it takes a set: a set left beside them is a face's that `max_faces` admits,
            // and no buffer is left for the group's datagrams.
            if at >= caps::MAX_TASKS {
                return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
            }
            let id = self.transport.links.next_face_id();
            // The group's place is the face table's first free one (the registry's places size
            // the table).
            let Some(at_place) = self.free_place() else {
                return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
            };
            // The group's row of the reads is made before its place takes the group's record.
            make_row(self, at_place)?;
            // The group's row first, its set made where it lies in the session's table of faces,
            // then its record: the group's task dispatches to its tables from its first step. They
            // are the face's for as long as the session holds the group, across its joins, and
            // answer a query whose key they cannot resolve by the session's policy.
            {
                let times = link_times(&self.config);
                let reply_keys = self.config.reply_keys;
                #[cfg(all(feature = "key-set-closed", feature = "query"))]
                let gate = self.key_gate();
                let Core {
                    transport,
                    session,
                    policy,
                    ..
                } = &mut *self;
                // SAFETY: `make_place` writes the place whole, the row's set columns by the sets'
                // maker.
                let taken = unsafe {
                    session
                        .faces
                        .take(at_place, FaceKind::Group, |place, sets| {
                            registry::make_place(
                                place,
                                id,
                                (times, LinkRole::Taken, 0),
                                link_sets::group(at),
                                |row| sets.make_set(at_place, row),
                                // The face's record is built as its link is placed in it.
                                |record| {
                                    record.write(wz_runtime_coop::faces::TablePlace::free());
                                },
                            );
                        })
                };
                if taken.is_none() {
                    return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
                }
                let made = transport
                    .links
                    .vacant_place(&mut session.faces, at_place)
                    .and_then(|place| {
                        // SAFETY: nothing else reaches the place.
                        place.fill(|place| unsafe { Face::group_in(place) })
                    });
                if made.is_none() {
                    session.faces.let_go(at_place);
                    return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
                }
                let Some(place) = session.faces.get_mut(at_place) else {
                    return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
                };
                let set = &mut *place.row;
                set.answer_unresolved_with(policy.query_unanswerable_final());
                set.read_reply_keys_in(reply_keys);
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
            }
            let held = HeldFace::new(at_place, id);
            let joined = self.listen_retrying(
                |refused| {
                    matches!(refused, OpenError::Group(why) if matches!(why.why, Refusal::Link(_)))
                },
                |core| core.join_group(held, at),
            );
            let group = match joined {
                Ok(group) => group,
                Err(refused) => {
                    self.session.departed.remove_face(
                        #[cfg(feature = "query")]
                        &mut self.session.gets,
                        &self.session.matching,
                        id,
                    );
                    self.transport
                        .links
                        .drop_face(&mut self.session.faces, at_place);
                    self.session.faces.let_go(at_place);
                    // A group the stack did not join is judged as a port the open could not
                    // listen on: passed over where the session goes on without it.
                    let ahead = self.transport.endpoints.dials() > 0
                        || at.saturating_add(1) < self.config.groups.len();
                    if matches!(refused, OpenError::Group(_)) && self.goes_on_without(None, ahead) {
                        continue;
                    }
                    return Err(refused);
                }
            };
            // The group is held apart from its row, in its row of the table of groups.
            self.transport.groups.hold(at_place, group);
            self.transport.links.advance_face_id();
        }
        #[cfg(not(feature = "group"))]
        if !self.config.groups.is_empty() {
            return Err(OpenError::Group(EndpointRefusal::new(
                EndpointAt::Group(0),
                Refusal::GroupsNotBuilt,
            )));
        }
        Ok(())
    }

    /// What the group the config states in row `row` is joined with as the face `face` names,
    /// whose tables the registry holds at its place: the stack joins the group, and the
    /// parameters, the waits and the session's places its session runs with, read off the
    /// config's one copy of the group. [`OpenError::Group`] when the stack joins no such group,
    /// naming it by its row.
    #[cfg(feature = "group")]
    fn group_joining(
        &mut self,
        face: HeldFace,
        row: usize,
    ) -> Result<GroupJoining<SinkOf<L>, C, GroupOf<L>>, OpenError> {
        // The group's row of the session's table of groups, made at the open for each group the
        // config states up to the build's task cells, which a join of the group again finds as the
        // join before left it; and the config's one copy of the group, which no join copies.
        let (Some(slot), Some(join)) =
            (self.transport.groups.slot(row), self.config.groups.get(row))
        else {
            return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
        };
        let halves = self
            .transport
            .open_group(&join.endpoint)
            .map_err(|why| OpenError::Group(EndpointRefusal::new(EndpointAt::Group(row), why)))?;
        #[cfg(all(test, feature = "std"))]
        seams::group_join_answered(row);
        let params = join.profile.params(
            self.config.whatami,
            self.transport.wire_zid,
            self.config.tx_queue,
            self.config.link_rx,
            self.policy,
            *resolve_limits(&self.config),
        );
        // The width the group's Join states and the origin its conduits start at, where its
        // endpoint states them apart from the session's (`link-settings`).
        #[cfg(feature = "link-settings")]
        let stated = self
            .transport
            .link_settings
            .of(Some(join.endpoint.as_str()));
        #[cfg(feature = "link-settings")]
        let params = wz_session_core::multicast_params::MulticastParams {
            seq_num_res: stated
                .and_then(|stated| stated.sn_resolution)
                .map_or(params.seq_num_res, |width| width as u8),
            ..params
        };
        // A member's query is held, and answered, under the group's own generation, as a link's
        // is under its; each join of the group is a generation of its own.
        #[cfg(feature = "queryable")]
        let generation = self.session.plane.next_generation();
        // The group is handed a record of its datagrams only while the round of deliveries has the
        // room one record of the group's batch can take (decision Q4), as a link is.
        #[cfg(wz_round)]
        let record_room = crate::round::read_room::<
            { caps::MAX_SUBSCRIPTIONS },
            { caps::MAX_LIVELINESS_SUBSCRIPTIONS },
        >(resolve_limits(&self.config));
        // A message the session puts on the group waits for room by running the session's tasks,
        // the group's among them, on the session's clock; where the read steps the group's session
        // itself, by the group's own write of its stage, on the same clock: the session's one pace.
        let pace = alloc::rc::Rc::clone(&self.group_pace);
        // The gate table the group's driver is placed on a gate of: the group's own, which every
        // holder of a place on it keeps a count on.
        let gates = wz_runtime_coop::gates::new_gates().ok_or(OpenError::HeapRefused)?;
        Ok(GroupJoining {
            face,
            declarations: join.declarations,
            #[cfg(feature = "connectivity")]
            label: group::GroupLabel::of(join, row),
            row,
            transport: halves.transport,
            receive: halves.receive,
            #[cfg(wz_round)]
            record_room,
            slot,
            // SAFETY: a group's transport is driven by the session's step alone, under its lock;
            // the round's handle is held by the group, which the session's tasks hold, all dropped
            // before its state (`Core`'s fields), whose round's owner changes it no more.
            #[cfg(wz_round)]
            lane: unsafe { self.session.lane.share() },
            params,
            #[cfg(wz_round)]
            policy: self.policy,
            limits: *resolve_limits(&self.config),
            pace,
            gates,
            #[cfg(feature = "queryable")]
            generation,
            #[cfg(feature = "link-settings")]
            initial_sn: stated.and_then(|stated| stated.initial_sn),
        })
    }

    /// Join the group the config states in row `row` as the face `face` names, whose
    /// tables the registry holds at its place: the stack joins the group, and its session, with a
    /// fresh dispatcher, is spawned on the session's local set and stepped once.
    /// [`OpenError::Group`] when the stack joins no such group or the session ended at its first
    /// step (its link did not open).
    #[cfg(all(feature = "group", wz_round))]
    fn join_group(
        &mut self,
        face: HeldFace,
        row: usize,
    ) -> Result<GroupFace<SinkOf<L>, C, GroupOf<L>>, OpenError> {
        let joining = self.group_joining(face, row)?;
        #[cfg(feature = "queryable")]
        let generation = joining.generation;
        #[cfg(feature = "queryable")]
        // SAFETY: the dispatch is held by the group's task, which the engine's links' end stops
        // and runs to its end (`Core::end_links`) before the session's state, which owns the
        // plane, is dropped.
        let dispatch = group::dispatch::<SinkOf<L>, C, GroupOf<L>, _>(
            self.registry_lend.clone(),
            face,
            unsafe { self.session.plane.share() },
            generation,
        );
        #[cfg(not(feature = "queryable"))]
        let dispatch =
            group::dispatch::<SinkOf<L>, C, GroupOf<L>, _>(self.registry_lend.clone(), face);
        let group = GroupFace::join(&self.local, joining, dispatch, L::hold_group)
            .map_err(OpenError::NoTask)?;
        self.run_tasks();
        if group.has_ended() {
            return Err(OpenError::Group(EndpointRefusal::new(
                EndpointAt::Group(row),
                Refusal::GroupLinkDidNotOpen,
            )));
        }
        // A droppable publish that finds the session held asks the group's socket for room as it
        // asks a link's, and its wait goes with the face, at the face's place.
        if let Some(on) = group.room() {
            self.rooms.hold(face.at(), on);
        }
        Ok(group)
    }

    /// Join the group the config states in row `row` as the face `face` names, whose
    /// tables the registry holds at its place, where the read steps the group's session itself:
    /// the stack joins the group, and the face owes the row of its place in the read slots' table
    /// what the row's slot takes of the join, its session, with a fresh dispatcher, built in the
    /// row by the slot's holder (`CoopEngine::group_turn`). Its first step is the read's, which
    /// tells a link that did not open (`CoopEngine::first_group_steps`). [`OpenError::Group`]
    /// when the stack joins no such group.
    #[cfg(all(feature = "group", not(wz_round)))]
    fn join_group(
        &mut self,
        face: HeldFace,
        row: usize,
    ) -> Result<GroupFace<SinkOf<L>, C, GroupOf<L>>, OpenError> {
        let joining = self.group_joining(face, row)?;
        // SAFETY: the plane is read by the group's session in its row of the read slots' table,
        // which the session's close leaves (`CoopEngine::leave_group_rows`), a read that holds the
        // row leaves once it finds the session closed, and the engine's drop leaves first
        // (`DirectFace::let_go_owned`), before the session's state, which owns the plane, is
        // dropped.
        #[cfg(feature = "queryable")]
        let plane = unsafe { self.session.plane.share() };
        let group = GroupFace::join(
            joining,
            #[cfg(feature = "queryable")]
            plane,
            L::hold_group,
        )
        .ok_or(OpenError::HeapRefused)?;
        // A droppable publish that finds the session held asks the group's socket for room as it
        // asks a link's, and its wait goes with the face, at the face's place.
        if let Some(on) = group.room() {
            self.rooms.hold(face.at(), on);
        }
        Ok(group)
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
    #[cfg(feature = "query")]
    fn up_wire(&self, id: FaceId) -> Option<&FaceLink<C, L>> {
        self.session
            .faces
            .placed()
            .find_map(|(_, place)| place.face.up(place.row).filter(|_| place.row.id == id))
    }

    /// The head of the receive buffer `payload` lies in, for a subscriber that keeps the payload to
    /// take a share of the buffer rather than copy it: named only while the pool keeps another
    /// buffer free, so the links can read on while the payload is kept, and `None` for an empty
    /// payload or one that lies in no buffer of the pool.
    #[cfg(all(not(wz_round), not(wz_on_use)))]
    fn payload_cell(&self, payload: &[u8]) -> Option<wz_session_core::byte_cells::PayloadCell> {
        let pool = self.rx_shares.as_ref()?;
        if payload.is_empty() || pool.in_use() >= pool.capacity() {
            return None;
        }
        pool.payload_cell(payload.as_ptr())
    }

    /// The links of the faces that are up, each with its face's place: what a put is sent over.
    fn up_wires_at(&self) -> impl Iterator<Item = (usize, &FaceLink<C, L>)> {
        self.up_wires_on(Reach::every())
    }

    /// [`Self::up_wires_at`] of the faces `reach` takes a put to (`filter_scope`): those its set
    /// of links admits and, under `write-filter-scope = link`, those whose peer declared what its
    /// filter counts; of a put addressed to one node, that node's face alone, read off what the
    /// face's link said of its peer as it came up.
    fn up_wires_on<'r>(
        &'r self,
        reach: Reach<'r>,
    ) -> impl Iterator<Item = (usize, &'r FaceLink<C, L>)> + 'r {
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
            .filter_map(|(at, place)| Some((at, place.face.up(place.row)?)))
    }

    /// The places of the groups `reach` takes a put or a get to (`Reach::groups`): `None` for
    /// every group, read off each group's face, whose peers are its members.
    #[cfg(feature = "group")]
    fn groups_reached(&self, reach: Reach<'_>) -> Option<filter_scope::GroupPlaces> {
        let faces = &self.session.faces;
        reach.groups(self.transport.groups().map(|group| {
            let row = faces.get(group.at()).map(|place| &*place.row);
            (group.at(), group.declarations(), row)
        }))
    }

    /// `step` on the batch window of each group the session joined, under the session's lock,
    /// which a group's stage is written under where each group's session is a task: how many
    /// groups' windows took it.
    #[cfg(all(feature = "group", wz_round))]
    fn batch_groups(&self, step: BatchStep) -> usize {
        self.transport
            .groups()
            .filter(|group| match step {
                BatchStep::Start => group.batch_start(),
                BatchStep::Flush => group.batch_flush(),
                BatchStep::Stop => group.batch_stop(),
            })
            .count()
    }

    /// The link of the face at place `at` a query came over under `generation`, while it is up
    /// and still the link of that session: where the query's answer goes. Read off the face's
    /// record of the link, as a lend of the link may find it held by the face's own read. `None`
    /// once the place holds another session, whose peer never asked the query.
    #[cfg(feature = "queryable")]
    fn answer_wire(&self, at: usize, generation: u64) -> Option<&FaceLink<C, L>> {
        let place = self.session.faces.place(at)?;
        match (place.face.up(place.row), &place.face.facts) {
            (Some(wire), Some(facts)) if facts.generation == generation => Some(wire),
            _ => None,
        }
    }

    /// The place in the replay's order of the declaration `prefix` names, when the entity going is
    /// the last that holds it, and the links it was told to: read while the rows stand. `None`
    /// when the entity's key is named by no declaration, or another entity holds it too. The one
    /// reading of a last hold for every kind of entity and for the key's own release.
    #[inline(never)]
    fn prefix_retraction(&self, prefix: Option<KeyexprHandle>) -> Option<(usize, RowLinks)> {
        let prefix = prefix?;
        let row = tables(&self.session.app)
            .keyexprs()
            .get(prefix)
            .filter(|row| row.holds() <= 1)?;
        Some((self.place_of(DeclaredRow::of(prefix)), row.links()))
    }

    /// Give back one hold of the declaration `row` names, the last retracting it: its place read
    /// while it stands, then its row let go of, then the links told. The one body of a key's
    /// release, for a holder the program keeps and for a write filter's row alike.
    fn let_go_of_keyexpr(&mut self, row: KeyexprHandle, tx: LinkTxOf<'_, C, L>) {
        let place = self.prefix_retraction(Some(row));
        let retracted = tables_mut(&mut self.session.app).undeclare_keyexpr(row);
        // The row went before the links are told: a send never finds the table borrowed.
        self.retract_keyexpr(place, retracted, tx);
    }

    /// Tell the links whose peers were told of it, and each group the session joined, that the
    /// declaration `mapping_id`, which lay at `place` in the replay's order and was told to the
    /// links of its set, is retracted, once the tables let it go: what its last holder's going
    /// sends, after the rows went, so a send never finds the tables borrowed.
    #[inline(never)]
    fn retract_keyexpr(
        &mut self,
        place: Option<(usize, RowLinks)>,
        mapping_id: Option<ExprId>,
        tx: LinkTxOf<'_, C, L>,
    ) {
        let (Some((place, links)), Some(mapping_id)) = (place, mapping_id) else {
            return;
        };
        self.retract_at(place, Some(Retract::Keyexpr(mapping_id)), links, tx);
    }

    /// Ask each link, through `tx`, and each group the session joined for the tokens of the
    /// liveliness subscriber `handle`, from its row as it stands now. A subscriber its own
    /// history's callback undeclared asks nothing: its row is gone, and so is its place in the
    /// replay's order.
    #[cfg(feature = "liveliness")]
    fn ask_liveliness_subscriber(
        &mut self,
        handle: LivelinessSubscriberHandle,
        tx: LinkTxOf<'_, C, L>,
    ) {
        let stands = tables(&self.session.app)
            .liveliness_subscribers()
            .get(handle)
            .is_some();
        if !stands {
            return;
        }
        self.announce(DeclaredRow::of(handle), tx);
        // Each group the subscriber's links reach is asked as its declarations say.
        #[cfg(feature = "group")]
        {
            let tables = tables(&self.session.app);
            if let Some(row) = tables.liveliness_subscribers().get(handle) {
                let wire = group::wire_key_of(tables.wire_of(row.key()));
                let groups = self.transport.groups();
                for group in
                    groups.filter(|group| link_sets::reaches_group(row.links(), group.row()))
                {
                    through_group::<L, C>(group, tx, |push| {
                        group.ask_liveliness(
                            push,
                            row.id(),
                            row.key().as_str(),
                            &wire,
                            row.history(),
                        );
                    });
                }
            }
        }
    }

    /// Move each group on (`Self::upkeep_group`), where each group's session is a task of the
    /// session's local set: the round's bookkeeping walks the face table for them.
    #[cfg(all(feature = "group", wz_round))]
    fn poll_groups(&mut self, redial_ms: Option<u64>) {
        let now_us = self.clock.now_us();
        for at in 0..self.session.faces.places() {
            self.upkeep_group(at, now_us, redial_ms);
        }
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
    /// (`CoopEngine::group_turn`), so no read walks the face table again for the groups.
    #[cfg(feature = "group")]
    fn upkeep_group(&mut self, at: usize, now_us: u64, redial_ms: Option<u64>) {
        let again_at = |ms: u64| now_us.saturating_add(ms.saturating_mul(1000));
        let Some(group) = self.transport.group_at_mut(at) else {
            return;
        };
        let id = group.id();
        let row = group.row();
        let face = HeldFace::new(group.at(), id);
        #[cfg(wz_round)]
        let outcome = group.take_outcome(&self.local);
        #[cfg(not(wz_round))]
        let outcome = group.take_outcome();
        let rejoins = group.rejoins();
        if let Some(outcome) = outcome {
            // A join refused before any was joined is joined again when the judgment of it said,
            // not at the redial.
            #[cfg(not(wz_round))]
            let opened_again = group.take_open_again();
            #[cfg(wz_round)]
            let opened_again = None;
            // What the join received is retired as its end is read: a join of the group again
            // places its cells in the group's row, the ended join's own let go of.
            #[cfg(feature = "resource-snapshot")]
            self.retired_groups.retire(&group.ended_reading());
            self.lose_link(id);
            self.members_went(face.at());
            let redialled = redial_ms
                .filter(|_| rejoins && outcome.warrants_rejoin())
                .map(again_at);
            if let Some(at_us) = opened_again.or(redialled) {
                self.rejoin_group_at(at, at_us);
            }
            return;
        }
        let due = self
            .transport
            .group_at(at)
            .is_some_and(|group| group.rejoin_due(now_us));
        if due {
            match self.join_group(face, row) {
                Ok(joined) => {
                    // Where the read steps the group's session itself, the new join's
                    // session is built in the row of the group's place by the turn of the row
                    // that made the join, in the place of the one that ended
                    // (`CoopEngine::group_turn`).
                    // The liveliness subscribers ask the group again, as they would have
                    // had it been there when they were declared, as the tokio engine's
                    // group asks again when it comes up. What the session announced is
                    // not told again: neither upstream tells a group that comes up of
                    // the entities a session already holds.
                    // Where each face's session is a task they ask it now, through the join's
                    // stage; where the read steps it, its turn asks once it holds the row's send
                    // place (`Self::ask_group`).
                    #[cfg(all(feature = "liveliness", wz_round))]
                    {
                        let push = joined.send_tx();
                        self.each_liveliness_ask(joined.row(), |id, key, wire, history| {
                            joined.ask_liveliness(&push, id, key, wire, history);
                        });
                    }
                    #[cfg(all(feature = "liveliness", not(wz_round)))]
                    joined.owe_liveliness_ask();
                    if let Some(ended) = self.transport.group_at_mut(at) {
                        // A change of a member untold outlives the join that ended in the
                        // member's peer row of the group's face; what the join received was
                        // retired as its end was read.
                        #[cfg(not(wz_round))]
                        let opening = ended.opening();
                        *ended = joined;
                        #[cfg(not(wz_round))]
                        ended.carry_opening(opening);
                    }
                }
                Err(_) => {
                    // A join again refused before any was joined is judged as the open judges
                    // it (`Self::group_join_judged`), by the turn that made it.
                    #[cfg(not(wz_round))]
                    if self
                        .transport
                        .group_at_mut(at)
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

    /// Each group's ask for its members' keyexprs (`Self::ask_group_for_keyexprs`), where each
    /// group's session is a task: the round's bookkeeping makes it.
    #[cfg(all(feature = "group", wz_round))]
    fn ask_groups_for_keyexprs(&mut self) {
        for at in 0..self.session.faces.places() {
            self.ask_group_for_keyexprs(at);
        }
    }

    /// The group at place `at`, told the session's keyexprs that came up, at the open or joined
    /// again, asks for its members' with the session's next entity id, as the tokio engine's group
    /// asks when it comes up: once the join's first JOIN has left
    /// (`GroupFace::owes_keyexpr_ask`), as zenoh-pico pulls its peers' resources once its
    /// multicast transport is open. Best effort: a member's own declarations reach the group later
    /// all the same, so a session with no entity id left does not ask. Where the read steps each
    /// group's session itself, the row's own turn asks, after the step that sent the JOIN, through
    /// the row's send place (`Self::ask_group`).
    ///
    /// A member let go of for a gap on its reliable channel that arrived again
    /// (`GroupFace::renew_asks`) owes the group the keyexpr ask again, and the asks of the
    /// session's liveliness subscribers ([`Self::each_liveliness_ask`]) and its write filters
    /// ([`Self::each_filter_ask`]).
    #[cfg(all(feature = "group", wz_round))]
    fn ask_group_for_keyexprs(&mut self, at: usize) {
        let Some(group) = self.transport.group_at(at) else {
            return;
        };
        let again = group.renew_asks();
        if group.owes_keyexpr_ask() {
            if let Some(interest_id) = self.session.take_entity_id() {
                group.ask_keyexprs(&group.send_tx(), u64::from(interest_id));
            }
        }
        if again {
            let push = group.send_tx();
            #[cfg(feature = "liveliness")]
            self.each_liveliness_ask(group.row(), |id, key, wire, history| {
                group.ask_liveliness(&push, id, key, wire, history);
            });
            self.each_filter_ask(|id, plane, key, wire| {
                group.ask_filter(&push, u64::from(id), plane, key, wire);
            });
        }
    }

    /// Each of the session's liveliness subscribers that reaches the group whose row is `row`,
    /// as `ask` asks the group for its members' tokens on its key: its id, its key, the key as
    /// the group is told it, and whether it asks for the tokens alive now. What a join of the
    /// group asks, again after a join again and after a member let go of for a gap arrived again.
    #[cfg(all(feature = "group", feature = "liveliness"))]
    fn each_liveliness_ask(&self, row: usize, mut ask: impl FnMut(EntityId, &str, &WireKey, bool)) {
        let tables = tables(&self.session.app);
        // A subscriber limited to a set asks the groups whose slots it names alone.
        let rows = tables.liveliness_subscribers().iter();
        for (_, sub) in rows.filter(|(_, sub)| link_sets::reaches_group(sub.links(), row)) {
            let wire = group::wire_key_of(tables.wire_of(sub.key()));
            ask(sub.id(), sub.key().as_str(), &wire, sub.history());
        }
    }

    /// Each write filter of the session's entities, as `ask` asks a group for its members'
    /// declarations on the filter's plane and key: by the id the filter spent, as its declaration
    /// asked the groups, with the key as the group is told it. None under
    /// `write-filter-scope = off`, which asks no group, as a filter's declaration asks none then.
    /// Asked again of a group once a member let go of for a gap arrived again: that member
    /// declares nothing to a node it holds no change of, and its declarations were retracted
    /// here when it was let go of.
    #[cfg(feature = "group")]
    fn each_filter_ask(&self, mut ask: impl FnMut(EntityId, Plane, &str, &WireKey)) {
        if self.policy.write_filter_scope() == WriteFilterScope::Off {
            return;
        }
        let tables = tables(&self.session.app);
        let Some(filters) = tables.kept_write_filters() else {
            return;
        };
        for (_, row) in filters.iter() {
            if let Some(id) = row.group_ask_id() {
                let wire = group::wire_key_of(tables.filter_wire_of(row));
                ask(id, row.plane(), row.key(), &wire);
            }
        }
    }

    /// What the group at place `at` owes its members, asked through `push`, the group's send part
    /// as the read's hold of the group's row's send place reaches it, with the session taken after
    /// that place (`CoopEngine::group_turn`): its members' keyexprs once the join's first JOIN has
    /// left, as `Self::ask_group_for_keyexprs` asks them where each face's session is a task,
    /// and, for a join again, the tokens of each of the session's liveliness subscribers. A member
    /// let go of for a gap that arrived again (`GroupFace::renew_asks`) owes the group all of
    /// these again and the asks of the session's write filters ([`Self::each_filter_ask`]).
    #[cfg(all(feature = "group", not(wz_round)))]
    fn ask_group(&mut self, at: usize, push: &dyn group::GroupPush) {
        let Some(group) = self.transport.group_at(at) else {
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
                self.each_liveliness_ask(group.row(), |id, key, wire, history| {
                    group.ask_liveliness(push, id, key, wire, history);
                });
            }
        }
        if again {
            self.each_filter_ask(|id, plane, key, wire| {
                group.ask_filter(push, u64::from(id), plane, key, wire);
            });
        }
    }

    /// Join the group whose row lies at place `at` again at `at_us`, on the session's clock; a
    /// place no group stands at waits for nothing.
    #[cfg(feature = "group")]
    fn rejoin_group_at(&mut self, at: usize, at_us: u64) {
        if let Some(group) = self.transport.group_at_mut(at) {
            group.wait_to_rejoin(at_us);
        }
    }

    /// Take the connections that wait on the ports the session listens on, each as a face of its
    /// own. A port that had no socket or buffer for one just now is looked at again on the next
    /// step, and one that is broken for good is let go of. The ports whose time to be listened on
    /// again came are listened on first (`Self::listen_again`). A port whose open under way was
    /// refused is judged as the open judges one (`Self::port_refused`): `Err` when that ends
    /// the session, the refusal in `last`.
    #[cfg(all(feature = "listen", wz_round))]
    fn accept_links(&mut self, last: &mut Option<TransportRefusal>) -> Result<(), SessionEnds> {
        let now_us = self.now_us();
        let mut judged = self.listen_again(now_us);
        let mut at = 0;
        while judged.is_ok() {
            let Some(taken) = self.transport.next_accepted(&mut at) else {
                break;
            };
            match taken {
                Ok((opened, endpoint, port)) => self.accept_face(opened, endpoint, port),
                Err(refused) => judged = self.port_refused(refused, now_us),
            }
        }
        judged.map_err(|refused| {
            *last = Some(refused);
            SessionEnds
        })
    }

    /// Listen again, at `now_us` on the session's clock, on each port whose time came
    /// (`LinkSupervisor::port_due_again`), each refusal judged as a port refused after the open
    /// returned is (`Self::port_refused_at`): `Err` when that ends the session.
    #[cfg(feature = "listen")]
    fn listen_again(&mut self, now_us: u64) -> Result<(), TransportRefusal> {
        while let Some(row) = self.transport.links.port_due_again(now_us) {
            if let Err(refused) = self.transport.listen_row(row) {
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
            let kept = self.transport.links.port_pace(row);
            if let Some((pace, again_us)) = self.listen_again_pace(kept, now_us) {
                self.transport.links.listen_again_at(row, pace, again_us);
                return Ok(());
            }
        }
        self.transport.links.let_go_port(row);
        self.judge_ports(refused)
    }

    /// Judge the session after a port was let go of for `refused`: a port the open requires
    /// (`OpenPersistence::listen_required`) ends it with the refusal, and so does a loss that
    /// leaves it no port, endpoint to dial that still stands, or group. A port held is one that
    /// listens, is under way or waits to be listened on again. The dial role's face rested only
    /// while the session held a port (`Self::rest_or_require`), so with none left an end of its
    /// walk ends the session again, and a face whose walk already ended at rest does not stand.
    #[cfg(feature = "listen")]
    fn judge_ports(&mut self, refused: TransportRefusal) -> Result<(), TransportRefusal> {
        if !self.goes_on_without(None, false) {
            return Err(refused);
        }
        Ok(())
    }

    /// The next try of a listen locator, a port or a group, the network refused at `now_us` on
    /// the session's clock after the open returned, at the pace of the open's persistence
    /// (`OpenPersistence::listen`): the pace as the locator's last refusal left it (`kept`), or
    /// counted from now for its first, moved on, and when the try is made; `None` once the retry
    /// is over, at once where the open tries nothing again.
    #[cfg(any(feature = "listen", all(feature = "group", not(wz_round))))]
    fn listen_again_pace(&self, kept: Option<RetryPace>, now_us: u64) -> Option<(RetryPace, u64)> {
        let mut pace =
            kept.unwrap_or_else(|| RetryPace::from(self.config.persistence.listen, now_us));
        let wait_us = pace.next_wait_us(now_us)?;
        Some((pace, now_us.saturating_add(wait_us)))
    }

    /// Whether the session goes on without a listen locator, a port or a group, it could not
    /// open or let go of: the one judgment of every listen locator, at the open and after it,
    /// as zenoh-pico's peer open judges its listen locator, a multicast group among them
    /// (`vendor/zenoh-pico/src/net/session.c` @ `if (listen_exit_on_failure) {`). Not where the
    /// open requires its listen locators (`OpenPersistence::listen_required`), nor where nothing
    /// is left to go on with (`vendor/zenoh-pico/src/net/session.c` @
    /// `_Z_ERROR("Failed to establish primary transport via listen or connect locators");`):
    /// what the open still opens past it (`ahead`), or what the session holds besides the group
    /// at place `besides` (`Self::holds_else`).
    #[cfg(any(feature = "listen", feature = "group"))]
    fn goes_on_without(&mut self, besides: Option<usize>, ahead: bool) -> bool {
        !self.config.persistence.listen_required && (ahead || self.holds_else(besides))
    }

    /// Whether the session holds something to go on with besides the group at place `besides`:
    /// a port (one that listens, is under way or waits to be listened on again), an endpoint to
    /// dial whose face still stands, or a group that stands (`GroupFace::stands`). The dial
    /// role's face rested only while the session held a port (`Self::rest_or_require`), so with
    /// none left an end of its walk ends the session again, and a face whose walk already ended
    /// at rest does not stand.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn holds_else(&mut self, besides: Option<usize>) -> bool {
        #[cfg(feature = "listen")]
        if self.transport.listens() {
            return true;
        }
        let dial_stands = self.transport.endpoints.dials() > 0
            && self
                .session
                .faces
                .get_mut(0)
                .is_some_and(|place| place.row.life.end_when_unreached());
        if dial_stands {
            return true;
        }
        #[cfg(feature = "group")]
        {
            self.transport
                .placed_groups()
                .any(|(at, group)| Some(at) != besides && group.stands())
        }
        #[cfg(not(feature = "group"))]
        {
            let _ = besides;
            false
        }
    }

    /// Judge, at `now_us` on the session's clock, the group at place `at` if the stack refused
    /// a join of it before any was joined, a refusal not judged yet
    /// (`GroupFace::first_join_refused`): as the open judges a group it could not join
    /// (`Self::group_refused`). `false` when that ends the session; any other group at `at`
    /// is let be.
    #[cfg(all(feature = "group", not(wz_round)))]
    fn group_join_judged(&mut self, at: usize, now_us: u64) -> bool {
        if !self
            .transport
            .group_at(at)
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
    #[cfg(all(feature = "group", not(wz_round)))]
    fn group_link_judged(&mut self, at: usize, now_us: u64) -> bool {
        if !self
            .transport
            .group_at(at)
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
    /// (`GroupFace::pass_over`), or ends (`false`).
    #[cfg(all(feature = "group", not(wz_round)))]
    fn group_refused(&mut self, at: usize, now_us: u64) -> bool {
        let kept = self.transport.group_at(at).and_then(GroupFace::open_pace);
        if let Some((pace, again_us)) = self.listen_again_pace(kept, now_us) {
            if let Some(group) = self.transport.group_at_mut(at) {
                group.retry_open(pace, again_us);
            }
            return true;
        }
        if !self.goes_on_without(Some(at), false) {
            return false;
        }
        if let Some(group) = self.transport.group_at_mut(at) {
            group.pass_over();
        }
        true
    }

    /// Take the face at `at` out of the session, with its tables. The dial role's face is never
    /// taken out, and is the only face of a session that takes none besides it.
    #[cfg(feature = "listen")]
    fn remove_face(&mut self, at: usize) {
        // A face still owed its departure untold or its lost link's tokens keeps its place, with
        // its tables, until it is owed nothing.
        #[cfg(any(feature = "connectivity", feature = "liveliness"))]
        if self.keep_departed(at) {
            return;
        }
        // The tables go with the face's record, which is dropped where it lies.
        if let Some(id) = self.session.faces.get(at).map(|place| place.row.id) {
            self.session.departed.remove_face(
                #[cfg(feature = "query")]
                &mut self.session.gets,
                &self.session.matching,
                id,
            );
            self.transport.links.drop_face(&mut self.session.faces, at);
            self.session.faces.let_go(at);
        }
    }

    /// What a lost link of face `id` takes with it: what its set in its record holds
    /// (`Dispatch::lose_face`). What the peer was told is the caller's, which holds the face's
    /// place: a group keeps no replay.
    /// Out of line: a lost face and a group that ended each take what the peer declared.
    #[inline(never)]
    fn lose_link(&mut self, id: FaceId) {
        self.hand().lose_face(id);
        // A read that steps its one link itself hands the tokens owed after it lets go of the
        // session (`tokens`).
        #[cfg(all(feature = "liveliness", wz_round))]
        self.retract_owed();
    }

    /// Retract the tokens the peers of lost links declared, as many as the round of deliveries
    /// takes now, each a record of it, and tell the round whether any is still owed: while one is,
    /// no link is read, so a token's `Delete` comes before anything a link brings after its loss,
    /// and none is dropped. Each `Delete` is a record of a token for every liveliness subscriber
    /// the session's limits admit.
    #[cfg(all(feature = "liveliness", wz_round))]
    fn retract_owed(&mut self) {
        // A token's record owes a callback to each liveliness subscriber the session admits.
        let callbacks = crate::round::session_liveliness::<{ caps::MAX_LIVELINESS_SUBSCRIPTIONS }>(
            resolve_limits(&self.config),
        )
        .max(1);
        let room = crate::round::ReadRoom { callbacks };
        let mut hand = Dispatch::over(&mut self.session);
        // The round the dispatch delivers to, read apart from the dispatch that writes the faces.
        let round = hand.state.delivery.round;
        // SAFETY: `Core` is reached under the session's lock alone, the round writer's lock.
        let mut has_room = || unsafe { round.has_room(room) };
        let done = hand.retract_owed(&mut has_room);
        round.owe(wz_session_core::round::Owing::Retractions, !done);
        #[cfg(feature = "listen")]
        self.let_go_retracted();
    }

    /// Walk each subscriber's machine for what it kept of walks the round had no room for, as far
    /// as the round takes it now, in the order each staged it, and tell the round whether any is
    /// still owed: while one is, no link is read, so what a machine hands on keeps its order with
    /// what the links bring after it.
    #[cfg(all(feature = "advanced", wz_round))]
    fn move_columns_owed(&mut self) {
        // The time of the dispatch the walks were owed by.
        let now_ms = self.session.delivery.now_ms;
        let round = self.session.delivery.round;
        let mut owed = false;
        for (_, entity) in tables(&self.session.app).subscribers().iter() {
            let Some(row) = entity.callback().samples() else {
                continue;
            };
            let Some(machine) = row.column() else {
                continue;
            };
            if row.latch.retired() {
                continue;
            }
            let mut staged = column::RoundStaged::new(&round, row, None);
            // SAFETY: `Core` is reached under the session's lock alone, which serializes the
            // walks of every column; the column stays attached while its row stands.
            unsafe { machine.walk(wz_capi_port::column::Entry::Owed, now_ms, &mut staged) };
            owed |= staged.owed;
        }
        round.owe(wz_session_core::round::Owing::Columns, owed);
    }

    /// Hold in the round what the declaration watches are owed, as far as it has room
    /// (`DeclWatches::tell_owed`): each new watch's catch-up from the peers of the links up now,
    /// each declaration named as its link's peer, and the events a watch lost.
    #[cfg(all(
        any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ),
        wz_round
    ))]
    fn tell_decl_watches_owed(&self) {
        let watches = &self.session.decl_watches;
        // The faces as the session's face table holds them, each beside its row: the supervisor
        // holds no face of its own.
        let rows = &self.session.faces;
        let faces = move || {
            rows.placed().filter_map(move |(_, place)| {
                let face = place.face;
                face.link.wire()?;
                // A link in its handshake names no peer yet: its facts come with it up.
                let up = face.up(place.row).is_some();
                let peer = decl_watch::named(|| {
                    face.facts
                        .as_ref()
                        .filter(|_| up)
                        .and_then(|facts| facts.peer)
                });
                Some((&**place.row, peer))
            })
        };
        // SAFETY: `Core` is reached under the session's lock alone, the round writer's lock.
        unsafe { watches.tell_owed(faces) };
    }

    /// The next call a declaration watch is owed (`DeclWatches::next_call`), its event copied
    /// into `told`: what the dispatch of the last record held, the events a watch lost, then each
    /// new watch's catch-up from the peers of the links up now, each declaration named as its
    /// link's peer.
    #[cfg(all(
        any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ),
        not(wz_round)
    ))]
    fn next_decl_watch_call(&self, told: &mut decl_watch::Told) -> Option<decl_watch::WatchCall> {
        let watches = &self.session.decl_watches;
        // The faces as the session's face table holds them, each beside its row: the supervisor
        // holds no face of its own.
        let rows = &self.session.faces;
        let faces = move || {
            rows.placed().filter_map(move |(_, place)| {
                let face = place.face;
                face.link.wire()?;
                // A link in its handshake names no peer yet: its facts come with it up.
                let up = face.up(place.row).is_some();
                let peer = decl_watch::named(|| {
                    face.facts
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
        #[cfg(test)]
        self.clock_reads.set(self.clock_reads.get() + 1);
        self.clock.now_us()
    }

    /// Whether an open that waits for its links waits still for the endpoints its dial role's
    /// settled one leaves to dial (`DialSet::Every`): owed their faces, or one of those faces still
    /// dialling or in its handshake. A build without `listen` dials no face besides.
    #[cfg(wz_round)]
    fn besides_unsettled(&self) -> bool {
        #[cfg(feature = "listen")]
        {
            self.besides_due().is_some() || self.besides_pending()
        }
        #[cfg(not(feature = "listen"))]
        {
            false
        }
    }

    /// The session's send epoch: equal at two reads, the links that are up and how each names
    /// what it sends, what the peers declared and the session's own subscribers are as they were,
    /// so a put planned at the one (`WriteFilterRow::planned_put`) is sent as planned at the
    /// other. Each count it adds up moves by one at a time and never back, so the sum moves
    /// whenever any of them does.
    fn send_epoch(&self) -> u64 {
        #[cfg(test)]
        self.epoch_reads.set(self.epoch_reads.get() + 1);
        self.transport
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
        self.tickers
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
    /// the bookkeeping's due and a periodic job's, `NO_DUE` for neither. The same dues the pass's
    /// take of the lock reads (`CoopEngine::quiet_dues`), read once for every reading of the clock.
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    fn quiet_due_ms(&self) -> u64 {
        use wz_session_core::due_word::{DUE_READ_ANEW, NO_DUE};
        #[cfg(test)]
        self.due_readings.set(self.due_readings.get() + 1);
        #[cfg(feature = "time-base")]
        if self.wake.is_none() && self.config.clock_moves.is_some() {
            return DUE_READ_ANEW;
        }
        let owed = self.ledger.owed()
            || self.ledger.counts_moved(self.seen())
            || self.transport.links.ports_to_ask();
        // Endpoints owed their faces are dialled after a pass that turns the faces whole.
        #[cfg(feature = "listen")]
        let owed = owed || self.besides_due().is_some();
        #[cfg(feature = "liveliness")]
        let owed = owed || self.session.faces.retracting();
        if owed {
            return DUE_READ_ANEW;
        }
        let due_us = self.ledger.next_due_us();
        #[cfg(feature = "ticker")]
        let due_us = self
            .tickers
            .next_due_ms()
            .map_or(due_us, |due_ms| due_us.min(due_ms.saturating_mul(1000)));
        // A port refused after the open is listened on again at its time; listening on it again
        // moves the links' count, which has the due read anew.
        #[cfg(feature = "listen")]
        let due_us = self
            .transport
            .links
            .ports_again_us()
            .map_or(due_us, |at_us| due_us.min(at_us));
        if due_us == u64::MAX {
            return NO_DUE;
        }
        // Rounded down, so a read of the word is never past the due: a whole turn it asks for short
        // of the due finds the bookkeeping not owed yet, and the gathered wait after it waits the
        // rest (`Core::idle_wait`); one rounded up would step a quiet face past the due and wait
        // on beyond it.
        self.session_time.ms_at(due_us)
    }

    /// What the session's own due is read off as this hold leaves it (`DueInputs`).
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    #[inline]
    fn due_inputs(&self) -> DueInputs {
        DueInputs {
            ledger: self.ledger.moves(),
            links: self.transport.links.moves(),
            written: self.session.matching.written(),
            ports: self.transport.links.ports_to_ask(),
            #[cfg(feature = "ticker")]
            tickers: self.tickers.moves(),
            #[cfg(feature = "liveliness")]
            retractions: self.session.departed.retractions_moved(),
        }
    }

    /// The session's own due as this hold leaves it, which every hold writes as it lets go
    /// (`direct::SessionDue`): read anew (`Self::quiet_due_ms`) only where what it is read off
    /// moved since the last hold that read it, and otherwise the due that hold read, which is the
    /// same. A hold that changes nothing the due depends on (a sample's dispatch, a put's decision)
    /// reads no due, as zenoh-pico's read task reads no timer of its session per message.
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    fn left_due_ms(&self) -> u64 {
        let inputs = self.due_inputs();
        match self.due_left.get() {
            Some((left, due_ms)) if left == inputs => due_ms,
            _ => {
                let due_ms = self.quiet_due_ms();
                self.due_left.set(Some((inputs, due_ms)));
                due_ms
            }
        }
    }

    /// What a read waits for before it steps the session: the link's next input, for at most
    /// [`CoopConfig::idle_wait_ms`] and at most `most_ms`, unless the link already holds some or
    /// waits in its own loop;
    /// and while no link is open, the next dial, for no longer either. zenoh-pico's read waits
    /// the same way, on a socket whose receive timeout is that long (`Z_CONFIG_SOCKET_TIMEOUT`).
    /// Bounded at nothing, the wait is a look of no time where a step reads only what a wait found
    /// ready, and none elsewhere. `faces_due_us`: when the faces a read steps itself are next due,
    /// on the session's clock in microseconds, `u64::MAX` for none, as their rows hold it
    /// (`direct`): the session keeps no copy of it.
    fn idle_wait(&mut self, #[cfg(not(wz_round))] faces_due_us: u64, most_ms: u32) -> IdleWait {
        let Dues {
            due_ms,
            #[cfg(feature = "group")]
            group_took,
        } = self.dues(
            #[cfg(not(wz_round))]
            faces_due_us,
        );
        // The clock is read when something is due, and that reading serves every bound after it:
        // a wait with nothing due reads it not at all.
        let mut clock_now: Option<u64> = None;
        let bound = self.config.idle_wait_ms.min(most_ms);
        let most = match due_ms {
            Some(due_ms) => Self::wait_until(
                bound,
                due_ms,
                *clock_now.get_or_insert_with(|| self.now_us()),
            ),
            None => bound,
        };
        self.idle_wait_after(
            most,
            clock_now,
            #[cfg(feature = "group")]
            group_took,
        )
    }

    /// How long from now the session can go unstepped before something other than input is due,
    /// in milliseconds of its clock, as [`Self::idle_wait`] reads it with no bound of its own:
    /// `u32::MAX` for nothing due, or for a due past what the count holds. What a program that
    /// steps the session sleeps for ([`CoopEngine::step_reported`]). `faces_due_us` as
    /// [`Self::idle_wait`] takes it.
    fn left_ms(&mut self, #[cfg(not(wz_round))] faces_due_us: u64) -> u32 {
        let due = self
            .dues(
                #[cfg(not(wz_round))]
                faces_due_us,
            )
            .due_ms;
        match due {
            Some(due_ms) => Self::wait_until(u32::MAX, due_ms, self.now_us()),
            None => u32::MAX,
        }
    }

    /// [`Self::left_ms`] as the round's own wait bounds it, where each link runs as a task of the
    /// session's set and its deadlines (a keep-alive, a lease check) lie in the task, out of the
    /// wait's sight: the round looks at its links again after [`CoopConfig::idle_wait_ms`] at
    /// most (`Self::idle_wait`), and a program that steps the session sleeps no longer. Within
    /// that bound, the timers the tasks sleep on and the time a face that is not up is to be
    /// looked at again (a dial, its handshake, a wait to dial again) bring it nearer
    /// ([`CoopEngine::step_reported`]).
    #[cfg(wz_round)]
    fn step_left_ms(&mut self) -> u32 {
        let own = self.left_ms().min(self.config.idle_wait_ms);
        let now_us = self.now_us();
        let timer_us = self.local.runtime().timers().next_deadline_us();
        let wake_us = self
            .session
            .faces
            .placed()
            .filter_map(|(_, place)| {
                let life = place.face.life(place.row)?;
                match life.phase() {
                    LinkPhase::Up | LinkPhase::Idle | LinkPhase::Held | LinkPhase::Closed => None,
                    _ => life.wake_at(now_us),
                }
            })
            .min();
        match timer_us.into_iter().chain(wake_us).min() {
            Some(due_us) => Self::wait_until(own, due_us.div_ceil(1000), now_us),
            None => own,
        }
    }

    /// What is due other than input, the earliest of it in milliseconds of the session's clock,
    /// and whether a group's socket may hold a datagram not yet read. `faces_due_us` as
    /// [`Self::idle_wait`] takes it.
    fn dues(&mut self, #[cfg(not(wz_round))] faces_due_us: u64) -> Dues {
        // What is due other than input, the earliest of it in milliseconds of the session's clock:
        // a get whose deadline comes first is swept when it is due, not up to a whole wait late
        // (read at the root of the index of the gets' deadlines, so no table is walked and a get
        // that ended bounds the wait no longer), and so is the next turn of a replay a link owes
        // its peer, a periodic job the program started, and a group's session when it is next due
        // with nothing arriving (its beacon, its sweep, what the session pushed onto it, its join
        // again). A group whose socket may hold a datagram not yet read is stepped again at once
        // (its task took one, or the read's step of it read to its bound), so its own time is
        // not asked.
        #[cfg(feature = "group")]
        let group_took = self.transport.group_took_input();
        let due_ms = [
            #[cfg(feature = "query")]
            self.session.next_get_deadline_ms(),
            self.session
                .faces
                .faces()
                .filter_map(|face| face.replay.next_turn_ms())
                .min(),
            #[cfg(feature = "ticker")]
            self.tickers.next_due_ms(),
            // The one link the read steps itself, by its life and its session's deadlines.
            #[cfg(not(wz_round))]
            (faces_due_us != u64::MAX).then_some(faces_due_us.div_ceil(1000)),
            #[cfg(feature = "group")]
            if group_took {
                None
            } else {
                self.transport.groups_due_ms()
            },
            // A port refused after the open is listened on again at its time.
            #[cfg(feature = "listen")]
            self.transport
                .links
                .ports_again_us()
                .map(|at_us| at_us.div_ceil(1000)),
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

    /// The rest of [`Self::idle_wait`], its bound `most` read off the session's dues, the clock
    /// as `clock_now` read it if it did.
    /// The session's wake as a read's wait names it beside the links (`wake_beside`), for a wait
    /// whose one link input is a group's to leave out and wait in that group's receive instead
    /// (`group::awaited_alone`): none where the session has no wake, and none where the clock is
    /// one the program moves, whose word that it moved only the wake carries.
    #[cfg(all(feature = "group", not(wz_round)))]
    fn wake_left_to_groups(&self) -> Option<wz_runtime_coop::session_drive::LinkWait> {
        #[cfg(any(feature = "time-base", all(feature = "threads", feature = "query")))]
        {
            #[cfg(feature = "time-base")]
            if self.config.clock_moves.is_some() {
                return None;
            }
            self.wake
                .as_ref()
                .map(|wake| wz_runtime_coop::session_drive::LinkWait::input(wake.on))
        }
        #[cfg(not(any(feature = "time-base", all(feature = "threads", feature = "query"))))]
        {
            None
        }
    }

    fn idle_wait_after(
        &mut self,
        most: u32,
        mut clock_now: Option<u64>,
        #[cfg(feature = "group")] group_took: bool,
    ) -> IdleWait {
        // A group's burst waits for nothing: the move that ends it has each link read again
        // (`LinkSupervisor::links_moved`).
        #[cfg(feature = "group")]
        if group_took {
            return IdleWait::None;
        }
        // A group whose stack gives no wait for its input is looked at on its tick.
        #[cfg(feature = "group")]
        let most = if self.transport.group_unwaited() {
            most.min(group::GROUP_TICK_MS)
        } else {
            most
        };
        // Bounded at nothing, the wait is still made where a step reads only what a wait found
        // ready, as a look of no time: a port is asked for a connection once a wait found it ready,
        // and the round passes over a link its last read found empty until a wait finds input
        // there (`RoundGate`), so steps that made no wait would read neither again. Elsewhere a
        // step reads every link and group as it is.
        #[cfg(not(any(feature = "listen", all(wz_round, feature = "group"))))]
        if most == 0 {
            return IdleWait::None;
        }
        // What the read waits on is the driver's to make (`LinkSupervisor::idle_wait`): the input
        // of every link and port, and each group's after them, since a wait over several is made
        // by the first and a link's names a group's socket to the platform beside its own.
        let clock = &self.clock;
        #[cfg(test)]
        let clock_reads = &self.clock_reads;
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
        let moves = self.config.clock_moves.is_some();
        #[cfg(all(not(feature = "time-base"), feature = "threads", feature = "query"))]
        let moves = false;
        #[cfg(any(feature = "time-base", all(feature = "threads", feature = "query")))]
        let (most, beside) = wake_beside(most, moves, self.wake.as_ref());
        #[cfg(not(any(feature = "time-base", all(feature = "threads", feature = "query"))))]
        let beside = None;
        self.transport
            .idle_wait(&self.session.faces, most, &mut now_us, beside)
    }

    /// Run the session's tasks until none is ready, the session's one reassembly Router lent to
    /// its links' receives for as long ([`RouterLend::lend_for`]). Every pass of the session's
    /// own is made here, so a link's receive finds its Router lent whenever its task runs; a pass
    /// a group's wait makes lends nothing, and a link's receive takes no input in it.
    /// The pass wakes the timers due by the clock, read now ([`Self::run_tasks_at`]).
    /// Out of line: nine places step the session's tasks. A build whose read steps its one link
    /// itself runs no task, and has no pass to make (`direct`).
    #[cfg(wz_round)]
    #[inline(never)]
    fn run_tasks(&mut self) {
        #[cfg(all(test, feature = "std"))]
        self.task_clock_reads.set(self.task_clock_reads.get() + 1);
        let now_us = self.clock.now_us();
        self.run_tasks_at(Some(now_us));
    }

    /// [`Self::run_tasks`] with no reading of the clock: the timers due by `due_at` are woken
    /// first when it is given, none when it is not ([`CoopLocalSet::run_ready`]).
    /// Out of line: every pass of the session's tasks is made here, the lend around them one body.
    #[cfg(wz_round)]
    #[inline(never)]
    fn run_tasks_at(&mut self, due_at: Option<u64>) {
        let Self {
            local,
            transport: TransportState { router, lend, .. },
            session,
            registry_lend,
            ..
        } = self;
        {
            // SAFETY: the borrows of the session's state and of the face table stand across the
            // lend below, and nothing else reaches either meanwhile: the tasks reach them through
            // the lend alone.
            let mut registered = unsafe { Registered::over(session) };
            registry_lend.lend_for(&mut registered, || {
                lend.lend_for(router, || local.run_ready(due_at))
            });
        }
        // A link's end let go of inside its own task's pass owes its owners to its face's slot
        // (`HeldTaskEnd`). The engine lets its faces' links go in its step and never inside a
        // pass, which a debug build asserts; what would be owed is paid here, after the pass.
        for (_, place) in session.faces.placed_mut() {
            let paid = place.face.owed.pay();
            debug_assert!(!paid, "a face's link let go of inside its own task's pass");
        }
    }

    /// End every face's link, whatever it is doing, telling an established peer so. The dial
    /// role's face stays, with no link and no redial; the others go.
    fn end_links(&mut self) {
        #[cfg(test)]
        self.links_let_go.set(self.links_let_go.get() + 1);
        // A dial under way is let go of: its connection is not made. The ports are let go of
        // first, so no connection is taken while the faces are ended. The one link a read steps
        // itself holds its dial beside it, let go of with it, and no port (`direct`).
        #[cfg(wz_round)]
        self.transport
            .links
            .end_dials_and_ports(&mut self.session.faces);
        // Each group's session is asked to stop, and its next step, taken here, tells the group it
        // leaves and lets the group's link go; its tables go with the other faces' below.
        #[cfg(feature = "group")]
        if self.transport.stop_groups() {
            // Where the read steps each group's session itself, the session in each group's row
            // left the group before (`CoopEngine::leave_group_rows`).
            #[cfg(wz_round)]
            self.run_tasks();
            #[cfg(feature = "resource-snapshot")]
            for group in self.transport.groups() {
                self.retired_groups.retire(&group.message_reading());
            }
            self.transport.drop_groups(&mut self.session.faces);
        }
        self.transport
            .links
            .end_faces(&mut self.session.faces, |face| {
                face.replay.discard();
                // The link a dial made and no handshake took goes with the dial.
                #[cfg(not(wz_round))]
                face.let_go_opened();
            });
        // Every place but the dial role's went with its face's record, its row with it.
        for at in 1..self.session.faces.places() {
            self.session.faces.let_go(at);
        }
        self.rooms.forget_all();
        self.session.departed.faces_ended(
            #[cfg(all(feature = "query", any(feature = "listen", feature = "group")))]
            &mut self.session.gets,
            &self.session.matching,
        );
        // Each link's task sees its end. The one link a read steps itself is no task: its session
        // goes with the face that holds it (`direct`).
        #[cfg(wz_round)]
        self.run_tasks();
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> CoopEngine<L, C> {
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
    /// [`OpenError::KeyIdsOverLimit`].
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
        #[cfg(all(wz_round, not(wz_on_use)))]
        let tables = RuntimeTables::of_shape::<C>(rows.shape());
        #[cfg(all(not(wz_round), not(wz_on_use)))]
        let tables = RuntimeTables::of_shape(rows.shape());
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
    /// the runtime's span of `runtime` bytes where the arena holds it, the engine's own place and
    /// its planes'.
    const fn open_holds(
        #[cfg(not(wz_on_use))] driver: usize,
        held: &HeldPlaces,
        #[cfg(not(wz_on_use))] runtime: usize,
    ) -> OpenHolds<'_> {
        OpenHolds {
            #[cfg(all(not(wz_on_use), wz_round))]
            cells: cells_of::<C, SinkOf<L>>(driver),
            #[cfg(all(not(wz_on_use), not(wz_round)))]
            cells: cells_of(driver),
            #[cfg(not(wz_on_use))]
            rooms: link_rooms_bytes::<L>(),
            held,
            #[cfg(not(wz_on_use))]
            runtime,
            engine: Shared::<Self>::layout().size(),
            planes: SessionPlanes::OF_BUILD,
            #[cfg(all(feature = "link-admission", not(wz_on_use)))]
            admission: core::mem::size_of::<Admission<C>>(),
            #[cfg(all(not(wz_round), not(wz_on_use)))]
            direct_face: Self::DIRECT_FACE_BYTES,
            #[cfg(all(feature = "group", not(wz_on_use)))]
            group_row: Self::GROUP_ROW_BYTES,
            #[cfg(all(feature = "group", not(wz_round), not(wz_on_use)))]
            group_reply: Self::GROUP_REPLY_BYTES,
            #[cfg(wz_lent)]
            face_row: Self::FACE_ROW_BYTES,
        }
    }

    /// The region an open takes whole once it admitted its config, laid out with the places of this
    /// engine over the links its maker named (`Self::open_region_over`): those this open is
    /// handed.
    fn by_region<'r>(region: &'r ShapeRegion, #[cfg(not(wz_on_use))] links: &L) -> OpenFrom<'r> {
        #[cfg(all(not(wz_on_use), wz_round))]
        debug_assert_eq!(region.cell_bytes(), link_cells::<C, L>(links));
        #[cfg(all(not(wz_on_use), not(wz_round)))]
        debug_assert_eq!(region.cell_bytes(), link_cells(links));
        debug_assert_eq!(region.places().engine, Shared::<Self>::layout().size());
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
        self.open_links(until)
    }

    /// The engine [`Self::open_made_in`] opens, built where it is kept and not yet bound, joined
    /// or dialled: the config made, the key-wire form judged, the arena reserved and its tables
    /// lent, the zid decided; then the links lent their buffers and cells, the task and timer
    /// tables reserved, the dial role's face and every table in place. Never inlined, for the
    /// stack: the frame has returned before the first link is opened.
    ///
    /// One frame from the config to the state: the links, the config, the entropy and what the
    /// arena lent are each borrowed while the open decides, and a value borrowed once is copied
    /// when it is handed on by value. Made here, each is moved only into the state, which is moved
    /// once, into the engine's place (`Self::engine_of`).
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
        admit_sn_widths(&config)?;
        #[cfg(feature = "link-settings")]
        link_settings
            .admit_under(config.sn_resolution)
            .map_err(|(_, refused)| OpenError::LinkSettings(refused))?;
        #[cfg(feature = "shared-key-ids")]
        let key_forms = key_ids.admit(&policy, resolve_limits(&config))?;
        #[cfg(not(feature = "shared-key-ids"))]
        key_ids.admit(&policy)?;
        // The row the engine is reached through, taken before anything is reserved: an open that
        // finds no row, the fixed table full or the heap out of room, reserves nothing.
        #[cfg(any(feature = "engine-rows", test))]
        let row = RowClaim::take().ok_or(OpenError::NoEngineRow)?;
        // Where the tables take their memory on use, the engine lies in an allocation of its own,
        // claimed here, after its row where the build keeps the table of engines: an open the
        // allocator has no room for reserves nothing.
        #[cfg(wz_on_use)]
        let claim = SharedClaim::<Self>::try_new()
            .ok_or_else(|| heap_refused(Shared::<Self>::layout().size()))?;
        // The runtime's tables: placed in the arena, whose plan then holds their span, or made of
        // the allocator where the tables take their memory on use.
        #[cfg(wz_round)]
        let tables = RuntimeTables::of::<C>(&config);
        #[cfg(not(wz_round))]
        let tables = RuntimeTables::of(&config);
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
            // The first region that admits the config where one does; the config's own rows
            // otherwise.
            #[cfg(feature = "runtime-plan")]
            PlanFrom::RegionsElseConfig { regions, held } => match regions.admitted(&config) {
                Ok(region) => Self::by_region(
                    region,
                    #[cfg(not(wz_on_use))]
                    &links,
                ),
                Err(_) => Self::from_config(
                    #[cfg(not(wz_on_use))]
                    &links,
                    held,
                    #[cfg(not(wz_on_use))]
                    tables,
                )?,
            },
        };
        #[cfg(not(wz_on_use))]
        let runtime_bytes = from.places().runtime;
        let mut lent_at = core::mem::MaybeUninit::<SessionLent<FaceRec<C, L>>>::uninit();
        #[cfg(feature = "udp-listen")]
        let mut ports_at = core::mem::MaybeUninit::<PortsLent>::uninit();
        lend_session(
            &mut lent_at,
            #[cfg(feature = "udp-listen")]
            &mut ports_at,
            &from,
            memory,
            &config,
            #[cfg(any(wz_round, not(any(feature = "listen", feature = "group"))))]
            &policy,
        )?;
        // SAFETY: the lend answered Ok, so it wrote a whole lend in `lent_at`, which nothing else
        // reaches or drops: held where it lies from here, read there, and let go of there by any
        // refusal below; the hold is given up once nothing refuses (`LentHold::let_go`).
        let mut held = unsafe { LentHold::written(&mut lent_at) };
        // SAFETY: the lend answered Ok, so it wrote the ports in `ports_at`, read out once, here: a
        // value the open holds until its links take them, let go of by a refusal before then, before
        // the lend, being made after the hold.
        #[cfg(feature = "udp-listen")]
        let ports = unsafe { ports_at.assume_init() };
        let lent = held.lend();
        // The texts of the endpoints, each read and written once into the row the plan laid out
        // for it: the session names an endpoint by its row from here, and a text that has no row
        // is refused here, before anything is bound or dialled.
        let written = endpoints.write_into(&mut lent.transport.endpoints);
        // Every step from here that can refuse reads what the arena lent where the lend lies, and
        // the runtime takes of it only its span, which has nothing to drop: a refusal lets go of
        // the lend whole, where it lies, by its hold (`LentHold`), after what the open made beside
        // it since, and of the ports where the build has them, which the lend holds none of. The
        // tables leave it once nothing after them refuses (below). One refusal for the
        // three below; the rooms lie in the row the plan laid out for them, or in an allocation of
        // their own where the tables take their memory on use, reserved here and written once
        // nothing after them refuses, a handle at each place a face may hold, the dial role's and
        // each group's among them.
        let (wire, entropy, rooms_at) = written.and_then(|()| {
            // A heap with no room for the source's cell is memory the open cannot be given.
            let mut entropy =
                SessionEntropy::<SharedCount>::try_held(entropy).map_err(heap_refused)?;
            let wire = session_zid(&config, &policy, &lent.transport.endpoints, &mut entropy)?;
            #[cfg(not(wz_on_use))]
            let rooms_at = lent
                .arena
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
        // The read slots and send places of the faces, the dial role's first, each with a Router
        // of its own over the session's chain buffers, lent to its pump in a cell of its own.
        #[cfg(all(
            not(wz_round),
            any(feature = "listen", feature = "group"),
            not(wz_on_use)
        ))]
        let taken = direct::lend_face_rows::<L, C>(
            lent.arena.arena_mut(),
            lent.face_rows,
            &policy,
            &lent.transport.reassembly,
        )
        .map_err(ArenaRefused::Lend)?;
        // Where the tables take their memory on use, a row for each of those faces and the dial
        // role's alone made: each other face is made at its place's first face or its group's
        // join, its Router over the same chain buffers.
        #[cfg(all(not(wz_round), any(feature = "listen", feature = "group"), wz_on_use))]
        let taken =
            direct::count_face_rows::<L, C>(lent.face_rows, &policy, &lent.transport.reassembly)?;
        // The rows of the groups the config states, up to the build's task cells, each made where
        // it lies and kept there for the session's life: the arena's, or, where the tables take
        // their memory on use, the allocator's, taken now; with them the replies each group's
        // session queues while another holder has its row's send place, where the read steps it.
        #[cfg(all(feature = "group", not(wz_round)))]
        let reply_shape = lent.group_replies;
        #[cfg(all(feature = "group", wz_round))]
        let reply_shape = group::NO_REPLY_SLOTS;
        #[cfg(all(feature = "group", not(wz_on_use)))]
        let group_rows = group::GroupTable::<SinkOf<L>, C, GroupOf<L>>::lent_in(
            lent.arena.arena_mut(),
            config.groups.len().min(caps::MAX_TASKS),
            reply_shape,
        )
        .map_err(ArenaRefused::Lend)?;
        #[cfg(all(feature = "group", wz_on_use))]
        let group_rows = group::GroupTable::<SinkOf<L>, C, GroupOf<L>>::counted(
            config.groups.len().min(caps::MAX_TASKS),
            reply_shape,
        )?;
        let wait_room = read_wait_room(&config);
        // The session's wake (`Core::wake`), made with the session's other holds: whoever reads
        // the session, a get asked from another thread wakes its wait through the ledger, and a
        // clock the program moves wakes it by its word.
        #[cfg(all(feature = "threads", feature = "query"))]
        let wake = links.waits().wake();
        #[cfg(all(
            feature = "time-base",
            not(all(feature = "threads", feature = "query"))
        ))]
        let wake = config
            .clock_moves
            .as_ref()
            .and_then(|_| links.waits().wake());
        #[cfg(feature = "time-base")]
        if let (Some(moves), Some(wake)) = (config.clock_moves.as_ref(), wake.as_ref()) {
            moves.watch(wake.waker.clone());
        }
        #[cfg(all(feature = "threads", feature = "query"))]
        let ledger = Ledger::watching(wake.as_ref().map(|wake| wake.waker.clone()));
        #[cfg(not(all(feature = "threads", feature = "query")))]
        let ledger = Ledger::new();
        // No watcher yet: the plane holds its watchers itself and each face's place its changes,
        // so a program that watches after the open is told its faces with nothing allocated. The
        // plane is built in the row the plan laid out for it (`ArenaPlan::lay_planes`), never in
        // this frame, or in the region where the build fixes the session's shape, or in the
        // session's own state where its tables take their memory on use.
        #[cfg(all(feature = "connectivity", wz_lent))]
        let watchers = FacePlane::place_in(lent.arena.arena_mut()).map_err(ArenaRefused::Lend)?;
        // SAFETY: the state's places were placed by the open's lend and its faces' field is
        // reached by this write alone; the block is held by `Core` after the session's state,
        // which holds the plane's owner, and neither moves nor goes back before it.
        #[cfg(all(feature = "connectivity", not(wz_lent)))]
        let watchers = unsafe { StatePlaces::faces(StateLayout::places_at(lent.state.as_ptr())) };
        // A row for each link the plan holds buffers for, reserved here: a link the session takes
        // after its open is admitted in place. The admission lies in the row the plan laid out for
        // it (`ArenaPlan::lay_admission`); its rows are the heap's, and a heap that refuses them
        // refuses the open.
        #[cfg(feature = "link-admission")]
        let admission = Admission::<C>::try_with_order(
            &wire,
            policy.link_tie_order(),
            wz_session_core::limit_binding::Quota::at_most(lent.links),
        )
        .ok_or_else(|| heap_refused(lent.links.saturating_mul(LinkBook::row_bytes())))?;
        #[cfg(all(feature = "link-admission", not(wz_on_use)))]
        let admission = lent
            .arena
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
            // SAFETY: the lend is whole and its runtime's place, which has nothing to drop, is read
            // out of it once, here.
            .runtime(clock.clone(), unsafe { core::ptr::read(&lent.runtime) })
            .ok_or_else(|| lend_exhausted(runtime_bytes))?;
        #[cfg(wz_on_use)]
        let (runtime, local) = tables
            .made(clock.clone())
            .ok_or_else(|| heap_refused(tables.rows().reserved_bytes()))?;
        // SAFETY: the runtime is the session's alone: it and its local set go into the `Core` made
        // below and into no other value, the opening frame owns them until the `Core` is behind
        // its `CoreLock`, and from then on every spawn, pass and handle of its tasks is reached
        // under that lock (`UnderCoreLock`'s `ConfinedOwner`); this handle is dropped here.
        unsafe { runtime.confine_tasks::<UnderCoreLock>() };
        let session_time = CoopTime::new(&runtime);
        // The ports go to the links first: their book is the heap's, the open's last refusal, and
        // the lend holds none of them (`PortsLent`).
        #[cfg(feature = "udp-listen")]
        links.lend_ports(ports).map_err(heap_refused)?;
        // The gates of the session's gate table where the tables take their memory on use, one
        // for each link the session may hold, taken now as the arena's are laid out at the open.
        #[cfg(all(wz_round, wz_on_use))]
        let row_gates =
            wz_session_core::row_link::HeapGates::try_new(lent.links).ok_or_else(|| {
                heap_refused(
                    lent.links
                        .saturating_mul(core::mem::size_of::<crate::arena::RowGateOf>()),
                )
            })?;
        // Nothing of the open refuses from here. The lend's hold is given up: each part of it is
        // read out of where it lies once, below, into the part of the engine that keeps it, the
        // links' tables first, or let go of there.
        let lent = held.let_go();
        #[cfg(all(not(wz_round), not(wz_on_use)))]
        let rx_shares = {
            use wz_runtime_coop::link_storage::BufferSource;
            lent.transport
                .links
                .tables()
                .map(wz_runtime_coop::link_storage::LinkTables::rx)
        };
        // SAFETY: each table is read out of the lend once, here, and nothing drops the lend.
        unsafe {
            links.lend_buffers(core::ptr::read(&lent.transport.links));
            #[cfg(feature = "group")]
            links.lend_groups(core::ptr::read(&lent.transport.groups));
        }
        // Where the tables are lent at the open, every part of a link is made of a table the plan
        // laid out and of nothing else: a part of a kind the plan laid out no table for is refused,
        // never made on the heap (`OnLent`'s cells). Where the tables take their memory on use,
        // every part of a link is made on the heap as the link opens: the plan laid out no table of
        // cells, and the links' kind names none.
        #[cfg(not(wz_on_use))]
        let cells: LinkCells<GateCells> = {
            // SAFETY: as above, for the links' cells.
            let laid = unsafe { core::ptr::read(&lent.transport.cells) };
            LinkCells {
                driver: laid.driver.into(),
                gate: laid.gate.into(),
                actions: laid.actions.into(),
            }
        };
        #[cfg(wz_on_use)]
        let cells = LinkCells {
            driver: wz_runtime_coop::link_cells::HeapCells,
            gate: wz_runtime_coop::link_cells::HeapCells,
            actions: wz_runtime_coop::link_cells::HeapCells,
        };
        links.lend_cells(cells.driver);
        // A stream link keeps what its stream did not take only under the session's
        // `tx-stream-owed` policy; told before the session dials or listens.
        #[cfg(feature = "tx-stream-owed")]
        links.owe_streams(policy.tx_stream_owed());
        // A stream dial is left under way only under the session's `dial-in-flight` policy, and
        // is made in the call that begins it otherwise; told before the session dials.
        #[cfg(feature = "dial-in-flight")]
        links.dial_in_flight(policy.dial_in_flight());
        // A dial reads the address its endpoint writes with wz's reader only under the session's
        // `dial-address-reader` policy, and hands the resolver every host otherwise.
        #[cfg(feature = "dial-address-reader")]
        links.read_dial_addresses(policy.dial_address_reader());
        // SAFETY: as above, for the places of the faces' rooms.
        let (waits, room_places) = (links.waits(), unsafe { core::ptr::read(&lent.room_places) });
        // SAFETY: the place reserved above, the arena's or the allocation of its own, was lent for
        // the rooms alone, aligned for them and valid for writes of them, where they stay.
        let rooms = unsafe {
            rooms_at.fill(|at| LinkRooms::init_at(NonNull::new_unchecked(at), waits, room_places))
        };
        // The dial role's face's life, over the endpoints it dials. Its record is built where its
        // place lies, with the face table, inside the engine's state below.
        let dial_life = (
            link_times(&config),
            LinkRole::Dial,
            lent.transport.endpoints.dials(),
        );
        // Nothing of the open is refused from here. The engine's place is made now: the place the
        // open lent it in the arena, or the allocation it claimed where the tables take their
        // memory on use. Its state is written below where it stays, behind its lock, each field
        // from the local it was made in, so no part of it is moved whole on its way.
        #[cfg(not(wz_on_use))]
        let claim = {
            // The place is a span of the arena, aligned as a span starts.
            const { assert!(Shared::<Self>::layout().align() <= wz_session_core::bounded::ARENA_ALIGN) };
            // SAFETY: the place was lent to the engine alone, aligned as asserted above and as
            // large as `Shared::<Self>::layout`, in the arena its memory keeps; the engine is read
            // through it only once it is written whole (`Self::engine_of`).
            unsafe { SharedClaim::<Self>::placed(lent.engine.at, lent.engine.memory) }
        };
        // SAFETY: the claim's place is valid for writes of a `Self` that stays there, so the place
        // of its lock is too; nothing takes the lock before the engine is handed out.
        let core_at = unsafe {
            CoreLock::init_lock_at(
                NonNull::new_unchecked(addr_of_mut!((*claim.value().as_ptr()).core)),
                #[cfg(all(
                    not(wz_round),
                    feature = "threads",
                    any(feature = "listen", feature = "group")
                ))]
                direct::SessionDue::new(clock.clone(), Core::<L, C>::left_due_ms),
            )
        };
        let at = core_at.as_ptr();
        // The one pace every join of a group waits with: made once for the session, each join
        // holding a count of it, so no join makes one of its own (`Core::group_joining`).
        #[cfg(all(feature = "group", wz_round))]
        let group_pace: alloc::rc::Rc<dyn group::Pace> = alloc::rc::Rc::new(group::SessionPace {
            local: local.clone(),
            clock: clock.clone(),
            waits: rooms.waits().clone(),
        });
        #[cfg(all(feature = "group", not(wz_round)))]
        let group_pace: alloc::rc::Rc<dyn group::Pace> = alloc::rc::Rc::new(group::ClockPace {
            clock: clock.clone(),
            waits: rooms.waits().clone(),
        });
        // SAFETY: `at` is the place of the state inside the lock, valid for writes of a `Core`
        // that stays there, and so is each of its fields, its transport's and its session's: each
        // is written once below, in the order its makers need (the config and the policy read before
        // they are moved, the handles of the step places taken before the places are), and nothing
        // reads the state before it is whole. The handles: the Router's is held by the transport
        // and the links' tasks, the registry's by `registry_lend` and the dispatch of the links and
        // groups, in the transport and the tasks, all dropped before the places' owner,
        // `Core::_steps`, which hands out no `&mut` of them. Each part of the lend written here is
        // read out of the lend once, as its write's value, and nothing drops the lend.
        unsafe {
            addr_of_mut!((*at).local).write(local);
            addr_of_mut!((*at).clock).write(clock);
            addr_of_mut!((*at).rooms).write(rooms);
            let transport = addr_of_mut!((*at).transport);
            #[cfg(feature = "listen")]
            addr_of_mut!((*transport).tx_pool_short).write(lent.tx_pool_short);
            // The dial role's row at the first place of the session's table of faces, its set made
            // where it lies: lent its rows from the first place's span, counted, or, in a region,
            // the region's one row, whose set columns the region wrote at the open.
            let made = lent.faces.take(0, FaceKind::Dial, |place, _sets| {
                registry::make_place(
                    place,
                    DIAL_FACE,
                    dial_life,
                    link_sets::dialled(),
                    |_row| {
                        #[cfg(any(wz_lent, wz_on_use))]
                        _sets.make_set(0, _row);
                    },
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
            // The supervisor of the links, the room reserved above gathering the waits of every
            // read: none grows after. The faces it supervises are the session's table's.
            LinkSupervisor::init_at(addr_of_mut!((*transport).links), links, room);
            // Two links to one node are judged as the node's peers judge them: by the two zids,
            // in the order of the session's `link-tie-order`.
            #[cfg(feature = "listen")]
            (*addr_of_mut!((*transport).links)).tie_links_by(wire, policy.link_tie_order());
            // A second link to a node is refused only where the session admits its links, as
            // each link's handshake asks the admission only then.
            #[cfg(feature = "listen")]
            (*addr_of_mut!((*transport).links)).admit_links(policy.link_admission());
            addr_of_mut!((*transport).endpoints).write(core::ptr::read(&lent.transport.endpoints));
            #[cfg(feature = "group")]
            addr_of_mut!((*transport).groups).write(group_rows);
            #[cfg(feature = "link-admission")]
            addr_of_mut!((*transport).admission).write(link_admission);
            addr_of_mut!((*transport).wire_zid).write(wire);
            addr_of_mut!((*transport).gate_cells).write(cells.gate);
            addr_of_mut!((*transport).actions_cells).write(cells.actions);
            // The session's gate table: the arena's, the heap's where the tables take their memory
            // on use (`Core::_row_gates`, which outlives the transport), none where no link runs as
            // a task.
            #[cfg(all(wz_round, not(wz_on_use)))]
            addr_of_mut!((*transport).row_gates).write(core::ptr::read(&lent.transport.row_gates));
            #[cfg(all(wz_round, wz_on_use))]
            addr_of_mut!((*transport).row_gates).write(row_gates.table());
            #[cfg(not(wz_round))]
            addr_of_mut!((*transport).row_gates).write(wz_session_core::row_link::GateTable::EMPTY);
            #[cfg(feature = "shared-key-ids")]
            addr_of_mut!((*transport).key_forms).write(key_forms);
            #[cfg(feature = "link-settings")]
            addr_of_mut!((*transport).link_settings).write(link_settings);
            #[cfg(wz_round)]
            addr_of_mut!((*transport).router).write(core::ptr::read(&lent.router));
            // The Router lies beside the one link the read steps itself, apart from the session's
            // state (`direct`).
            #[cfg(not(wz_round))]
            addr_of_mut!((*transport).router).write(());
            addr_of_mut!((*transport).lend).write(RouterLend::over(lent.steps.router.share()));
            let session = addr_of_mut!((*at).session);
            addr_of_mut!((*session).faces).write(core::ptr::read(&lent.faces));
            addr_of_mut!((*session).app).write(core::ptr::read(&lent.app));
            addr_of_mut!((*session).departed).write(core::ptr::read(&lent.departed));
            addr_of_mut!((*session).decl_watches).write(core::ptr::read(&lent.decl_watches));
            addr_of_mut!((*session).delivery).write(core::ptr::read(&lent.delivery));
            #[cfg(feature = "connectivity")]
            addr_of_mut!((*session).watchers).write(watchers);
            #[cfg(not(feature = "connectivity"))]
            addr_of_mut!((*session).watchers).write(());
            addr_of_mut!((*session).entities).write(());
            addr_of_mut!((*session).keys).write(core::ptr::read(&lent.keys));
            #[cfg(feature = "shared-key-ids")]
            addr_of_mut!((*session).key_ids).write(key_ids.at_open.ids);
            #[cfg(not(feature = "shared-key-ids"))]
            addr_of_mut!((*session).key_ids).write(());
            // From 0.
            #[cfg(feature = "local-queryable")]
            addr_of_mut!((*session).local_requests).write(LocalRequests::default());
            #[cfg(not(feature = "local-queryable"))]
            addr_of_mut!((*session).local_requests).write(());
            addr_of_mut!((*session).matching).write(MatchingRead::default());
            addr_of_mut!((*session).replay_pacing)
                .write(ReplayPacing::of_snapshot(&policy, resolve_limits(&config)));
            #[cfg(feature = "queryable")]
            addr_of_mut!((*session).plane).write(core::ptr::read(&lent.plane));
            #[cfg(not(feature = "queryable"))]
            addr_of_mut!((*session).plane).write(());
            addr_of_mut!((*session).gets).write(core::ptr::read(&lent.gets));
            #[cfg(wz_round)]
            addr_of_mut!((*session).lane).write(core::ptr::read(&lent.samples));
            #[cfg(not(wz_round))]
            addr_of_mut!((*session).lane).write(());
            #[cfg(wz_round)]
            addr_of_mut!((*at).registry_lend)
                .write(RegistryLend::over(lent.steps.registry.share()));
            #[cfg(any(feature = "time-base", all(feature = "threads", feature = "query")))]
            addr_of_mut!((*at).wake).write(wake);
            #[cfg(all(not(wz_round), not(wz_on_use)))]
            addr_of_mut!((*at).rx_shares).write(rx_shares);
            addr_of_mut!((*at).entropy).write(entropy);
            #[cfg(feature = "listen")]
            addr_of_mut!((*at).besides).write(faces_added::Besides::at_open(
                config.dial_set,
                config.endpoints.count,
            ));
            addr_of_mut!((*at).config).write(config);
            addr_of_mut!((*at).policy).write(policy);
            #[cfg(feature = "key-set-closed")]
            addr_of_mut!((*at).key_set).write(None);
            addr_of_mut!((*at).released).write(false);
            #[cfg(wz_round)]
            addr_of_mut!((*at).batching).write(false);
            #[cfg(all(feature = "resource-snapshot", feature = "group"))]
            addr_of_mut!((*at).retired_groups)
                .write(wz_session_core::resource_snapshot::BuildReceiveLedger::new());
            #[cfg(feature = "group")]
            addr_of_mut!((*at).group_pace).write(group_pace);
            #[cfg(wz_round)]
            addr_of_mut!((*at).links_settled).write(None);
            addr_of_mut!((*at).ledger).write(ledger);
            addr_of_mut!((*at).verdicts_at).write(core::cell::Cell::new(None));
            #[cfg(all(
                not(wz_round),
                feature = "threads",
                any(feature = "listen", feature = "group")
            ))]
            addr_of_mut!((*at).due_left).write(core::cell::Cell::new(None));
            #[cfg(all(
                test,
                all(
                    not(wz_round),
                    feature = "threads",
                    any(feature = "listen", feature = "group")
                )
            ))]
            addr_of_mut!((*at).due_readings).write(core::cell::Cell::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).services).write(core::cell::Cell::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).clock_reads).write(core::cell::Cell::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).link_polls).write(core::cell::Cell::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).links_let_go).write(core::cell::Cell::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).filter_rows).write(core::cell::Cell::new(0));
            #[cfg(test)]
            addr_of_mut!((*at).epoch_reads).write(core::cell::Cell::new(0));
            #[cfg(all(test, feature = "std"))]
            addr_of_mut!((*at).plan_links).write(core::cell::Cell::new(0));
            #[cfg(all(feature = "group", wz_round))]
            addr_of_mut!((*at).group_reads).write(0);
            #[cfg(all(
                test,
                feature = "std",
                feature = "group",
                feature = "app-transport",
                not(feature = "threads")
            ))]
            addr_of_mut!((*at).group_places_made).write(0);
            #[cfg(all(test, feature = "std"))]
            addr_of_mut!((*at).task_clock_reads).write(core::cell::Cell::new(0));
            #[cfg(feature = "ticker")]
            addr_of_mut!((*at).tickers).write(Tickers::reserved(caps::MAX_TICKERS));
            addr_of_mut!((*at).session_time).write(session_time);
            addr_of_mut!((*at).places).write(core::ptr::read(&lent.places));
            #[cfg(wz_on_use)]
            addr_of_mut!((*at)._handle).write(core::ptr::read(&lent.handle_block));
            addr_of_mut!((*at)._steps).write(core::ptr::read(&lent.steps));
            #[cfg(feature = "link-admission")]
            addr_of_mut!((*at)._admission).write(admission);
            #[cfg(all(wz_round, wz_on_use))]
            addr_of_mut!((*at)._row_gates).write(row_gates);
            #[cfg(all(wz_on_use, any(feature = "listen", feature = "group"), not(wz_round)))]
            addr_of_mut!((*at).face_chains).write(core::ptr::read(&lent.transport.reassembly));
            #[cfg(not(wz_lent))]
            addr_of_mut!((*at)._state).write(core::ptr::read(&lent.state));
            #[cfg(not(wz_on_use))]
            addr_of_mut!((*at).arena).write(core::ptr::read(&lent.arena));
        }
        // Each field of the state, of its transport and of its session is written above, one
        // statement each: a field added to any of them and not there fails this pattern.
        let _every_field_is_written = |core: &Core<L, C>| {
            let Core {
                local: _,
                clock: _,
                rooms: _,
                transport:
                    TransportState {
                        #[cfg(feature = "listen")]
                            tx_pool_short: _,
                        links: _,
                        endpoints: _,
                        #[cfg(feature = "group")]
                            groups: _,
                        #[cfg(feature = "link-admission")]
                            admission: _,
                        wire_zid: _,
                        gate_cells: _,
                        actions_cells: _,
                        row_gates: _,
                        #[cfg(feature = "shared-key-ids")]
                            key_forms: _,
                        #[cfg(feature = "link-settings")]
                            link_settings: _,
                        router: _,
                        lend: _,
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
                #[cfg(wz_round)]
                    registry_lend: _,
                #[cfg(any(feature = "time-base", all(feature = "threads", feature = "query")))]
                    wake: _,
                #[cfg(all(not(wz_round), not(wz_on_use)))]
                    rx_shares: _,
                entropy: _,
                config: _,
                policy: _,
                #[cfg(feature = "key-set-closed")]
                    key_set: _,
                released: _,
                #[cfg(wz_round)]
                    batching: _,
                #[cfg(all(feature = "resource-snapshot", feature = "group"))]
                    retired_groups: _,
                #[cfg(feature = "group")]
                    group_pace: _,
                #[cfg(wz_round)]
                    links_settled: _,
                ledger: _,
                verdicts_at: _,
                #[cfg(feature = "listen")]
                    besides: _,
                #[cfg(all(
                    not(wz_round),
                    feature = "threads",
                    any(feature = "listen", feature = "group")
                ))]
                    due_left: _,
                #[cfg(all(
                    test,
                    all(
                        not(wz_round),
                        feature = "threads",
                        any(feature = "listen", feature = "group")
                    )
                ))]
                    due_readings: _,
                #[cfg(test)]
                    services: _,
                #[cfg(test)]
                    clock_reads: _,
                #[cfg(test)]
                    link_polls: _,
                #[cfg(test)]
                    links_let_go: _,
                #[cfg(test)]
                    filter_rows: _,
                #[cfg(test)]
                    epoch_reads: _,
                #[cfg(all(test, feature = "std"))]
                    plan_links: _,
                #[cfg(all(feature = "group", wz_round))]
                    group_reads: _,
                #[cfg(all(
                    test,
                    feature = "std",
                    feature = "group",
                    feature = "app-transport",
                    not(feature = "threads")
                ))]
                    group_places_made: _,
                #[cfg(all(test, feature = "std"))]
                    task_clock_reads: _,
                #[cfg(feature = "ticker")]
                    tickers: _,
                session_time: _,
                places: _,
                #[cfg(wz_on_use)]
                    _handle: _,
                _steps: _,
                #[cfg(feature = "link-admission")]
                    _admission: _,
                #[cfg(all(wz_round, wz_on_use))]
                    _row_gates: _,
                #[cfg(all(wz_on_use, any(feature = "listen", feature = "group"), not(wz_round)))]
                    face_chains: _,
                #[cfg(not(wz_lent))]
                    _state: _,
                #[cfg(not(wz_on_use))]
                    arena: _,
            } = core;
        };
        // SAFETY: as the lend's parts read into the state above: each is read out of the lend once,
        // here, and nothing drops the lend.
        let apart = unsafe {
            LentApart {
                #[cfg(all(not(wz_round), not(any(feature = "listen", feature = "group"))))]
                router: core::ptr::read(&lent.router),
                handle_place: core::ptr::read(&lent.handle_place),
                abi_value: core::ptr::read(&lent.abi_value),
                #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
                handed: core::ptr::read(&lent.transport.handed),
                #[cfg(feature = "advanced-cache")]
                cache: core::ptr::read(&lent.cache),
            }
        };
        // The handle of the reassembly table no part of the engine keeps, each Router holding one
        // of its own, is let go of where it lies.
        // SAFETY: the field is let go of once, here, and nothing reads it after.
        #[cfg(not(all(wz_on_use, any(feature = "listen", feature = "group"), not(wz_round))))]
        unsafe {
            core::ptr::drop_in_place(&mut lent.transport.reassembly)
        };
        // Each part of the lend is read out of it above, once, or let go of there, the plain counts
        // and the places of no drop read where they lie: a field added to the lend or to its
        // transport's tables and not there fails this pattern.
        let _every_part_is_taken = |lent: &SessionLent<FaceRec<C, L>>| {
            let SessionLent {
                transport:
                    TransportTables {
                        links: _,
                        #[cfg(feature = "group")]
                            groups: _,
                        #[cfg(not(wz_on_use))]
                            cells: _,
                        #[cfg(all(wz_round, not(wz_on_use)))]
                            row_gates: _,
                        reassembly: _,
                        endpoints: _,
                        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
                            handed: _,
                    },
                #[cfg(any(wz_round, not(any(feature = "listen", feature = "group"))))]
                    router: _,
                #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
                    face_rows: _,
                #[cfg(all(feature = "group", not(wz_round)))]
                    group_replies: _,
                keys: _,
                faces: _,
                app: _,
                departed: _,
                decl_watches: _,
                delivery: _,
                gets: _,
                #[cfg(feature = "queryable")]
                    plane: _,
                handle_place: _,
                #[cfg(wz_on_use)]
                    handle_block: _,
                places: _,
                abi_value: _,
                #[cfg(any(feature = "link-admission", all(wz_round, wz_on_use)))]
                    links: _,
                #[cfg(feature = "listen")]
                    tx_pool_short: _,
                #[cfg(feature = "advanced-cache")]
                    cache: _,
                room_places: _,
                steps: _,
                #[cfg(wz_round)]
                    samples: _,
                #[cfg(not(wz_on_use))]
                    runtime: _,
                #[cfg(not(wz_on_use))]
                    engine: _,
                #[cfg(not(wz_lent))]
                    state: _,
                #[cfg(not(wz_on_use))]
                    arena: _,
            } = lent;
        };
        Ok(Self::engine_of(
            claim,
            core_at,
            apart,
            #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
            taken,
            #[cfg(any(feature = "engine-rows", test))]
            row,
        ))
    }

    /// The engine at the place the open claimed for it (`claim`): the place it lent it in the
    /// session's arena, or the allocation of its own where the tables take their memory on use,
    /// counted by its holders there, its state written by the open behind its lock at `core`
    /// ([`CoreLock::init_lock_at`]); put in the row `row` the open claimed for it, which reaches
    /// it without holding it (`EngineHandle`, in a build that keeps the table), with what the open
    /// lent apart from the state (`apart`) and the rows of the faces' read slots where they are
    /// lent (`taken`). Out of line, so the open's measure shows it apart.
    #[inline(never)]
    fn engine_of(
        claim: SharedClaim<Self>,
        core: NonNull<Core<L, C>>,
        apart: LentApart,
        #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
        taken: direct::FaceSlots<L, C>,
        #[cfg(any(feature = "engine-rows", test))] row: RowClaim,
    ) -> EngineHold<Self> {
        let LentApart {
            #[cfg(all(not(wz_round), not(any(feature = "listen", feature = "group"))))]
            router,
            handle_place,
            abi_value,
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            handed,
            #[cfg(feature = "advanced-cache")]
            cache,
        } = apart;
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
        // SAFETY: the engine holds the handle beside the `Core` it owns and uses it last in its
        // own drop, before its fields, `core` among them, are dropped; the round's owner changes it
        // no more.
        #[cfg(wz_round)]
        let samples = unsafe { core.session.lane.share() };
        let wire = core.transport.wire_zid;
        // The links' milliseconds count from this reading: what the faces' rows read their links'
        // due words on.
        #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
        let due_epoch_us = core.session_time.us_at_ms(0);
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
        let decl_watches = core.session.decl_watches.clone();
        // SAFETY: the engine holds the handle beside the `Core` that owns the rooms, which is
        // dropped before the handle and hands out no `&mut` of them.
        let rooms = unsafe { core.rooms.share() };
        let wait_before_drop_us = core.config.tx_queue.wait_before_drop_us;
        let held_drop = core.config.tx_queue.held_drop;
        #[cfg(feature = "local-subscriber")]
        let local_subscribers = core.policy.local_subscriber();
        #[cfg(feature = "local-queryable")]
        let local_queryables = core.policy.local_queryable();
        #[cfg(all(feature = "interest-answer", not(wz_round)))]
        let answers_link_interests = core.policy.interest_answer();
        // A miss listener may be retracted from inside a call where the session's policy says so;
        // off, the rows are called with their lock held, as zenoh-pico calls its miss handlers.
        #[cfg(feature = "advanced")]
        let reentrant_listeners = core.policy.advanced_miss_self_retract();
        #[cfg(any(feature = "query", feature = "queryable"))]
        let reply_keys = core.config.reply_keys;
        let longest_key = resolve_limits(&core.config).max_keyexpr_bytes();
        #[cfg(all(not(wz_round), feature = "group"))]
        let joins_groups = !core.config.groups.is_empty();
        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
        let handed_limits = HandedLimits::new(core.config.tx_queue.sizes);
        #[cfg(not(wz_on_use))]
        let arena_bytes = core.arena.bytes();
        // SAFETY: `this` is where the `Shared` the open places lays the engine, which is
        // taken out of its row at its close and first in its drop, before its place is given
        // back.
        #[cfg(any(feature = "engine-rows", test))]
        let reach = unsafe { row.fill(this) };
        // The round hands the queries it holds to their queryables through the engine,
        // which sends what they answer. A read that steps its one link itself holds no query
        // in the round (`queries`).
        #[cfg(all(feature = "queryable", wz_round))]
        {
            let answering: NonNull<dyn crate::round::AnswersQueries<crate::calls::CoopCalls>> =
                this;
            // SAFETY: the engine owns the round and tells it to answer no more first in
            // its drop, before the round is let go of; the place is the engine's from here
            // on.
            unsafe { samples.answer_queries_with(answering) };
        }
        // SAFETY: `at` is the engine's place, valid for writes of a `Self` that stays there
        // (`SharedClaim::value`), so each field is too; each field but the state, which the open
        // wrote, is written once, below, and the locks are made where they stay.
        unsafe {
            #[cfg(not(wz_round))]
            direct::init_face_rows(
                NonNull::new_unchecked(addr_of_mut!((*at).direct)),
                #[cfg(not(any(feature = "listen", feature = "group")))]
                router,
                #[cfg(any(feature = "listen", feature = "group"))]
                taken,
            );
            #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
            addr_of_mut!((*at).epoch_us).write(due_epoch_us);
            #[cfg(wz_face_places)]
            {
                addr_of_mut!((*at).hold_marks).write(core::sync::atomic::AtomicUsize::new(0));
                addr_of_mut!((*at).faces_brought_up).write(AtomicU64::new(0));
                addr_of_mut!((*at).put_takes).write(AtomicU64::new(0));
            }
            #[cfg(wz_transmit_hold)]
            addr_of_mut!((*at).transmit_holder).write(core::sync::atomic::AtomicUsize::new(0));
            #[cfg(all(
                not(wz_round),
                test,
                feature = "group",
                feature = "app-transport",
                feature = "threads"
            ))]
            addr_of_mut!((*at).groups_told).write(core::sync::atomic::AtomicUsize::new(0));
            #[cfg(all(not(wz_round), feature = "group"))]
            addr_of_mut!((*at).joins_groups).write(joins_groups);
            #[cfg(all(not(wz_round), feature = "group"))]
            addr_of_mut!((*at).groups_joined).write(AtomicBool::new(false));
            #[cfg(all(not(wz_round), feature = "group"))]
            addr_of_mut!((*at).groups_rest_owed).write(AtomicBool::new(false));
            #[cfg(not(wz_round))]
            addr_of_mut!((*at).batching).write(AtomicBool::new(false));
            addr_of_mut!((*at).rooms).write(rooms);
            addr_of_mut!((*at).wait_before_drop_us).write(wait_before_drop_us);
            addr_of_mut!((*at).held_drop).write(held_drop);
            #[cfg(feature = "local-subscriber")]
            addr_of_mut!((*at).local_subscribers).write(local_subscribers);
            #[cfg(feature = "local-queryable")]
            addr_of_mut!((*at).local_queryables).write(local_queryables);
            #[cfg(all(feature = "interest-answer", not(wz_round)))]
            addr_of_mut!((*at).answers_link_interests).write(answers_link_interests);
            #[cfg(any(feature = "query", feature = "queryable"))]
            addr_of_mut!((*at).reply_keys).write(reply_keys);
            addr_of_mut!((*at).sending_on).write(AtomicU64::new(Holder::Step.mark()));
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            os::mutex_in(
                NonNull::new_unchecked(addr_of_mut!((*at).handed)),
                |table| table.write(handed),
            );
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            addr_of_mut!((*at).owed).write(AtomicBool::new(false));
            #[cfg(wz_round)]
            addr_of_mut!((*at).input_held).write(AtomicBool::new(false));
            addr_of_mut!((*at).unlinked_writes).write(UnlinkedWrites::new());
            #[cfg(feature = "threads")]
            HandBack::init_at(NonNull::new_unchecked(addr_of_mut!((*at).hand_back)));
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            addr_of_mut!((*at).handed_limits).write(handed_limits);
            #[cfg(feature = "transport-stats")]
            addr_of_mut!((*at).unsent_drops).write(AtomicU64::new(0));
            #[cfg(feature = "transport-stats")]
            addr_of_mut!((*at).reassembly_drops).write(AtomicU64::new(0));
            #[cfg(wz_round)]
            addr_of_mut!((*at).samples).write(samples);
            #[cfg(not(wz_round))]
            addr_of_mut!((*at).releases).write(RowReleases::new());
            addr_of_mut!((*at).matching_owed).write(AtomicBool::new(false));
            #[cfg(feature = "queryable")]
            addr_of_mut!((*at).plane).write(plane);
            #[cfg(feature = "query")]
            addr_of_mut!((*at).gets_ended).write(AtomicBool::new(false));
            #[cfg(all(wz_interest_future, not(wz_round)))]
            addr_of_mut!((*at).settle_owed).write(core::sync::atomic::AtomicU32::new(0));
            #[cfg(feature = "connectivity")]
            addr_of_mut!((*at).faces).write(faces);
            #[cfg(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            addr_of_mut!((*at).decl_watches).write(decl_watches);
            addr_of_mut!((*at).zid).write(wire);
            addr_of_mut!((*at).longest_key).write(longest_key);
            addr_of_mut!((*at).closed).write(AtomicBool::new(false));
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
            addr_of_mut!((*at).handle_place).write(handle_place);
            addr_of_mut!((*at).abi_value).write(abi_value);
            #[cfg(feature = "advanced-cache")]
            os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).cache)), |held| {
                held.write(cache)
            });
            #[cfg(feature = "advanced")]
            wz_capi_port::ext_listeners::ExtListenerRows::write_in(
                NonNull::new_unchecked(addr_of_mut!((*at).ext_listeners)),
                false,
                reentrant_listeners,
            );
            #[cfg(test)]
            addr_of_mut!((*at).takes).write(Takes::default());
            #[cfg(any(feature = "engine-rows", test))]
            addr_of_mut!((*at).reach).write(reach);
        }
        // Each field of the engine is written above, one statement each, and its state (`core`) by
        // the open: a field added to the engine and not there fails this pattern.
        let _every_field_is_written = |engine: &Self| {
            let Self {
                #[cfg(not(wz_round))]
                    direct: _,
                #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
                    epoch_us: _,
                #[cfg(wz_face_places)]
                    hold_marks: _,
                #[cfg(wz_face_places)]
                    faces_brought_up: _,
                #[cfg(wz_face_places)]
                    put_takes: _,
                #[cfg(wz_transmit_hold)]
                    transmit_holder: _,
                #[cfg(all(
                    not(wz_round),
                    test,
                    feature = "group",
                    feature = "app-transport",
                    feature = "threads"
                ))]
                    groups_told: _,
                #[cfg(all(not(wz_round), feature = "group"))]
                    joins_groups: _,
                #[cfg(all(not(wz_round), feature = "group"))]
                    groups_joined: _,
                #[cfg(all(not(wz_round), feature = "group"))]
                    groups_rest_owed: _,
                #[cfg(not(wz_round))]
                    batching: _,
                core: _,
                rooms: _,
                wait_before_drop_us: _,
                held_drop: _,
                #[cfg(feature = "local-subscriber")]
                    local_subscribers: _,
                #[cfg(feature = "local-queryable")]
                    local_queryables: _,
                #[cfg(all(feature = "interest-answer", not(wz_round)))]
                    answers_link_interests: _,
                #[cfg(any(feature = "query", feature = "queryable"))]
                    reply_keys: _,
                sending_on: _,
                #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
                    handed: _,
                #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
                    owed: _,
                #[cfg(wz_round)]
                    input_held: _,
                unlinked_writes: _,
                #[cfg(feature = "threads")]
                    hand_back: _,
                #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
                    handed_limits: _,
                #[cfg(feature = "transport-stats")]
                    unsent_drops: _,
                #[cfg(feature = "transport-stats")]
                    reassembly_drops: _,
                #[cfg(wz_round)]
                    samples: _,
                #[cfg(not(wz_round))]
                    releases: _,
                matching_owed: _,
                #[cfg(feature = "queryable")]
                    plane: _,
                #[cfg(feature = "query")]
                    gets_ended: _,
                #[cfg(all(wz_interest_future, not(wz_round)))]
                    settle_owed: _,
                #[cfg(feature = "connectivity")]
                    faces: _,
                #[cfg(any(
                    feature = "remote-declaration-watch",
                    feature = "declarations-synced-event"
                ))]
                    decl_watches: _,
                zid: _,
                longest_key: _,
                closed: _,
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

    /// Open the links of the engine [`Self::assemble`] built: the ports bound and the groups
    /// joined before anything is dialled, so a session that cannot listen, or join a group, where
    /// it was told to does not open; then the first endpoint dialled and the session stepped on
    /// this thread until the dial settles. A session that only listens, or only joins groups, is
    /// open once it is bound and joined; one that dials is open once a link completes its
    /// handshake. Never inlined: what it holds under the session's first steps is the guard of the
    /// engine's state, which nothing else can take before the open returns the engine.
    /// With [`OpenUntil::DialBegun`] the first endpoint is dialled and nothing is waited for.
    #[cfg(wz_round)]
    #[inline(never)]
    fn open_links(&self, until: OpenUntil) -> Result<(), OpenError> {
        let mut held = self.core.lock_called();
        let core = &mut held.0;
        #[cfg(feature = "key-set-closed")]
        core.install_key_gates();
        #[cfg(wz_interest_future)]
        core.keep_peer_interests();
        core.open_ports()?;
        // Each group's link is a task of its own, its place apart from any read's row.
        core.join_groups(|_, _| Ok(()))?;
        // Asked as the arena asked it, so the dial role's face dials exactly when its plan lent
        // it a link.
        if crate::arena::dials_of(
            core.transport.endpoints.dials(),
            core.transport.endpoints.listens(),
            core.config.groups.len(),
        ) {
            // An open that no endpoint answers ends here once its retry is over, unless its face
            // rests (`Core::rest_or_require`): the link has not been up, so its life dials none
            // again after.
            let partial = core.rest_or_require();
            let mut last = None;
            let now_us = core.now_us();
            if core
                .give_face(0, LinkInput::Open, now_us, &mut last)
                .is_err()
            {
                return Err(dial_refusal(walk_ended(last), partial));
            }
            // Open once the dial's link is up, or once the node it reached is held by a face that
            // came first (a peer that listens and dials its own listener's peer), and each endpoint
            // dialled besides it answered or was given up (`DialSet::Every`).
            while until == OpenUntil::LinkUp
                && (!core.transport.dial_settled(&core.session.faces) || core.besides_unsettled())
            {
                let mut wait = core.idle_wait(NO_STEP_BOUND_MS);
                wait.wait(core.rooms.waits(), sleep_ms);
                core.transport.links.waited(&core.session.faces, wait);
                core.run_tasks();
                let now_us = core.now_us();
                if core.poll_links(None, now_us, &mut last).is_err() {
                    return Err(dial_refusal(walk_ended(last), partial));
                }
            }
            if until == OpenUntil::LinkUp && core.open_short() {
                return Err(OpenError::PartialConnectivity);
            }
        }
        // What the open spawned has its cells: from here a spawn finds a free cell or is refused.
        // The direct read's runtime holds no cell, and has nothing to seal.
        #[cfg(all(feature = "group", wz_round))]
        core.local.runtime().seal();
        Ok(())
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

    /// Whether `at` is a byte of the state the places of the session's own values lie in: the
    /// region the build fixes the session's shape in, the head of the block its arena is the tail
    /// of, or the session's own state where its tables take their memory on use.
    #[cfg(all(
        test,
        feature = "std",
        not(wz_lent),
        any(feature = "queryable", feature = "connectivity")
    ))]
    pub(crate) fn state_holds(&self, at: *const u8) -> bool {
        let start = self.core.lock().0._state.as_ptr().as_ptr() as usize;
        (start..start + core::mem::size_of::<StateLayout<FaceRec<C, L>>>()).contains(&(at as usize))
    }

    /// Where the planes the session's state owns lie, each where its feature is.
    #[cfg(all(
        test,
        feature = "std",
        any(feature = "queryable", feature = "connectivity")
    ))]
    pub(crate) fn plane_places(&self) -> alloc::vec::Vec<*const u8> {
        [
            #[cfg(feature = "queryable")]
            core::ptr::from_ref::<QueryPlane>(&self.plane).cast::<u8>(),
            #[cfg(feature = "connectivity")]
            core::ptr::from_ref::<FacePlane>(&self.faces).cast::<u8>(),
        ]
        .to_vec()
    }

    /// How many cells of the session's table of links' gates hold a link's gates now: `None` for
    /// a session whose plan laid out no such table.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn link_gates_in_use(&self) -> Option<usize> {
        use wz_runtime_coop::link_cells::{CellSource, CountKind};
        <GateCells as CellSource<<LinkCount as CountKind>::Flag>>::table(
            &self.core.lock().0.transport.gate_cells,
        )
        .map(LentByteCells::in_use)
    }

    /// How many cells of the session's table of links' actions hold a link's actions, and the
    /// halves beside them, now: `None` for a session whose plan laid out no such table.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn link_actions_in_use(&self) -> Option<usize> {
        use wz_runtime_coop::link_cells::{CellSource, CountKind};
        <GateCells as CellSource<<LinkCount as CountKind>::Flag>>::table(
            &self.core.lock().0.transport.actions_cells,
        )
        .map(LentByteCells::in_use)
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
        self.core.lock().0.transport.admission
    }

    /// Run `f` on the session's local set under the session's lock, for a test that spawns a
    /// task of the session's: the runtime is confined to that lock (`confine_tasks`), so the set
    /// is used under it and a handle of it taken out is used only once the engine has gone. A
    /// session whose read steps each face where it lies runs no link as a task.
    // Its one reader is `tests::admission_heap`, compiled with the link admission.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "link-admission",
        wz_round
    ))]
    pub(crate) fn with_local_set<R>(&self, f: impl FnOnce(&CoopLocalSet<C>) -> R) -> R {
        f(&self.core.lock().0.local)
    }

    /// How many places of `kind` the ABI holds now, and how many the session's arena lends at
    /// most.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn place_counts(&self, kind: EntityKind) -> (usize, usize) {
        self.core.lock().0.places.counts(kind)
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

    /// What the session's key arena holds now, closed or not.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn key_counts(&self) -> wz_session_core::key_arena::KeyCounts {
        self.core.lock().0.session.keys.counts()
    }

    /// What the session's round of deliveries did not hand a callback, by why (`crate::round`).
    #[cfg(wz_round)]
    pub fn round_counts(&self) -> RoundCounts {
        self.samples.counts()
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
                .transport
                .groups()
                .map(|group| group.congestion_drops(priority))
                .sum()
        })
    }

    /// Each row of the session's face table that holds a group: its place, the place its group's
    /// tables name, and whether the row holds no link of the faces' with its life `Idle`. Compiled
    /// where its readers are, the tests of members stepped by their read tasks (`tests::group`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(crate) fn group_face_rows(&self) -> Vec<(usize, usize, bool)> {
        self.live().map_or_else(Vec::new, |core| {
            core.0
                .session
                .faces
                .placed()
                .filter_map(|(at, place)| {
                    let group = core.0.transport.group_at(at)?;
                    let rests = matches!(place.face.link, Link::Idle)
                        && place.row.life.phase() == wz_session_core::link_life::LinkPhase::Idle;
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
            core.0.transport.joins_groups()
                && core
                    .0
                    .transport
                    .groups()
                    .all(|group| group.waits_with(&core.0.group_pace))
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
            for group in core.0.transport.groups() {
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
                .transport
                .links
                .listening()
                .map(|at| at.to_string())
                .collect()
        })
    }

    /// Whether a write (a put, a delete, a get) made now is refused because no link of the session
    /// is up, in a session opened with [`OpenUntil::DialBegun`]: such a write is counted
    /// ([`Self::take_writes_not_sent`]) and the caller answers it as zenoh-pico answers a write
    /// with no transport. A declaration is not a write: the session's tables keep it, and the link
    /// that comes up is told it as a link that comes up again is. `false` in any other session.
    pub fn write_unlinked(&self) -> bool {
        if !self.unlinked_writes.refused.load(Ordering::Relaxed) || self.faces_up() > 0 {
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
        SessionDrive::step_once(self, most_ms)?;
        Ok(StepReport {
            next_due_ms: self.next_due_ms(),
            faces_up: self.faces_up(),
            writes_not_sent: self.take_writes_not_sent(),
        })
    }

    /// [`StepReport::next_due_ms`] where the links run as tasks: 0 with input held, else the
    /// earliest of the session's dues and its links' own ([`Core::step_left_ms`]).
    #[cfg(wz_round)]
    fn next_due_ms(&self) -> u32 {
        if self.holds_input() {
            return 0;
        }
        self.live()
            .map_or(u32::MAX, |mut held| held.0.step_left_ms())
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
        self.live().map_or(0, |core| {
            core.0
                .session
                .faces
                .placed()
                .filter(|(_, place)| place.face.facts(place.row).is_some())
                .count()
        })
    }

    /// How many of the session's links owe their stack the rest of a frame it took only in part,
    /// each holding an outbound slot for it. Compiled where its readers are (`tests::tx_pool`).
    #[cfg(all(test, feature = "std", feature = "listen", feature = "tx-probe"))]
    pub(crate) fn links_owing(&self) -> usize {
        self.live().map_or(0, |core| {
            core.0
                .session
                .faces
                .faces()
                .filter(|face| face.link.wire().is_some_and(|wire| wire.owes_write()))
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
            lend_actions(wire, |actions: &LinkActions<C, SinkOf<L>>| {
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
            .map(|core| (core.0.session.replay_pacing, core.0.policy))
    }

    /// How often the session's read path read its clock since the open ([`Core::now_us`]): what a
    /// test of the cost of one read step counts. Read under the lock, uncounted as a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn clock_reads(&self) -> usize {
        self.core.lock().0.clock_reads.get()
    }

    /// How often a put looked its write filter's row up since the open (`Self::filter_row`):
    /// what a test of the cost of a put through a filter counts. Read under the lock, uncounted as
    /// a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn filter_rows(&self) -> usize {
        self.core.lock().0.filter_rows.get()
    }

    /// How often the session's send epoch was read since the open (`Core::send_epoch`): what a
    /// test of the cost of a put through a filter's plan counts. Read under the lock, uncounted as
    /// a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn epoch_reads(&self) -> usize {
        self.core.lock().0.epoch_reads.get()
    }

    /// The three counts the session's send epoch adds up (`Core::send_epoch`): the links' changes,
    /// the writes of what the peers declared and the session's subscribers' epoch, apart, for a
    /// test that tells which one moved. Read under the lock, uncounted as a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn epoch_parts(&self) -> (u64, u64, u64) {
        let core = self.core.lock();
        (
            core.0.transport.links.generation(),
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
        let Some(row) = row_of(filter)
            .and_then(|handle| tables(&core.0.session.app).write_filters().get(handle))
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
        self.core.lock().0.plan_links.get()
    }

    /// How often the session moved its links on since the open (`Core::link_polls`): what a
    /// test of the cost of a batch counts. Read under the lock, uncounted as a take.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn link_polls(&self) -> usize {
        self.core.lock().0.link_polls.get()
    }

    /// How often the faces' tables were handed out to a write since the open
    /// (`MatchingRead::written`): what a test of the bookkeeping a received sample owes counts.
    /// Read under the lock, uncounted as a take.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "threads",
        not(wz_round)
    ))]
    pub(crate) fn faces_written(&self) -> u64 {
        self.core.lock().0.session.matching.written()
    }

    /// How often a pass of the session's tasks read the clock to wake its timers since the open
    /// ([`Core::run_tasks`]): what a test of the cost of a batch counts. Read under the lock.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn task_clock_reads(&self) -> usize {
        self.core.lock().0.task_clock_reads.get()
    }

    /// How often the session's own due was read since the open (`Core::quiet_due_ms`): what a test
    /// of the cost of a hold counts. Read under the lock, whose drop reads nothing it changed.
    // Read only by the read task's tests (`tests::listen_host`, `std`), so compiled where they are.
    #[cfg(all(
        test,
        feature = "std",
        not(wz_round),
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn due_readings(&self) -> usize {
        self.core.lock().0.due_readings.get()
    }

    /// How often the step's bookkeeping ran since the open (`Self::service`): what a test of the
    /// cost of a stream of input counts. Read under the lock.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn services(&self) -> usize {
        self.core.lock().0.services.get()
    }

    /// The most a read waits now for the earliest deadline of the session's gets, in whole
    /// milliseconds, as the index of their deadlines answers the read ([`Core::idle_wait`]); `None`
    /// when no get is due by time. Under the lock, uncounted as a reading of the session's clock.
    #[cfg(all(test, feature = "std", feature = "query"))]
    pub(crate) fn get_wait_ms(&self) -> Option<u32> {
        let mut held = self.core.lock();
        let core = &mut held.0;
        core.session
            .next_get_deadline_ms()
            .map(|due_ms| Core::<L, C>::wait_until(u32::MAX, due_ms, core.clock.now_us()))
    }

    /// Run `f` on the session's one reassembly Router with the time now on the epoch its chains
    /// are staged on: what a test of the chains the session's step ends stages its chain in and
    /// reads them by. Under the lock, uncounted as a take and as a reading of the session's clock.
    #[cfg(all(test, feature = "std", wz_round))]
    pub(crate) fn with_chain_router<T>(
        &self,
        f: impl FnOnce(&mut SessionReassembly, u64) -> T,
    ) -> T {
        let mut core = self.core.lock();
        let now_ms = core.0.session_time.ms_at(core.0.clock.now_us());
        f(&mut core.0.transport.router, now_ms)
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
    #[cfg(all(test, feature = "std", feature = "listen", not(wz_round)))]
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
        self.core.lock().0.links_let_go.get()
    }

    /// How many places for a group's session the session made since the open, its first join
    /// of each group and each join again (`CoopEngine::group_turn`). Compiled where its reader
    /// is: the groups of one thread over the program's transport (`tests::one_thread::group`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        not(feature = "threads")
    ))]
    pub(crate) fn group_places_made(&self) -> usize {
        self.core.lock().0.group_places_made
    }

    /// How many samples the session handed to its subscribers' callbacks since the open, each
    /// counted once however many callbacks it reached, whichever way it was delivered: what a
    /// test of the cost of one received sample counts.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn samples_handed(&self) -> usize {
        #[cfg(not(wz_round))]
        let pinned = self.takes.pinned_samples.load(Ordering::Relaxed);
        #[cfg(wz_round)]
        let pinned = 0;
        #[cfg(wz_round)]
        let round = self.samples.tally().samples();
        #[cfg(not(wz_round))]
        let round = 0;
        round + pinned
    }

    /// Of the samples [`Self::samples_handed`] counts, how many were handed where their datagram
    /// lies.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn samples_lent(&self) -> usize {
        #[cfg(not(wz_round))]
        let pinned = self.takes.pinned_lent.load(Ordering::Relaxed);
        #[cfg(wz_round)]
        let pinned = 0;
        #[cfg(wz_round)]
        let round = self.samples.tally().lent();
        #[cfg(not(wz_round))]
        let round = 0;
        round + pinned
    }

    /// How many peers' replies the read handed to the get each answers itself, with nothing of
    /// them held in the round (`replies`).
    #[cfg(all(test, feature = "std", feature = "query", not(wz_round)))]
    pub(crate) fn replies_handed_by_the_read(&self) -> usize {
        self.takes.pinned_replies.load(Ordering::Relaxed)
    }

    /// How many calls of the session's queryables the read made itself for the peers' queries, one
    /// for each queryable a query reached, with nothing of them held in the round (`queries`).
    #[cfg(all(test, feature = "std", feature = "queryable", not(wz_round)))]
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
    #[cfg(all(test, feature = "std", feature = "liveliness-get", not(wz_round)))]
    pub(crate) fn owes_ended_get(&self) -> bool {
        tables(&self.core.lock().0.session.app).owes_ended_get()
    }

    /// How often the session's links drained a run of Pushes before a later record of its own
    /// frame: what tells a test that a Push and the record after it came in one frame.
    #[cfg(all(test, feature = "std", feature = "queryable"))]
    pub(crate) fn drains_within_frames(&self) -> usize {
        self.core
            .lock()
            .0
            .session
            .delivery
            .counts
            .drains_within_frames()
    }

    /// How often what a face's peer is owed was settled outside the dispatch of a record
    /// (`Dispatch::settle`): what a test of what a reply owes counts.
    #[cfg(all(test, feature = "std", feature = "query"))]
    pub(crate) fn settles(&self) -> usize {
        self.core.lock().0.session.delivery.counts.settles()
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
                .all(|face| face.replay.finished())
        })
    }

    /// What the application did changed what each face's kept Interests reconcile with: every
    /// face's next run of Pushes settles it (`direct::DirectSink::drain_pushes`), the face whose
    /// link a read holds now among them, which the change could not settle at once
    /// (`Core::settle_faces`). Called under the session's lock, which orders its load and store
    /// against every other call of it.
    #[cfg(all(wz_interest_future, not(wz_round)))]
    fn owe_settles(&self) {
        let owed = self.settle_owed.load(Ordering::Relaxed);
        self.settle_owed
            .store(owed.wrapping_add(1), Ordering::Release);
    }

    /// The count [`Self::owe_settles`] moves, where it moved from `settled`, a face's count at its
    /// last settle; `None` where it did not, nothing having been owed since. Read without the
    /// session's lock: a change made after the read is owed to the face's next run.
    #[cfg(all(wz_interest_future, not(wz_round)))]
    fn settle_owed_since(&self, settled: u32) -> Option<u32> {
        let owed = self.settle_owed.load(Ordering::Acquire);
        (owed != settled).then_some(owed)
    }

    /// Whether a link of the session answers its peer's Interest: in a build with this crate's
    /// `interest-answer`, as the session's policy of the same name says.
    #[cfg(not(wz_round))]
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
    fn live(&self) -> Option<LiveCore<'_, L, C>> {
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
            #[cfg(wz_round)]
            lane: &self.samples,
        })
    }

    /// The session's state for what a step that ended the session left to hand out: reached past
    /// that end, which [`Self::live`] refuses, until the program's close lets go of what the
    /// session holds (`Core::released`). `None` once it has: the close ended every get itself,
    /// and nothing of the session is handed out after it.
    #[cfg(feature = "query")]
    fn unreleased(&self) -> Option<CoreGuard<'_, L, C>> {
        let guard = self.core.lock();
        #[cfg(test)]
        self.takes.core.fetch_add(1, Ordering::Relaxed);
        (!guard.0.released).then_some(guard)
    }

    /// The session's state for an operation that sends on the faces, with what it sends through
    /// (`LinkTx`): the session's lock alone, where each face's record holds its link and is
    /// reached under it. `None` once the session is closed.
    #[cfg(wz_round)]
    fn live_on_link<U>(
        &self,
        f: impl FnOnce(&mut Core<L, C>, LinkTxOf<'_, C, L>) -> U,
    ) -> Option<U> {
        let mut guard = self.live()?;
        Some(f(&mut guard.0, core::marker::PhantomData))
    }

    /// A publish's leg to the faces (`LinkTx`), for one that takes the session's lock its own
    /// way: one leg through nothing, where each face's record holds its link and is reached under
    /// that lock.
    /// No face's place is held apart from the session's lock, so nothing is dropped at one and
    /// `_dropped` is never asked.
    #[cfg(wz_round)]
    #[inline(always)]
    fn on_faces(
        &self,
        _droppable: bool,
        leg: impl FnOnce(LinkTxOf<'_, C, L>) -> Result<usize, FanoutError>,
        _dropped: impl FnOnce(bool) -> Result<usize, FanoutError>,
    ) -> Result<usize, FanoutError> {
        leg(core::marker::PhantomData)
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
    fn live_to_publish(&self, droppable: bool, leg: Option<usize>) -> ToPublish<'_, L, C> {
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
                    #[cfg(wz_round)]
                    lane: &self.samples,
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
                #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
                Behind::Dropped { on, told } => ToPublish::DroppedOn {
                    faces: match on {
                        DropSet::Faces(faces) => faces,
                        DropSet::Face(place) => self.rooms.dropped_on(place_of_mark(place)),
                    },
                    told,
                },
                // The dial face alone: the face congested, or held by another publish's send, is
                // that face, and there is no other to owe the publish to.
                #[cfg(not(all(wz_round, any(feature = "listen", feature = "group"))))]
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
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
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
                lend_actions(wire, |actions: &LinkActions<C, SinkOf<L>>| {
                    report.absorb(&actions.stats_report());
                });
            }
            // A group charges what its queue dropped, for want of room or past the reply limit,
            // where the tokio engine's group charges it, the transport's dropped messages; it
            // leaves with the group's join, as what the group received does.
            #[cfg(feature = "group")]
            for group in core.0.transport.groups() {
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
        // Where the links are tasks their dispatch counts the drops in the session's round.
        #[cfg(wz_round)]
        let rejoined = rejoined.saturating_add(self.samples.chains_refused());
        report.rx.n_dropped = report
            .rx
            .n_dropped
            .saturating_add(usize::try_from(rejoined).unwrap_or(usize::MAX));
        report
    }

    /// What the receive paths of the session's links and groups counted (`resource-snapshot`),
    /// those up and those let go of (`LinkSupervisor::message_reading`, `Core::retired_groups`),
    /// as one reading that only grows. Read under the session's lock, the one a link or a join is
    /// let go of under, so one that goes meanwhile is counted once; a closed session reads what
    /// its links and groups had counted when they ended.
    #[cfg(feature = "resource-snapshot")]
    pub fn message_reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        let held = self.core.lock();
        #[cfg(feature = "group")]
        {
            let groups = held.0.transport.groups();
            let mut total = held
                .0
                .retired_groups
                .total(groups.map(|group| group.message_reading()));
            total.merge(
                &held
                    .0
                    .transport
                    .links
                    .message_reading(&held.0.session.faces),
            );
            total
        }
        #[cfg(not(feature = "group"))]
        {
            held.0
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
        let word = ticker::runner_word();
        let mut next = match self.live() {
            Some(mut core) => core.0.tickers.take_next_due(started_ms, word),
            None => return,
        };
        while let Some((id, tick)) = next {
            let goes_on = tick.call();
            let (done, after) = match self.live() {
                Some(mut core) => {
                    let now_ms = core.0.clock.now_us() / 1000;
                    let done = core.0.tickers.rearm(id, tick, goes_on, now_ms);
                    (done, core.0.tickers.take_next_due(started_ms, word))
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
                let _hold = self.core.lock().0.tickers.let_go(id);
                #[cfg(feature = "threads")]
                self.deliveries.tell_let_go();
            }
            next = after;
        }
    }

    /// A build without periodic jobs has none due ([`Core::jobs_due_at`]).
    #[cfg(not(feature = "ticker"))]
    fn run_due_tickers(&self, _started_ms: u64) {}

    /// Hand out what the session delivered, with no lock held.
    ///
    /// A callback may step its session again (`zp_read` from inside a subscriber), and that step
    /// delivers nothing itself: the delivery this thread is already making goes on to hand out
    /// what the inner step queued, in order. Delivering from the inner call would run a callback
    /// inside itself, waiting on its own lock.
    /// Whether this call handed anything out: none inside the delivery it is already making.
    fn deliver(&self) -> bool {
        #[cfg(all(test, not(wz_round)))]
        self.takes.delivers.fetch_add(1, Ordering::Relaxed);
        #[cfg(not(wz_round))]
        if !self.owes_delivery() {
            return false;
        }
        #[cfg(all(test, not(wz_round)))]
        self.takes
            .deliveries_entered
            .fetch_add(1, Ordering::Relaxed);
        self.deliveries
            .within(|entered| entered && self.hand_out_entered())
    }

    /// Whether a delivery has anything to hand out, read off the word each plane that queues for
    /// it sets under the session's lock before the queuer's own delivery: a listener's verdict, a
    /// change of the faces, a declaration watch's event, a get that ended. A read whose records
    /// were handed in its walk (a Push to its subscribers) sets none, and enters no delivery: the
    /// entry reads the thread's word and takes the owner's place, which a read paid for nothing
    /// at each message. A word set by another thread after this read is handed out by that
    /// thread's own delivery, or by the next.
    #[cfg(not(wz_round))]
    #[inline(always)]
    fn owes_delivery(&self) -> bool {
        #[allow(unused_mut)]
        let mut owes = self.matching_owed.load(Ordering::Acquire);
        #[cfg(feature = "connectivity")]
        {
            owes |= self.faces.owed();
        }
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        {
            owes |= self.decl_watches.owes();
        }
        #[cfg(feature = "query")]
        {
            owes |= self.gets_ended.load(Ordering::Acquire);
        }
        owes
    }

    /// Everything [`Self::deliver`] hands out, inside the delivery it entered: whether its passes
    /// handed anything out.
    fn hand_out_entered(&self) -> bool {
        // A callback can queue more for this delivery than the pass that ran it has already passed
        // over (a queryable's answer to the session's own get lies in the next round): the passes
        // go on until one hands nothing, so a get its own queryables answer inside the call ends
        // there.
        let mut handed = false;
        while self.hand_out() {
            handed = true;
        }
        // The subscribers undeclared while a call of theirs ran, whose last call has ended now.
        #[cfg(wz_round)]
        self.let_go_of_released();
        // What the declaration watches are owed and the round had no room for when it came (the
        // catch-up of a watch declared while a round was handed out, the events a watch lost),
        // held now the round is handed out, each round sealed as the session is let go of and
        // handed out in turn.
        #[cfg(all(
            any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ),
            wz_round
        ))]
        while self.decl_watches.owes() {
            let Some(core) = self.live() else {
                break;
            };
            core.0.tell_decl_watches_owed();
            drop(core);
            if !self.hand_out() {
                break;
            }
        }
        // What a read that steps its one link itself held for the declaration watches as it
        // dispatched the record, and the catch-up a watch is owed, a call at a time; what their
        // sinks queue is handed out after them.
        #[cfg(all(
            any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ),
            not(wz_round)
        ))]
        if self.hand_decl_watches() {
            handed = true;
            while self.hand_out() {}
        }
        // What the subscribers' machines kept of walks the round had no room for, moved into it
        // now the round is handed out, each round sealed as the session is let go of and handed out
        // in turn.
        #[cfg(all(feature = "advanced", wz_round))]
        while self.samples.owes() {
            let Some(mut core) = self.live() else {
                break;
            };
            core.0.move_columns_owed();
            drop(core);
            if !self.hand_out() {
                break;
            }
        }
        // The tokens of a lost link the round had no room for, retracted now the round is handed
        // out, each round sealed as the session is let go of and handed out in turn.
        #[cfg(all(feature = "liveliness", wz_round))]
        while self.samples.owes() {
            let Some(mut core) = self.live() else {
                break;
            };
            core.0.retract_owed();
            drop(core);
            if !self.hand_out() {
                break;
            }
        }
        // The legs that are over, after every reply queued before their ends: each callback is
        // dropped here, with no lock held, which is how the C program learns it (the reply
        // closure's `drop(context)`). A round another delivery still hands out may hold a reply
        // of one of them: that delivery tells the ends once it is through.
        #[cfg(feature = "query")]
        if self.round_owes_no_reply() && self.gets_ended.swap(false, Ordering::AcqRel) {
            handed |= self.hand_out_ended_gets();
        }
        handed
    }

    /// Hand each declaration watch what it is owed (`DeclWatches::next_call`), a call at a time:
    /// the row pinned under the session's lock and its sink called with no lock held, so a sink may
    /// reach back into the session. Whether any was handed.
    #[cfg(all(
        any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ),
        not(wz_round)
    ))]
    fn hand_decl_watches(&self) -> bool {
        let mut told = decl_watch::Told::default();
        let mut handed = false;
        while self.decl_watches.owes() {
            let call = {
                let Some(core) = self.live() else {
                    break;
                };
                core.0.next_decl_watch_call(&mut told)
            };
            let Some(call) = call else {
                break;
            };
            call.hand(told.event());
            call.end();
            handed = true;
        }
        handed
    }

    /// Hand out every get its answer or its deadline ended, one call at a time: under the
    /// session's lock the first such get is found (`SessionTables::next_ended_get`) and either a
    /// reply it held back is taken out of the tables with a call begun on its row, or, none left,
    /// a call begun for its timeout when its deadline ended it, the get retired and its legs
    /// forgotten on every face; the call is made and ended with no lock held, and the row let go of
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
        // marks the engine again, and the next delivery finds it.
        let mut cursor = 0;
        let mut current = None;
        // The room each reply a get held back is copied into, its parts and not its row's room, to
        // be handed with no lock held: one for the walk, its row freed in the tables.
        let mut room = wz_session_core::reply_hold::HeldReply::room();
        loop {
            let Some(mut core) = self.unreleased() else {
                break;
            };
            let SessionState {
                gets, app, faces, ..
            } = &mut core.0.session;
            let tables = tables_mut(app);
            let found = current.or_else(|| tables.next_ended_get(&mut cursor));
            let Some((handle, end)) = found else {
                break;
            };
            current = found;
            if tables.take_held_into(handle, &mut room) {
                let call = tables.begin_reply(handle).map(GetCall::new);
                drop(core);
                if let Some(call) = call {
                    self.make_get_call(call, &room);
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
                .cancel_get(handle, |row: &ReplyRow| row.end_as(outcome))
                .map(|removal| removal.map(CoopGet::into_callback));
            // An answered get holds no leg: it ended answered because its last leg ended, and
            // every leg leaves the session's legs as it ends. Only a get its deadline ended may
            // hold legs still owed a Final.
            if end != GetEnd::Answered {
                gets.forget(handle, faces as &mut dyn FaceSets);
            }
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

    /// Say that a get its answer or its deadline ended may be still to hand out, read off
    /// `core`'s tables under the session's lock: after a step, and after each hold that ends a
    /// leg of a get.
    #[cfg(feature = "query")]
    fn note_ended_gets(&self, core: &Core<L, C>) {
        if tables(&core.session.app).owes_ended_get() {
            self.gets_ended.store(true, Ordering::Release);
        }
    }

    /// One pass over what the session queued for the program's callbacks, under the delivery
    /// [`Self::deliver`] entered. Whether anything was handed out. The round, the matching changes
    /// and the queries each say without their locks whether they hold anything, so a pass that
    /// finds nothing, which every delivery's last pass is, takes none of their locks.
    fn hand_out(&self) -> bool {
        // The round the session wrote under its lock, in the order it was written. A build that
        // puts nothing in the round hands none out (`wz_round`, the crate's build script).
        #[cfg(wz_round)]
        let mut handed = self.samples.deliver();
        #[cfg(not(wz_round))]
        let mut handed = false;
        // A face that came up or went down, a change at a time in the order the face table made
        // them, taken out of its place under the session's lock and told to each watcher after
        // it, each taken out of its lock alone, so a sink that undeclares a watcher does not wait
        // on it. One thread hands them out at a time, so the order holds across threads.
        #[cfg(feature = "connectivity")]
        if self.faces.hand_out(|| self.next_face_change()) {
            handed = true;
        }
        // Each listener owed its verdict, one at a time: its callback is taken out of its row
        // under the session's lock and called after it, and put back under the lock that looks
        // for the next. A callback out for a call is not taken again, so two calls of one never
        // overlap, and the thread that put it back finds the verdict it is owed since. A listener
        // undeclared since its verdict changed is handed nothing.
        if self.matching_owed.load(Ordering::Acquire) {
            // Each callback is moved into the walk that puts it back, so the pass itself lets
            // none go: `Self::owed_matching` is where one is.
            let mut called = None;
            while let Some((handle, matching, sink)) = self.owed_matching(called) {
                handed = true;
                sink.call(matching);
                called = Some((handle, sink));
            }
        }
        handed
    }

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
        let released = core.released;
        self.faces.take_next(|| {
            if released {
                None
            } else {
                core.take_face_change()
            }
        })
    }

    /// Put `called`'s callback back in its row and take the next one owed its verdict out of its
    /// row, under the session's lock, with the verdict it is owed. A callback with no row to go
    /// back to, its row gone during the call or the session closed, is let go of here, after the
    /// lock: the one place a pass lets one go.
    fn owed_matching(
        &self,
        called: Option<(MatchingListenerHandle, MatchingSink)>,
    ) -> Option<(MatchingListenerHandle, bool, MatchingSink)> {
        let (gone, next) = match self.live() {
            Some(mut core) => {
                let tables = tables_mut(&mut core.0.session.app);
                // Put back in its row, or let go of below, with no lock held, when the row went
                // during the call (an undeclare from inside it): the handle's generation tells a
                // row that took the slot since from the listener's. A row holds no callback while
                // its own is out, so what the put back replaces is none.
                let gone = called.and_then(|(handle, sink)| {
                    match tables.matching_listener_callback_mut(handle) {
                        Some(call) => call.sink.replace(sink).map(|sink| (sink, None)),
                        // Undeclared during the call, its row was kept retired for it: let go of
                        // with the callback, which tells the undeclaration waiting on it.
                        None => Some((sink, tables.release_matching_listener(handle))),
                    }
                });
                let next = tables.take_owed_matching(&mut 0, |call| call.sink.take());
                // Cleared under the lock a read sets it under, so a change found after this walk
                // keeps its word.
                if next.is_none() {
                    self.matching_owed.store(false, Ordering::Release);
                }
                (gone, next)
            }
            // The session closed during the call: the callback goes with no row to go to.
            None => (called.map(|(_, sink)| (sink, None)), None),
        };
        // Read before the drop: an undeclaration waiting on the row is told once it is let go of,
        // with no lock held. With one thread no undeclaration waits on another's call.
        #[cfg(feature = "threads")]
        let released = gone.as_ref().is_some_and(|(_, row)| row.is_some());
        drop(gone);
        #[cfg(feature = "threads")]
        if released {
            self.deliveries.tell_let_go();
        }
        next
    }

    /// A matching listener declared on the write filter `filter`, the first the table holds;
    /// `None` once it holds none, or the session is closed.
    fn listener_of(&self, filter: WriteFilterHandle) -> Option<MatchingListenerHandle> {
        let guard = self.live()?;
        // Bound before the guard drops: the walk's temporaries borrow the state it holds.
        let found = tables(&guard.0.session.app)
            .matching_listeners()
            .iter()
            .find(|(_, row)| row.filter() == filter)
            .map(|(handle, _)| handle);
        found
    }

    /// Undeclare the matching listener `handle`, then return once its callback is let go of: a
    /// row kept retired for a call of it that runs is let go of as that call returns, which this
    /// waits for, as an entity's undeclaration does.
    fn undeclare_listener(&self, handle: MatchingListenerHandle) {
        if self.unwatch(WatchedRow::Listener(handle)) {
            self.wait_until_let_go(&|tables: &CoopTables| {
                tables.matching_listeners().holds_slot(handle)
            });
        }
    }

    /// Run the callback `call` was begun for on `query`, which arrived on the link of
    /// `generation`, and send what it answered: its replies go out, then the hold its arrival took
    /// on the Final is let go. A queryable undeclared since lets go of the hold all the same. The
    /// caller ends the call.
    #[cfg(feature = "queryable")]
    fn run_queryable(&self, call: &QueryableCall, query: &dyn QueryView, generation: u64) {
        let mut onward = Onward::to(self, generation);
        if !call.retired() {
            let engine = self as *const Self as usize;
            query::Answering::during(engine, generation, query.rid(), || {
                let mut responder = query::responder_for(
                    query.rid(),
                    query.keyexpr(),
                    query.parameters(),
                    query.qos(),
                    self.reply_keys,
                    &mut onward,
                );
                // The queries the callback keeps are held through the session, as the face's
                // holder.
                let holder = CoopHolder::<L, C> {
                    engine: EngineHandle::reaching(self.reach),
                };
                call.ask(query, &mut responder, &holder);
            });
        }
        self.answer(
            generation,
            query.rid(),
            query::Release::Hold,
            onward.raised(),
        );
    }

    /// One put of the session, the body every put goes through: a publish with options
    /// (`SessionEngine::publish_on_wire_all`, `SessionEngine::publish_filtered`) and a plain put
    /// through a write filter (`SessionEngine::publish_filtered` with none,
    /// `SessionEngine::put_plain_filtered`), sent to the peers the session's faces reach, then to
    /// its own subscribers, as zenoh-pico's `_z_write` sends one put over its transmit path.
    /// Where each face's leg is sent apart, one take of the session answers the put, reads the
    /// faces it goes to and writes each group's row (`Self::put_on_faces`); elsewhere each face's leg (`Self::put_leg`) takes the session in its turn and the
    /// first that holds it answers the put (`Asked`). A put no leg held the session for is
    /// answered here, by a take of its own. A link that is down skips it, as a send over it would.
    ///
    /// `Suppressed` with nothing sent when the put's filter holds it back, `NotPlain` with
    /// nothing sent for a plain put this node does not send plain (no plain way kept, a
    /// subscriber of the session that wants it, a group the general publish reaches), for the
    /// caller to send it the general way.
    // Out of line: the doors' three entries send through this one body.
    #[inline(never)]
    fn put_on_links(&self, put: &PutOn<'_>) -> FilteredPut {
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
                self.on_faces(
                    droppable,
                    |tx| self.put_leg(put, &asked, tx),
                    // A put dropped at a face's place another send holds, before anything of the
                    // session is taken, is answered as one dropped behind the session. The round
                    // holds no place apart from the session's lock and asks this never.
                    |told| {
                        #[cfg(not(wz_round))]
                        return self.dropped_leg(put, &asked, told);
                        #[cfg(wz_round)]
                        {
                            let _ = told;
                            Ok(0)
                        }
                    },
                )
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
        // The session's own subscribers after the link, and nothing local when the link refused
        // it; a plain put one of them wants was answered `NotPlain` for the general publish. A put
        // addressed to one node is that node's alone, and no subscriber of the session's.
        #[cfg(feature = "local-subscriber")]
        let sent = match put.by {
            PutBy::Options(opts) if opts.target_peer().is_none() => {
                match self.publish_to_subscribers(keyexpr, put.payload, opts) {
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
                .is_some_and(|core| !core.0.policy.publisher_admission_retry())
    }

    /// Whether this session refuses a set of links by name: a build without `link-sets` always,
    /// and a session opened with its `entity-link-restriction` off. A closed session refuses none
    /// here, the call that states one being answered as every call on a closed session is.
    fn refuses_links(&self) -> bool {
        #[cfg(feature = "link-sets")]
        {
            self.live()
                .is_some_and(|core| !core.0.policy.entity_link_restriction())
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
    /// `SessionEngine::write_filter_holds_back` answers, for a publish its caller names; a write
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
    // One body where each face's leg is sent apart: every leg calls it between its take of a
    // face's send place and of the session's lock, the four legs that decide a put (a face's, the
    // take of its own and the groups' two) would each carry it whole, and a call is nothing beside
    // those takes. Elsewhere it is inlined whole into the leg that sends a put, which takes no other
    // lock around it, as a put's path is the one a message takes each time.
    #[cfg_attr(wz_face_places, inline(never))]
    #[cfg_attr(not(wz_face_places), inline(always))]
    fn decide_put<'p>(
        core: &Core<L, C>,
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
        // the way at this same reading once the put is sent. A `wz_round` build that sends what
        // was handed to the session before the put may move the epoch in between; a plan kept at
        // the earlier reading is then never taken, which costs one more put that is named, and
        // sends none as planned at an epoch that moved.
        // A plan sends to every face, so under `write-filter-scope = link`, which sends a filter's
        // write only to the faces whose peers declared a match, no put is planned and none is sent
        // from a plan.
        let scope = core.policy.write_filter_scope();
        // A plan sends to every face, too, so a publisher limited to a set is not planned either.
        let plan_at = match (put.by, row) {
            (PutBy::Plain { given: None, .. }, Some(row))
                if scope != WriteFilterScope::Link && link_sets::states_no_set(row.links()) =>
            {
                #[cfg(feature = "group")]
                let groups_left = !core.transport.joins_groups();
                #[cfg(not(feature = "group"))]
                let groups_left = true;
                if groups_left {
                    let epoch = core.send_epoch();
                    if let Some(planned) = row.planned_put(epoch, key.keyexpr) {
                        return PutGoes::Sent(SentPut {
                            plain: Some(planned.params()),
                            head: Some(planned.head()),
                            plan_at: None,
                            key: LegKey::Planned(planned.key(), key.keyexpr),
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
            && core.policy.local_subscriber()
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
        // A group is sent a put by the general publish, which pushes it onto the group's stage,
        // where no leg of the put is the groups' own.
        #[cfg(all(wz_round, feature = "group"))]
        if first && core.transport.joins_groups() {
            return PutGoes::Unsent(Answer::NotPlain);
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
    /// (`SessionEngine::declare_filtered`). `None` for a filter the tables hold no more.
    #[inline(always)]
    fn key_of<'p>(
        core: &Core<L, C>,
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
    /// declared with them (`SessionEngine::declare_filtered`).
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
        core: &Core<L, C>,
        row: &wz_session_core::session_tables::WriteFilterRow<
            <RowPolicy as wz_session_core::bounded::Storage>::Key,
        >,
    ) -> PutKey<'p> {
        // SAFETY: the caller's.
        let keyexpr: &'p str = unsafe { &*core::ptr::from_ref::<str>(row.key()) };
        let declared = row
            .own()
            .and_then(|own| Some((own, tables(&core.session.app).keyexprs().get(own)?.id())));
        let wire = match declared {
            Some((own, id)) => WireKey::aliased_tail(id, 0).at_row(Some(own)),
            None => WireKey::literal(),
        };
        PutKey {
            keyexpr,
            wire: PutWire::Row(wire),
            matching: FilterMatch::under(core.policy.write_filter_scope(), row.plane(), keyexpr),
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
        core: &Core<L, C>,
        filter: Option<FilterId>,
    ) -> Option<
        &wz_session_core::session_tables::WriteFilterRow<
            <RowPolicy as wz_session_core::bounded::Storage>::Key,
        >,
    > {
        let handle = row_of(filter?)?;
        #[cfg(test)]
        core.filter_rows.set(core.filter_rows.get() + 1);
        tables(&core.session.app).write_filters().get(handle)
    }

    /// What a leg of `put` answers when the put was dropped before anything of the session was
    /// taken: behind a send that holds the session (`ToPublish::DroppedOn`), or at the one face's
    /// place another send holds (`direct`), `told` when its caller is told (the pico profile).
    /// The first leg answers the put by its filter's verdict, read with nothing taken
    /// (`Self::dropped_held_back`): one held back is answered so, nothing dropped or counted; a
    /// leg after the first sends as the first answered. Where the session's other faces are owed
    /// the put (`wz_round` with faces of its own), it is handed to the next holder of the session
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
        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))] faces: DroppedOn,
    ) -> Result<usize, FanoutError> {
        if asked.first() && self.dropped_held_back(put) {
            asked.answer_first(Answer::HeldBack);
            return Ok(0);
        }
        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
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

    /// `put`'s leg through `tx`, what the caller holds of the one link (`Self::put_on_links`):
    /// the session taken as the put's options say, the put answered by the first leg that holds
    /// it (`Self::decide_put`), and sent from its plan, from its plain way or from its options,
    /// each publish of a run as the face send value orders it (`PublishRun`). A build that sends
    /// each face's leg apart decides a put once for its faces instead (`Self::put_on_faces`).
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
        // A blocking publish waits for its face's room with that face's send place held and
        // nothing of the session, as zenoh-pico's blocking put waits under its transmit lock
        // alone: a wait under the session's lock would hold up every other face's send and the
        // read, up to `wait_before_close`. Where no other thread reaches the session, nothing
        // waits behind it. The wait comes before the session is taken, so the filter is asked
        // first, by a take of its own: a put the filter holds back waits for nothing.
        #[cfg(not(wz_round))]
        if !droppable && <CoopForm as ThreadForm>::OTHER_THREADS {
            if let Some((opts, _)) = &options {
                if tx.alone_wire().is_some()
                    && !matches!(
                        asked.answer_or(|| self.decide_alone(put)),
                        Answer::Through(_)
                    )
                {
                    return Ok(0);
                }
                match tx.wait_for_room(opts.priority_band()) {
                    Ok(wz_session_core::session_actions::WireRoom::Send) => {}
                    // The drop the send would have made past its wait, settled by the wait.
                    Ok(wz_session_core::session_actions::WireRoom::Expired) => return Ok(0),
                    Err(error) => return leg_outcome(Err(error)),
                }
            }
        }
        #[cfg(not(wz_round))]
        let leg = tx.leg_place();
        #[cfg(wz_round)]
        let leg = None;
        let mut core = match self.live_to_publish(droppable, leg) {
            ToPublish::Live(core) => core,
            ToPublish::Closed => return Ok(0),
            ToPublish::DroppedOn {
                #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
                faces,
                told,
            } => {
                return self.dropped_leg(
                    put,
                    asked,
                    told,
                    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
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
        // Named in the session's tables, a plain put is counted for the tests.
        #[cfg(test)]
        let plain_named = sent.plain.is_some() && matches!(sent.key, LegKey::Named(_));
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
            LegKey::Planned(named, _) => {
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
                    #[cfg(not(wz_face_places))]
                    reach: Reach::new(put.links(), None),
                };
                // A blocking put whose leg holds its face alone is sent with that face's send
                // place held and nothing of the session, as a put by options is
                // (`Self::publish_alone`) and as zenoh-pico's blocking put sends under its transmit
                // lock alone: a send under the session's lock holds the read up for the whole
                // system call, through which a loopback peer may already have answered, and for as
                // long as the sending thread is off its CPU.
                #[cfg(not(wz_round))]
                if <CoopForm as ThreadForm>::OTHER_THREADS && !droppable {
                    if let Some(alone) = tx.alone_wire() {
                        #[cfg(feature = "listen")]
                        let short = probes(
                            false,
                            core.0.transport.tx_pool_short,
                            core.0.policy.tx_probe(),
                        );
                        #[cfg(not(feature = "listen"))]
                        let short = false;
                        let (up, run) = Self::alone_run(&core.0, tx, short, leg.reach);
                        drop(core);
                        return self.send_leg_alone(&leg, alone, tx, up, run, Ok(0));
                    }
                }
                // Marked as a publish for as long as it holds the session, as every put is.
                let _publishing = SendingOn::enter(&self.sending_on, Holder::Publish);
                return self
                    .send_on_links(&core.0, &leg, None, Pass::EVERY_FACE, tx)
                    .0;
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
            reach: put.reach(
                link_sets::of_put(put.links(), key.links),
                key.matching,
                key.node,
            ),
        };
        // A blocking leg that holds its face alone is sent with that face's send place held and
        // nothing of the session, as zenoh-pico's blocking put sends under its transmit lock
        // alone: every wait of its send for the link's room (each fragment's of a chain) would
        // otherwise hold up every other face's leg and the read. A session whose links share
        // fewer outbound slots than they are waits for one its own way, below. A bare put is judged
        // by how its caller says it rides, so it is sent so too, its first at a send epoch planning
        // its way under the take as the fan-out's would.
        #[cfg(not(wz_round))]
        if !droppable && <CoopForm as ThreadForm>::OTHER_THREADS {
            #[cfg(feature = "listen")]
            let short = probes(
                droppable,
                core.0.transport.tx_pool_short,
                core.0.policy.tx_probe(),
            );
            #[cfg(not(feature = "listen"))]
            let short = false;
            if let Some(alone) = tx.alone_wire() {
                let plan = plan_at.map(|epoch| (put, epoch));
                return self.publish_alone(core, &publication, alone, tx, short, plan);
            }
        }
        // Marked as the holder for as long as it holds the session: a droppable publish that
        // finds it held between this one's sends tries the session again, where one behind what
        // is not a publish waits for it.
        let publishing = SendingOn::enter(&self.sending_on, Holder::Publish);
        // A put that may not be dropped, on a session whose links share fewer outbound slots than
        // they are, may find every slot held by another link's frame its stream has not finished.
        // It then waits for one with nothing of the session held, as zenoh-pico's blocking put
        // waits for its transmit lock, within its `wait_before_close` (`Self::wait_for_slots`).
        // The run's order is the face send value's (`PublishRun`).
        #[cfg(feature = "listen")]
        let probe = probes(
            face_send::droppable(
                send.reliable,
                meta.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
            ),
            core.0.transport.tx_pool_short,
            core.0.policy.tx_probe(),
        );
        #[cfg(not(feature = "listen"))]
        let probe = false;
        let mut run = PublishRun::new(
            cfg!(all(wz_round, any(feature = "listen", feature = "group"))),
            probe,
            core.0.config.tx_queue.wait_before_close_us,
            // The faces are sent in the order of their places, the dial role's the first.
            FIRST_FACE,
        );
        let begin = run.begin();
        // What was handed to the session before this publish leaves before it, and what was
        // handed while this publish held the session leaves after it.
        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
        if begin.hand_before {
            self.send_handed(&mut core.0);
        }
        // The put's leg is made once: the fan-out sends it, and the plan is made with the key it
        // named. An empty key names nothing a link carries.
        let leg = Self::leg_of(&core.0, &publication);
        let (outcome, stuck) = match &leg {
            Some(leg) => self.fan_out_leg(&mut core.0, &publication, leg, None, begin.pass, tx),
            None => (Err(FanoutError::ExceedsCapacity), None),
        };
        // The clock is read only for a fan-out that stopped at a face, whose wait it bounds. Only
        // a send that waits for no slot stops one, which a build that listens on nothing never
        // makes: there the fan-out is done, and neither the clock nor the wait is read.
        debug_assert!(
            stuck.is_none() || cfg!(feature = "listen"),
            "a fan-out stops at a face only where a send waits for no slot"
        );
        let stuck = stuck.filter(|_| cfg!(feature = "listen"));
        let fanned = run.fanned(stuck, || core.0.now_us());
        if let (Some(epoch), Some(leg)) = (plan_at, &leg) {
            Self::keep_plan(&core.0, put, epoch, leg.named, tx);
        }
        #[cfg(feature = "listen")]
        let waits = match fanned.then {
            Then::WaitForSlots { .. } => core.0.transport.links.owing_waits(&core.0.session.faces),
            Then::Done => OwingWaits::new_static(),
        };
        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
        if fanned.hand_after {
            self.send_handed(&mut core.0);
        }
        drop(publishing);
        drop(core);
        match fanned.then {
            Then::Done => outcome,
            #[cfg(feature = "listen")]
            Then::WaitForSlots { left_us, .. } => self.wait_for_slots(
                Again::Fan {
                    put: &publication,
                    tx,
                },
                run,
                waits,
                left_us,
                outcome,
            ),
            // Only a fan-out whose sends wait for no slot stops at a face, which a build that
            // listens on nothing never makes.
            #[cfg(not(feature = "listen"))]
            Then::WaitForSlots { .. } => outcome,
        }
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
        // A session's groups are rows the take reaches whatever its faces' state.
        let faces_awake = self.direct.any_awake();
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
        // On a session whose links share fewer outbound slots than they are, a put that may not be
        // dropped sends without waiting for a slot and waits for one with nothing of the session
        // held (`Self::send_leg_alone`).
        #[cfg(feature = "listen")]
        let probe = probes(
            face_send::droppable(
                send.reliable,
                meta.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
            ),
            core.0.transport.tx_pool_short,
            core.0.policy.tx_probe(),
        );
        #[cfg(not(feature = "listen"))]
        let probe = false;
        let run = PublishRun::new(
            false,
            probe,
            core.0.config.tx_queue.wait_before_close_us,
            FIRST_FACE,
        );
        drop(core);
        // Each group's row is sent its leg on the row's own place, after the take that decided
        // the put, as each face is (`Self::put_on_group_rows`), so the put is decided once for
        // faces and groups alike. A planned put's plan stands at an epoch no group was joined at,
        // so a planned put is no group's.
        #[cfg(feature = "group")]
        let groups = match group_put {
            Some(group_put) if self.joins_groups => {
                self.put_on_group_rows(group_put, droppable, groups_to)
            }
            _ => Ok(0),
        };
        #[cfg(not(feature = "group"))]
        let groups: Result<usize, FanoutError> = Ok(0);
        // A group that failed answers the put, as the faces' failure would.
        let mut leg_on = |tx: LinkTxOf<'_, C, L>| -> Result<usize, FanoutError> {
            match tx.alone_wire() {
                Some(alone) => self.send_leg_alone(&leg, alone, tx, true, run, Ok(0)),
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
        let sent = groups.and(self.on_face_legs(droppable, take, &mut leg_on));
        (Some(Answer::Through(keyexpr)), sent)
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
        let mut offer_on = |tx: LinkTxOf<'_, C, L>| match tx.alone_wire() {
            Some(alone) => leg.offer_to(&alone.actions),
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
            core.0.transport.links.write_owed_now(&core.0.session.faces);
            drop(core);
            again = Some(no_room);
        }
    }

    /// Plan the plain way of `put`'s write filter at the sender's `epoch`, its first put at that
    /// epoch sent with its key named `named`, as its leg named it (`Self::leg_of`): kept when that
    /// is the filter's key and every link names it as the session does, by the head's declaration
    /// alone (`WriteFilterRow::keep_plan`), so a plan is never made of a key the put was not sent
    /// on. The epoch counts the session's own subscribers, the queryables none, so a filter that
    /// counts queryables plans nothing.
    fn keep_plan(
        core: &Core<L, C>,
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
        // to check is the row's own: no link is asked.
        #[cfg(feature = "shared-key-ids")]
        if !core.up_wires_at().all(|(_, wire)| {
            #[cfg(all(test, feature = "std"))]
            core.plan_links.set(core.plan_links.get() + 1);
            send_through(wire, tx, &|actions: &LinkActions<C, SinkOf<L>>| {
                key_on_link(actions, named).wire() == named.wire()
            }) == Some(true)
        }) {
            return;
        }
        #[cfg(not(feature = "shared-key-ids"))]
        let _ = tx;
        row.keep_plan(epoch, named);
    }

    /// Send what `again` names again after a wait for an outbound slot, until it is sent or its
    /// wait is spent: the fan-out of a put from the face whose link found every outbound slot of the
    /// session held, the faces before it being sent it already, or one face's leg sent with nothing
    /// of the session held (`Self::send_leg_alone`). Each pass waits with nothing of the session
    /// held until a link that holds a slot for a frame its stream has not finished has room or
    /// input (`waits`, `LinkSupervisor::owing_waits`, the wait its own step makes for its room,
    /// `left_us` at most): its stack then takes what it owes, written by its step or by this
    /// publish, which has every link write what it owes before it sends again, so the slot is back.
    /// Past the deadline, or with no link whose room can be waited on, the put is sent as any
    /// blocking send past its wait is. A fan-out sends under the session through what the publish
    /// holds of the faces: where a publish holds one face's send place at a time (`direct`), that
    /// face's, which stays held across the wait as a blocking send's transmit lock does. A leg sent
    /// alone takes the session only to read the clock and the links' waits, and to have every link
    /// write what it owes.
    #[cfg(feature = "listen")]
    fn wait_for_slots(
        &self,
        again: Again<'_, '_, C, SinkOf<L>>,
        mut run: PublishRun,
        mut waits: OwingWaits,
        mut left_us: u64,
        mut outcome: Result<usize, FanoutError>,
    ) -> Result<usize, FanoutError> {
        #[cfg(test)]
        let _waiting = SlotWaiting::begin(&self.takes);
        loop {
            let waited = !waits.is_empty();
            if waited {
                let ms = u32::try_from(left_us.div_ceil(1_000)).unwrap_or(u32::MAX);
                #[cfg(test)]
                self.takes.slot_wait(waits.len(), ms);
                self.rooms.waits().wait(&waits, ms);
                #[cfg(test)]
                self.takes.slot_wakes.fetch_add(1, Ordering::Relaxed);
            }
            let Some(mut core) = self.live() else {
                return outcome;
            };
            // A fan-out marks the publish as the session's holder for as long as it holds the
            // session, as its first pass did; a leg sent alone holds the session for no send, and
            // where each face's leg is sent alone there is no fan-out to mark.
            #[cfg(not(wz_face_places))]
            let publishing = match again {
                Again::Fan { .. } => Some(SendingOn::enter(&self.sending_on, Holder::Publish)),
                #[cfg(not(wz_round))]
                Again::Alone { .. } => None,
            };
            let now_us = core.0.now_us();
            core.0.transport.links.write_owed_now(&core.0.session.faces);
            let pass = run.waited(waited, now_us);
            // Where the send stopped again, and the clock its next wait is read from: the reading
            // before a fan-out, and one after a leg sent alone, whose send the session was let go
            // of for.
            let (stuck, stuck_us) = match again {
                #[cfg(not(wz_face_places))]
                Again::Fan { put, tx } => {
                    let (more, stuck) = self.fan_out_in(&mut core.0, put, None, pass, tx);
                    if more.is_err() {
                        outcome = more;
                    }
                    (stuck, now_us)
                }
                #[cfg(not(wz_round))]
                Again::Alone { leg, alone, place } => {
                    drop(core);
                    if !self.send_alone(leg, alone, pass.face_send(place, false), &mut outcome) {
                        return outcome;
                    }
                    let Some(taken) = self.live() else {
                        return outcome;
                    };
                    core = taken;
                    (Some(place), core.0.now_us())
                }
            };
            let fanned = run.fanned(stuck, || stuck_us);
            waits = match fanned.then {
                Then::WaitForSlots { .. } => {
                    core.0.transport.links.owing_waits(&core.0.session.faces)
                }
                Then::Done => OwingWaits::new_static(),
            };
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            if fanned.hand_after {
                self.send_handed(&mut core.0);
            }
            #[cfg(not(wz_face_places))]
            drop(publishing);
            drop(core);
            match fanned.then {
                Then::Done => return outcome,
                Then::WaitForSlots { left_us: left, .. } => left_us = left,
            }
        }
    }

    /// Send `put` to each face whose link is up and to each group the session joined, but the
    /// faces in `skip`. Each face is sent the put, and one a face's link could not have carried is
    /// the one that is reported; a face whose link is down is skipped, as a send over it would.
    /// The face being sent to is marked as the one this publish holds ([`SendingOn`]) for as long
    /// as its send takes. What a handed leg is sent by, so a build that hands none has none.
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    fn fan_out(
        &self,
        core: &mut Core<L, C>,
        put: &Publication<'_>,
        skip: Option<&DroppedOn>,
    ) -> Result<usize, FanoutError> {
        self.fan_out_in(core, put, skip, Pass::EVERY_FACE, core::marker::PhantomData)
            .0
    }

    /// [`Self::fan_out`] by `pass`: with `listen`, to the faces from the one whose place is
    /// `pass.from` on ([`mark_of_place`]), with a send that does not wait for a slot when
    /// `pass.probe`. The faces are sent the put in order until one's link finds no outbound slot
    /// for it, which is answered beside the outcome and is sent nothing, nor are the faces after
    /// it, nor the groups. What a publish sent again after a wait for a slot, and a handed one, are
    /// sent by, each try naming its key afresh, as the session was let go between tries.
    #[cfg(any(
        all(feature = "listen", not(wz_face_places)),
        all(wz_round, feature = "group")
    ))]
    fn fan_out_in(
        &self,
        core: &mut Core<L, C>,
        put: &Publication<'_>,
        skip: Option<&DroppedOn>,
        pass: Pass,
        tx: LinkTxOf<'_, C, L>,
    ) -> (Result<usize, FanoutError>, Option<u64>) {
        // An empty key names nothing a link carries.
        let Some(link_leg) = Self::leg_of(core, put) else {
            return (Err(FanoutError::ExceedsCapacity), None);
        };
        self.fan_out_leg(core, put, &link_leg, skip, pass, tx)
    }

    /// `leg`, the leg `put` is sent each link by (`Self::leg_of`), sent as `Self::fan_out_in`
    /// sends it: to the faces by `pass`, then to each group the session joined unless a face's link
    /// found no outbound slot for it.
    // Inlined whole: a put's leg sends through it in its own body, with no call added.
    #[cfg(not(wz_face_places))]
    #[inline(always)]
    fn fan_out_leg(
        &self,
        core: &mut Core<L, C>,
        put: &Publication<'_>,
        leg: &LinkLeg<'_>,
        skip: Option<&DroppedOn>,
        pass: Pass,
        tx: LinkTxOf<'_, C, L>,
    ) -> (Result<usize, FanoutError>, Option<u64>) {
        let (outcome, stuck) = self.send_on_links(core, leg, skip, pass, tx);
        if stuck.is_some() {
            return (outcome, stuck);
        }
        // Each group is sent the put where the put's reach takes it (`Reach::groups`).
        #[cfg(all(feature = "group", wz_round))]
        if let sent @ Err(_) = self.publish_to_groups(core, put, leg.send, skip, leg.reach) {
            return (sent, None);
        }
        #[cfg(all(feature = "group", not(wz_round)))]
        if let sent @ Err(_) =
            self.put_on_group_rows_held(core, Self::group_put(put, leg.send), leg.reach)
        {
            return (sent, None);
        }
        #[cfg(not(feature = "group"))]
        let _ = put;
        (outcome, None)
    }

    /// The put `put` as each link is sent it ([`LinkLeg`]), read off the session's tables:
    /// `None` for a key that names nothing a link carries.
    fn leg_of<'p>(core: &Core<L, C>, put: &Publication<'p>) -> Option<LinkLeg<'p>> {
        let Publication {
            keyexpr,
            wire,
            payload,
            kind,
            meta,
            send,
            head,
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
        }
    }

    /// Send `put` as `send` says to each group the session joined where each face's session is
    /// a task, which keeps no send place of a row: each group's task frames and sends it, but a
    /// group a dropped publish passes over (`skip`). What the last group that failed came to,
    /// else `Ok(0)`.
    #[cfg(all(feature = "group", wz_round))]
    fn publish_to_groups(
        &self,
        core: &mut Core<L, C>,
        put: &Publication<'_>,
        send: wz_session_core::session_actions::SendAs,
        skip: Option<&DroppedOn>,
        reach: Reach<'_>,
    ) -> Result<usize, FanoutError> {
        let put = Self::group_put(put, send);
        let mut outcome = Ok(0);
        // The groups the put's reach takes it to, read before the session is lent for a send.
        let reached = core.groups_reached(reach);
        // The groups are read by their field, apart from the face table lent beside the registry.
        let Core {
            transport,
            session,
            registry_lend,
            ..
        } = core;
        for (_, group) in transport.groups.placed() {
            if skip.is_some_and(|dropped| self.rooms.skips(dropped, group.at()))
                || reached.is_some_and(|reached| !reached.contains(group.at()))
            {
                continue;
            }
            let _sending =
                SendingOn::enter(&self.sending_on, Holder::Sending(mark_of_place(group.at())));
            // A group whose queue is full runs the session's tasks while it waits for room
            // (`group::SessionPace`): what they dispatch reaches the registry and the face
            // table lent for that wait.
            // SAFETY: the borrows of the session's state and of the face table stand across
            // the lend below, and nothing else reaches either meanwhile.
            let mut registered = unsafe { Registered::over(session) };
            let sent = registry_lend.lend_for(&mut registered, || group.publish(put));
            if sent.is_err() {
                outcome = sent;
            }
        }
        outcome
    }

    /// A blocking publish's leg on the one face `tx` holds alone, whose wire is `alone`
    /// (`Self::put_leg`): the key named and the groups sent under `core`, which is
    /// let go of before the face is sent the put, so the send waits for its link's room with
    /// that face's send place held and nothing of the session. The face is sent it while the
    /// session's record of it is up, as a fan-out sends only the faces that are. On a session
    /// whose links share fewer outbound slots than they are (`probe`) the send waits for no
    /// slot, and a link that has none is waited on as [`Self::wait_for_slots`] waits, the
    /// session taken only to read the clock and the links' waits. A bare put's first at a send
    /// epoch (`plan`, its put and the epoch) plans its way under `core`, with the key its leg
    /// named, before the session is let go of.
    #[cfg(not(any(wz_round, wz_face_places)))]
    #[inline(never)]
    fn publish_alone(
        &self,
        core: LiveCore<'_, L, C>,
        put: &Publication<'_>,
        alone: &WireOf<C, L>,
        tx: LinkTxOf<'_, C, L>,
        probe: bool,
        plan: Option<(&PutOn<'_>, u64)>,
    ) -> Result<usize, FanoutError> {
        let Some(leg) = Self::leg_of(&core.0, put) else {
            return Err(FanoutError::ExceedsCapacity);
        };
        if let Some((filtered, epoch)) = plan {
            Self::keep_plan(&core.0, filtered, epoch, leg.named, tx);
        }
        let (up, run) = Self::alone_run(&core.0, tx, probe, leg.reach);
        // Each group is sent the put where the put's reach takes it (`Reach::groups`).
        #[cfg(feature = "group")]
        let groups =
            self.put_on_group_rows_held(&core.0, Self::group_put(put, leg.send), leg.reach);
        drop(core);
        // What the publish came to before the leg: the groups' failure, where a build has groups.
        #[cfg(feature = "group")]
        let outcome = groups.and(Ok(0));
        #[cfg(not(feature = "group"))]
        let outcome = Ok(0);
        self.send_leg_alone(&leg, alone, tx, up, run, outcome)
    }

    /// What a leg sent with nothing of the session held reads of the session first: whether the
    /// link `tx` holds is up and one `reach` takes the put to, as a fan-out sends only the faces
    /// that are, and the publish run its send is made in (`probe` as [`Self::publish_alone`]
    /// takes it).
    #[cfg(not(any(wz_round, wz_face_places)))]
    fn alone_run(
        core: &Core<L, C>,
        tx: LinkTxOf<'_, C, L>,
        probe: bool,
        reach: Reach<'_>,
    ) -> (bool, PublishRun) {
        let up = core.up_wires_on(reach).any(|(_, link)| tx.reaches(link));
        let run = PublishRun::new(
            false,
            probe,
            core.config.tx_queue.wait_before_close_us,
            FIRST_FACE,
        );
        (up, run)
    }

    /// Send `leg` over `alone`, the one link `tx` holds, with nothing of the session held, in
    /// `run` (`Self::alone_run`, `Self::put_on_faces`): nothing when the link was not `up`, and a
    /// link with no outbound slot waited on as [`Self::wait_for_slots`] waits. A blocking send
    /// waits for its link's room itself, with the face's place held. `outcome` is what the
    /// publish came to before the leg, which a failed send replaces.
    #[cfg(not(wz_round))]
    fn send_leg_alone(
        &self,
        leg: &LinkLeg<'_>,
        alone: &WireOf<C, L>,
        tx: LinkTxOf<'_, C, L>,
        up: bool,
        run: PublishRun,
        mut outcome: Result<usize, FanoutError>,
    ) -> Result<usize, FanoutError> {
        if !up {
            return outcome;
        }
        let place = mark_of_place(tx.leg_place().unwrap_or(0));
        let stopped = self.send_alone(
            leg,
            alone,
            run.begin().pass.face_send(place, false),
            &mut outcome,
        );
        // Only a send that waits for no slot stops, which a build that listens on nothing never
        // makes. Its first wait is read as each after it is, under a take of the session: the
        // clock, and the waits of the links that hold the outbound slots.
        #[cfg(feature = "listen")]
        if stopped {
            let Some(core) = self.live() else {
                return outcome;
            };
            let mut run = run;
            let Then::WaitForSlots { left_us, .. } =
                run.fanned(Some(place), || core.0.now_us()).then
            else {
                return outcome;
            };
            let waits = core.0.transport.links.owing_waits(&core.0.session.faces);
            drop(core);
            return self.wait_for_slots(
                Again::Alone { leg, alone, place },
                run,
                waits,
                left_us,
                outcome,
            );
        }
        #[cfg(not(feature = "listen"))]
        let _ = stopped;
        outcome
    }

    /// Send `leg` over `alone` as `how` says, with nothing of the session held, the failure kept
    /// in `outcome`: whether the link had no outbound slot for a send that waits for none.
    #[cfg(not(wz_round))]
    fn send_alone(
        &self,
        leg: &LinkLeg<'_>,
        alone: &WireOf<C, L>,
        how: FaceSend,
        outcome: &mut Result<usize, FanoutError>,
    ) -> bool {
        if how == FaceSend::Skip {
            return false;
        }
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

    /// Send `leg` to the session's links by `pass` (`Self::fan_out_in`), each face marked as the
    /// session's holder's send on it while it is sent (`SendingOn`), as every put the session
    /// sends to its links is, a plain one through a write filter among
    /// them. A link that does not take the plain form (one that rewrites the keys the session
    /// originates) is sent the owned message in its place, so each link answers for itself.
    // Out of line: the publish and the put through a write filter send through this one body.
    #[cfg(not(wz_face_places))]
    #[inline(never)]
    fn send_on_links(
        &self,
        core: &Core<L, C>,
        leg: &LinkLeg<'_>,
        skip: Option<&DroppedOn>,
        pass: Pass,
        tx: LinkTxOf<'_, C, L>,
    ) -> (Result<usize, FanoutError>, Option<u64>) {
        let mut outcome = Ok(0);
        #[cfg(not(all(wz_round, any(feature = "listen", feature = "group"))))]
        let _ = skip;
        // A put goes to the faces its reach takes it to alone (`Reach::face`).
        for (at, wire) in core.up_wires_on(leg.reach) {
            // A publish's leg held for one face goes to that face alone.
            #[cfg(not(wz_round))]
            if !tx.reaches(wire) {
                continue;
            }
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            let dropped_on = skip.is_some_and(|dropped| self.rooms.skips(dropped, at));
            #[cfg(not(all(wz_round, any(feature = "listen", feature = "group"))))]
            let dropped_on = false;
            // How the face is sent the publish is the face send value's (`Pass::face_send`): the
            // faces go in the order of their places, so a pass that stopped at one goes on from it.
            let place = mark_of_place(at);
            let how = pass.face_send(place, dropped_on);
            if how == FaceSend::Skip {
                continue;
            }
            let _sending = SendingOn::enter(&self.sending_on, Holder::Sending(place));
            #[cfg(all(test, feature = "std"))]
            self.takes.face_marks.fetch_add(1, Ordering::Relaxed);
            // A link not lent to the put skips it, as a link that is down does.
            let Some(sent) = publish_through(wire, tx, leg, how) else {
                continue;
            };
            #[cfg(test)]
            if sent.planned {
                self.takes.planned.fetch_add(1, Ordering::Relaxed);
            }
            if sent.outcome.is_err() {
                outcome = sent.outcome;
            }
            if sent.stop {
                return (outcome, Some(place));
            }
        }
        (outcome, None)
    }

    /// How a dropped put names its key to the holder that sends it: its caller's text, or the write
    /// filter whose row names it, which that holder reads under its take, as the dropping thread
    /// holds none.
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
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
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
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
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    #[inline(never)]
    fn send_handed(&self, core: &mut Core<L, C>) {
        if self.owed.load(Ordering::SeqCst) {
            self.send_handed_now(core);
        }
    }

    /// [`Self::send_handed`], looking at the table under its lock whatever `owed` says: what a
    /// read step sends, so a publish a holder passed over on a stale reading leaves on the next
    /// step. Each publish is taken out under the table's lock, sent with the lock let go, since a
    /// send may wait for room and a publish that finds the session held must not wait behind it,
    /// and given back under the lock, so its place is free for the next. It is sent by its whole
    /// key, which holds no declaration the session might retract meanwhile, or, when its write
    /// filter names it, as the filter's row names it, whose declaration stands while the row does.
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    fn send_handed_now(&self, core: &mut Core<L, C>) {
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
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    fn handed(&self) -> MutexGuard<'_, HandedTable> {
        #[cfg(test)]
        self.takes.handed.fetch_add(1, Ordering::Relaxed);
        lock(&self.handed)
    }

    /// A publish's leg to the session's own subscribers, when its destination admits them: the
    /// subscribers whose origin admits it, as the registry's loopback finds them, are each handed
    /// it here, with no lock of the session held, inside the put as zenoh-pico's does
    /// (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_trigger_subscriptions_impl`), by a
    /// call begun on each one's row under the session's lock ([`SubscriberCall`]). A callback is
    /// called through a shared borrow: one running on another thread is called beside it, and one
    /// the putting thread is inside of is called again from inside itself, as pico's is, so a put a
    /// callback makes on its own subscriber's key reaches it at once, at any depth. A subscriber an
    /// earlier callback undeclares is still handed the sample when its turn comes
    /// (`SubscriberCall::hand_pinned`). The number of subscribers reached.
    #[cfg(all(feature = "local-subscriber", wz_round))]
    fn publish_to_subscribers(
        &self,
        keyexpr: &str,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        if !self.local_subscribers || !opts.allowed_destination.allows_local() {
            return Ok(0);
        }
        let Some(mut core) = self.live() else {
            return Ok(0);
        };
        let sample = opts.loopback_sample(keyexpr, payload);
        // A subscriber's machine walked by the put's dispatch is walked at the put's time.
        #[cfg(feature = "advanced")]
        if core.0.session.delivery.columns != 0 {
            core.0.session.delivery.now_ms = core.0.clock.now_us() / 1000;
        }
        // SAFETY: the session's lock is held (`core`).
        unsafe { self.samples.capture() };
        core.0.hand().local_publish(&sample);
        // SAFETY: as above.
        let mut reached = unsafe { self.samples.captured() };
        drop(core);
        let count = reached.len();
        let sample = SampleRef::of(&sample);
        // A callback that steps the session from inside the put hands out nothing itself, as one
        // inside a delivery does; nor does an undeclare inside it wait for this call.
        // Every call was begun in the one hold above, so a row an earlier callback undeclared is
        // still handed the sample, as the read that hands each record out hands it.
        self.deliveries.within(|_| {
            for call in reached.iter() {
                call.hand_pinned(&sample);
            }
        });
        // Each call is ended; a row whose last call this was, its subscriber undeclared meanwhile,
        // is let go of by the delivery below, its drop perhaps the program's own, with no lock held.
        while let Some(call) = reached.pop() {
            self.samples.end_call(call);
        }
        self.deliver();
        Ok(count)
    }

    /// Attach this engine to `fan` as what ends the get its row `get` is, naming the fan by that
    /// row ([`row_id`]), once the issue is over and before the asker's own leg ends: from here a
    /// cancel on any thread ends the get. Until then no thread but the issuer ends it
    /// ([`Self::cut_short`]), so the get's callback, and the fan where its caller keeps it, stand
    /// for the whole issue. A fan cancelled after the issuing last looked ends the get here, as
    /// the issuing would have; a get none of whose legs was held has no row and nothing to end.
    /// The last read of the fan by the issue.
    #[cfg(feature = "query")]
    fn attach_after_issue(&self, fan: Option<&CancellableFan>, get: Option<PendingGetHandle>) {
        if let (Some(fan), Some(get)) = (fan, get) {
            if !fan.attach(self.reach.canceller(), FanKey::of_row(row_id(get))) {
                self.cancel_get(get);
            }
        }
    }

    /// Whether `fan` was cancelled while the legs of the get `get` names were being issued: none
    /// further is issued, and the get is ended here, since the cancel ran before the engine was
    /// attached to tell it.
    #[cfg(feature = "query")]
    fn cut_short(&self, fan: Option<&CancellableFan>, get: Option<PendingGetHandle>) -> bool {
        if !fan.is_some_and(CancellableFan::is_cancelled) {
            return false;
        }
        if let Some(get) = get {
            self.cancel_get(get);
        }
        true
    }

    /// End the get `get` names, as its fan's cancellation does: marked cancelled and retired under
    /// the session's lock, what it held back going with it and nothing of it handed out after, its
    /// legs forgotten on every face, and its row dropped with no lock held, or waited for while a
    /// call of it runs, so a token's `cancel` returns with no call of its callback running or to
    /// come, whether or not the session is stepped, as zenoh's cancellation token waits for its
    /// callbacks. Nothing for a get that ended and went, whose row's generation no longer names
    /// it, nor on a closed session, whose close retired it.
    #[cfg(feature = "query")]
    fn cancel_get(&self, get: PendingGetHandle) {
        let retired = self
            .live()
            .and_then(|mut guard| cancel_get_in(guard.0.hand(), get));
        match retired {
            Some(Removal::Taken(callback)) => drop(callback),
            Some(Removal::AfterCalls) => self.wait_for_get_release(get),
            None => {}
        }
    }

    /// Let go of each row whose last call ended after it was undeclared, when a call the round
    /// ended said one may wait ([`RowReleases::take_marked`]): a walk of each table whose calls the
    /// round ends takes them out one at a time under the session's lock
    /// (`SessionTables::release_drained_subscriber` and its kin) and drops each after it, so a C
    /// program's `drop` never runs under the lock. A build that puts nothing in the round marks
    /// no row: each walk lets go of the rows whose calls it ended itself.
    #[cfg(wz_round)]
    fn let_go_of_released(&self) {
        if !self.releases().take_marked() {
            return;
        }
        #[cfg(test)]
        self.takes.walks.fetch_add(1, Ordering::Relaxed);
        for &table in CALLED_TABLES {
            self.let_go_of_drained_rows(table);
        }
        #[cfg(feature = "query")]
        self.let_go_of_drained_gets();
    }

    /// Make `call`, begun on a get's row under the session's lock, with no lock held, in either
    /// form: hand it `reply`, then end it ([`Self::end_get_call`]). A callback that steps the
    /// session inside the call hands out nothing itself; the delivery the caller is inside of, or
    /// enters after, does.
    #[cfg(feature = "query")]
    fn make_get_call(&self, call: GetCall, reply: &dyn ReplyView) {
        self.deliveries.within(|_| call.hand(reply));
        self.end_get_call(call);
    }

    /// End `call`, made of a get's row: a get retired while it ran, whose last call it was, is let
    /// go of here, with no lock held, as a Push's walk lets a subscriber's go (`pinned`).
    #[cfg(feature = "query")]
    fn end_get_call(&self, call: GetCall) {
        if call.end() {
            self.let_go_of_drained_gets();
        }
    }

    /// What the ends of the calls of the session's rows leave it to let go of: the round's, which
    /// ends the calls it holds.
    #[cfg(wz_round)]
    fn releases(&self) -> &RowReleases {
        self.samples.releases()
    }

    /// What the ends of the calls of the session's rows leave it to let go of: the engine's own,
    /// where nothing is put in the round.
    #[cfg(not(wz_round))]
    fn releases(&self) -> &RowReleases {
        &self.releases
    }

    /// Walk one table with `take`, which takes out the next row at or after its cursor whose last
    /// call ended: each row is taken under the session's lock, its drop counted as under way from
    /// there, and dropped after the lock.
    fn let_go_of_drained<R>(&self, mut take: impl FnMut(&mut CoopTables, &mut usize) -> Option<R>) {
        let mut cursor = 0;
        let mut let_go = false;
        loop {
            let taken = {
                let mut guard = self.core.lock();
                let tables = tables_mut(&mut guard.0.session.app);
                take(tables, &mut cursor).map(|row| (row, self.releases().releasing()))
            };
            let Some((row, releasing)) = taken else {
                break;
            };
            drop(row);
            // Only now is the row's drop over, which a waiting undeclaration reads.
            drop(releasing);
            let_go = true;
        }
        // Told once the walk's drops are over, with no lock held: an undeclaration that waits
        // for one of these rows reads them gone and settled.
        #[cfg(feature = "threads")]
        if let_go {
            self.deliveries.tell_let_go();
        }
        #[cfg(not(feature = "threads"))]
        let _ = let_go;
    }

    /// Let go of the rows of `table` whose last call ended ([`Self::let_go_of_drained`]): one
    /// walk for every kind whose rows hold a callback, the kind read off the table.
    // Out of line in the round form, whose delivery walks every such table and where the end of a
    // call of each kind walks its own: one body for all of them, where a walk written per kind is
    // compiled again at each place. A form that does not keep the round walks one table at one
    // place, which keeps it inlined there.
    #[cfg_attr(wz_round, inline(never))]
    fn let_go_of_drained_rows(&self, table: DeclaredTable) {
        self.let_go_of_drained(|tables, cursor| tables.release_drained_row(table, cursor));
    }

    /// Let go of the gets whose last call ended ([`Self::let_go_of_drained`]).
    // Out of line in the round form, as the rows' walk is: the delivery's walk and the end of a
    // get's call share it.
    #[cfg(feature = "query")]
    #[cfg_attr(wz_round, inline(never))]
    fn let_go_of_drained_gets(&self) {
        self.let_go_of_drained(|tables, cursor| {
            tables
                .release_drained_get(cursor)
                .map(|row| row.into_callback())
        });
    }

    /// Undeclare the write filter or the matching listener `what` names, by one body: its row
    /// leaves the tables, then the links are told the end of the Interest of the filter that went
    /// with it, at the place that filter held in the replay's order, and the declaration its key
    /// was named by is given back as a holder's is. The groups a filter asked are told the asking
    /// ended. A listener's row is let go of after the lock, nothing it was owed handed. Answers
    /// whether the listener's row stays retired until a call of its callback that runs returns,
    /// which lets it go.
    // Out of line: the port's undeclarations of filters and listeners are this one call.
    #[inline(never)]
    fn unwatch(&self, what: WatchedRow) -> bool {
        let gone = self
            .live_on_link(|core, tx| {
                // The place and the set its Interest was told through are read while the filter
                // stands.
                let (place, links) = {
                    let tables = tables(&core.session.app);
                    let filter = tables.ending_filter(what);
                    let links = filter.map_or(RowLinks::ANY, |filter| {
                        tables.links_of(DeclaredRow::of(filter))
                    });
                    (filter.and_then(|filter| filter_rank(tables, filter)), links)
                };
                let unwatched = tables_mut(&mut core.session.app).unwatch(what)?;
                // The row went before the links are told: a send never finds the tables borrowed.
                core.end_interest(unwatched.interest_final, place, links, tx);
                // The key expressions come first in the replay's order, so the Interest's end
                // moved no place of theirs.
                if let Some(held) = unwatched.held {
                    core.let_go_of_keyexpr(held, tx);
                }
                // A listener's own filter asked no group; a filter's Interest on each group it
                // asked ends by the id its row spent, which the groups were asked by whether or not
                // the links were asked an Interest by it.
                #[cfg(feature = "group")]
                if let (WatchedRow::Filter(_), Some(spent)) = (what, unwatched.spent) {
                    let groups = core.transport.groups();
                    for group in groups.filter(|group| link_sets::reaches_group(links, group.row()))
                    {
                        through_group::<L, C>(group, tx, |push| {
                            group.end_filter(push, u64::from(spent));
                        });
                    }
                }
                Some(unwatched.row)
            })
            .flatten();
        // Unwatched with no row handed back: a listener whose callback is out for a call, whose
        // row the call lets go of as it returns.
        let deferred = matches!(gone, Some(None));
        drop(gone);
        deferred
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
        mut unmade: Option<RowOrder<'_>>,
    ) -> Result<Declared<EntityRow>, Declined> {
        // Read before the order is taken: a declaration a listener counts delivers after the lock.
        let counted = unmade
            .as_ref()
            .is_some_and(|order| self.counted_locally(order.table()));
        // What a refused declaration hands back, the program's callback among it, let go of after
        // the lock.
        let mut refused = None;
        // A token's key the ABI named it by, which the token's row does not keep: held to the end
        // of the call, past the lock, as what a key keeps may re-enter the session as it goes.
        #[cfg(feature = "liveliness")]
        let mut unkept: Option<WireKey> = None;
        let declared = self.live_on_link(|core, tx| {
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
                RowOrder::Subscriber { wire, origin, sink } => EntityAsk::Subscriber {
                    origin,
                    callback: SubscriberRow::new(
                        wire.into_anchor(),
                        sink,
                        exposed_by(&core.policy),
                    ),
                },
                #[cfg(feature = "queryable")]
                RowOrder::Queryable {
                    wire,
                    origin,
                    complete,
                    history,
                    sink,
                } => EntityAsk::Queryable {
                    origin,
                    complete,
                    history,
                    callback: QueryableRow::new(wire.into_anchor(), sink),
                },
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
                } => EntityAsk::LivelinessSubscriber {
                    history,
                    callback: LivelinessRow::new(wire.into_anchor(), sink),
                },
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
                    let asks = core.policy.write_filter_scope() != WriteFilterScope::Off;
                    #[cfg(feature = "group")]
                    if asks {
                        filter_ask = Some((plane, wire));
                    }
                    #[cfg(not(feature = "group"))]
                    let _ = wire;
                    EntityAsk::WriteFilter {
                        plane: plane_of(plane),
                        count_local: counts_own(plane, count_local, &core.policy),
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
                        core.let_go_of_keyexpr(kept, tx);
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
            if !interest {
                core.announce(row, tx);
            }
            // Each group a write filter asks (`asks_for_filters`) is asked for its members'
            // declarations by the id the filter spent, as the tokio engine's group is.
            #[cfg(feature = "group")]
            let asked = filter_ask
                .zip(row.handle::<kind::WriteFilter>())
                .filter(|_| {
                    core.transport
                        .groups()
                        .any(|group| group.declarations().asks_for_filters())
                });
            // A filter on a set asks the groups its links reach alone.
            #[cfg(feature = "group")]
            if let Some(((plane, wire), _)) = asked {
                let groups = core.transport.groups();
                for group in groups.filter(|group| link_sets::reaches_group(links, group.row())) {
                    through_group::<L, C>(group, tx, |push| {
                        group.ask_filter(
                            push,
                            u64::from(declared.id),
                            plane_of(plane),
                            keyexpr,
                            wire,
                        );
                    });
                }
            }
            #[cfg(feature = "liveliness")]
            if let Some(handle) = row.handle().filter(|_| interest && asks_now) {
                core.ask_liveliness_subscriber(handle, tx);
            }
            // What a subscriber owes the Interests the peers asked goes now, after the
            // declaration itself.
            #[cfg(wz_interest_answer)]
            if row.table == DeclaredTable::Subscribers {
                core.settle_faces(tx);
                // A face whose link a read holds now is settled by that read's next run.
                #[cfg(all(wz_interest_future, not(wz_round)))]
                self.owe_settles();
            }
            // A matching listener that counts the session's own entities of its kind may now
            // match: it is told, outside the lock.
            if self.counted_locally(row.table) {
                self.read_matching(core);
            }
            Ok(Declared {
                id: entity_row(row),
                key: lent,
            })
        });
        drop(unmade);
        drop(refused);
        let declared = match declared {
            Some(Ok(declared)) => declared,
            Some(Err(why)) => return Err(why),
            None => return Err(Declined::Closed),
        };
        if counted {
            self.deliver();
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
        // The row is the filter's: its id is the handle's bits, as `row_id` makes it.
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
    // Out of line: the port's undeclarations of every kind are this one call.
    #[inline(never)]
    fn undeclare_row(&self, row: DeclaredRow) {
        let undeclared = self
            .live_on_link(|core, tx| {
                // What the links are told is read while the row stands. A row of an earlier
                // generation stands in no slot, and is retracted by nothing.
                let (id, (prefix, named)) = tables(&core.session.app).entity_of(row)?;
                // The links are asked while the rows stand, which are their places in the replay's
                // order: the entity's, then the declarations', which come before every entity.
                let place = core.place_of(row);
                let keyexpr_place = core.prefix_retraction(prefix);
                let named_place = core.prefix_retraction(named);
                // The faces and groups told it are those its links admit.
                let links = tables(&core.session.app).links_of(row);
                // A liveliness subscriber ends what it asked the groups; any other entity is
                // retracted from them from its row, read before the row goes: a group keeps no
                // list of what it was told (`replay::retract_from_group`).
                #[cfg(all(feature = "group", feature = "liveliness"))]
                if row.table == DeclaredTable::LivelinessSubscribers {
                    let groups = core.transport.groups();
                    for group in groups.filter(|group| link_sets::reaches_group(links, group.row()))
                    {
                        through_group::<L, C>(group, tx, |push| group.end_liveliness_ask(push, id));
                    }
                }
                #[cfg(feature = "group")]
                {
                    let tables = tables(&core.session.app);
                    let groups = core.transport.groups();
                    for group in groups.filter(|group| link_sets::reaches_group(links, group.row()))
                    {
                        through_group::<L, C>(group, tx, |push| {
                            replay::retract_from_group(tables, group, push, row);
                        });
                    }
                }
                let undeclared = tables_mut(&mut core.session.app).undeclare_row(row)?;
                // The rows went before the links are told: a send never finds the tables borrowed.
                // The retraction names the key as the row named it, holding the key past the row.
                let names = undeclared
                    .retraction
                    .as_ref()
                    .map(|retraction| retraction.names());
                core.retract_at(place, retraction_of(row.table, id, names), links, tx);
                core.retract_keyexpr(keyexpr_place, undeclared.keyexpr, tx);
                core.retract_keyexpr(named_place, undeclared.named, tx);
                // An aggregate answer a subscriber alone stood for is retracted now, as it was
                // declared.
                #[cfg(wz_interest_answer)]
                if row.table == DeclaredTable::Subscribers {
                    core.settle_faces(tx);
                    // A face whose link a read holds now is settled by that read's next run.
                    #[cfg(all(wz_interest_future, not(wz_round)))]
                    self.owe_settles();
                }
                // A listener that counted it may now match no more.
                if self.counted_locally(row.table) {
                    self.read_matching(core);
                }
                Some(undeclared.taken)
            })
            .flatten();
        match undeclared {
            Some(Some(taken)) => drop(taken),
            Some(None) => {
                self.wait_until_let_go(&|tables: &CoopTables| tables.holds_row(row));
            }
            None => {}
        }
        if self.counted_locally(row.table) {
            self.deliver();
        }
    }

    /// The row of the liveliness subscriber the wire numbers `id`, for a test whose callback
    /// retracts its own subscriber before the declaration has answered its row.
    #[cfg(all(test, feature = "std", feature = "liveliness", not(wz_round)))]
    pub(crate) fn liveliness_subscriber_numbered(&self, id: EntityId) -> Option<EntityRow> {
        let guard = self.live()?;
        let found = tables(&guard.0.session.app)
            .liveliness_subscribers()
            .iter()
            .find(|(_, row)| row.id() == id)
            .map(|(handle, _)| handle);
        found.map(|handle| entity_row(DeclaredRow::of(handle)))
    }

    /// Return once a row of the session's tables undeclared while a call of it ran is let go of:
    /// `held` reads whether its table still holds it. At once on a thread that delivers now (see
    /// [`Self::undeclare_row`]).
    // Inlined whole: where every call runs on the caller's thread this is one delivery, and `held`
    // is read by nothing.
    #[inline(always)]
    fn wait_until_let_go(&self, held: &dyn Fn(&CoopTables) -> bool) {
        // Every call runs on this thread: one that runs now is below on this stack and lets the
        // row go as the delivery it is inside of ends (the delivery here is then none), and with
        // none running the delivery here ends every call the round owes and lets the rows go.
        #[cfg(not(feature = "threads"))]
        {
            let _ = held;
            self.deliver();
        }
        #[cfg(feature = "threads")]
        self.wait_for_let_go(held);
    }

    /// [`Self::wait_until_let_go`] where calls run on other threads: the rows' calls handed out
    /// and the table read under the session's lock until the row is out of it and no drop of a
    /// row taken out of its table is under way.
    // Out of line: the undeclaration of every kind of row waits through this one body, its kind
    // read through `held`, where a body of each kind repeated the whole wait.
    #[cfg(feature = "threads")]
    #[inline(never)]
    fn wait_for_let_go(&self, held: &dyn Fn(&CoopTables) -> bool) {
        if self.deliveries.delivers_here() {
            return;
        }
        // A round sealed and handed out by no delivery yet, or a query queued, may owe the row a
        // call: handed out here, the call hands nothing to an undeclared entity and is ended, and
        // the rows whose last call ended are let go of. A call that runs on another thread ends
        // in that thread's delivery, whose let-go of the row tells this wait
        // ([`Self::let_go_of_drained`]).
        self.deliver();
        self.deliveries.wait_let_go(|| {
            let still_held = {
                let guard = self.core.lock_called();
                held(tables(&guard.0.session.app))
            };
            // Out of its table, the row is dropped by whoever took it, after the lock: settled,
            // no drop is under way.
            still_held || !self.releases().settled()
        });
    }

    /// Let go of the rows of the session's own declarations, which its close emptied: each row is
    /// taken out under the session's lock, and the row let go of after the lock, one at a time, so
    /// the last holder of a callback, a C program's `drop`, never runs under it. A row a call of
    /// which runs is let go of once the call ends, as an undeclaration waits for it
    /// ([`Self::undeclare_row`]). The kinds with a callback the build keeps are walked by one
    /// loop, the kind read off each table ([`CALLED_TABLES`]).
    fn let_go_of_rows(&self) {
        for &table in CALLED_TABLES {
            loop {
                let undeclared = {
                    let mut guard = self.core.lock_called();
                    let tables = tables_mut(&mut guard.0.session.app);
                    let Some(row) = tables.slots_of(table).nth_live(0) else {
                        break;
                    };
                    let row = DeclaredRow { table, row };
                    tables
                        .undeclare_row(row)
                        .map(|undeclared| (row, undeclared.taken))
                };
                match undeclared {
                    Some((_, Some(taken))) => drop(taken),
                    Some((row, None)) => {
                        self.wait_until_let_go(&|tables: &CoopTables| tables.holds_row(row));
                    }
                    None => {}
                }
            }
        }
        loop {
            let row = {
                let mut guard = self.core.lock_called();
                let tables = tables_mut(&mut guard.0.session.app);
                let Some((handle, _)) = tables.matching_listeners().iter().next() else {
                    break;
                };
                tables
                    .undeclare_matching_listener(handle)
                    .and_then(|unwatched| unwatched.row)
            };
            drop(row);
        }
    }

    /// Walk the column of `row` with `entry` under the session's lock where the build keeps no
    /// round, and hand on what the machine kept of the walk as the lock is let go of, `lent` handed
    /// where the walk staged its entry. One thread at a time hands a column's outs, each walk's in
    /// its turn: so what one walk kept is handed before the next walk's.
    #[cfg(all(feature = "advanced", not(wz_round)))]
    pub(super) fn walk_kept(
        &self,
        row: &SubscriberRow,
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
            let now_ms = held.0.clock.now_us() / 1000;
            // SAFETY: under the session's lock, which serializes the walks of every column; the
            // column stays attached while its row stands.
            unsafe { machine.walk(entry, now_ms, &mut column::KeepStaged) };
        }
        // SAFETY: no lock of the session is held, and what is handed was kept by the walk just
        // made of this column.
        unsafe { machine.hand_out(wz_capi_port::column::Handed::Kept(lent)) };
    }

    /// Return once the get `handle` named, cancelled while a call of it ran, is let go of: as an
    /// undeclared entity's (`Self::undeclare_row`), so a cancellation returns with no call
    /// of the get's callback running and none to come.
    #[cfg(feature = "query")]
    fn wait_for_get_release(&self, handle: PendingGetHandle) {
        self.wait_until_let_go(&|tables: &CoopTables| tables.pending_gets().holds_slot(handle));
    }

    /// The core's one get ([`SessionEngine::get`]), of either kind, its kind read as data: its legs
    /// by the one walk (`Self::ask_legs`); then the asker's own leg, where the walk left it
    /// standing (its fan was cancelled meanwhile, or no leg was held), ended in a hold of its own,
    /// the last leg ending the get answered; and the ends written meanwhile handed out, with no lock
    /// held, as a step hands out the ends its read wrote. Out of line: every door of every kind
    /// issues its get through this one body.
    #[cfg(feature = "query")]
    #[inline(never)]
    pub fn get(
        &self,
        ask: wz_capi_port::GetAsk<'_, '_>,
        fan: Option<&CancellableFan>,
        callback: ReplyCallback,
    ) -> Result<usize, Declined> {
        self.get_on(ask, RowLinks::ANY, None, fan, callback)
    }

    /// [`Self::get`] of a liveliness snapshot asked on the links of `snapshot_links` alone; a
    /// query is asked on the links its options state, whatever this says, and, for a querier
    /// whose write filter counts `filtered` (`write-filter-scope = link`), of the faces and
    /// groups whose peers declared what it counts alone.
    #[cfg(feature = "query")]
    fn get_on(
        &self,
        ask: wz_capi_port::GetAsk<'_, '_>,
        snapshot_links: RowLinks,
        filtered: Option<Plane>,
        fan: Option<&CancellableFan>,
        callback: ReplyCallback,
    ) -> Result<usize, Declined> {
        let asked_for = match ask.of {
            wz_capi_port::GetOf::Query(opts) => GetAsked {
                filtered,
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
        let mut asker = None;
        let issued = self.ask_legs(ask.keyexpr, ask.wire, asked_for, fan, callback, &mut asker);
        if asker.is_some() {
            if let Some(mut core) = self.live() {
                self.end_asker_in(&mut core.0, &mut asker);
            }
        }
        if self.gets_ended.load(Ordering::Acquire) {
            self.deliver();
        }
        issued
    }

    /// The issue of a get's legs, of either kind ([`GetAsked`]): a query's Requests and a
    /// liveliness snapshot's Interests are held and written by this one walk of the faces, the
    /// get's asker held by its `LegAsk` until it returns ([`Self::get`]).
    #[cfg(feature = "query")]
    fn ask_legs(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        asked_for: GetAsked<'_, '_>,
        fan: Option<&CancellableFan>,
        callback: ReplyCallback,
        get: &mut Option<PendingGetHandle>,
    ) -> Result<usize, Declined> {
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
        // A fan cancelled before a leg is issued issues none: the get reached nobody, and its
        // callback is told it was cancelled.
        if fan.is_some_and(CancellableFan::is_cancelled) {
            callback.note_end(wz_capi_port::GetOutcome::Cancelled);
            return Ok(0);
        }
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
        let mut own: Option<query::OwnFinalHold<'_>> = None;
        // Whether the get was refused whole under its first hold, before its callback was made or
        // any leg asked: the tables hold no more queries, or the session's own queryables no more
        // Finals.
        let mut refused = false;
        let mut started = false;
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
            get,
            deadline_ms: None,
            told: asked_for.told,
        };
        // The asker's own leg ends in the hold of the get's last leg, so the issue takes no hold of
        // its own to end it, but only for a get no token can cancel: the issue reads a fan after
        // its last leg (`Self::cut_short`, `Self::attach_after_issue`), so the asker's leg of a get
        // with one, which keeps the get's callback and the fan where its caller keeps it, ends
        // after the issue (`Self::get`).
        let ends_in_hold = fan.is_none();
        // A get the tables refused to begin, its callback with it, dropped once no lock is held.
        let mut unbegun: Option<ReplyRow> = None;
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
        // The faces whose links are up, each asked once in the order of their ids: the walk keeps
        // the last face it asked and holds the faces and the session for each, holding no list of
        // them; it ends with the face after which none is up, read in that face's hold, so none is
        // taken only to learn that no face is left.
        let mut asked = None;
        let mut more = true;
        loop {
            let turn = self.live_on_link(|core, tx| {
                if !started {
                    started = true;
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
                        return LegTurn::Done;
                    }
                    // The session's own queryables are not the node a query is addressed to, and
                    // are asked only while its `local-queryable` policy is on, which upstream
                    // leaves off.
                    #[cfg(feature = "local-queryable")]
                    if self.local_queryables
                        && !reach.addresses_a_node()
                        && asked_for
                            .opts
                            .is_some_and(|opts| opts.allowed_destination.allows_local())
                    {
                        // The session's own request ids are a space of their own: the leg is
                        // registered in the session's own pending gets (`Legs::local`) and
                        // answered under the local generation (`query::LOCAL_QUERY`), so no table
                        // a link's ids reach holds it, and the two counters never meet.
                        let rid = core.session.local_requests.take();
                        match query::OwnFinalHold::take(&self.plane, rid) {
                            Some(hold) => own = Some(hold),
                            None => {
                                refused = true;
                                return LegTurn::Done;
                            }
                        }
                    }
                    // `entity-timestamp-opt-in`: the query's choice, or the session's policy when
                    // it states none, applied to every leg's callback, after its replies are
                    // consolidated; a snapshot's tokens are shown as they came.
                    ask.expose = match asked_for.opts {
                        Some(opts) => opts.expose_timestamp_by(&core.policy),
                        None => true,
                    };
                    // One deadline for every leg, read here as the expose is: the legs time out
                    // in one sweep, so the get ends with one timeout.
                    let timeout_ms = asked_for.timeout_ms;
                    ask.deadline_ms =
                        (timeout_ms > 0).then(|| leg_deadline_ms(core.clock.now_us(), timeout_ms));
                }
                // The links' legs are the get's last where no group is asked after them, nor the
                // session's own queryables: the last of them then takes the asker's own leg in the
                // hold that holds it, or the asker's own leg ends in the hold that finds no face
                // left.
                #[cfg(feature = "local-queryable")]
                let links_last = !asks_groups && own.is_none();
                #[cfg(not(feature = "local-queryable"))]
                let links_last = !asks_groups;
                let Some(face) = core.next_face_on(remote, asked, reach) else {
                    if links_last && ends_in_hold {
                        self.end_asker_in(core, &mut *ask.get);
                    }
                    return LegTurn::Done;
                };
                asked = Some(face);
                // A face whose link went since the walk found it is not asked.
                if core.up_wire(face).is_none() {
                    return LegTurn::Skipped;
                }
                // Whether a face is up after this one, read in this hold: where none is and the
                // links' legs are the get's last, this leg is the get's last and, for a get no token
                // can cancel, takes its asker's own leg.
                more = core.next_face_on(remote, asked, reach).is_some();
                // A query's leg is held under the get's own request id, which its peer's answer
                // names; a snapshot's under an Interest id the face's link allocates, and a face
                // whose session has none left is not asked.
                let rid = match request {
                    Some(_) => LegRid::OfGet,
                    #[cfg(feature = "liveliness-get")]
                    None => {
                        let Some(interest_id) = core
                            .up_wire(face)
                            .and_then(|link| {
                                lend_through(link, tx, |actions: &LinkActions<C, SinkOf<L>>| {
                                    actions.alloc_next_interest_id()
                                })
                            })
                            .flatten()
                        else {
                            return LegTurn::Skipped;
                        };
                        LegRid::Taken(registry::snapshot_leg(u64::from(interest_id)))
                    }
                    // A build that asks for no snapshot has a request for every get.
                    #[cfg(not(feature = "liveliness-get"))]
                    None => return LegTurn::Done,
                };
                // One Final: the face's peer's. Held before the request goes out, so no answer
                // can arrive before its entry.
                let (rid, get) = match self.hold_leg(
                    Dispatch::over(&mut core.session),
                    &mut core.ledger,
                    &mut ask,
                    LegEntry {
                        face,
                        rid,
                        finals: 1,
                        last: !more && links_last && ends_in_hold,
                    },
                ) {
                    LegHeld::Held { rid, get } => (rid, get),
                    LegHeld::Gone => return LegTurn::Skipped,
                    LegHeld::NoRoom => {
                        unheld = unheld.saturating_add(1);
                        return LegTurn::Skipped;
                    }
                    LegHeld::Refused { table_full, row } => {
                        unheld = unheld.saturating_add(usize::from(table_full));
                        // A get the tables cannot begin is asked of nobody.
                        unbegun = Some(row);
                        return LegTurn::Done;
                    }
                };
                // The link names the key as its own key-wire form says, and the query is written
                // from the options where they lie, with nothing copied; a snapshot's Interest
                // names the key alone.
                let abi = abi_names(wire, keyexpr);
                let refused = core::cell::Cell::new(None);
                let passes_ended = core.passes_ended_links();
                let ended = core::cell::Cell::new(false);
                let sent = core.up_wire(face).and_then(|link| {
                    send_through(link, tx, &|actions: &LinkActions<C, SinkOf<L>>| {
                        let send = || {
                            get_key_on_link(actions, keyexpr, abi, |mapping_id, suffix| {
                                match request {
                                    Some(query) => wz_session_core::wire_key::WireKey::from_parts(
                                        mapping_id, suffix,
                                    )
                                    .is_some_and(|key| {
                                        actions
                                            .send_get_parts(
                                                wz_session_core::query_parts::GetParts {
                                                    rid,
                                                    key,
                                                    query,
                                                },
                                            )
                                            .map_err(|why| refused.set(Some(why)))
                                            .is_ok()
                                    }),
                                    #[cfg(feature = "liveliness-get")]
                                    None => actions
                                        .send_interest_liveliness_get(
                                            u64::from(rid),
                                            mapping_id,
                                            suffix,
                                        )
                                        .map_err(|why| refused.set(Some(why)))
                                        .is_ok(),
                                    #[cfg(not(feature = "liveliness-get"))]
                                    None => false,
                                }
                            })
                        };
                        let took = face_took(passes_ended, || !actions.sends_open(), send);
                        ended.set(took == FaceTook::Ended);
                        took == FaceTook::Sent
                    })
                }) == Some(true);
                if !sent {
                    // Nothing went out: the entry and the leg go, and the leg is over. The get is
                    // told why when no other leg goes out, not ended as one that reached nobody.
                    // A last leg took the asker's own, so its end may end the get, which the
                    // delivery after the issue hands out.
                    forget_unsent_leg(core.hand(), ask.kind, face, get);
                    self.note_ended_gets(core);
                    // A face whose link ended under it is not asked where the session passes over
                    // such a face, as one whose link went before the walk is not: no refusal.
                    if !ended.get() {
                        unsent = Some(unsent_refusal(refused.get()));
                    }
                    return LegTurn::Skipped;
                }
                LegTurn::Issued
            });
            if refused {
                return Err(Declined::TableFull);
            }
            match turn {
                None => return issued_so_far(issued),
                Some(LegTurn::Done) => break,
                Some(LegTurn::Skipped) => continue,
                Some(LegTurn::Issued) => {}
            }
            issued = issued.saturating_add(1);
            // A fan cancelled while the legs are issued stops the issuing.
            if self.cut_short(fan, *ask.get) {
                return Ok(issued);
            }
            if !more {
                break;
            }
        }
        // And one leg for each group the session asks queries of
        // (`GroupDeclarations::asks_queries`), owed a Final by each member it holds when the get
        // is asked: the shared count (`QueryOptions::remote_finals`) over the members the
        // group's JOINs admitted, as the tokio engine's group counts them. A member that leaves
        // before its Final is not taken off the count, there as here: the leg ends at its
        // deadline.
        #[cfg(all(feature = "group", wz_round))]
        let mut asked = None;
        #[cfg(all(feature = "group", wz_round))]
        loop {
            // A get the tables refused to begin is asked of no group either, and a snapshot of
            // none at all.
            if unbegun.is_some() {
                break;
            }
            let (Some(opts), Some(request)) = (asked_for.opts.filter(|_| asks_groups), request)
            else {
                break;
            };
            let Some(mut guard) = self.live() else {
                return issued_so_far(issued);
            };
            let core = &mut guard.0;
            let Some(face) = core.transport.next_group_to_ask(remote, asked) else {
                // The groups' legs are the get's last where the session's own queryables are not
                // asked after them: the asker's own leg ends in the hold that finds no group left.
                #[cfg(feature = "local-queryable")]
                let groups_last = own.is_none();
                #[cfg(not(feature = "local-queryable"))]
                let groups_last = true;
                if groups_last && ends_in_hold {
                    self.end_asker_in(core, &mut *ask.get);
                }
                break;
            };
            asked = Some(face);
            // The groups the get's reach takes it to (`Reach::groups`).
            let reached = core.groups_reached(reach);
            // The groups are read by their field, apart from the face table the leg is held in.
            let Some(group) = wz_runtime_coop::transport::GroupRows::placed(&core.transport.groups)
                .map(|(_, group)| group)
                .find(|group| group.id() == face)
                .filter(|group| reached.is_none_or(|reached| reached.contains(group.at())))
            else {
                continue;
            };
            let finals = opts.remote_finals(group.member_count());
            // A group that holds no member reaches nobody, as zenoh-pico's get with no peer does.
            if finals == 0 {
                continue;
            }
            // Held before the query is queued, as a link's leg is before it is sent, under the
            // get's own request id, which a member's answer names.
            // A group's leg is never known to be the get's last in its hold: the asker's own leg
            // ends in the hold that finds no group left.
            let (rid, get) = match self.hold_leg(
                Dispatch::over(&mut core.session),
                &mut core.ledger,
                &mut ask,
                LegEntry {
                    face,
                    rid: LegRid::OfGet,
                    finals,
                    last: false,
                },
            ) {
                LegHeld::Held { rid, get } => (rid, get),
                LegHeld::Gone => continue,
                LegHeld::NoRoom => {
                    unheld = unheld.saturating_add(1);
                    continue;
                }
                LegHeld::Refused { table_full, row } => {
                    unheld = unheld.saturating_add(usize::from(table_full));
                    unbegun = Some(row);
                    break;
                }
            };
            if !group.ask(&group.send_tx(), rid, keyexpr, wire, request) {
                // Nothing was queued: the leg goes, and with it its count on the get's row.
                forget_unsent_leg(Dispatch::over(&mut core.session), GetKind::Query, face, get);
                continue;
            }
            drop(guard);
            issued = issued.saturating_add(1);
            if self.cut_short(fan, *ask.get) {
                return Ok(issued);
            }
        }
        // Where the read steps each group itself, each group's row is walked in the order of the
        // face table, its send place held first and then the session, as every send on the row
        // takes them, and the leg written through the send part that place holds. A snapshot asks
        // no group.
        #[cfg(all(feature = "group", not(wz_round)))]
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
                let Some(group) =
                    wz_runtime_coop::transport::GroupRows::placed(&core.transport.groups)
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
                let (rid, get) = match self.hold_leg(
                    Dispatch::over(&mut core.session),
                    &mut core.ledger,
                    &mut ask,
                    LegEntry {
                        face,
                        rid: LegRid::OfGet,
                        finals,
                        last: false,
                    },
                ) {
                    LegHeld::Held { rid, get } => (rid, get),
                    LegHeld::Gone => continue,
                    LegHeld::NoRoom => {
                        unheld = unheld.saturating_add(1);
                        continue;
                    }
                    LegHeld::Refused { table_full, row } => {
                        unheld = unheld.saturating_add(usize::from(table_full));
                        unbegun = Some(row);
                        break;
                    }
                };
                let written = place
                    .tx()
                    .is_some_and(|tx| group.ask(tx, rid, keyexpr, wire, request));
                if !written {
                    // Nothing was queued: the leg goes, and with it its count on the get's row.
                    forget_unsent_leg(Dispatch::over(&mut core.session), GetKind::Query, face, get);
                    continue;
                }
                drop(guard);
                drop(place);
                issued = issued.saturating_add(1);
                if self.cut_short(fan, *ask.get) {
                    return Ok(issued);
                }
            }
            // The groups' legs are the get's last where the session's own queryables are not
            // asked after them: the asker's own leg ends in the hold that finds no group left.
            if unbegun.is_none() {
                #[cfg(feature = "local-queryable")]
                let groups_last = own.is_none();
                #[cfg(not(feature = "local-queryable"))]
                let groups_last = true;
                if groups_last && ends_in_hold {
                    let Some(mut guard) = self.live() else {
                        return issued_so_far(issued);
                    };
                    self.end_asker_in(&mut guard.0, &mut *ask.get);
                }
            }
        }
        // Nor of the session's own queryables, which a query alone asks.
        #[cfg(feature = "local-queryable")]
        if let (Some(own), Some(opts)) = (own.filter(|_| unbegun.is_none()), asked_for.opts) {
            let Some(mut guard) = self.live() else {
                return issued_so_far(issued);
            };
            let core = &mut guard.0;
            let rid = own.rid();
            let asked = match self.hold_leg(
                Dispatch::over(&mut core.session),
                &mut core.ledger,
                &mut ask,
                LegEntry {
                    face: LOCAL_FACE,
                    rid: LegRid::Taken(rid),
                    finals: 1,
                    last: ends_in_hold,
                },
            ) {
                // Asked once the legs to the peers were, as zenoh-pico asks it only once the send
                // succeeded.
                LegHeld::Held { .. } => Some(self.ask_own_queryables(core, own, keyexpr, opts)),
                LegHeld::Refused { row, .. } => {
                    unbegun = Some(row);
                    None
                }
                LegHeld::NoRoom | LegHeld::Gone => {
                    unheld = unheld.saturating_add(1);
                    None
                }
            };
            // The session's own leg is the get's last: held, it took the asker's own leg of a get no
            // token can cancel, and where it was not held that leg ends in its hold.
            if ends_in_hold {
                self.end_asker_in(core, &mut *ask.get);
            }
            drop(guard);
            if let Some(asked) = asked {
                issued = issued.saturating_add(1);
                let cut = self.cut_short(fan, *ask.get);
                self.hand_own_get(asked, &query::OwnGet::of(keyexpr, opts, rid));
                // A get cut short let go of its callback with its row, and of the fan its caller
                // keeps with it: the issue reads the fan no more.
                if cut {
                    return Ok(issued);
                }
            }
        }
        self.attach_after_issue(fan, *ask.get);
        drop(unbegun);
        get_outcome(issued, unheld, unsent)
    }

    /// Whether no delivery is handing out a round that may still hold a reply of a leg that
    /// ended, so the leg's end may follow it.
    #[cfg(all(feature = "query", wz_round))]
    fn round_owes_no_reply(&self) -> bool {
        self.samples.is_idle()
    }

    /// See the build that keeps a round: one that keeps none holds no reply in one.
    #[cfg(all(feature = "query", not(wz_round)))]
    fn round_owes_no_reply(&self) -> bool {
        true
    }

    /// Hold one leg of a get pending under `entry`: the get's row begun at its first leg (its gate,
    /// consolidation, deadline and callback, the deadline owed in `ledger` so a read waits no
    /// longer and the step's bookkeeping sweeps the get when it is due), the leg counted on that
    /// row, and the leg held in its face's table under the id its answers carry. Out of line
    /// where a get issues more than one kind of leg (to groups, or to the session itself, besides
    /// its links), so those legs are held by one body and not by a copy each; a build whose get
    /// asks its links alone has one caller, which keeps it inline.
    ///
    /// The get's last leg is not counted beside the asker's own leg: it takes it, so the row counts
    /// the legs that owe a Final and the asker ends nothing once the leg is held. A row begun in
    /// this hold stands; one begun in an earlier hold is looked at once, as a cancellation or a
    /// deadline may have ended it between the two.
    #[cfg(feature = "query")]
    #[cfg_attr(any(feature = "group", feature = "local-queryable"), inline(never))]
    fn hold_leg(
        &self,
        hand: Dispatch<'_, FaceRec<C, L>>,
        ledger: &mut Ledger,
        ask: &mut LegAsk<'_>,
        entry: LegEntry,
    ) -> LegHeld {
        let LegEntry {
            face,
            rid,
            finals,
            last,
        } = entry;
        // A leg of a face the session no longer holds, or one the session's legs have no row for,
        // is refused before the get's row is begun.
        if !registry::asks(&hand.state.faces, face) {
            return LegHeld::Gone;
        }
        if !hand.state.gets.has_room(ask.kind) {
            return LegHeld::NoRoom;
        }
        let (get, begun) = match *ask.get {
            Some(get) => (get, false),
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
                let shown = GetShown::new(ask.expose).holding(callback.owner().and_then(|owner| {
                    tables(&hand.state.app)
                        .subscribers()
                        .iter()
                        .find_map(|(_, entity)| entity.callback().samples()?.hold_owned_by(owner))
                }));
                #[cfg(not(feature = "advanced"))]
                let shown = GetShown::new(ask.expose);
                let row = ReplyRow::for_get(callback, shown);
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
                        ledger.owe_leg_due(deadline_ms);
                        *ask.get = Some(begun.handle);
                        (begun.handle, true)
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
        // A get that ended while its legs were issued (cancelled, or timed out) takes no leg. A
        // last leg takes the asker's count and adds none, so a row begun in an earlier hold is only
        // looked at, by the body that counts the other legs.
        let counted =
            (last && begun) || tables_mut(&mut hand.state.app).add_legs(get, u16::from(!last));
        if !counted {
            return LegHeld::NoRoom;
        }
        let rid = rid.of(get);
        let held = hand.state.gets.hold(
            ask.kind,
            &mut hand.state.faces as &mut dyn FaceSets,
            face,
            rid,
            get,
            finals,
        );
        if !held {
            // A leg counted beside the asker's goes with it; the asker's own leg, still the
            // asker's, keeps the get standing.
            if !last {
                let _ = tables_mut(&mut hand.state.app).end_leg(get);
            }
            return LegHeld::NoRoom;
        }
        if last {
            *ask.get = None;
        }
        LegHeld::Held { rid, get }
    }

    /// The asker's own leg of the get `get` names ends under the hold `core` is, the last leg
    /// ending the get answered, which the delivery after the hold hands out; `get` then names
    /// none, so the issue's caller ends nothing more. Called in the hold that finds no leg left to
    /// issue, or in that of a last leg that was not held, so the issue takes no hold of its own to
    /// end it; a last leg that was held took the asker's own leg, and `get` names none.
    #[cfg(feature = "query")]
    fn end_asker_in(&self, core: &mut Core<L, C>, get: &mut Option<PendingGetHandle>) {
        if let Some(get) = get.take() {
            let _ = tables_mut(&mut core.session.app).end_leg(get);
            self.note_ended_gets(core);
        }
    }

    /// One reply to the query that came in under `generation`, as its queryable makes it: onto
    /// the query's link, written into the link's transmit slot under the session's lock, or to the
    /// session's own get. Refused, sending nothing, when its payload or its attachment is longer
    /// than the session's `MAX_REPLY_PAYLOAD_BYTES`; dropped, as a lost link drops it, when the
    /// session is closed or the query's link is no longer the session's. A reply onto a link holds
    /// the link's replies unless `raised` says this turn of the answer holds them already, and
    /// sets it when this one raised the hold, which the turn's end lets go of ([`Self::answer`]).
    #[cfg(feature = "queryable")]
    fn send_reply(
        &self,
        generation: u64,
        parts: ReplyParts<'_>,
        raised: &mut bool,
    ) -> Result<(), ReplyError> {
        let fits = |core: &Core<L, C>| {
            let (payload, attachment) = parts.bounded_lengths();
            let most = core.config.limits.max_reply_payload_bytes();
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
            let call = core.0.hand().admit_local_reply(&reply);
            drop(core);
            if let Some(call) = call {
                // A callback that steps the session from inside the reply hands out nothing
                // itself, as one inside a delivery does.
                self.make_get_call(call, &reply);
                self.deliver();
            }
            return Ok(());
        }
        // The place the query came by, kept in its row as it arrived: a reply goes there while the
        // place holds the session the query came on, and is dropped and counted once it holds
        // another, whose peer never asked it.
        let Some(at) = self
            .plane
            .with_holds(|holds| holds.place_of(generation, parts.rid))
        else {
            self.plane.note_stale();
            return Ok(());
        };
        // The query's link's place is taken before the session, as every send on it takes them.
        // Held from the first reply, so the rest and the Final join its frame and the answer
        // leaves in one send. A hold another turn raised is that turn's to let go of.
        self.live_on_link(|core, tx| -> Result<(), ReplyError> {
            fits(core)?;
            // A query that came in on a group is answered through the group's row's send place,
            // which the operation holds (`through_group`).
            #[cfg(feature = "group")]
            if let Some(group) = core.transport.group_at(at) {
                if !group.answers_as(generation) {
                    self.plane.note_stale();
                    return Ok(());
                }
                let mut answer = Some(parts);
                through_group::<L, C>(group, tx, |push| {
                    push.answer(&mut |sink| {
                        if !*raised {
                            *raised = sink.hold_replies();
                        }
                        if let Some(parts) = answer.take() {
                            sink.send_reply_parts(parts);
                        }
                    });
                });
                return Ok(());
            }
            let Some(link) = core.answer_wire(at, generation) else {
                self.plane.note_stale();
                return Ok(());
            };
            let hold = !*raised;
            let held = send_through(link, tx, &|actions: &LinkActions<C, SinkOf<L>>| {
                let held = hold && actions.hold_replies();
                wz_session_core::response_sink::ResponseSink::send_reply_parts(actions, parts);
                held
            });
            if held == Some(true) {
                *raised = true;
            }
            Ok(())
        })
        .unwrap_or(Ok(()))
    }

    /// One turn of the answer to the query `rid` on the link of `generation` has ended, its
    /// replies written as they were made ([`Self::send_reply`]): with `release`, let go of one
    /// hold on its Final, sending the Final when it was owed and this was the last hold, then let
    /// go of the hold on the link's replies the turn raised (`replies`), so the replies and the
    /// Final leave in one send. Nothing is sent on a link that is no longer the session's. On a
    /// group, what the replies staged there is written by this call, on the calling thread.
    #[cfg(feature = "queryable")]
    fn answer(
        &self,
        generation: u64,
        rid: wz_session_core::wire_id::RequestId,
        release: query::Release,
        replies: bool,
    ) {
        // Let go of the hold under the session's lock, the place the query came by read before,
        // as the last hold takes the row with it.
        let due = || {
            self.plane.with_holds(|holds| {
                let at = holds.place_of(generation, rid);
                let due = match release {
                    query::Release::Hold => holds.release(generation, rid),
                    query::Release::Kept => holds.release_kept(generation, rid),
                    query::Release::Turn => None,
                };
                (at, due)
            })
        };
        // The session's own get is answered to its pending entry, which is the registry's.
        #[cfg(feature = "local-queryable")]
        if generation == query::LOCAL_QUERY {
            let Some(mut core) = self.live() else {
                return;
            };
            if due().1.is_some() {
                core.0.hand().end_local_leg(rid);
                // The Final may have ended its get: the delivery below hands it out.
                self.note_ended_gets(&core.0);
            }
            drop(core);
            self.deliver();
            return;
        }
        // The query's link's place is taken before the session, as every send on it takes them.
        let _ = self.live_on_link(|core, tx| {
            let (at, due) = due();
            // A query with no row was answered already: its turn holds no reply of the link.
            let Some(at) = at else {
                return;
            };
            // A query that came in on a group is ended through the group's row's send place,
            // which the operation holds (`through_group`); one whose place holds another session
            // since sends nothing, its Final counted as dropped.
            #[cfg(feature = "group")]
            if let Some(group) = core.transport.group_at(at) {
                if !group.answers_as(generation) {
                    if due.is_some() {
                        self.plane.note_stale();
                    }
                    return;
                }
                through_group::<L, C>(group, tx, |push| {
                    push.answer(&mut |sink| {
                        if let Some(qos) = due {
                            sink.send_response_final(rid, qos);
                        }
                        sink.release_replies(replies);
                    });
                });
                return;
            }
            // The Final joins the frame the turn's replies were held in, and the hold the turn
            // raised is let go of after it, so the replies and the Final leave in one send.
            let Some(link) = core.answer_wire(at, generation) else {
                if due.is_some() {
                    self.plane.note_stale();
                }
                return;
            };
            send_through(link, tx, &|actions: &LinkActions<C, SinkOf<L>>| {
                if let Some(qos) = due {
                    actions.send_response_final(rid, qos);
                }
                actions.release_replies(replies);
                true
            });
        });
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

    /// The history [`Self::hand_history`] hands, inside the delivery it entered.
    #[cfg(feature = "liveliness")]
    fn tell_history(&self, handle: LivelinessSubscriberHandle) {
        let begun = self.live().and_then(|core| {
            let tables = tables(&core.0.session.app);
            let id = tables.liveliness_subscribers().get(handle)?.id();
            let call = tables.begin_liveliness_subscriber(handle)?;
            Some((id, LivelinessCall::new(call)))
        });
        let Some((id, call)) = begun else {
            return;
        };
        let mut cursor = HistoryCursor::default();
        let mut key = [0u8; caps::MAX_KEYEXPR_BYTES];
        loop {
            let next = {
                let Some(core) = self.live() else {
                    break;
                };
                let found = registry::next_history_token(
                    &core.0.session.app,
                    &core.0.session.faces,
                    u64::from(id),
                    cursor,
                )
                .and_then(|(at, token, text)| {
                    let bytes = text.as_bytes();
                    key.get_mut(..bytes.len())?.copy_from_slice(bytes);
                    Some((at, token, bytes.len()))
                });
                found
            };
            let Some((at, token_id, len)) = next else {
                break;
            };
            cursor = at;
            // The key was a `&str` the registry held, copied whole.
            let Some(keyexpr) = key
                .get(..len)
                .and_then(|bytes| core::str::from_utf8(bytes).ok())
            else {
                break;
            };
            call.hand(LivelinessSample {
                kind: LivelinessSampleKind::Put,
                keyexpr,
                token_id,
            });
        }
        // A row whose last call this was, its subscriber undeclared from inside its history, is
        // let go of as the call ends.
        self.end_liveliness_call(call);
    }

    /// End `call`, made of a liveliness subscriber's row: a row whose last call it was is marked
    /// for the walk the round's delivery ends with.
    #[cfg(all(feature = "liveliness", wz_round))]
    fn end_liveliness_call(&self, call: LivelinessCall) {
        self.samples.end_liveliness_call(call);
    }

    /// End `call`, made of a liveliness subscriber's row: a row whose last call it was is let go
    /// of here, with no lock held, as a Push's walk lets a subscriber's go (`pinned`).
    #[cfg(all(feature = "liveliness", not(wz_round)))]
    fn end_liveliness_call(&self, call: LivelinessCall) {
        if call.end() {
            self.let_go_of_drained_rows(DeclaredTable::LivelinessSubscribers);
        }
    }

    /// Step the session until it has nothing more to do, move its link on, and notice a session
    /// that ended. The step reads the clock once, and its tasks' timers and everything it does
    /// after them are measured by that reading, which it returns ([`Stepped`]). A step whose
    /// tasks ran first reads it before them; a deadline passed while they ran is then found by
    /// the next step, so a sweep is late by one step's run of its tasks at most. A step that read
    /// records of a link that holds more input it has already taken from its stack reads no clock
    /// and moves nothing.
    #[cfg(wz_round)]
    fn step(&self, core: &mut Core<L, C>) -> Stepped {
        // What a lost link's peer is still owed comes before anything the links bring now.
        #[cfg(feature = "liveliness")]
        if self.samples.owes() {
            core.retract_owed();
        }
        // So does what the subscribers' machines kept of walks the round had no room for.
        #[cfg(feature = "advanced")]
        if self.samples.owes() {
            core.move_columns_owed();
        }
        let was_idle = self.samples.is_idle();
        // A step that goes on with what a link took from its stack in an earlier receive wakes no
        // timer and reads no clock for its tasks: a timer due meanwhile is woken by the step that
        // reads the last of it, by that step's own reading below. A timer is so late by one
        // receive's reading at most, as zenoh-pico's read task looks at its lease and keep-alive
        // after the batch it read.
        // A group's burst goes on the same way, the step before having read one of its datagrams.
        #[cfg(feature = "group")]
        let group_going_on = core.group_reads > 0;
        #[cfg(not(feature = "group"))]
        let group_going_on = false;
        let going_on =
            was_idle && (group_going_on || core.transport.links.holds_input(&core.session.faces));
        // The one reading of a step whose tasks run first, which every bound after them shares.
        let read_us = (!going_on).then(|| core.now_us());
        // A subscriber's machine walked as the tasks dispatch is walked at the step's reading; one
        // that goes on keeps the step before's, as its timers do.
        #[cfg(feature = "advanced")]
        if let Some(now_us) = read_us {
            core.session.delivery.now_ms = now_us / 1000;
        }
        core.run_tasks_at(read_us);
        // A step reads what the round has room for and no more: one record in a build of one
        // thread, the records of one datagram in a build of threads, whose next datagram waits
        // while a record lies in the one lent (`Round::has_room`, `RoundGate`). What the link
        // took from its stack in one receive is then read a step at a time, each after the
        // callbacks of the one before returned. The links are moved once, by the step that reads
        // the last of it: a move a step would look at every port and turn every face's replay once
        // a message, and batching would save nothing. A round that was not empty took no record (a
        // step from inside a callback, or while another thread hands a round out), and that step
        // moves the links as any other. Only a link's input counts: what it took in one receive
        // ends. A group takes a datagram of its socket a step for as long as they come, so its
        // input goes on so up to `GROUP_READS_PER_MOVE` datagrams in a row, and the step that finds
        // none, or the one past that bound, moves the links.
        if was_idle && !self.samples.is_idle() {
            if core.transport.links.holds_input(&core.session.faces) {
                return Stepped::Read;
            }
            #[cfg(feature = "group")]
            if core.group_reads < core.config.limits.group_reads_per_move()
                && core.transport.group_holds_input()
            {
                core.group_reads = core.group_reads.saturating_add(1);
                return Stepped::Read;
            }
        }
        #[cfg(feature = "group")]
        {
            core.group_reads = 0;
        }
        // The timers the steps of this receive passed over, by the step's one reading.
        let now_us = match read_us {
            Some(now_us) => now_us,
            None => {
                let now_us = core.now_us();
                core.run_tasks_at(Some(now_us));
                now_us
            }
        };
        // The bookkeeping, only when a deadline of it passed or something it follows changed
        // since it last ran: a stream of input that changes neither runs none of it.
        if core.owes_bookkeeping(now_us) {
            return self.service(core, now_us);
        }
        Stepped::Moved(now_us)
    }

    /// The step's bookkeeping at `now_us`, the step's reading of the clock: the sweeps of the
    /// Router's chains and of the gets, the move of the links, a group's ask and the read of the
    /// matching listeners, each where its own deadline or count says, and the ledger settled
    /// after them ([`Core::settle_ledger`]). `Stepped::Closed` when the move of the links ends
    /// the session.
    #[cfg(wz_round)]
    fn service(&self, core: &mut Core<L, C>, now_us: u64) -> Stepped {
        #[cfg(test)]
        core.services.set(core.services.get() + 1);
        // A link's receive sweeps nothing, so the session ends the chains of its one reassembly
        // Router past their deadline here, once a step and by its reading, whichever link's task
        // ran; on the epoch its links staged them on, which is not the clock's own.
        let chain_ms = core.session_time.ms_at(now_us);
        if chain_ms >= core.transport.router.due_ms() {
            core.transport.router.sweep(chain_ms);
        }
        core.sweep_gets(now_us);
        let redial_ms = core.config.redial_ms;
        // Why the session ends is no reader's here: a handle finds it closed.
        let mut last = None;
        if core.move_links(redial_ms, now_us, &mut last).is_err() {
            self.end_with_links();
            return Stepped::Closed;
        }
        #[cfg(feature = "group")]
        core.ask_groups_for_keyexprs();
        // What the peers declared moved only where a face's tables were written since the
        // listeners were last read.
        let written = core.session.matching.written();
        if core.session.matching.moved(written) {
            self.read_matching(core);
        }
        core.settle_ledger();
        Stepped::Moved(now_us)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> Core<L, C> {
    /// End the gets whose deadline passed by `now_us`: a get whose deadline has passed ends with
    /// zenoh's timeout reply and its Final, at the step's bookkeeping, because the entries are the
    /// registry's.
    fn sweep_gets(&mut self, now_us: u64) {
        #[cfg(feature = "query")]
        {
            let now_ms = now_us / 1000;
            let tables = tables_mut(&mut self.session.app);
            // The tables keep the earliest deadline of a standing get, read with no walk, so a
            // step no get is due at walks none; a get due ends in place, timed out, and the
            // delivery after the hold hands out what it held and its timeout.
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

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> CoopEngine<L, C> {
    /// One take of the session for a step after `wait`: its links, what publishes handed to it,
    /// and whether a periodic job is due by the clock reading the step made. What publishes handed
    /// to the session while it was held leaves on this step too, so a program that only reads its
    /// session sends it; let go of once the session is. What the step came to, and the time a
    /// job is due.
    #[cfg(wz_round)]
    fn step_after(&self, wait: IdleWait) -> (Stepped, Option<u64>) {
        let Some(mut core) = self.live() else {
            return (Stepped::Closed, None);
        };
        #[cfg(feature = "threads")]
        let handed = matches!(wait, IdleWait::Input { .. });
        let held: &mut Core<L, C> = &mut core.0;
        held.transport.links.waited(&held.session.faces, wait);
        #[cfg(feature = "threads")]
        if handed {
            self.hand_back.handed_back();
        }
        let stepped = self.step(&mut core.0);
        // A Final the step read, a face it lost or a deadline its bookkeeping passed may have
        // ended a get, handed out by the delivery after the step.
        #[cfg(feature = "query")]
        self.note_ended_gets(&core.0);
        self.input_held.store(
            stepped != Stepped::Closed && core.0.transport.holds_input(&core.0.session.faces),
            Ordering::Relaxed,
        );
        let jobs_due_ms = match stepped {
            Stepped::Moved(now_us) => core.0.jobs_due_at(now_us),
            Stepped::Read | Stepped::Closed => None,
        };
        // What was handed to the session leaves with the step that moves the links.
        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
        if stepped != Stepped::Read {
            self.send_handed_now(&mut core.0);
        }
        (stepped, jobs_due_ms)
    }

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
            .transport
            .next_up_face(&core.session.faces, true, asked)
        {
            asked = Some(face);
            if let Some(link) = core.up_wire(face) {
                lend_actions(link, |actions: &LinkActions<C, SinkOf<L>>| {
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
        declare: impl FnOnce(&mut Core<L, C>) -> MatchingDeclared,
    ) -> Result<MatchId, Declined> {
        // The listener's callback the tables refuse, let go of once neither is held: the
        // declaration answers only why, so its answer carries no callback.
        let mut refused_call = None;
        let declared = self.live_on_link(|core, tx| -> Result<MatchId, Declined> {
            let watching = match declare(core) {
                Ok(watching) => watching,
                Err(refused) => {
                    refused_call = Some(refused.callback);
                    return Err(Declined::from(refused.why));
                }
            };
            // A listener on a key asks its own Interest of each link from its row; one on a
            // filter asks nothing.
            if let Some(opened) = watching.interest {
                core.announce(DeclaredRow::of(opened.handle), tx);
            }
            // A listener that matches already is told so as it is declared, as zenoh-pico tells
            // it (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_ctx_add_callback`).
            self.read_matching(core);
            Ok(row_id(watching.handle))
        });
        drop(refused_call);
        match declared {
            Some(Ok(id)) => {
                self.deliver();
                Ok(id)
            }
            Some(Err(why)) => Err(why),
            None => Err(Declined::Closed),
        }
    }

    /// Read the verdict of every matching listener off what the peers and the session itself
    /// declare now, each one that changed owed to its callback in its row, which the delivery
    /// after the lock hands it: after a step that wrote the faces' tables, and after each
    /// declaration of the session's own that may move a verdict.
    fn read_matching(&self, core: &Core<L, C>) {
        let peers = core.peers();
        core.session
            .matching
            .read_at(core.session.matching.written());
        let mut cursor = 0;
        while tables(&core.session.app)
            .next_matching_change(&mut cursor, &peers)
            .is_some()
        {
            self.matching_owed.store(true, Ordering::Release);
        }
    }

    /// Ask the session's own queryables a get of this session, as zenoh-pico's
    /// `_z_session_deliver_query_locally` does after the query went out: each queryable that
    /// matches holds the get's Final, the Final is owed now and the row `own` took for it is let
    /// go, so it reaches the get once the last of them has answered, at once when none matched.
    /// The queryables it matched, which the get hands its query itself ([`Self::hand_own_get`]).
    #[cfg(feature = "local-queryable")]
    fn ask_own_queryables(
        &self,
        core: &mut Core<L, C>,
        own: query::OwnFinalHold<'_>,
        keyexpr: &str,
        opts: &QueryOptionsOf<'_>,
    ) -> query::Asked {
        let rid = own.rid();
        let qos = opts.qos.unwrap_or(QosLevel::DEFAULT);
        let envelope = QueryEnvelope {
            rid,
            target: opts.effective_target(),
            qos,
            reply_keys: self.reply_keys,
        };
        // A body the codec refuses is one no link could carry either: no queryable is asked, and
        // the Final is owed as one that matched none.
        let query = opts.loopback_query().ok();
        // The session's queryables only begin a call and hold the query's Final
        // (`QueryPlane::arrive`, `QueryPlane::arrive_own`), so none stages a reply here: the
        // stage they are handed has no room.
        #[cfg(not(wz_on_use))]
        let mut staged = ReplyStage::<RowPolicy>::default();
        #[cfg(wz_on_use)]
        let mut staged = ReplyStage::<RowPolicy>::counted(0, 0);
        let mut hand = core.hand();
        if let Some(query) = &query {
            self.plane
                .asking_locally(|| hand.ask_own_queryables(envelope, keyexpr, query, &mut staged));
        }
        self.plane
            .with_holds(|holds| holds.owe(query::LOCAL_QUERY, rid, qos));
        // The session's own leg is the get's last and, for a get no token can cancel, holds its
        // asker's own leg (`Self::hold_leg`), so its Final owed now may end the get, which the
        // delivery after the issue hands out.
        if own.release().is_some() {
            hand.end_local_leg(rid);
            self.note_ended_gets(core);
        }
        self.plane.take_asked()
    }

    /// Hand the session's own get to each of its queryables it was asked of, inside the get and
    /// with no lock held, then hand out what they answered. Each is called at once on the caller's
    /// thread, one whose callback this thread is inside of as well, as zenoh-pico's
    /// `_z_session_deliver_query_locally` hands it to `_z_trigger_queryables`, which calls each
    /// callback where it stands (`vendor/zenoh-pico/src/session/queryable.c` @
    /// `qle_info->_callback(&query, qle_info->_arg);`): a callback is called through a shared
    /// borrow, from inside itself too, so nothing of the query is kept or copied.
    #[cfg(feature = "local-queryable")]
    fn hand_own_get(&self, asked: query::Asked, get: &query::OwnGet<'_>) {
        // A callback that steps the session or asks a get from inside one of these hands out
        // nothing itself, as one inside a delivery does.
        self.deliveries.within(|_| {
            for call in asked {
                self.run_queryable(&call, get, query::LOCAL_QUERY);
                self.end_own_call(call);
            }
        });
        // What they answered is handed out with no lock held, and, in a build of threads, a row
        // whose last call one of these was, its queryable undeclared meanwhile, is let go of by
        // the delivery's walk, its drop perhaps the program's own.
        self.deliver();
    }

    /// End `call`, which the session's own get made of one of its queryables: a row whose last
    /// call it was is marked for the round's walk to let go of after the delivery.
    #[cfg(all(feature = "local-queryable", wz_round))]
    fn end_own_call(&self, call: QueryableCall) {
        self.samples.end_query_call(call);
    }

    /// End `call`, which the session's own get made of one of its queryables: a row whose last
    /// call it was is let go of here, with no lock held, as a link's query's walk lets it go
    /// (`queries`).
    #[cfg(all(feature = "local-queryable", not(wz_round)))]
    fn end_own_call(&self, call: QueryableCall) {
        if call.end() {
            self.let_go_of_drained_rows(DeclaredTable::Queryables);
        }
    }

    /// Whether write filter `id` holds what it filters back: a filter is created suppressing,
    /// until a peer declares what it counts, or the session itself does when it counts its own
    /// (`vendor/zenoh-pico/src/net/filtering.c` @ `ctx->state = WRITE_FILTER_ACTIVE`). A filter
    /// the session does not hold holds nothing back.
    fn filter_active_in(core: &Core<L, C>, id: FilterId) -> bool {
        let Some(handle) = row_of(id) else {
            return false;
        };
        // What the peers answered is kept by the filter's row until a face's tables are written.
        let open = tables(&core.session.app).write_filter_open(handle, &core.peers());
        open.is_some_and(|open| !open)
    }

    /// What write filter `id` answers link by link (`SessionEngine::write_filter_links`): each
    /// face that is up and each group, by the slot it is numbered by, whose peers declared what
    /// the filter counts, and to which a write of its entity goes now, as a put reaches it: not at
    /// all while the filter holds the write back ([`Self::holds_back_in`]), else to the faces and
    /// groups its set and the session's scope take it to ([`Reach`]). A group the filters do not
    /// ask, whose members declare nothing, has no peer that declared a match. `None` for a filter
    /// the session does not hold.
    #[cfg(feature = "link-sets")]
    fn filter_links_in(
        core: &Core<L, C>,
        published: Published<'_>,
        id: FilterId,
    ) -> Option<wz_capi_port::FilterLinks> {
        let row = tables(&core.session.app).write_filters().get(row_of(id)?)?;
        let (plane, keyexpr) = (row.plane(), row.key());
        let declared = FilterMatch::counting(plane, keyexpr);
        let reach = Reach::new(
            row.links(),
            FilterMatch::under(core.policy.write_filter_scope(), plane, keyexpr),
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
        for group in core.transport.groups() {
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
        core: &Core<L, C>,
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
            if at.face.replay.has_told(place) {
                state.note_told(link.slot());
            } else {
                state.owed = true;
                state.held_back |= at.face.replay.held_back();
            }
        }
        #[cfg(feature = "group")]
        for group in core.transport.groups() {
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
    fn holds_back_in(core: &Core<L, C>, published: Published<'_>, id: FilterId) -> bool {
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
        spawn: impl FnOnce(ReaderBody<L, C>) -> Option<(JoinHandle, ThreadId)>,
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
        // The step it is in ends now, not at its wait's bound, and hands the session's buffer of
        // waits to a read waiting behind it (`HandBack`): its wait is ended by the session's
        // wake, which every read waits on beside its links.
        #[cfg(any(feature = "time-base", feature = "query"))]
        if let Some(waker) = self
            .live()
            .and_then(|core| core.0.wake.as_ref().map(|wake| wake.waker.clone()))
        {
            waker.wake();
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
        if SessionDrive::is_closed(self) {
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
    /// declaration of every kind, on every link or on a set (`SessionEngine::declare_entity_on_wire`
    /// and its twin on a set), each kind's arm handing the one out-of-line declaration its order.
    /// The caller has admitted the set (`Self::refuses_links`).
    // Left to inline into the key step's one body (`SessionEngine::declare_entity`), whose own
    // match on the door's kind then reaches one arm here.
    #[inline]
    fn declare_on(
        &self,
        keyexpr: &str,
        wire: WireKey,
        links: LinkRestriction,
        retraction: Option<RetractionKey>,
        order: wz_capi_port::EntityOrder,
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
    /// ([`SessionEngine::declare_entity_on_wire`]), which hands it the tokens the session knows
    /// first with `history`.
    #[cfg(feature = "liveliness")]
    fn declare_liveliness_subscriber(
        &self,
        keyexpr: &str,
        wire: WireKey,
        history: bool,
        links: LinkRestriction,
        sink: LivelinessSink,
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
            self.live_on_link(|core, tx| core.ask_liveliness_subscriber(handle, tx))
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
        self.deliver();
        Ok(Declared {
            id: declared.id,
            key: lent.unwrap_or(KeyView::ABSENT),
        })
    }
}

/// An entity's key, as its row in `tables` keeps it ([`RowKey`]), lent with the declaration the
/// row holds that the key is lent with: that of the entity's own key, or else the one the key is
/// named by. The caller holds the session, and the row `key` was read off stands.
fn lent_key(tables: &CoopTables, key: RowKey) -> KeyView {
    // SAFETY: the caller's: the row stands, so its text is where it was read.
    let text = unsafe { key.text() };
    // A declaration on a set names the key only on the links of its set, so the program, which
    // may name the key on any link, is lent the text alone.
    match key
        .held
        .and_then(|handle| Some((handle, tables.keyexprs().get(handle)?)))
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
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> wz_capi_port::KeyHolds
    for CoopEngine<L, C>
{
    #[inline(never)]
    fn release_keyexpr(&self, row: KeyexprHandle) {
        #[cfg(test)]
        self.takes.holds.fetch_sub(1, Ordering::Relaxed);
        let _ = self.live_on_link(|core, tx| {
            // A row that went names nothing, whichever declaration took its slot or its id since.
            core.let_go_of_keyexpr(row, tx);
        });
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
        } else if tables.keyexprs().get(row).is_some() {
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

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> wz_capi_port::Tickers
    for CoopEngine<L, C>
{
    #[cfg(feature = "ticker")]
    fn start_ticker(&self, period_ms: u64, tick: Tick) -> Result<TickerId, Declined> {
        let mut core = self.live().ok_or(Declined::Closed)?;
        let id = self.next_local_id();
        let now_ms = core.0.clock.now_us() / 1000;
        // A job a subscriber's column owns holds the column's place in its row while it stands.
        #[cfg(feature = "advanced")]
        let hold = tick.owner().and_then(|owner| {
            tables(&core.0.session.app)
                .subscribers()
                .iter()
                .find_map(|(_, entity)| entity.callback().samples()?.hold_owned_by(owner))
        });
        #[cfg(not(feature = "advanced"))]
        let hold = ticker::JobHold;
        // A table of the build's `MAX_TICKERS` rows, reserved at the open: a start past them is
        // refused as a full table.
        if core.0.tickers.start(id, period_ms, tick, hold, now_ms) {
            Ok(id)
        } else {
            Err(Declined::TableFull)
        }
    }

    // Out of line, as the table operations below are: every place an entity's periodic job is
    // let go of calls this one body rather than holding the table's walk of its own.
    #[cfg(feature = "ticker")]
    #[inline(never)]
    fn stop_ticker(&self, id: TickerId) {
        let word = ticker::runner_word();
        // Read whether or not the session closed: a job a close found running keeps its row
        // until its runner lets it go (`Tickers::take_all`).
        let stopped = self.core.lock_called().0.tickers.stop(id, word);
        match stopped {
            // Let go of with no lock held, as a run's end lets a job go: the job, then its row's
            // hold of the column that owns it.
            ticker::Stopped::Taken(tick, _hold) => drop(tick),
            // A run on another thread: waited for until its runner has let the job go and told so,
            // unless this thread delivers for the session, whose call the run may be waiting for.
            // Where every call runs on one thread, a job runs only below this call on its stack.
            #[cfg(feature = "threads")]
            ticker::Stopped::Running if !self.deliveries.delivers_here() => {
                self.deliveries
                    .wait_let_go(|| self.core.lock_called().0.tickers.holds(id));
            }
            // Inside its own run, or not held: the run's end lets it go.
            _ => {}
        }
    }
}

// The operations a door of a C ABI calls on the session's tables are out of line: the engine is
// one type per build, so each is one body the doors call, counted as the engine's, and not a
// copy inside each door.
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> SessionEngine for CoopEngine<L, C> {
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    fn session_zid(&self) -> SessionZid {
        self.zid
    }

    #[cfg(feature = "resource-snapshot")]
    fn message_reading(&self) -> Option<wz_session_core::resource_snapshot::BuildMessageReading> {
        Some(CoopEngine::message_reading(self))
    }

    fn now_ms(&self) -> u64 {
        // The session's own clock, which is what its deadlines and its jobs run on. Read under the
        // session's lock, which nothing here holds while a callback runs.
        self.core.lock().0.clock.now_us() / 1000
    }

    fn next_entity_id(&self) -> Option<EntityId> {
        // The session's tables number every entity, open or closed: an id is taken under the lock.
        self.core.lock().0.session.take_entity_id()
    }

    #[inline(never)]
    fn next_peer(&self, from: u64) -> Option<(u64, PeerIdentity)> {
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
            .transport
            .placed_groups()
            .flat_map(|(at, _)| faces.peers_of(at))
            .map(|(id, facts)| (id.arrival(), facts.zid))
            .filter(|(key, _)| *key >= from);
        members.min_by_key(|(key, _)| *key)
    }

    /// Each group's session sends its JOIN at its next step, which this call takes, as the tokio
    /// engine's group sends one at once.
    #[cfg(feature = "group")]
    fn send_join_on_groups(&self) -> Result<usize, Declined> {
        let mut guard = self.live().ok_or(Declined::Closed)?;
        let core = &mut guard.0;
        let asked = core
            .transport
            .groups()
            .filter(|group| group.ask_join())
            .count();
        if asked == 0 {
            return Ok(0);
        }
        #[cfg(wz_round)]
        core.run_tasks();
        drop(guard);
        // Where the read turns each group's row itself, the turn is a read's, made at once with no
        // wait and the session let go of; one asked from a callback's call reads nothing, as every
        // read inside a delivery does, and leaves the JOIN to the next read.
        #[cfg(not(wz_round))]
        let _ = self.read_direct(0);
        // What the step took from a group is handed out outside the lock, as a read's is.
        self.deliver();
        Ok(asked)
    }

    #[cfg(feature = "connectivity")]
    fn face_snapshots(&self) -> Vec<FaceSnapshot> {
        self.live()
            .map_or_else(Vec::new, |core| core.0.standing_faces())
    }

    #[cfg(feature = "connectivity")]
    fn face_link_at(&self, at: usize) -> Option<(FaceLinkRow, LinkTexts)> {
        self.live().and_then(|core| core.0.face_link_at(at))
    }

    #[cfg(feature = "link-facts")]
    fn face_link_facts_at(
        &self,
        at: usize,
    ) -> Option<(FaceLinkRow, LinkTexts, wz_capi_port::LinkFacts)> {
        self.live().and_then(|core| core.0.face_link_facts_at(at))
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
        if core.released {
            return None;
        }
        core.announced_face_link_at(at)
    }

    #[cfg(feature = "connectivity")]
    fn end_face_history(&self) {
        self.faces.end_history();
        self.deliver();
    }

    // The faces are told a row at a time, as they are written in place: a watcher of snapshots is
    // told each face its rows gather into, gathered in a place of its own.
    #[cfg(feature = "connectivity")]
    fn watch_faces(&self, sink: FaceEventSink) -> Result<u64, Declined> {
        // The snapshots' gathering is a box of its own: the form a program of the heap asks for,
        // which the session's memory lays out no place for.
        let place = wz_capi_port::lodge::Lent::try_boxed().map_err(|_| Declined::NoRoom)?;
        SessionEngine::watch_face_rows(
            self,
            wz_capi_port::face_rows::snapshots_of_rows(sink, place),
        )
    }

    #[cfg(feature = "connectivity")]
    fn watch_face_rows(&self, sink: FaceRowSink) -> Result<u64, Declined> {
        if SessionEngine::is_closed(self) {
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
        sink: DeclWatchSink,
    ) -> Result<DeclWatchId, Declined> {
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
        #[cfg(wz_round)]
        core.tell_decl_watches_owed();
        // The catch-up is handed now, before the link is read again; a declare from inside a
        // callback has it handed by the delivery the callback runs in, as the call returns.
        #[cfg(not(wz_round))]
        {
            drop(guard);
            self.deliver();
        }
        Ok(id)
    }

    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    fn undeclare_decl_watch(&self, id: DeclWatchId) -> bool {
        // A closed session let go of every watch at its close.
        let sink = match self.live() {
            Some(mut core) => self.decl_watches.undeclare(&mut core.0.session.app, id),
            None => None,
        };
        let found = sink.is_some();
        drop(sink);
        found
    }

    fn has_transport(&self) -> bool {
        // A session that joined a group holds it, in its row, from its join to the close, so it
        // holds a transport for as long as it is open, read with no take of its lock: the batch
        // doors ask before each step, on the thread of a put that waits for its send. A group
        // whose join is under way holds none yet, which the session's state says.
        #[cfg(all(not(wz_round), feature = "group"))]
        if self.joins_groups && self.groups_joined.load(Ordering::Acquire) {
            return !self.closed.load(Ordering::Acquire);
        }
        self.live()
            .is_some_and(|core| core.0.transport.holds_transport(&core.0.session.faces))
    }

    #[inline(never)]
    fn has_router_peer(&self) -> bool {
        self.live().is_some_and(|core| {
            core.0
                .session
                .faces
                .placed()
                .filter_map(|(_, place)| place.face.facts(place.row))
                .any(|facts| facts.whatami == Some(0))
        })
    }

    #[cfg(feature = "shared-key-ids")]
    fn names_keys_by_link(&self) -> bool {
        self.live().is_some_and(|core| {
            core.0.session.key_ids.is_some() || core.0.transport.key_forms.departs_from_declared()
        })
    }

    fn redeclare(&self) -> Result<usize, wz_capi_port::RedeclareRefusal> {
        self.live_on_link(|core, tx| core.redeclare(tx))
            .ok_or(wz_capi_port::RedeclareRefusal::Closed)
    }

    fn redeclare_entity(&self, row: EntityRow) -> Result<usize, wz_capi_port::RedeclareRefusal> {
        // Every kind is a row of the one table of entities; a word no row writes names none.
        let Some(declared) = DeclaredRow::from_bits(row.bits()) else {
            return Err(wz_capi_port::RedeclareRefusal::Undeclared);
        };
        self.live_on_link(|core, tx| core.reannounce(declared, tx))
            .unwrap_or(Err(wz_capi_port::RedeclareRefusal::Closed))
    }

    #[inline(never)]
    fn publish_on_wire_all(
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
        }) {
            FilteredPut::Sent(sent) => sent,
            // A publish no publisher made has no filter to hold it back, and is no plain put.
            FilteredPut::Suppressed | FilteredPut::NotPlain => Ok(0),
        }
    }

    // Left to inline into the key step's one body (`SessionEngine::declare_entity`).
    #[inline]
    fn declare_entity_on_wire(
        &self,
        keyexpr: &str,
        wire: WireKey,
        retraction: Option<RetractionKey>,
        order: wz_capi_port::EntityOrder,
    ) -> Result<Declared<EntityRow>, Declined> {
        self.declare_on(keyexpr, wire, LinkRestriction::Any, retraction, order)
    }

    // A set is honoured where the build keeps sets and the session's policy admits one, and
    // refused by name otherwise, with nothing declared.
    fn declare_entity_on_link_set(
        &self,
        keyexpr: &str,
        wire: WireKey,
        links: LinkRestriction,
        retraction: Option<RetractionKey>,
        order: wz_capi_port::EntityOrder,
    ) -> Result<Declared<EntityRow>, Declined> {
        if links.is_restricted() && self.refuses_links() {
            return Err(Declined::NotHonoured(
                wz_capi_port::StatementNotHonoured::Links,
            ));
        }
        self.declare_on(keyexpr, wire, links, retraction, order)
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
        fan: Option<&CancellableFan>,
        callback: ReplyCallback,
    ) -> Result<usize, Declined> {
        let filtered = self.live().and_then(|core| {
            if core.0.policy.write_filter_scope() != WriteFilterScope::Link {
                return None;
            }
            Self::filter_row(&core.0, Some(filter)).map(|row| row.plane())
        });
        self.get_on(ask, RowLinks::ANY, filtered, fan, callback)
    }

    // A query states its set in its options, so one asked with a set here is refused as the
    // provided answer refuses it, as the tokio engine refuses it; a liveliness snapshot is asked
    // on the set, which is refused by name where the session honours none.
    #[cfg(feature = "query")]
    fn get_on_link_set(
        &self,
        ask: wz_capi_port::GetAsk<'_, '_>,
        links: LinkRestriction,
        fan: Option<&CancellableFan>,
        callback: ReplyCallback,
    ) -> Result<usize, Declined> {
        if matches!(ask.of, wz_capi_port::GetOf::Query(_)) {
            wz_capi_port::LinksNotHonoured::unless_unrestricted(links)?;
            return CoopEngine::get(self, ask, fan, callback);
        }
        if links.is_restricted() && self.refuses_links() {
            return Err(Declined::NotHonoured(
                wz_capi_port::StatementNotHonoured::Links,
            ));
        }
        self.get_on(ask, link_sets::of_set(links), None, fan, callback)
    }

    fn undeclare_entity(&self, row: EntityRow) {
        // Every kind is a row of the one table of entities, whose kind `undeclare_row` reads off
        // the row: a write filter's row, or a word no row writes, is let be.
        if let Some(row) = DeclaredRow::from_bits(row.bits()) {
            self.undeclare_row(row);
        }
    }

    // The session's own list, run where the last delivery in flight returns.
    unsafe fn defer_let_go(&self, node: core::ptr::NonNull<wz_capi_port::DeferredLetGo>) -> bool {
        // SAFETY: the caller's.
        unsafe { self.deliveries.defer(node) };
        true
    }

    fn entity_id_of(&self, row: EntityRow) -> Option<EntityId> {
        // Read off the row where it stands: a closed session's rows are gone, as zenoh-pico
        // answers its entities' ids with the null id.
        let declared = DeclaredRow::from_bits(row.bits())?;
        let guard = self.live()?;
        // Every kind is a row of the one table of entities, read by one lookup.
        tables(&guard.0.session.app)
            .entity_of(declared)
            .map(|(id, _)| id)
    }

    fn entity_key(&self, row: EntityRow) -> KeyView {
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

    unsafe fn key_of_loan(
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

    fn entity_key_loan(
        &self,
        row: EntityRow,
    ) -> Option<NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>> {
        // The words lie in the row, which stands where it was put until it is retracted, so they
        // are answered where they lie, with no lock kept past the lookup.
        let declared = DeclaredRow::from_bits(row.bits())?;
        let guard = self.live()?;
        tables(&guard.0.session.app).entity_key_loan(declared)
    }

    // The filter's row holds the words, standing where it was put until it is undeclared.
    fn filter_key_loan(
        &self,
        id: FilterId,
    ) -> Option<NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>> {
        let handle = row_of(id)?;
        let guard = self.live()?;
        tables(&guard.0.session.app)
            .write_filters()
            .get(handle)
            .map(|row| row.key_loan())
    }

    // As `filter_key_loan`. Out of line: a publisher's declaration and its id doors read the facts
    // by this one body.
    #[inline(never)]
    fn filter_facts(
        &self,
        id: FilterId,
    ) -> Option<NonNull<[usize; wz_session_core::session_tables::FILTER_FACTS_WORDS]>> {
        let handle = row_of(id)?;
        let guard = self.live()?;
        tables(&guard.0.session.app)
            .write_filters()
            .get(handle)
            .map(|row| row.facts())
    }

    // The schema lies where the session keeps its keys, held by the row until it is undeclared.
    // Out of line: every send of a publisher whose encoding has a schema reads it by this body.
    #[inline(never)]
    fn filter_schema(&self, id: FilterId) -> Option<wz_capi_port::BytesView> {
        let handle = row_of(id)?;
        let guard = self.live()?;
        tables(&guard.0.session.app)
            .write_filters()
            .get(handle)
            .and_then(|row| row.schema())
            .map(wz_capi_port::BytesView::of)
    }

    fn longest_key(&self) -> wz_session_core::limit_binding::Quota {
        self.longest_key
    }

    fn acquire_keyexpr(&self, keyexpr: &str) -> Result<KeyHold, Declined> {
        self.acquire_keyexpr_on(keyexpr, LinkRestriction::Any)
    }

    // A declaration on a set is a row of its own (`declare_keyexpr_on`), told to the faces and
    // groups of its set alone by the one announcement and replay of every row.
    #[inline(never)]
    // A closed session admits: what follows refuses its declaration as it refuses any.
    fn admit_declared(
        &self,
        keyexpr: &str,
        kind: wz_session_core::key_gate::EntityKind,
    ) -> Result<(), Declined> {
        match self.live() {
            Some(mut core) => tables_mut(&mut core.0.session.app)
                .admit_declared(keyexpr, kind)
                .map_err(Declined::KeyNotDeclared),
            None => Ok(()),
        }
    }

    fn acquire_keyexpr_on(
        &self,
        keyexpr: &str,
        links: LinkRestriction,
    ) -> Result<KeyHold, Declined> {
        if links.is_restricted() && self.refuses_links() {
            return Err(Declined::NotHonoured(
                wz_capi_port::StatementNotHonoured::Links,
            ));
        }
        self.live_on_link(|core, tx| -> Result<KeyHold, Declined> {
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
            // A declaration held once more is told no one again. A new one a link refuses is not
            // made, and the links that took it take it back; one made while a link is down, or that
            // a replay has not reached, is sent in its turn. A link refuses one it cannot carry.
            // Either way the hold is handed out in one place below.
            if declared.new {
                // Each link is told it from the row, as every declaration is.
                let taken = core.announce_or_undo(
                    DeclaredRow::of(declared.handle),
                    Retract::Keyexpr(id),
                    tx,
                );
                if !taken {
                    tables_mut(&mut core.session.app).undeclare_keyexpr(declared.handle);
                    return Err(Declined::ExceedsCapacity);
                }
            }
            #[cfg(test)]
            self.takes.holds.fetch_add(1, Ordering::Relaxed);
            // SAFETY: the hold just taken keeps the row standing, and the session's rows lie in its
            // region, in the span lent at its open, or in the rows their table took at its first
            // (`RowPolicy`), none of which moves while the session's state stands.
            Ok(unsafe { KeyHold::taken(id, declared.handle).placed_at(declared.count()) })
        })
        .unwrap_or(Err(Declined::Closed))
    }

    fn key_arena(&self) -> Option<&dyn SessionKeys> {
        Some(self)
    }

    fn place_lender(&self) -> Option<&dyn PlaceLender> {
        Some(self)
    }

    // The place the open's plan laid out for the value (`HeldPlaces::with_abi_value`), kept once.
    unsafe fn keep_abi_value(
        &self,
        layout: core::alloc::Layout,
        drop: unsafe fn(NonNull<u8>),
    ) -> Option<NonNull<u8>> {
        self.abi_value.keep(layout, drop)
    }

    fn abi_value(&self) -> Option<NonNull<u8>> {
        self.abi_value.kept()
    }

    #[cfg(feature = "advanced-cache")]
    fn cache_bytes(&self) -> Option<&dyn wz_capi_port::CacheBytes> {
        Some(self)
    }

    #[cfg(feature = "advanced")]
    fn ext_listeners(&self) -> Option<&wz_capi_port::ext_listeners::ExtListenerRows> {
        Some(&self.ext_listeners)
    }

    fn declare_matching_listener(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        sink: MatchingSink,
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
                    counts_own(plane, count_local, &core.policy),
                    MatchingCall { sink: Some(sink) },
                )
            })
        }
    }

    #[inline(never)]
    fn declare_filter_matching_listener(
        &self,
        filter: FilterId,
        sink: MatchingSink,
    ) -> Result<MatchId, Declined> {
        let handle = row_of(filter).ok_or(Declined::Closed)?;
        // The listener is a callback of the filter's row, which it reads and goes with, and asks
        // nothing of its own, as zenoh-pico's is a callback of its entity's filter.
        self.matching_declared(|core| {
            tables_mut(&mut core.session.app)
                .declare_matching_listener(handle, MatchingCall { sink: Some(sink) })
                .map(|handle| Watching {
                    handle,
                    interest: None,
                })
        })
    }

    fn undeclare_matching_listener(&self, id: MatchId) {
        if let Some(handle) = row_of(id) {
            self.undeclare_listener(handle);
        }
    }

    // Left to inline into the key step's body (`SessionEngine::declare_filtered`), as
    // `declare_entity_on_wire` is into `SessionEngine::declare_entity`'s.
    fn declare_write_filter(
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

    // Refused by name where the session honours no set, as an entity's is; else the row keeps the
    // set from its declaration, before its Interest is told to the faces the set admits.
    fn declare_write_filter_on_link_set(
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

    // Every build: one without sets refuses a set at the key's declaration, before anything is
    // declared or told.
    fn asks_write_filters_on_link_set(&self) -> bool {
        true
    }

    fn write_filter_active(&self, id: FilterId) -> bool {
        let Some(core) = self.live() else {
            return false;
        };
        Self::filter_active_in(&core.0, id)
    }

    fn write_filter_holds_back(&self, id: FilterId) -> bool {
        let Some(core) = self.live() else {
            return false;
        };
        Self::holds_back_in(&core.0, self.core.published(), id)
    }

    // A build that numbers no link has no answer by link (`link-sets`).
    #[cfg(feature = "link-sets")]
    fn write_filter_links(&self, id: FilterId) -> Option<wz_capi_port::FilterLinks> {
        let core = self.live()?;
        Self::filter_links_in(&core.0, self.core.published(), id)
    }

    // Read off the row, which keeps the set only where the build keeps sets (`link-sets`).
    #[cfg(feature = "link-sets")]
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

    #[cfg(feature = "link-sets")]
    fn write_filter_link_set(&self, id: FilterId) -> Option<LinkRestriction> {
        let core = self.live()?;
        let row = tables(&core.0.session.app)
            .write_filters()
            .get(row_of(id)?)?;
        Some(row.links().restriction())
    }

    // Out of line: each door that ends a filter calls this one reading of its row.
    #[inline(never)]
    fn undeclare_write_filter(&self, id: FilterId) {
        if let Some(handle) = row_of(id) {
            // Its listeners go first, each as its own undeclaration lets it go: its callback let
            // go of after the lock and waited for, as zenoh-pico's filter takes its callbacks with
            // it.
            while let Some(listener) = self.listener_of(handle) {
                self.undeclare_listener(listener);
            }
            let _ = self.unwatch(WatchedRow::Filter(handle));
        }
    }

    fn put_plain_filtered(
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
        })
    }

    #[inline(never)]
    fn keep_write_filter_plain(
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
            core.0.verdicts_at.set(None);
        }
    }

    // A publisher's set, which every write of it that states none of its own is sent by
    // (`Self::put_links`); refused by name where the session honours no set, as an entity's is.
    fn limit_write_filter_links(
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

    #[inline(never)]
    fn publish_filtered(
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
        })
    }

    /// Each group the session joined takes the step too, and is counted as a link is: a group's
    /// window holds what the session sends on the group, as pico's batch holds what it sends on
    /// its multicast transport, and is written by a flush or a stop on the caller's thread, as a
    /// link's is. Where each face keeps its own send place, a face's window takes the step under a
    /// hold of that face's place alone, as a put's leg is sent, so a step waits behind no send on
    /// another face.
    fn batch_all(&self, step: BatchStep) -> usize {
        // Before the faces that are up are read, so that a link brought up after takes the
        // window (`direct`'s `DirectIo::bring_up`).
        #[cfg(not(wz_round))]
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
            #[cfg(all(feature = "group", not(wz_round)))]
            let groups = self.batch_group_rows(step);
            #[cfg(not(all(feature = "group", not(wz_round))))]
            let groups = 0;
            links.saturating_add(groups)
        }
        // The one link's place is taken before the session, as every send on it takes them; the
        // groups' rows after both are let go of, each row's place before the session again.
        #[cfg(not(wz_face_places))]
        {
            let links = self
                .live_on_link(|core, tx| {
                    #[cfg(wz_round)]
                    if let Some(open) = window_open(step) {
                        core.batching = open;
                    }
                    let links = core
                        .up_wires_at()
                        .filter(|(_, wire)| {
                            send_through(*wire, tx, &|actions: &LinkActions<C, SinkOf<L>>| {
                                batch_link(actions, step)
                            }) == Some(true)
                        })
                        .count();
                    #[cfg(all(feature = "group", wz_round))]
                    let groups = core.batch_groups(step);
                    #[cfg(not(all(feature = "group", wz_round)))]
                    let groups = 0;
                    links.saturating_add(groups)
                })
                .unwrap_or(0);
            #[cfg(all(feature = "group", not(wz_round)))]
            let groups = self.batch_group_rows(step);
            #[cfg(not(all(feature = "group", not(wz_round))))]
            let groups = 0;
            links.saturating_add(groups)
        }
    }

    #[cfg(feature = "query")]
    fn get(
        &self,
        ask: wz_capi_port::GetAsk<'_, '_>,
        fan: Option<&CancellableFan>,
        callback: ReplyCallback,
    ) -> Result<usize, Declined> {
        CoopEngine::get(self, ask, fan, callback)
    }

    // Each get's row is retired by one of the walks that tell its callback how it ended: the
    // delivery of an answered or timed-out get, a cancellation, the close.
    #[cfg(feature = "query")]
    fn tells_get_ends(&self) -> bool {
        true
    }

    // One walk of the tables carried across the holds of the session, each get of the owner ended
    // one at a time: marked cancelled and retired under the session's lock, and its row dropped
    // with no lock held, or, while a call of it runs, waited for or left to the call's end, whose
    // let-go the session's walk of its tables takes.
    #[cfg(feature = "query")]
    fn cancel_gets_of(&self, owner: *const core::ffi::c_void, wait: bool) {
        let mut cursor = 0;
        while let Some((handle, retired)) = self.live().and_then(|mut guard| {
            cancel_next_get(
                guard.0.hand(),
                &mut cursor,
                |row| row.owned_by(owner),
                wz_capi_port::GetOutcome::Cancelled,
            )
        }) {
            match retired {
                Removal::Taken(callback) => drop(callback),
                Removal::AfterCalls if wait => self.wait_for_get_release(handle),
                Removal::AfterCalls => {}
            }
        }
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
        let handle = DeclaredRow::from_bits(row.bits())
            .and_then(DeclaredRow::handle::<kind::Subscriber>)
            .ok_or(Declined::NotBuilt)?;
        let guard = self.live().ok_or(Declined::Closed)?;
        let subscriber = tables(&guard.0.session.app)
            .subscribers()
            .get(handle)
            .and_then(|entity| entity.callback().samples())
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
        // From here a local put reads the clock its columns are walked at.
        #[cfg(wz_round)]
        {
            let mut guard = guard;
            let delivery = &mut guard.0.session.delivery;
            delivery.columns = delivery.columns.saturating_add(1);
        }
        Ok(())
    }

    // The side row's own row holds the column, let go of with it after its last call.
    #[cfg(feature = "advanced")]
    fn tie_to_column(&self, row: EntityRow, column_row: EntityRow) -> Result<(), Declined> {
        let column = DeclaredRow::from_bits(column_row.bits())
            .and_then(DeclaredRow::handle::<kind::Subscriber>)
            .ok_or(Declined::NotBuilt)?;
        let side = DeclaredRow::from_bits(row.bits()).ok_or(Declined::NotBuilt)?;
        let guard = self.live().ok_or(Declined::Closed)?;
        let tables = tables(&guard.0.session.app);
        let hold = tables
            .subscribers()
            .get(column)
            .and_then(|entity| entity.callback().samples())
            .and_then(SubscriberRow::another_hold)
            .ok_or(Declined::NotBuilt)?;
        if let Some(handle) = side.handle::<kind::Subscriber>() {
            let tied = tables
                .subscribers()
                .get(handle)
                .and_then(|entity| entity.callback().samples())
                .filter(|subscriber| subscriber.column().is_none())
                .ok_or(Declined::NotBuilt)?;
            // SAFETY: the session's lock is held, and a side row holds no column.
            unsafe { tied.tie(hold) };
            return Ok(());
        }
        #[cfg(feature = "liveliness")]
        if let Some(handle) = side.handle::<kind::LivelinessSubscriber>() {
            let tied = tables
                .liveliness_subscribers()
                .get(handle)
                .ok_or(Declined::NotBuilt)?;
            // SAFETY: the session's lock is held, and the row was tied to no column: a side row
            // is tied once, as it is declared.
            unsafe { tied.callback().shown.tie(hold) };
            return Ok(());
        }
        Err(Declined::NotBuilt)
    }

    // Walked under the session's lock, what the walk hands on held in the round or kept by the
    // machine, and the round handed out as the lock is let go of.
    #[cfg(all(feature = "advanced", wz_round))]
    fn walk_column(&self, row: EntityRow, entry: wz_capi_port::column::Entry<'_>) {
        let Some(handle) =
            DeclaredRow::from_bits(row.bits()).and_then(DeclaredRow::handle::<kind::Subscriber>)
        else {
            return;
        };
        {
            let Some(core) = self.live() else {
                return;
            };
            let session = &core.0.session;
            let Some(subscriber) = tables(&session.app)
                .subscribers()
                .get(handle)
                .and_then(|entity| entity.callback().samples())
            else {
                return;
            };
            let Some(machine) = subscriber.column() else {
                return;
            };
            let round = &session.delivery.round;
            let now_ms = core.0.clock.now_us() / 1000;
            let mut staged = column::RoundStaged::new(round, subscriber, None);
            // SAFETY: under the session's lock, which serializes the walks of every column; the
            // column stays attached while its row stands.
            unsafe { machine.walk(entry, now_ms, &mut staged) };
            if staged.owed {
                round.owe(wz_session_core::round::Owing::Columns, true);
            }
        }
        self.deliver();
    }

    // Walked under the session's lock, what the machine kept of the walk handed as the lock is
    // let go of, one thread at a time; the row is held by a call begun on it meanwhile.
    #[cfg(all(feature = "advanced", not(wz_round)))]
    fn walk_column(&self, row: EntityRow, entry: wz_capi_port::column::Entry<'_>) {
        let Some(handle) =
            DeclaredRow::from_bits(row.bits()).and_then(DeclaredRow::handle::<kind::Subscriber>)
        else {
            return;
        };
        let call = {
            let Some(core) = self.live() else {
                return;
            };
            tables(&core.0.session.app)
                .subscribers()
                .get(handle)
                .and_then(|entity| entity.callback().samples())
                .and_then(RowCallback::begin)
                .map(SubscriberCall::new)
        };
        let Some(call) = call else {
            return;
        };
        self.walk_kept(call.row(), entry, None);
        // A row undeclared while the walk held it is let go of by the call that ends last.
        if call.end() {
            self.let_go_of_drained_rows(DeclaredTable::Subscribers);
        }
    }

    #[cfg(feature = "queryable")]
    fn reply_held(
        &self,
        id: wz_capi_port::HeldQueryId,
        key: &str,
        answer: &mut dyn FnMut(&mut dyn wz_session_core::query_sink::ReplyOut),
    ) {
        self.reply_kept(id, key, answer);
    }

    #[cfg(feature = "queryable")]
    fn release_held(&self, id: wz_capi_port::HeldQueryId) {
        self.answer(id.generation, id.rid, query::Release::Kept, false);
    }
}

/// The places the session's arena laid out at its open for the ABI's objects of its entities
/// ([`HeldPlaces::with_entity`]), one for each row the session keeps of a kind, lent and given
/// back under the session's lock, as every table of its arena is.
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> PlaceLender for CoopEngine<L, C> {
    /// Closed or not: a place is the session's memory and not its state, and the declaration the
    /// place is taken for answers a closed session itself, as it would with a place to spare.
    fn claim_place(&self, kind: EntityKind) -> Option<EntityPlace> {
        self.core.lock().0.places.claim(kind)
    }

    /// Closed or not: the arena the place lies in is the session's until the engine is let go,
    /// which the ABI's object of the entity holds off.
    fn give_back_place(&self, place: EntityPlace) -> Result<(), EntityPlace> {
        self.core.lock().0.places.give_back(place)
    }
}

/// The ring the session keeps for its advanced publishers' caches (`CacheRing`): the span its
/// arena laid out at its open, or its own bytes taken at the caches' first use where the tables
/// take their memory on use, lent under a lock of its own: a cache's put and its queryable's answer take
/// it, from whatever thread, and neither takes the session's lock with it.
#[cfg(feature = "advanced-cache")]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> wz_capi_port::CacheBytes
    for CoopEngine<L, C>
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
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> SessionKeys for CoopEngine<L, C> {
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
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> SessionKeys for CoopEngine<L, C> {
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
                // Every key this engine hands out is a copy of its own.
                if key.is_own() {
                    // SAFETY: a copy of its own, which its holder lets go of here, once.
                    unsafe { key.free_own() };
                }
                Ok(None)
            }
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> SessionDrive for CoopEngine<L, C> {
    fn zid(&self) -> [u8; 16] {
        SessionEngine::zid(self)
    }

    fn close(&self) {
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
        #[cfg(all(not(wz_round), feature = "group"))]
        self.leave_group_rows();
        let mut guard = self.core.lock_called();
        // A session a step ended is closed already, and still holds its row and its links: the
        // close lets them go all the same, whoever said the session closed first.
        if core::mem::replace(&mut guard.0.released, true) {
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
        // The rows of the session's own declarations, and the callbacks they hold, go after the
        // lock is let go of, one row at a time (`Self::let_go_of_rows`).
        // The session's tokens end with its link: the rows of its tables go, each with its hold of the
        // declaration its key is named by.
        #[cfg(feature = "liveliness")]
        {
            let tables = tables_mut(&mut core.session.app);
            loop {
                let Some(handle) = tables.tokens().iter().next().map(|(handle, _)| handle) else {
                    break;
                };
                let _ = tables.undeclare_token(handle);
            }
        }
        // The watches end with the session; their sinks, and the C contexts they hold, are let go
        // of with no lock held.
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        let watches = self.decl_watches.close();
        // A closed session runs no periodic job, so each ends with it, and what it holds (a place
        // of the session's, which goes back under this lock) is let go of with no lock held.
        #[cfg(feature = "ticker")]
        let jobs = core.tickers.take_all();
        drop(guard);
        // The one link's session goes once no read steps it: here, or at the end of the read
        // whose callback closed the session (`direct`).
        #[cfg(not(wz_round))]
        self.let_go_link();
        #[cfg(feature = "ticker")]
        drop(jobs);
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        drop(watches);
        // What publishes handed to the session and it never sent goes with it, let go of with no
        // lock held, as a sent leg is.
        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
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
        // no lock held, or by the call that ends last, a call the round owes ended unhanded below.
        #[cfg(feature = "query")]
        {
            let mut cursor = 0;
            loop {
                let cancelled = {
                    let mut guard = self.core.lock_called();
                    let core = &mut guard.0;
                    cancel_next_get(
                        core.hand(),
                        &mut cursor,
                        |_| true,
                        wz_capi_port::GetOutcome::Closed,
                    )
                };
                let Some((_, retired)) = cancelled else {
                    break;
                };
                drop(retired);
            }
        }
        // A round sealed and handed out by no delivery is emptied unhanded, its calls ended: no
        // callback of the session is called after its close. The rows whose last call that was
        // go first, then every row the close emptied.
        #[cfg(wz_round)]
        self.samples.discard();
        #[cfg(wz_round)]
        self.let_go_of_released();
        self.let_go_of_rows();
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    #[cfg(feature = "threads")]
    fn start_read_task(&self) -> Result<(), ReadTaskStartRefused> {
        self.start_reader(|body| os::spawn(move || body.run()))
    }

    // A build of one thread starts none: its rows count their calls for that thread alone
    // (`CoopForm`), and a read task would end them on another.
    #[cfg(not(feature = "threads"))]
    fn start_read_task(&self) -> Result<(), ReadTaskStartRefused> {
        Err(ReadTaskStartRefused::NoThread)
    }

    #[cfg(feature = "threads")]
    fn stop_read_task(&self) -> Result<(), CalledFromReadTask> {
        self.stop_reader()
    }

    #[cfg(not(feature = "threads"))]
    fn stop_read_task(&self) -> Result<(), CalledFromReadTask> {
        Ok(())
    }

    #[cfg(feature = "threads")]
    fn read_task_is_running(&self) -> bool {
        // A task armed for the program's thread serves the session as one running does.
        lock(&self.reader).as_ref().is_some_and(|task| match task {
            ReadTask::Own { thread, .. } => !thread.is_finished(),
            ReadTask::Armed { .. } | ReadTask::Running { .. } => true,
        })
    }

    #[cfg(not(feature = "threads"))]
    fn read_task_is_running(&self) -> bool {
        false
    }

    fn read(&self, _single: bool) -> Result<(), SessionClosed> {
        self.read_within(NO_STEP_BOUND_MS)
    }

    fn send_keep_alive(&self) -> Result<(), SessionClosed> {
        // The one link's place is taken before the session, as every send on it takes them.
        self.live_on_link(|core, tx| {
            // A link that is down has no lease to keep; the session is not closed.
            for (_, wire) in core.up_wires_at() {
                send_through(wire, tx, &|actions: &LinkActions<C, SinkOf<L>>| {
                    actions.send_keep_alive();
                    true
                });
            }
        })
        .ok_or(SessionClosed)
    }

    fn spin_once(&self) -> bool {
        self.read(false).is_ok()
    }

    fn step_once(&self, most_ms: u32) -> Result<(), StepRefused> {
        // The task steps the session itself; a step of the program's beside it would be a second
        // reader the program did not choose at the open. A start made while this step runs reads
        // beside it, as two reads may (`HandBack`).
        #[cfg(feature = "threads")]
        if SessionDrive::read_task_is_running(self) {
            return Err(StepRefused::ReadTaskRuns);
        }
        self.read_within(most_ms).map_err(StepRefused::from)
    }

    #[cfg(wz_transmit_hold)]
    fn hold_transmit(&self, hold: bool, most_ms: u32) -> Result<(), TransmitHoldRefused> {
        if hold {
            self.keep_transmit(most_ms)
        } else {
            self.let_go_transmit()
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A cancelled fan names the one get it was attached for by its row
/// (`CoopEngine::attach_after_issue`), which is ended as the issue would end it
/// (`CoopEngine::cancel_get`): no walk of the gets, and no get names its fan.
#[cfg(feature = "query")]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> FanCanceller for CoopEngine<L, C> {
    fn cancel_fan(&self, key: FanKey) {
        if let Some(get) = row_of(key.row()) {
            self.cancel_get(get);
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> CoopEngine<L, C> {
    /// [`SessionDrive::read`] with its wait for input bounded by `most_ms` as well as by the
    /// config's ([`CoopConfig::idle_wait_ms`]): the read task and `zp_read` read with no bound of
    /// their own ([`NO_STEP_BOUND_MS`]), and a step the program makes with the one it gives
    /// ([`SessionDrive::step_once`]).
    // The read steps its faces itself (`direct`).
    #[cfg(not(wz_round))]
    fn read_within(&self, most_ms: u32) -> Result<(), SessionClosed> {
        self.read_direct(most_ms)
    }

    /// Whether the session holds input its next read takes at once, with no wait: input the last
    /// step left held, or input its links hold that the session's own wait counts as there. What a
    /// program that steps the session reads to know a step now has work, and a simulated world
    /// whether the session rests. Input still in the links' stack is the stack's to tell.
    #[cfg(wz_round)]
    pub fn holds_input(&self) -> bool {
        self.input_held.load(Ordering::Relaxed)
            || self
                .live()
                .is_some_and(|held| held.0.transport.holds_input(&held.0.session.faces))
    }

    /// Whether a link of the session owes its stack the rest of a frame it was handed, which a
    /// step writes as far as the stack takes it. With [`Self::holds_input`], what a simulated world
    /// reads to tell whether the session rests.
    #[cfg(wz_round)]
    pub fn owes_write(&self) -> bool {
        self.live()
            .is_some_and(|held| held.0.transport.links.owes_write(&held.0.session.faces))
    }

    /// [`SessionDrive::read`] with its wait for input bounded by `most_ms` as well as by the
    /// config's ([`CoopConfig::idle_wait_ms`]), as in a build whose read steps its faces itself.
    #[cfg(wz_round)]
    fn read_within(&self, most_ms: u32) -> Result<(), SessionClosed> {
        // The wait comes first and holds nothing of the session, so what arrives during it is
        // read by this call and a publisher on another thread is not held up by it. Input the last
        // step left held makes it none, which it is then without the session taken to say so:
        // under a stream of batches each read takes the session once, for its step.
        // A read behind another's wait counts itself in under the session's lock, which the
        // hand-back it waits for is made under too. Without a read task the program's reads are
        // one at a time, so none is ever behind another.
        #[cfg(feature = "threads")]
        let mut seen = None;
        let mut wait = if self.input_held.swap(false, Ordering::Relaxed) {
            IdleWait::None
        } else {
            // Marked as a holder that holds no send, so a droppable publish that finds the session
            // held for the wait tries it again at once (`LinkRooms::for_held`): the mark is let go
            // before the session is.
            self.live().map_or(IdleWait::None, |mut core| {
                let _waiting = SendingOn::enter(&self.sending_on, Holder::Waiting);
                let wait = core.0.idle_wait(most_ms);
                #[cfg(feature = "threads")]
                if matches!(wait, IdleWait::Behind(_)) {
                    seen = Some(self.hand_back.enter());
                }
                wait
            })
        };
        #[cfg(test)]
        self.takes.wait(&wait);
        #[cfg(feature = "threads")]
        match (&wait, seen) {
            (IdleWait::Behind(ms), Some(seen)) => {
                self.hand_back.wait(seen, *ms);
            }
            _ => wait.wait(self.rooms.waits(), sleep_ms),
        }
        #[cfg(not(feature = "threads"))]
        wait.wait(self.rooms.waits(), sleep_ms);
        // One pass of the session's task reads what its link holds, a batch at a time, and does
        // what is due: `single` asks for one message, and a pass is the least this engine reads.
        let (mut stepped, mut jobs_due_ms) = self.step_after(wait);
        let mut handed = self.deliver();
        // A step that read part of what a link took from its stack moved nothing (`Stepped::Read`):
        // the read goes on with the rest, each part read once the callbacks of the one before
        // returned, until the step that reads the last of it moves the links and finds the jobs
        // due. One thread: the round took one record of what the links hold (`Round::has_room`),
        // so the read goes on as well while the links hold input and a step hands something out.
        while stepped == Stepped::Read
            || (!<CoopForm as ThreadForm>::OTHER_THREADS
                && handed
                && stepped != Stepped::Closed
                && self.input_held.load(Ordering::Relaxed))
        {
            let (next, due) = self.step_after(IdleWait::None);
            stepped = next;
            jobs_due_ms = jobs_due_ms.or(due);
            handed = self.deliver();
        }
        if let Some(started_ms) = jobs_due_ms {
            self.run_due_tickers(started_ms);
        }
        if stepped == Stepped::Closed {
            Err(SessionClosed)
        } else {
            Ok(())
        }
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
        if core.0.key_set.is_some() {
            return false;
        }
        core.0.key_set = Some(catalogue);
        true
    }

    /// The session `engine` holds as the C handle's drive: one of the engine's holders, so the
    /// open makes nothing more for it.
    pub fn into_drive(engine: EngineHold<Self>) -> CoopDrive<L, C> {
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
pub struct CoopDrive<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> {
    engine: EngineHold<CoopEngine<L, C>>,
    handle_place: Option<HandlePlace>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> CoopDrive<L, C> {
    /// The engine the session's entities keep.
    pub fn engine(&self) -> EngineHold<CoopEngine<L, C>> {
        self.engine.clone()
    }

    /// The engine, borrowed for the length of one call.
    pub fn engine_ref(&self) -> &CoopEngine<L, C> {
        &self.engine
    }

    /// The session's own hold of the engine, borrowed for the length of one call: a caller that
    /// keeps the engine clones it where it keeps it, and one that only reaches it counts nothing.
    pub fn engine_hold(&self) -> &EngineHold<CoopEngine<L, C>> {
        &self.engine
    }

    /// The place the session's arena lent the ABI's handle (`open_made_in`'s `handle`), `None`
    /// for a session opened without one. It stands while the engine does.
    pub fn handle_place(&self) -> Option<HandlePlace> {
        self.handle_place
    }

    /// The session's own zid, zero-padded to 16 bytes ([`SessionEngine::zid`]).
    pub fn zid(&self) -> [u8; 16] {
        SessionEngine::zid(self.engine_ref())
    }

    /// [`SessionDrive::close`].
    pub fn close(&self) {
        SessionDrive::close(self.engine_ref())
    }

    /// [`SessionDrive::is_closed`].
    pub fn is_closed(&self) -> bool {
        SessionDrive::is_closed(self.engine_ref())
    }

    /// [`SessionDrive::start_read_task`].
    pub fn start_read_task(&self) -> Result<(), ReadTaskStartRefused> {
        SessionDrive::start_read_task(self.engine_ref())
    }

    /// [`SessionDrive::stop_read_task`].
    pub fn stop_read_task(&self) -> Result<(), CalledFromReadTask> {
        SessionDrive::stop_read_task(self.engine_ref())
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

    /// [`CoopEngine::arm_program_reader`].
    #[cfg(feature = "threads")]
    pub fn arm_program_read_task(&self) -> Result<(), ProgramTaskRefused> {
        self.engine_ref().arm_program_reader()
    }

    /// [`CoopEngine::run_program_reader`].
    #[cfg(feature = "threads")]
    pub fn run_program_read_task(&self) -> Result<(), ProgramTaskRefused> {
        self.engine_ref().run_program_reader()
    }

    /// [`CoopEngine::cancel_program_reader`].
    #[cfg(feature = "threads")]
    pub fn cancel_program_read_task(&self) -> Result<(), ProgramTaskRefused> {
        self.engine_ref().cancel_program_reader()
    }

    /// [`SessionDrive::read_task_is_running`].
    pub fn read_task_is_running(&self) -> bool {
        SessionDrive::read_task_is_running(self.engine_ref())
    }

    /// [`SessionDrive::read`].
    pub fn read(&self, single: bool) -> Result<(), SessionClosed> {
        SessionDrive::read(self.engine_ref(), single)
    }

    /// [`SessionDrive::send_keep_alive`].
    pub fn send_keep_alive(&self) -> Result<(), SessionClosed> {
        SessionDrive::send_keep_alive(self.engine_ref())
    }

    /// [`SessionDrive::spin_once`].
    pub fn spin_once(&self) -> bool {
        SessionDrive::spin_once(self.engine_ref())
    }

    /// [`SessionDrive::step_once`].
    pub fn step_once(&self, most_ms: u32) -> Result<(), StepRefused> {
        SessionDrive::step_once(self.engine_ref(), most_ms)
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
        SessionDrive::hold_transmit(self.engine_ref(), hold, most_ms)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> Drop for CoopDrive<L, C> {
    /// The C program let go of its session (zenoh-pico's `z_session_drop`), which closes it: the
    /// read task, which holds the engine too, is stopped and joined, and an entity declared on the
    /// session that outlives it finds it closed.
    fn drop(&mut self) {
        SessionDrive::close(self.engine_ref());
    }
}

/// What the builders of [`IpLinks`](wz_runtime_coop::ip_stack::IpLinks) turn links into: the links
/// `with_tls` makes over a secure channel `S`, those `with_groups` makes joining groups by `J`,
/// and those `waited_by_owner` makes, whose owner waits for their input. An ABI names with it the
/// links it opens its sessions over, and so the engine's type, whatever its build adds to the
/// host's.
pub trait ComposedLinks {
    /// The links `with_tls` makes.
    type WithTls<S>;
    /// The links `with_groups` makes.
    type WithGroups<J>;
    /// The links `waited_by_owner` makes.
    type WaitedByOwner;
    /// The links `closed` makes, which their sessions read as the one type they are: what an ABI
    /// names where its build adds no links of its own beside these. Where the engine joins groups
    /// the set is closed over the group's driver too, as the one kind the engine adds
    /// (`CoopLinks::hold_group`), so a group's stage sends through the links' own type.
    type Closed;
    /// The links `closed` makes where the build wraps them in stacks of its own that add the kinds
    /// `K` (`wz_runtime_coop::ip_link::Kinds`, of WebSocket, serial and unixpipe links): each link
    /// a wrapping stack makes is placed as a variant of the same one type, so the sessions read
    /// every link of the build with no table between. [`Self::Closed`] is these over no kind.
    type ClosedOver<K>;
}

impl<U, D, L, G, N: wz_runtime_coop::link_cells::CountKind, W, F> ComposedLinks
    for wz_runtime_coop::ip_stack::IpLinks<U, D, L, G, N, W, F>
where
    G: wz_runtime_coop::group_transport::GroupJoiner,
{
    type WithTls<S> = wz_runtime_coop::ip_stack::IpLinks<U, D, S, G, N, W, F>;
    type WithGroups<J> = wz_runtime_coop::ip_stack::IpLinks<U, D, L, J, N, W, F>;
    type WaitedByOwner = wz_runtime_coop::ip_stack::IpLinks<
        U,
        D,
        L,
        G,
        N,
        wz_runtime_coop::session_drive::WaitedByOwner,
        F,
    >;
    type Closed = <Self as ComposedLinks>::ClosedOver<wz_runtime_coop::ip_link::NoKinds>;
    #[cfg(not(feature = "group"))]
    type ClosedOver<K> = wz_runtime_coop::ip_stack::IpLinks<
        U,
        D,
        L,
        G,
        N,
        W,
        wz_runtime_coop::ip_link::ClosedSet<wz_runtime_coop::ip_link::NoLink, K>,
    >;
    #[cfg(feature = "group")]
    type ClosedOver<K> = wz_runtime_coop::ip_stack::IpLinks<
        U,
        D,
        L,
        G,
        N,
        W,
        wz_runtime_coop::ip_link::ClosedSet<
            group::FaceDriver<<G as wz_runtime_coop::group_transport::GroupJoiner>::Transport>,
            K,
        >,
    >;
}

#[cfg(all(feature = "queryable", wz_round))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>
    crate::round::AnswersQueries<crate::calls::CoopCalls> for CoopEngine<L, C>
{
    fn answer_query(&self, call: &QueryableCall, query: &dyn QueryView, generation: u64) {
        self.run_queryable(call, query, generation);
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> Drop for CoopEngine<L, C> {
    fn drop(&mut self) {
        // No handle reaches the engine once its last holder let go: its row is vacated before its
        // place is given back, which a session never closed has not done yet.
        #[cfg(any(feature = "engine-rows", test))]
        self.reach.clear();
        // The one link's session holds handles of the state's cells: it goes first (`direct`).
        #[cfg(not(wz_round))]
        for face in self.direct.made_mut() {
            face.let_go_owned();
        }
        // The round names this engine to answer its queries: no longer, before anything of the
        // engine goes (`Round::answer_queries_with`).
        #[cfg(all(feature = "queryable", wz_round))]
        self.samples.answer_no_queries();
        // The last handle is gone, so no read task holds one: it has stopped, or is about to
        // drop the handle it held. A session never closed is closed now; a closed one has no
        // link left to end.
        self.core.dropping().end_links();
        // The kept publishes' places lie in the session's arena where it lends them, which the
        // state's drop gives back: they are given back first.
        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
        lock(&self.handed).clear();
        // The round's tables lie in the session's arena, which the state's drop gives back: they
        // are let go of first, with the callbacks their records owe, each call ended before the
        // row it reads is dropped with the tables.
        #[cfg(wz_round)]
        // SAFETY: the last handle is gone, so no delivery runs or starts.
        unsafe {
            self.samples.let_go()
        };
        // The held Finals' rows lie in the arena too; the round's calls were ended above.
        #[cfg(feature = "queryable")]
        self.plane.let_go();
        // No task of the session outlives it, though a handle of its set is kept past it (by one
        // of its own tasks, say): each goes here, before `Core`'s fields, what its tasks borrow
        // among them, as the set's last handle would drop them.
        self.core.dropping().local.drop_tasks();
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
        let word = Arc::new(Word::default());
        let moves: ClockMovesWord = word.clone();
        let wake = PosixWaits.wake().expect("the host makes a wake");
        moves.watch(wake.waker.clone());
        let (most, beside) = wake_beside(5_000, true, Some(&wake));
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
            wake_beside(9, true, Some(&wake)),
            (9, Some(LinkWait::input(wake.on)))
        );
        assert_eq!(wake_beside(9, true, None), (1, None), "no wake");
        assert_eq!(
            wake_beside(7, false, Some(&wake)),
            (7, Some(LinkWait::input(wake.on))),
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
    use super::{counts_own, entity_row, plane_of, row_id, row_id_of, row_of};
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
        let id = row_id(handle);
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
        assert_ne!(word.bits(), row_id(handle));
        assert_eq!(u64::from(row_id_of(word)), row_id(handle));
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

#[cfg(all(test, feature = "std", feature = "threads"))]
mod hand_back_tests {
    use super::{lock, HandBack};
    use core::ptr::NonNull;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// A hand-back made where it stays, as the engine makes its own.
    fn made() -> Arc<HandBack> {
        let mut place = Arc::<HandBack>::new_uninit();
        let at =
            NonNull::from(Arc::get_mut(&mut place).expect("the one holder")).cast::<HandBack>();
        // SAFETY: `at` is the place the Arc holds, aligned for a `HandBack` and holding none,
        // which the Arc does not move; every field is written before it is read as made.
        unsafe {
            HandBack::init_at(at);
            place.assume_init()
        }
    }

    /// A read waiting for another read's buffer wakes when the buffer is handed back, well
    /// before its bound, and is counted out after. Turned red by a hand-back that wakes no one,
    /// which leaves a read task asleep for its whole bound behind a program's read.
    #[test]
    fn a_read_waiting_for_the_buffer_wakes_when_it_is_handed_back() {
        let back = made();
        let seen = back.enter();
        let handing = {
            let back = back.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                back.handed_back();
            })
        };
        let started = Instant::now();
        back.wait(seen, 5_000);
        let took = started.elapsed();
        handing
            .join()
            .expect("the thread that hands the buffer back");
        assert!(
            took < Duration::from_millis(2_500),
            "the read slept out its bound ({took:?})"
        );
        assert_eq!(back.behind.load(core::sync::atomic::Ordering::SeqCst), 0);
    }

    /// A hand-back made after a read counted itself in and before its wait began ends that wait
    /// at once. Turned red by a wait that looks for a notification alone, which this one missed.
    #[test]
    fn a_hand_back_before_the_wait_begins_ends_it_at_once() {
        let back = made();
        let seen = back.enter();
        back.handed_back();
        let started = Instant::now();
        back.wait(seen, 5_000);
        assert!(started.elapsed() < Duration::from_millis(2_500));
    }

    /// A hand-back with no read waiting takes no lock and moves no count. Turned red by one
    /// that counts a hand-back no read waits for.
    #[test]
    fn a_hand_back_with_no_read_waiting_counts_nothing() {
        let back = made();
        back.handed_back();
        assert_eq!(*lock(&back.handed), 0);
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
            #[cfg(any(wz_interest_answer, feature = "listen", feature = "link-facts"))]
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

    /// Where the record holds the link's session, facts stand while that session is established
    /// as they are read, with no mark made by a pass of the links. Turned red by a
    /// `standing_while` that reads past a session that is no longer established (`Face::facts`
    /// would then stand a face whose session a pass ended), or past `ended`.
    #[cfg(wz_round)]
    #[test]
    fn facts_stand_while_their_session_is_established() {
        let mut up = facts(4, 1);
        assert!(
            up.standing_while(true).is_some(),
            "CONTROL: an established session"
        );
        assert!(
            up.standing_while(false).is_none(),
            "a session no longer established"
        );
        up.ended = true;
        assert!(up.standing_while(true).is_none(), "a session seen to end");
    }
}

#[cfg(all(test, not(wz_round)))]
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

#[cfg(test)]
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
mod session_turns_tests {
    use super::*;
    use core::mem::MaybeUninit;
    use std::boxed::Box;
    use std::time::{Duration, Instant};
    use std::vec::Vec;

    /// A lock of the test's own with the turns its waiting takes keep, as the session's lock keeps
    /// them, its value the order the takes came in.
    type Turned = InTurns<Mutex<Vec<&'static str>>>;

    /// Turns no take waits in, over a lock nobody holds, made where they stay for the test.
    fn turned() -> &'static Turned {
        let place: &'static mut MaybeUninit<Turned> = Box::leak(Box::new(MaybeUninit::uninit()));
        let at = place.as_mut_ptr();
        // SAFETY: `at` is a leaked place of a `Turned`, written field by field once here and
        // never moved.
        unsafe {
            SessionTurns::init_at(NonNull::new_unchecked(addr_of_mut!((*at).turns)));
            addr_of_mut!((*at).lock).write(Mutex::new(Vec::new()));
            place.assume_init_ref()
        }
    }

    /// A hold of `turned`'s lock, taken as the session's lock is (`CoreLock::lock`).
    fn take(turned: &'static Turned) -> MutexGuard<'static, Vec<&'static str>> {
        turned.take()
    }

    /// A take that found the lock held and waits for it is not passed by a take after it: the
    /// thread that held the lock and takes it again at once, as a loop of puts takes the session,
    /// takes it after the waiter, every time. The CONTROL is the waiter counted as waiting before
    /// the holder lets go. Turned red by takes that keep no turns, where the holder's next take,
    /// made while the thread its release woke is not yet running, takes the lock first and a read
    /// waits for as long as the loop of puts runs.
    #[test]
    fn a_take_that_waits_is_not_passed_by_the_holders_next_take() {
        for _ in 0..100 {
            let turned = turned();
            let held = take(turned);
            let waiter = std::thread::spawn(move || take(turned).push("waiter"));
            let started = Instant::now();
            while turned.turns.waiting.load(Ordering::SeqCst) == 0 {
                assert!(
                    started.elapsed() < Duration::from_secs(5),
                    "CONTROL: the waiter is counted as waiting"
                );
                std::thread::yield_now();
            }
            drop(held);
            take(turned).push("holder");
            waiter.join().expect("the waiter ran");
            assert_eq!(*take(turned), ["waiter", "holder"]);
            assert_eq!(
                turned.turns.waiting.load(Ordering::SeqCst),
                0,
                "every turn was passed on"
            );
        }
    }

    /// A take made as one call ([`InTurns::take_called`], the take of a site off a message's path)
    /// keeps the turns a take in line keeps: a waiter that takes the lock that way is not passed by
    /// the holder's next take made that way. The CONTROL is the waiter counted as waiting before the
    /// holder lets go. Turned red by a take as one call that tries the lock past a waiting take.
    #[test]
    fn a_take_as_one_call_waits_its_turn_as_a_take_in_line_does() {
        for _ in 0..20 {
            let turned = turned();
            let held = turned.take_called();
            let waiter = std::thread::spawn(move || turned.take_called().push("waiter"));
            let started = Instant::now();
            while turned.turns.waiting.load(Ordering::SeqCst) == 0 {
                assert!(
                    started.elapsed() < Duration::from_secs(5),
                    "CONTROL: the waiter is counted as waiting"
                );
                std::thread::yield_now();
            }
            drop(held);
            turned.take_called().push("holder");
            waiter.join().expect("the waiter ran");
            assert_eq!(*take(turned), ["waiter", "holder"]);
        }
    }

    /// A try while a take waits for its turn takes nothing, though the lock is free: the try would
    /// be the take that passes it. Turned red by a try that takes a free lock past a waiting take.
    #[test]
    fn a_try_does_not_pass_a_waiting_take() {
        let turned = turned();
        assert!(
            turned.try_take().is_some(),
            "CONTROL: a free lock nobody waits for is taken by a try"
        );
        turned.turns.waiting.store(1, Ordering::SeqCst);
        assert!(turned.try_take().is_none());
        turned.turns.waiting.store(0, Ordering::SeqCst);
    }
}
