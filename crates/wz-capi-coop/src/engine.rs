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
use crate::form::{LinkCount, LockForm, SessionLock, SharedCount, StateGuard, StateLock};
#[cfg(wz_round)]
use crate::round::RoundGate;
#[cfg(wz_round)]
use crate::round::{Round, RoundCounts};
use crate::RowPolicy;
use wz_runtime_coop::kept::Shared;
use wz_runtime_coop::kept::SharedClaim;
#[cfg(all(
    not(wz_round),
    any(feature = "listen", feature = "group"),
    not(wz_on_use)
))]
use wz_session_core::bounded::Arena;
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::KeyUnkept;
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::TableLender;
use wz_session_core::bounded::{KeyBacking, LendRefused};
use wz_session_core::caps;
use wz_session_core::face_table::FaceKind;
#[cfg(all(feature = "liveliness", wz_round))]
use wz_session_core::key_arena::KeyRef;
#[cfg(not(wz_on_use))]
use wz_session_core::key_arena::{KeySpace, KeysLocked};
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
use wz_session_core::session_state::{MatchingRead, SessionParts};
use wz_session_core::session_tables::{
    kind, DeclaredRow, DeclaredTable, EntityAsk, FilterInterest, InterestKind, InterestName,
    KeyexprHandle, KeyexprRef, MatchingListenerHandle, Plane, Refused, Retracting, Retraction,
    RowCallbacks, RowKey, SessionTables, WatchedRow, Watching, WriteFilterHandle,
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
    FilteredPut, HoldRefused, KeyAnchor, KeyHold, KeyView, MatchId, MatchingSink, PeerIdentity,
    PlaceLender, ReadTaskStartRefused, SessionClosed, SessionDrive, SessionEngine, StepRefused,
    SubscriberSink, WireKey,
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
    LinkSupervisor, NoRowsLent, RowsLent, WaitRoom, WaitedFaces, DIAL_LOOK_MS,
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
#[cfg(any(feature = "time-base", feature = "threads"))]
use wz_runtime_coop::session_drive::LinkWait;
#[cfg(any(feature = "time-base", feature = "threads"))]
use wz_runtime_coop::session_drive::StackWake;
use wz_runtime_coop::session_drive::{
    DynLink, DynSink, OpenedLink, SessionDatagramLink, SessionLinks, SessionRole, SharedPump,
};
use wz_runtime_coop::session_drive::{LinkWaits, WaitOn};
use wz_runtime_coop::session_runtime::{SessionEntropy, SessionHandle};
use wz_runtime_coop::sync::Lend;
use wz_runtime_coop::sync::{HoldRank, RankHeld};
// The cell a link's actions are placed in with their two halves, which the end of a link that runs
// as a task owns (`RoundOwners`) whatever the tables' policy, and which the arena lays out where
// it holds the links' cells.
#[cfg(wz_round)]
use wz_runtime_coop::transport::ActionsCell;
#[cfg(wz_round)]
use wz_runtime_coop::transport::OpenedAs;
pub use wz_runtime_coop::transport::{EndpointAt, EndpointRefusal, Refusal};
use wz_runtime_coop::transport::{
    LinkCalls, TransportFaces, TransportRefusal, TransportSession, WireMaking,
};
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
#[cfg(wz_round)]
use wz_session_core::link_life::FaceIo;
#[cfg(any(wz_round, feature = "connectivity"))]
use wz_session_core::link_life::LinkInput;
#[cfg(wz_round)]
use wz_session_core::link_life::{Effects, LinkPhase, Refused as HandshakeRefusal, SessionEnded};
use wz_session_core::link_life::{FaceLives, LinkRole, LinkTimes, UnicastLink};
use wz_session_core::locality::Locality;

use crate::open_source::{Counted, EndpointList, OpenInput, OpenSource};
use wz_runtime_coop::locator_text::parse_listen_locator;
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
// The seat of the session's one reader, which holds the buffer its waits are gathered in.
mod seat;
// The reads of several threads that lead and follow each other on that seat.
#[cfg(wz_leaders)]
mod leader_seat;
// An operation's sends decided under the session's lock and written after it.
#[cfg(wz_plans)]
mod plan;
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
#[cfg(not(wz_on_use))]
use crate::region::RegionField;
#[cfg(not(wz_on_use))]
use crate::region::{RegionBlock, StateRegion};
use filter_scope::{FilterMatch, Reach};
#[cfg(not(wz_on_use))]
pub(crate) use registry::placed::{RegistryRegion, REGISTRY_REGION_LINES};
// The values the state owns and its tasks reach by handles, as fields of the region.
mod state_places;
#[cfg(wz_face_spans)]
pub(crate) use registry::set_peer_bytes;
#[cfg(feature = "group")]
use registry::FacePeerRows;
#[cfg(wz_round)]
use registry::Registered;
#[cfg(all(feature = "group", wz_face_spans))]
pub(crate) use registry::FACE_PEER_ROW_BYTES;
#[cfg(feature = "local-queryable")]
use registry::LOCAL_FACE;
// The face table's trait: how a dispatch, a get's legs and a link's tables reach each face's row.
use registry::FaceSets;
use registry::{App, AppHold, Dispatch, FaceId, FaceTable, HeldFace, Peers, DIAL_FACE};
#[cfg(feature = "queryable")]
use state_places::PlacedTables;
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
#[cfg(not(wz_on_use))]
type StateLayout<Rec> = StateRegion<Rec>;
/// See the form of a build without `tables-on-use`.
#[cfg(wz_on_use)]
type StateLayout<Rec> = OwnState<Rec>;
/// What holds that state and drops it in place after every owner written in it: the region's
/// block, whose memory its arena gives back, or the state's own allocation, which it gives back.
#[cfg(not(wz_on_use))]
type StateHold<Rec> = RegionBlock<StateRegion<Rec>>;
/// See the form of a build without `tables-on-use`.
#[cfg(wz_on_use)]
type StateHold<Rec> = OwnBlock<OwnState<Rec>>;

/// How the session's state holds its application's half: by value where the open lent its tables
/// from the arena or where they take their memory at their first row, or by the handle of the field
/// of the session's region the build laid it out in (`crate::region`), which drops it in place.
#[cfg(wz_on_use)]
type AppStore = AppHold;
#[cfg(not(wz_on_use))]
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
use wz_session_core::keyexpr_canon::outbound_key_gate;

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
    wz_capi_port::{DeclPlane, DeclWatchId, DeclWatchSink},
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
#[cfg(any(feature = "time-base", feature = "threads"))]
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
    /// The buffer a read's waits are gathered in, reserved at the open: the reader's seat's.
    room: WaitRoom,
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
    /// The session's gets' part, which its state holds by value: the read of its own queryables'
    /// replies.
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
    // The registry and the key arena lie in the region the build lays out, the head of the one
    // block the open reserves, zeroed, the arena of what it sizes at run time after it: the
    // session's tables are the region's fields, placed over their rows by one walk.
    #[cfg(not(wz_on_use))]
    let (mut arena, state) = SessionArena::reserve_after::<StateRegion<Rec>, _>(plan, memory)?;
    // SAFETY: the head is a zeroed `StateRegion` this open alone reaches; the arena gives the
    // block back only after its last holder, and the region's block is dropped before the arena
    // wherever both are held (here, being made after it, then `SessionLent` and `Core`, whose
    // arena is their last field).
    #[cfg(not(wz_on_use))]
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
    // Where the tables take their memory on use the ABI's places are laid out in no row: each is
    // an allocation of its own, taken as it is claimed or lent, the handle's at the open.
    #[cfg(wz_on_use)]
    let places = EntityPlaces::counted(plan.places(), plan.entities());
    #[cfg(not(wz_on_use))]
    lend.finish().map_err(ArenaRefused::Lend)?;
    // SAFETY: the block is a zeroed state (`StateLayout`) this open alone reaches; it neither moves
    // nor goes back before the registry and every key of it are let go of, being held after them
    // by what this hands back and then by the session's state.
    let keys = unsafe { StateLayout::place(state.as_ptr(), resolve_limits(config)) };
    // The plane, the round, the step places, the queryables' plane and the plain tables' rows lie
    // in the region where the build fixes the session's shape, each in a field of it no other owner
    // reaches; where its tables take their memory on use, the same values lie in the session's own
    // state, and the plain tables and the round's take their rows at their first row instead.
    // SAFETY: the state was placed above, and nothing reaches its places' fields but this open,
    // which writes each once; the block is held after every owner written in it (`SessionLent`,
    // then `Core`), and neither moves nor goes back before them.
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
    #[cfg(any(wz_round, not(any(feature = "listen", feature = "group"))))]
    let router = chain_router(policy, &transport.reassembly);
    // SAFETY: as above, for the round's field and the field of its tables' rows.
    #[cfg(wz_round)]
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
    // SAFETY: as above, for the step places' fields.
    let steps = unsafe { StatePlaces::steps(region_places) };
    // The queries the session's queryables are asked wait for their callbacks here, and the
    // Finals of them are held here, in rows the plan counts.
    #[cfg(feature = "queryable")]
    let final_holds = query::FinalHolds::keeping(held_finals, query::Kept::over(kept_answers));
    // SAFETY: as above, for the queryables' field.
    #[cfg(feature = "queryable")]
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
            core::mem::size_of::<registry::FacePlace<Rec>>(),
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
    // A region of the dial role's face alone builds its one set over the rows the region keeps.
    // SAFETY: the region was written and placed by `StateRegion::place` above, its sets' rows are
    // reached by the sets alone, and `keys` is the region's key arena's.
    #[cfg(not(any(wz_on_use, wz_face_spans)))]
    let sets = unsafe {
        RegistryRegion::sets(
            StateRegion::registry_at(state.as_ptr()),
            keys,
            *resolve_limits(config),
        )
    };
    // SAFETY: the region was written and placed by `StateRegion::place` above, its places are
    // reached by the table alone, and the block is held after the table (`SessionLent`, then
    // `Core`).
    #[cfg(not(any(wz_on_use, wz_face_spans)))]
    let faces = unsafe { RegistryRegion::faces(StateRegion::registry_at(state.as_ptr()), sets) };
    let at = lent.as_mut_ptr();
    // The application's tables are the region's, placed above (`RegistryRegion`).
    // SAFETY: the region was written and placed by `StateRegion::place` above and nothing reaches
    // its application's half yet; the block is held after the handle (`SessionLent`, then `Core`).
    #[cfg(not(wz_on_use))]
    let app = unsafe {
        RegistryRegion::bind(
            StateRegion::registry_at(state.as_ptr()),
            resolve_limits(config),
            &plan.tables(),
        )
    };
    // The application's tables and the faces', made by value and counted from the rows the plan
    // counts for them, none taking a row before its first, their keys counted against the state's
    // budget; the session's one table set holds its tokens as rows, as above.
    #[cfg(wz_on_use)]
    let app = AppHold::counted(keys, plan.tables(), resolve_limits(config))?;
    let departed = registry::Departed::new();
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
        #[cfg(not(wz_face_spans))]
        addr_of_mut!((*at).faces).write(faces);
        // Where faces come and go the table is written where the lend keeps it, never in this
        // frame.
        #[cfg(wz_face_spans)]
        sets.write_face_table(
            NonNull::new_unchecked(addr_of_mut!((*at).faces)),
            #[cfg(feature = "group")]
            members,
        );
        addr_of_mut!((*at).app).write(app);
        addr_of_mut!((*at).departed).write(departed);
        addr_of_mut!((*at).decl_watches).write(decl_watches);
        addr_of_mut!((*at).delivery).write(delivery);
        addr_of_mut!((*at).gets).write(GetsStore::default());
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
    /// `DirectFace::word_due_us`).
    #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
    epoch_us: u64,
    /// The session's timers over its face rows: the bound of the rows' dues a read waits for in
    /// their place (`direct`'s `RowsTimers`).
    #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
    timers: direct::RowsTimers,
    /// The bound of the rows' link due words, lent with each word (`direct`'s `LinkTimers`).
    #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
    link_timers: direct::LinkTimers,
    /// The last mark an operation's hold of the faces was given (`direct`'s `next_mark`).
    #[cfg(wz_face_places)]
    hold_marks: core::sync::atomic::AtomicUsize,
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
    /// Whether a read waited in a group's receive since the groups' inputs were last named to a
    /// wait over the session's links again (`CoopEngine::rest_groups_on_their_input`): what a
    /// read that waits over those links owes first.
    #[cfg(all(not(wz_round), feature = "group"))]
    groups_rest_owed: AtomicBool,
    core: CoreLock<L, C>,
    /// The waits for room of the faces that are up, asked by a publish that may be dropped while
    /// another holds the session ([`Self::live_to_publish`]), how long it waits
    /// (`congestion_control/drop/wait_before_drop`), and whether the queue profile has it ask at
    /// all (`TxQueueConf::held_drop`). A handle of the rooms `core` owns, dropped after it.
    rooms: PlacedRef<LinkRooms<L::Waits>>,
    wait_before_drop_us: u64,
    held_drop: HeldDrop,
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
    /// The seat of the session's one reader ([`seat`]): the read task's for its run, a program's
    /// read's for one read, the open's for its handshake's turns. A read that finds it taken reads
    /// nothing. Its mark lies in the session's state, under the session's lock (`EngineHalf::seat`).
    seat: seat::ReaderSeat<ReaderOwn>,
    /// The slots of the operations' plans, and the one wait object of the faces' writers
    /// ([`plan::PlanRoom`]), reserved at the open by the session's `PLAN_SLOTS`.
    #[cfg(wz_plans)]
    plans: plan::PlanRoom,
    /// The session's one wake (`EngineHalf::wake`), the one its reader's seat waits on, held here
    /// off the session's lock: a thread that causes the session work off that lock (a group's send
    /// that left the group due, `CoopEngine::group_sent`) rings it once it wrote the due, and so
    /// does the stop of the read task.
    #[cfg(feature = "threads")]
    reader_wake: Option<core::task::Waker>,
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
    /// lock to look for one. Without the round the producer that read the change hands it out
    /// itself (`Self::tell_matching`), and no word is kept.
    #[cfg(wz_round)]
    matching_owed: AtomicBool,
    /// The queries waiting for their callbacks and the Finals held for them (`query`).
    #[cfg(feature = "queryable")]
    plane: PlacedRef<QueryPlane>,
    /// Whether a get its answer or its deadline ended may be still to hand out, written under the
    /// session's lock where the tables said so (`SessionTables::owes_ended_get`): a delivery of
    /// the round that reads it clear takes no lock to look for one. Without the round the hold that
    /// ended a get hands it out itself (`Self::end_gets`), and no word is kept.
    #[cfg(all(feature = "query", wz_round))]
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

/// What the session's one reader owns while it reads ([`seat::ReaderSeat`]): the buffer its waits
/// are gathered in, and, where the read steps each face itself, what its last pass left (`direct`).
#[cfg(wz_round)]
type ReaderOwn = WaitRoom;
/// What the session's one reader owns while it reads ([`seat::ReaderSeat`]): the buffer its waits
/// are gathered in, and, where the read steps each face itself, what its last pass left (`direct`).
#[cfg(not(wz_round))]
type ReaderOwn = direct::ReaderOwn;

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
    /// The turns of a group's row a read or the open made through the one turn of a row, each a
    /// look at the group and a step of its session where it runs (`direct`).
    #[cfg(all(not(wz_round), feature = "group"))]
    pub(crate) group_row_turns: core::sync::atomic::AtomicUsize,
    /// The units the walks of a group's steps took, each a datagram of a member the face's walk
    /// read through the group's reads (`direct`).
    #[cfg(all(not(wz_round), feature = "group"))]
    pub(crate) group_walk_units: core::sync::atomic::AtomicUsize,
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
    /// The turns of a face whose look made a turn of its replay (`direct`).
    #[cfg(not(wz_round))]
    pub(crate) replay_holds: core::sync::atomic::AtomicUsize,
    /// The first legs of plans written to a face, in the order written, each the face's place and
    /// the ticket the decision took of it (`direct`'s `CoopEngine::write_leg_on`), in words of
    /// their own, so the record takes no memory of the heap that a test of an answer counts.
    #[cfg(wz_plans)]
    pub(crate) legs_written: [core::sync::atomic::AtomicU64; 32],
    /// How many legs were written (`Self::legs_written`).
    #[cfg(wz_plans)]
    pub(crate) legs_counted: core::sync::atomic::AtomicUsize,
    /// The legs of a plan found at their write on a link the face holds no more, or on no link,
    /// and so written to no link: the face's next link is told by its replay.
    #[cfg(wz_plans)]
    pub(crate) legs_off_link: core::sync::atomic::AtomicUsize,
    /// The place, counted from one, of the face whose link a test has refuse the operation's own
    /// message at a plan's write, the face keeping its link (`CoopEngine::write_leg_on`); zero for
    /// none.
    #[cfg(wz_plans)]
    pub(crate) refuse_own_at: core::sync::atomic::AtomicUsize,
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
    #[cfg(all(feature = "threads", not(wz_round)))]
    pub(crate) readers_inside: core::sync::atomic::AtomicUsize,
    /// The most readers [`Self::readers_inside`] ever counted at once.
    #[cfg(all(feature = "threads", not(wz_round)))]
    pub(crate) readers_most: core::sync::atomic::AtomicUsize,
    /// The reads that found the reader's seat taken for their whole bound and read nothing
    /// (`direct`): where reads lead and follow each other, a follower whose bound ended first.
    #[cfg(all(feature = "threads", not(wz_round)))]
    pub(crate) seat_refusals: core::sync::atomic::AtomicUsize,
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
    /// The reads of the read task that ended where a wait on the kept set spent the session's
    /// wait bound with nothing found and nothing due by then (`direct`,
    /// `CoopEngine::pass_on_kept`).
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(crate) bound_ends: core::sync::atomic::AtomicUsize,
    /// The session's clock, in microseconds, at the last service of its bookkeeping by its own
    /// entry (`direct`, `CoopEngine::serve_session`).
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(crate) served_at_us: core::sync::atomic::AtomicU64,
    /// The faces a read stepped with no look (`direct`, `CoopEngine::row_turn`).
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(crate) quiet_steps: core::sync::atomic::AtomicUsize,
    /// The passes of the read task the kept set served with no walk of the rows (`direct`,
    /// `CoopEngine::kept_turn`).
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(crate) kept_turns: core::sync::atomic::AtomicUsize,
    /// The rows a pass of the pump walked to turn (`direct`, `CoopEngine::face_pass`).
    #[cfg(not(wz_round))]
    pub(crate) face_passes: core::sync::atomic::AtomicUsize,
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
    /// The waits a pass of the pump gathered under the session's lock (`direct`,
    /// `CoopEngine::pump_wait`).
    #[cfg(not(wz_round))]
    pub(crate) pass_gathers: core::sync::atomic::AtomicUsize,
    /// The readings of the faces' dues a pass of the pump made for its wait (`direct`,
    /// `CoopEngine::pass_wait_due`).
    #[cfg(not(wz_round))]
    pub(crate) pass_wait_dues: core::sync::atomic::AtomicUsize,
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
            IdleWait::Input { ms, .. } | IdleWait::Sleep(ms) => *ms,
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
    /// stay, as the reader's seat makes its own (`seat::ReaderSeat::init_at`).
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
    /// The condition paired with the session's lock: a reader that must read waits on it for the
    /// reader's seat (`seat::SeatMonitor`), and the hold that frees the seat, or ends what the
    /// reader waits for, tells it before the lock is let go.
    #[cfg(feature = "threads")]
    changed: os::Condvar,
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
/// Beside the lock, where a read task reads the faces on the kept set of its waits, the session's
/// own due (`direct::SessionDue`): one word as a face row's due is, which every hold writes as it
/// lets go and the read task reads with nothing of the session held.
struct CoreLock<L: CoopLinks + 'static, C: ClockSource + 'static>(
    InTurns<StateLock<Confined<Core<L, C>>>>,
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    direct::SessionDue<L, C>,
);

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
            core::ptr::addr_of_mut!((*at.as_ptr()).1).write(due);
            #[cfg(feature = "threads")]
            SessionTurns::init_at(NonNull::new_unchecked(core::ptr::addr_of_mut!(
                (*at.as_ptr()).0.turns
            )));
            #[cfg(feature = "threads")]
            os::condvar_in(NonNull::new_unchecked(core::ptr::addr_of_mut!(
                (*at.as_ptr()).0.changed
            )));
            let cell = <CoopForm as LockForm>::init_lock_at(NonNull::new_unchecked(
                core::ptr::addr_of_mut!((*at.as_ptr()).0.lock),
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
    ///
    /// Out of line where threads take the lock: inlined, each site held the hold's mark, rank and
    /// guard as well as the take. On one thread the flag's take is smaller than a call.
    #[cfg_attr(feature = "threads", inline(never))]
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
        let rank = crate::form::rank_waited(HoldRank::Session).naming(self);
        CoreGuard::taken(
            take(&self.0),
            held,
            rank,
            #[cfg(all(
                not(wz_round),
                feature = "threads",
                any(feature = "listen", feature = "group")
            ))]
            &self.1,
        )
    }

    fn try_lock(&self) -> Option<CoreGuard<'_, L, C>> {
        #[cfg(feature = "threads")]
        let guard = self.0.try_take()?;
        #[cfg(not(feature = "threads"))]
        let guard = <CoopForm as LockForm>::try_lock(&self.0.lock)?;
        let held = wz_platform::sync::SessionHeld::enter(core::ptr::from_ref(self).cast());
        Some(CoreGuard::taken(
            guard,
            held,
            crate::form::rank_tried(HoldRank::Session).naming(self),
            #[cfg(all(
                not(wz_round),
                feature = "threads",
                any(feature = "listen", feature = "group")
            ))]
            &self.1,
        ))
    }

    /// The state with no lock, the engine being let go of: the key arena is its owner's alone for
    /// the rest of the engine's drop, which drops every row that keeps a key on whichever thread
    /// let go of the engine last. The only reference to the lock keeps every other thread out as
    /// a hold of it does, so the state handed back names the lock held, as a take of it names it,
    /// to the lockset check of the values taken through it.
    fn dropping(&mut self) -> Dropping<'_, L, C> {
        let rank = crate::form::rank_tried(HoldRank::Session).naming(&*self);
        let core = &mut <CoopForm as LockForm>::get_mut(&mut self.0.lock).0;
        core.session.keys.owner_alone();
        Dropping { core, _rank: rank }
    }
}

/// The session's state reached through the only reference to its lock ([`CoreLock::dropping`]),
/// the lock marked held on the calling thread for as long as it is kept.
struct Dropping<'a, L: CoopLinks + 'static, C: ClockSource + 'static> {
    core: &'a mut Core<L, C>,
    _rank: RankHeld,
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> Deref for Dropping<'_, L, C> {
    type Target = Core<L, C>;

    fn deref(&self) -> &Core<L, C> {
        self.core
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> DerefMut for Dropping<'_, L, C> {
    fn deref_mut(&mut self) -> &mut Core<L, C> {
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

/// The session's lock as the reader's seat takes it: its mark is a field of the session's state,
/// and a wait for it is a wait on the condition paired with the lock.
impl<L: CoopLinks + 'static, C: ClockSource + 'static> seat::SeatMonitor for CoreLock<L, C> {
    type Held<'a>
        = SeatHeld<'a, L, C>
    where
        Self: 'a;

    fn hold(&self) -> SeatHeld<'_, L, C> {
        SeatHeld(self.lock_called())
    }

    #[cfg(feature = "threads")]
    fn wait<'a>(&'a self, held: SeatHeld<'a, L, C>) -> SeatHeld<'a, L, C> {
        SeatHeld(held.0.wait(&self.0.changed))
    }

    #[cfg(feature = "threads")]
    fn tell(&self, _held: &SeatHeld<'_, L, C>) {
        self.0.changed.notify_all();
    }
}

/// A hold of [`CoreLock`] as the reader's seat takes it, which reaches the seat's mark.
struct SeatHeld<'a, L: CoopLinks + 'static, C: ClockSource + 'static>(CoreGuard<'a, L, C>);

impl<L: CoopLinks + 'static, C: ClockSource + 'static> Deref for SeatHeld<'_, L, C> {
    type Target = seat::SeatMark;

    fn deref(&self) -> &seat::SeatMark {
        &self.0 .0.engine.seat
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> DerefMut for SeatHeld<'_, L, C> {
    fn deref_mut(&mut self) -> &mut seat::SeatMark {
        &mut self.0 .0.engine.seat
    }
}

/// A hold of [`CoreLock`]: the key arena is marked held from its taking to its drop.
struct CoreGuard<'a, L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// Let go of in the hold's own drop, so the release of the lock is in that one body.
    guard: core::mem::ManuallyDrop<StateGuard<'a, Confined<Core<L, C>>>>,
    // The thread's mark of the hold, which a debug build reads: a second take of this lock on
    // this thread, or a C ABI's place given back under it, fails there instead of waiting.
    _held: wz_platform::sync::SessionHeld,
    // The last of the session's locks (`HoldRank::Session`): a read waits for it inside its face's
    // slot and its lend of the face's place, so under it a face's slot and place are only tried,
    // never waited on, and the mark fails a debug build on such a wait.
    _rank: RankHeld,
    /// The session's due the hold writes as it lets go.
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    due: &'a direct::SessionDue<L, C>,
}

impl<'a, L: CoopLinks + 'static, C: ClockSource + 'static> CoreGuard<'a, L, C> {
    /// What a hold does before the lock is let go of, by its drop or by a wait: the session's due
    /// written, and the key arena marked let go.
    #[inline(always)]
    fn letting_go(&mut self) {
        // Written by every hold, whatever it changed: a word only some holds wrote would be stale
        // after the others, and a stale word skips a due. Written before the lock is let go of, so
        // a read of the word after a hold reads at least what that hold left.
        #[cfg(all(
            not(wz_round),
            feature = "threads",
            any(feature = "listen", feature = "group")
        ))]
        self.due.leave(&self.guard.0);
        self.guard.0.session.keys.owner_lock_released();
    }

    /// Let the lock go, wait on `changed` until told, and hold the lock again: the hold made
    /// again as a take makes it, its thread's marks kept across the wait.
    #[cfg(feature = "threads")]
    fn wait(self, changed: &os::Condvar) -> Self {
        let mut this = core::mem::ManuallyDrop::new(self);
        this.letting_go();
        // SAFETY: `this` is never dropped, so each field is read out of it once and owned here
        // alone; the guard goes to the wait, which hands it back holding the lock again.
        let (guard, held, rank) = unsafe {
            (
                core::mem::ManuallyDrop::into_inner(core::ptr::read(&this.guard)),
                core::ptr::read(&this._held),
                core::ptr::read(&this._rank),
            )
        };
        #[cfg(all(
            not(wz_round),
            feature = "threads",
            any(feature = "listen", feature = "group")
        ))]
        let due = this.due;
        Self::taken(
            changed.wait(guard),
            held,
            rank,
            #[cfg(all(
                not(wz_round),
                feature = "threads",
                any(feature = "listen", feature = "group")
            ))]
            due,
        )
    }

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
        #[cfg(all(
            not(wz_round),
            feature = "threads",
            any(feature = "listen", feature = "group")
        ))]
        due: &'a direct::SessionDue<L, C>,
    ) -> Self {
        guard.0.session.keys.owner_lock_taken();
        Self {
            guard: core::mem::ManuallyDrop::new(guard),
            _held: held,
            _rank: rank,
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
    // Out of line where the body marks the arena, in a debug build, or writes the session's due:
    // every hold of the session is let go through it, the lock's release with it. Elsewhere a
    // release build's body is the release alone, and a call to it would be all it saves.
    #[cfg_attr(
        any(
            debug_assertions,
            all(
                not(wz_round),
                feature = "threads",
                any(feature = "listen", feature = "group")
            )
        ),
        inline(never)
    )]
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
    /// What a wait for the face's room waits on, which only the held-conduit wait asks.
    #[cfg(feature = "tx-held-wait")]
    on: WaitOn,
    /// The table's mark when the face took the place.
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    since: u64,
    /// How many blocking publishes wait for the face's room with nothing of the session held
    /// (`LinkRooms::waiting`).
    #[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
    waiting: u16,
}

/// What a droppable publish that found the session held is told of the faces it would be sent
/// to, the faces that took no bytes named by their places in the table of rooms: what the face's
/// send value reads into what the publish does ([`face_send::Room::behind`]).
pub(crate) type Room = face_send::Room<DroppedOn>;

/// A blocking publish's wait for the room of one face with nothing of the session held
/// (`LinkRooms::waiting`), the face unmarked as it ends.
#[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
pub(crate) struct WaitingOn<'r, W: LinkWaits> {
    rooms: &'r LinkRooms<W>,
    at: usize,
    /// The mark of the face whose place was marked; `None` where no face held it.
    since: Option<u64>,
}

#[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
impl<W: LinkWaits> Drop for WaitingOn<'_, W> {
    fn drop(&mut self) {
        let Some(since) = self.since else {
            return;
        };
        if let Some(Some(place)) = lock(&self.rooms.rooms).held(self.at) {
            if place.since == since {
                place.waiting = place.waiting.saturating_sub(1);
            }
        }
    }
}

/// What a droppable send meets of the faces a blocking publish waits on for their room with
/// nothing of the session held (`LinkRooms::waiting`): each such face is answered as behind a
/// send that holds it (`LinkRooms::for_held`). Pico's profile drops the send on it at once and
/// tells the caller, as pico's put fails when the transmit lock a blocking put holds drops it;
/// zenoh's asks that face for room within the send's `wait_before_drop`, spent once whatever the
/// number of faces, and drops it there when none comes, as zenoh's queue drops a droppable message
/// it held behind a blocking one. The other faces are sent it as ever.
#[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
struct BehindWaiters {
    droppable: bool,
    left_us: u64,
    dropped: bool,
    told: bool,
}

#[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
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
            #[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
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

    /// Mark the face at place `at` as waited on for its room by a blocking publish with nothing of
    /// the session held, until the mark is dropped: a droppable send that reaches the face
    /// meanwhile is answered as behind a send that holds it (`BehindWaiters`), as pico's try of
    /// a transmit lock a blocking put holds across its wait fails. A place no face holds is marked
    /// with nothing, and a mark outlived by its face's place unmarks nothing of the next face's.
    #[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
    pub(crate) fn waiting(&self, at: usize) -> WaitingOn<'_, W> {
        let since = lock(&self.rooms).held(at).and_then(|place| {
            let place = place.as_mut()?;
            place.waiting = place.waiting.saturating_add(1);
            Some(place.since)
        });
        WaitingOn {
            rooms: self,
            at,
            since,
        }
    }

    /// Whether a blocking publish waits for the room of the face at place `at` with nothing of
    /// the session held (`Self::waiting`).
    #[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
    pub(crate) fn waited(&self, at: usize) -> bool {
        lock(&self.rooms)
            .place(at)
            .flatten()
            .is_some_and(|place| place.waiting > 0)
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
/// (`tx_pool_short`), in a build with the probe stage (`tx-probe`).
#[cfg(all(feature = "listen", feature = "tx-probe"))]
const fn probes(droppable: bool, tx_pool_short: bool) -> bool {
    !droppable && tx_pool_short
}

/// `probes` in a build without the probe stage: no fan-out probes, and each face is sent by the
/// caller's own send, which waits for its slot with the session held, as zenoh-pico's peer writes
/// each of its sockets in turn under its one transmit lock.
#[cfg(all(feature = "listen", not(feature = "tx-probe")))]
const fn probes(_droppable: bool, _tx_pool_short: bool) -> bool {
    false
}

/// Whether a publish that rides as `send` and `meta` say, in a build that keeps the round, waits
/// for a face's room with nothing of the session held: one that may not be dropped and blocks
/// for every message (`Block`). Its fan-out asks each face for room without a wait, a face with
/// none stops it there, and the publish waits for that face's room once it let go of the session
/// (`CoopEngine::wait_for_slots`), as zenoh-pico's blocking put waits under its transmit lock
/// alone: a wait under the session's lock, the send place of every face, would hold up every
/// other face's send and the read up to `wait_before_close`. A message that blocks for its
/// first alone is handed off its sending thread by its own send, and one that may be dropped
/// waits `wait_before_drop` at most, as its own send says.
#[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
fn waits_unheld(send: wz_session_core::session_actions::SendAs, meta: &PushMetadata<'_>) -> bool {
    blocks_unheld(
        send.reliable,
        meta.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
    )
}

/// `waits_unheld` of a message that is reliable when `reliable` and whose congestion control is
/// `congestion`.
#[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
const fn blocks_unheld(
    reliable: bool,
    congestion: wz_session_core::qos::CongestionControl,
) -> bool {
    !face_send::droppable(reliable, congestion)
        && matches!(congestion, wz_session_core::qos::CongestionControl::Block)
}

#[cfg(all(test, feature = "listen"))]
mod probe_tests {
    use super::probes;

    /// With the probe stage a publish that may not be dropped probes the faces of a short pool;
    /// one that may be, or one on a pool of a slot for each link, does not. Turned red by a
    /// droppable publish that probes, or a blocking one on a short pool that does not.
    #[cfg(feature = "tx-probe")]
    #[test]
    fn a_blocking_publish_probes_a_short_pool() {
        assert!(probes(false, true));
        assert!(!probes(true, true));
        assert!(!probes(false, false));
        assert!(!probes(true, false));
    }

    /// Without the probe stage no fan-out probes, short pool or not: every face is sent by the
    /// caller's own send, as zenoh-pico's peer sends each of its transports in turn. Turned red by
    /// `probes` answering `true` in this build.
    #[cfg(not(feature = "tx-probe"))]
    #[test]
    fn without_the_probe_stage_no_fan_out_probes() {
        for droppable in [false, true] {
            for short in [false, true] {
                assert!(!probes(droppable, short), "{droppable} {short}");
            }
        }
    }

    /// Only a reliable message that blocks for every message waits for its room with nothing of
    /// the session held: a best-effort one and one whose congestion control drops it may be
    /// dropped, and one that blocks for its first alone is handed off by its own send. Turned red
    /// by a droppable message that waits off the session, or a reliable blocking one that waits
    /// under it.
    #[cfg(all(wz_round, feature = "tx-probe"))]
    #[test]
    fn only_a_reliable_blocking_message_waits_with_the_session_let_go() {
        use wz_session_core::qos::CongestionControl;
        assert!(super::blocks_unheld(true, CongestionControl::Block));
        assert!(!super::blocks_unheld(false, CongestionControl::Block));
        assert!(!super::blocks_unheld(true, CongestionControl::Drop));
        assert!(!super::blocks_unheld(false, CongestionControl::Drop));
        assert!(!super::blocks_unheld(true, CongestionControl::BlockFirst));
        assert!(!super::blocks_unheld(false, CongestionControl::BlockFirst));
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
    /// A plain Put, which brings nothing of its own: of the facts its caller gave, or, for `None`,
    /// of the way its write filter's row keeps, which is read under the session's lock. Its leg
    /// takes the session as a put that may not be dropped and sends it under that take.
    Plain(Option<PlainPutParams>),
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

impl PutOn<'_> {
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
            PutBy::Plain(_) => RowLinks::ANY,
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
        matches!(self.answer.get(), Some(Answer::HeldBack | Answer::NotPlain))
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
}

/// What a publish that stopped at a face waits on with nothing of the session held
/// (`CoopEngine::wait_for_slots`): the links that owe what they hold, whose slots come back as they
/// write it, or, for a publish that waits for its room off the session (`waits_unheld`), the
/// room of the face it stopped at, at that face's place, while its link has none.
#[cfg(feature = "listen")]
struct SlotWaits {
    owing: OwingWaits,
    #[cfg(all(wz_round, feature = "tx-probe"))]
    room: Option<(usize, WaitOn)>,
}

#[cfg(feature = "listen")]
impl SlotWaits {
    /// Nothing to wait on.
    fn none() -> Self {
        Self::owing(OwingWaits::new_static())
    }

    /// The links that owe what they hold, `owing`, alone.
    fn owing(owing: OwingWaits) -> Self {
        Self {
            owing,
            #[cfg(all(wz_round, feature = "tx-probe"))]
            room: None,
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
    /// Send the put over the link of `actions`, as `how` says it is sent
    /// ([`CoopEngine::send_on_links`]). A link that does not take the plain form (one that
    /// rewrites the keys the session originates) is sent the owned message in its place.
    fn send_to<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        how: FaceSend,
    ) -> LegSent {
        let LinkLeg {
            named,
            payload,
            kind,
            meta,
            send,
            head,
            planned,
            #[cfg(not(wz_face_places))]
                reach: _,
        } = *self;
        #[cfg(not(all(feature = "listen", feature = "tx-probe")))]
        let _ = how;
        let mut outcome = Ok(0);
        // Each link names the key as its own key-wire form says; a planned put's key was named on
        // every link when it was planned. Which form the link writes the Push in (from the head,
        // as a plain Put, as a publication with its fields) is its session's to read from the
        // parts, into the slot its link lends, unless the session or the build leaves it to the
        // owned send below.
        let key = if planned {
            named
        } else {
            key_on_link(actions, named)
        };
        let parts = wz_session_core::session_actions::PushParts {
            kind,
            value: payload,
            meta,
            head,
        };
        // A send that may not wait is told apart from one whose link has room: one with none
        // ends the fan-out at this face, and a chain of fragments, which such a send does not
        // begin, is sent as the caller's own send.
        #[cfg(all(feature = "listen", feature = "tx-probe"))]
        if how == FaceSend::Probe {
            // A publish that waits for its room with the session let go asks the link for room
            // without any wait; one that waits under the session asks for a slot without one, and
            // waits for room its link's stack answers as its own send waits.
            #[cfg(wz_round)]
            let probed = if waits_unheld(send, meta) {
                actions.probe_push_qos(key, parts, send)
            } else {
                actions.try_send_push_qos(key, parts, send)
            };
            #[cfg(not(wz_round))]
            let probed = actions.try_send_push_qos(key, parts, send);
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
                Some(Ok(Probed::Chain)) | None => ProbeAnswer::Chain,
            };
            match after_probe(answer) {
                AfterProbe::StopHere => return LegSent::of(outcome, true),
                AfterProbe::Next => return LegSent::of(outcome, false),
                AfterProbe::SendAsOwn => {}
            }
        }
        // A send whose wait for room was spent with the session let go waits for none again.
        #[cfg(all(feature = "listen", feature = "tx-probe"))]
        let lent = if how == FaceSend::Spent {
            actions.spent_push_qos(key, parts, send)
        } else {
            actions.send_push_qos(key, parts, send)
        };
        #[cfg(not(all(feature = "listen", feature = "tx-probe")))]
        let lent = actions.send_push_qos(key, parts, send);
        let sent = if let Some(lent) = lent {
            leg_outcome(lent)
        } else if !lent_push::LENT_PUBLICATION_MAY_DECLINE {
            // No send of this build declines one, so the owned builders are not linked.
            Err(FanoutError::ExceedsCapacity)
        } else {
            let wz_session_core::session_actions::SendAs {
                reliable,
                express,
                priority,
            } = send;
            let suffix = key.wire().suffix();
            let push = match (kind, key.wire().id()) {
                (SampleKind::Put, 0) => {
                    push_build::build_push_literal_with_meta(key.text(), payload, meta)
                }
                (SampleKind::Del, 0) => {
                    push_build::build_push_del_literal_with_meta(key.text(), meta)
                }
                (SampleKind::Put, mapping_id) => {
                    push_build::build_push_aliased_with_meta(mapping_id, suffix, payload, meta)
                }
                (SampleKind::Del, mapping_id) => {
                    push_build::build_push_del_aliased_with_meta(mapping_id, suffix, meta)
                }
            };
            match push {
                Ok(push) => leg_outcome(actions.send_network_message_qos(
                    NetworkMessage::Push(Box::new(push)),
                    reliable,
                    express,
                    priority,
                )),
                Err(_) => Err(FanoutError::ExceedsCapacity),
            }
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
) -> wz_runtime_coop::sync::OwnerHeld<u8, crate::form::UnderCoreLock> {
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
    // A get's legs are a column of its row: a bit for each place of the face table.
    type GetLegs = registry::GetColumn;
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
    })
}

/// Whether an entity of `table` is one a matching listener may count as the session's own: a
/// subscriber with `local-subscriber`, a queryable with `local-queryable`. Its declaration and
/// its undeclaration read the listeners again and deliver what they owe.
fn counted_locally(table: DeclaredTable) -> bool {
    (cfg!(feature = "local-subscriber") && table == DeclaredTable::Subscribers)
        || (cfg!(feature = "local-queryable") && table == DeclaredTable::Queryables)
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
    /// A queryable answering what `origin` admits, `complete` or not.
    #[cfg(feature = "queryable")]
    Queryable {
        wire: WireKey,
        origin: Locality,
        complete: bool,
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
/// as its asker's cancellation or the session's close ends it: marked cancelled, so no call of it
/// hands anything from here (`get::GetShown`), retired, what it held back and its legs' column
/// gone with it. Its handle and how its row left: taken, its key let go of here
/// under the session's lock and its callback handed back to drop with no lock held, or kept until
/// the call that runs ends. `None` once the walk is through: the cursor moves past every get it
/// reads, so a walk the caller carries across its holds of the session ends.
#[cfg(feature = "query")]
fn cancel_next_get<Rec: 'static>(
    hand: Dispatch<'_, Rec>,
    cursor: &mut usize,
    picks: impl Fn(&ReplyRow) -> bool,
) -> Option<(PendingGetHandle, Removal<ReplyRow>)> {
    let (handle, retired) =
        tables_mut(&mut hand.state.app).retire_next_get_of(cursor, picks, ReplyRow::cancel)?;
    Some((handle, retired.map(CoopGet::into_callback)))
}

/// End the get `get` names under the hold `hand` is, as [`cancel_next_get`] ends each it reads:
/// marked cancelled and retired, its legs' column with its row. How its row left, or `None` for a
/// handle that names no live get.
#[cfg(feature = "query")]
fn cancel_get_in<Rec: 'static>(
    hand: Dispatch<'_, Rec>,
    get: PendingGetHandle,
) -> Option<Removal<ReplyRow>> {
    let retired = tables_mut(&mut hand.state.app).cancel_get(get, ReplyRow::cancel)?;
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

/// The column of the subscriber `row` names, with one more hold of its place: what a side row
/// walked at its dispatch carries in a build of rounds. None for a row that stands no more or holds
/// no column.
#[cfg(all(feature = "advanced", wz_round))]
fn carried_column(
    tables: &CoopTables,
    row: EntityRow,
) -> Option<(
    wz_capi_port::column::Column,
    wz_capi_port::column::ColumnHold,
)> {
    let handle =
        DeclaredRow::from_bits(row.bits()).and_then(DeclaredRow::handle::<kind::Subscriber>)?;
    let subscriber = tables
        .subscribers()
        .get(handle)
        .and_then(|entity| entity.callback().samples())?;
    Some((subscriber.column()?, subscriber.another_hold()?))
}

/// One more hold of the column that lies at `owner`, a get's or a job's owner, taken from the
/// subscriber row that holds it; none when no row of the session holds a column there.
// Out of line: a get's first leg and a job's start find the column by this one walk.
#[cfg(all(feature = "advanced", any(feature = "ticker", feature = "query")))]
#[inline(never)]
fn column_hold_of(
    app: &App,
    owner: *const core::ffi::c_void,
) -> Option<wz_capi_port::column::ColumnHold> {
    tables(app)
        .subscribers()
        .iter()
        .find_map(|(_, entity)| entity.callback().samples()?.hold_owned_by(owner))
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

/// The read task: a thread that steps the session until it is told to stop.
#[cfg(feature = "threads")]
struct ReadTask {
    thread: JoinHandle,
    id: ThreadId,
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
        // Where the read steps each face itself, the task sits in the reader's seat for its whole
        // run, once a program's read in it stood up: a read of the program's beside it reads
        // nothing (`direct`). Where reads lead and follow each other, the task is one of them,
        // sitting for each pass it leads and stepping what it claimed after it stood up. The wait
        // for the seat is given up once the run is over: the stop tells it
        // (`CoopEngine::stop_reader`).
        let running = || self.engine.reader_run.load(Ordering::Acquire) == self.run;
        #[cfg(all(not(wz_round), not(wz_leaders)))]
        let Some(mut seat) = self.engine.seat.sit_while(&self.engine.core, running) else {
            return;
        };
        // Each step blocks in the read of the session's links, so the loop waits there and spins
        // nowhere; it ends once the engine starts another run or the session's read fails.
        while running() {
            // A read sits by itself and answers at once where a program's read sits: the task
            // waits for that read to stand up rather than read again at once.
            #[cfg(wz_round)]
            self.engine.seat.wait_free(&self.engine.core, running);
            #[cfg(wz_round)]
            let read = self.engine.read(false);
            #[cfg(wz_leaders)]
            let read = self.engine.read_on_task();
            #[cfg(all(not(wz_round), not(wz_leaders)))]
            let read = self.engine.read_on_task(&mut seat);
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

/// The engine's half of the session's state under its one lock ([`Core::engine`]): everything of
/// the engine that is not the session, so a look at a face borrows the two apart. What the
/// session's links run on (their tasks and clock, what they carry, their waits for room, the draws
/// of their handshakes, the bookkeeping their moves owe), the config and the policies the session
/// opened with, the program's periodic jobs and the ABI's places. Its fields are dropped in the
/// order they are declared, and laid out in it (`repr(C)`): the small fields every turn reads
/// first, then the tables. The order is measured, not cosmetic: with the compiler's own order the
/// pico library's code was 160 B larger, the turn's reads of these fields taking longer offsets.
#[repr(C)]
struct EngineHalf<L: CoopLinks + 'static, C: ClockSource + 'static> {
    clock: C,
    /// The time the session measures on: each link's actions and task are given it, so what one
    /// link sets a deadline by and another reads it by (the Router's chains among them) are on one
    /// epoch, whenever each link came up.
    session_time: CoopTime<C>,
    /// When the step's bookkeeping is owed next ([`Self::owes_bookkeeping`]).
    ledger: Ledger,
    /// The config the session opened with, which counts its endpoints: their texts are the
    /// session's rows (`endpoints`).
    config: CoopConfig<Counted>,
    /// The policies the session runs under, as its open was handed them: every link's session
    /// is given them, and the replay and the admission of a second link follow them.
    policy: SessionPolicy,
    /// Whether the close let go of what the session holds: its row, its links, its tables' rows.
    /// Apart from the session's being closed, which a step that loses the dial role's link says
    /// too, so the close that follows such a step still lets them go, and once.
    released: bool,
    /// Whether a reader sits in the session's reader's seat, and how many wait for it
    /// ([`seat::SeatMark`]): the seat's one mark, under the session's lock.
    seat: seat::SeatMark,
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
    /// How often a pass of the session's tasks read the clock to wake its timers
    /// ([`Self::run_tasks`]), which the tests count. Kept where the tests that read it build
    /// (`std`): a build whose read steps its one link itself makes no pass to read it otherwise.
    #[cfg(all(test, feature = "std"))]
    task_clock_reads: core::cell::Cell<usize>,
    /// How many steps in a row read a group's datagram and moved nothing, up to
    /// the deploy `GROUP_READS_PER_MOVE` limit (`CoopEngine::step`).
    #[cfg(all(feature = "group", wz_round))]
    group_reads: usize,
    /// The links as the last move left them, when it left them settled ([`Self::move_links`]).
    #[cfg(wz_round)]
    links_settled: Option<LinksSettled>,
    /// The session's wake, made by the links' stack at the open, which every read waits on beside
    /// its links: a get asked from another thread that lowered the bookkeeping's due wakes it
    /// (`Ledger::owe_leg_due`, in a build with `threads` and `query`), and so does the program's
    /// word that the clock moved on (`CoopConfig::clock_moves`). None on a stack that makes no
    /// wake, and in a build with neither where the clock moves by itself. Held for the session: a
    /// wait names it by value.
    #[cfg(any(feature = "time-base", feature = "threads"))]
    wake: Option<StackWake>,
    /// The session's tasks, and the runtime their cells and timers lie in, which the set holds.
    local: CoopLocalSet<C>,
    /// The session's table of groups, a row for each group the config states (`group`): what a
    /// group alone has (its join, its member table), whose row the place of the group's face
    /// names (`group::group_place`). Dropped before `transport`, so each join lets go of its
    /// driver while the cells it was placed in and the stack its transport came from stand.
    #[cfg(feature = "group")]
    groups: group::GroupTable<SinkOf<L>, C, GroupOf<L>>,
    /// What the session's links carry: the links, their cells and reassembly, and what each
    /// handshake announces. Dropped before `session`, so a link is let go of before the tables
    /// and keys its declarations name.
    transport: TransportState<L, C>,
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
    #[cfg(all(not(wz_round), not(wz_on_use)))]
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
    /// Router over this, as the open made the dial role's.
    #[cfg(all(any(feature = "listen", feature = "group"), not(wz_round)))]
    face_chains: ChainSource,
}

/// The session's state under its one lock, in two owners: the engine's half ([`EngineHalf`]: the
/// links and what they run on, the config, the policies, the places) and the session's
/// ([`SessionState`]: what the session declared and asked), each borrowed apart, then what is
/// held only to be dropped in its order after both, the arena last. Laid out as declared
/// (`repr(C)`), the engine's half first, which its small fields lead (see [`EngineHalf`]).
#[repr(C)]
struct Core<L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// Everything of the engine that is not the session ([`EngineHalf`]): first, so a link is let
    /// go of before the tables and keys its declarations name.
    engine: EngineHalf<L, C>,
    /// What the session declared and asked, and the round its deliveries go through.
    session: SessionState<FaceRec<C, L>>,
    /// Where the session's registry is lent to the dispatch of its links and groups for the length
    /// of a pass of its tasks: the one way a task reaches it.
    #[cfg(wz_round)]
    registry_lend: RegistryLend<FaceRec<C, L>>,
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
    /// The state the places of the session's own values and its keys lie in (`StateHold`): the
    /// region, which holds its registry too (`crate::region`), or the session's own state where
    /// its tables take their memory on use. After the session's state, whose handle of the registry
    /// drops it in place, and every table that keeps a key in it. Held for its owner's drop alone:
    /// the session reaches the state through those handles.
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
    /// The session's own gets carry their rows' request ids (`LegRid::OfGet`): no counter apart.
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
    /// initial interest, which a build that listens or answers Interests sends.
    #[cfg(wz_initial_final)]
    peer_hat: Option<bool>,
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
            #[cfg(wz_initial_final)]
            peer_hat: actions.meets_remote_as_peer_hat(),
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

/// The key of the row of the table of groups the group whose face lies at place `at` of `faces`
/// holds: the place's kind says it is a group's, and the place names its row
/// (`group::GroupTable::key_at`). No face record is read: a group's place holds none.
#[cfg(feature = "group")]
fn group_key_at<C: ClockSource + 'static, L: CoopLinks + 'static>(
    faces: &FaceTable<FaceRec<C, L>>,
    groups: &group::GroupTable<SinkOf<L>, C, GroupOf<L>>,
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
fn group_at<'g, C: ClockSource + 'static, L: CoopLinks + 'static>(
    faces: &FaceTable<FaceRec<C, L>>,
    groups: &'g group::GroupTable<SinkOf<L>, C, GroupOf<L>>,
    at: usize,
) -> Option<&'g GroupFace<SinkOf<L>, C, GroupOf<L>>> {
    groups.group(group_key_at(faces, groups, at)?)
}

/// [`group_at`], to change the group (`group`).
#[cfg(feature = "group")]
fn group_at_mut<'g, C: ClockSource + 'static, L: CoopLinks + 'static>(
    faces: &FaceTable<FaceRec<C, L>>,
    groups: &'g mut group::GroupTable<SinkOf<L>, C, GroupOf<L>>,
    at: usize,
) -> Option<&'g mut GroupFace<SinkOf<L>, C, GroupOf<L>>> {
    let key = group_key_at(faces, groups, at)?;
    groups.group_mut(key)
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
/// keeps its gates' cell (`GateKeeper`), as the gates read the link, then the link's hold: its
/// owner with the gate's place on it, and the owner of the actions' cell, kept until the retire
/// has found the gate in the session's gate table.
#[cfg(wz_round)]
type RoundOwners<C, D> = (
    GateKeeper<C, D>,
    wz_runtime_coop::session_runtime::GatedHold<
        D,
        LinkCount,
        <SessionLock as wz_runtime_coop::sync::LockKind>::Word,
        CellOwner<ActionsCell<LinkRuntime<C, D>, CoopTime<C>>, LinkCount>,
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
/// operation holds the place of every face that holds a link before the session's lock
/// (`CoopEngine::live_on_link`) and tries only a place that held none when it walked the faces,
/// which nothing holds then; where the faces share the session's lock as their one place
/// (`wz_one_send_place`), it tries every face's place on the one thread of the form, which holds
/// none of them while it holds the session. A debug build of either fails on it; a release build
/// owes the send's debt, as any other form does. A question the take that decides a publish asks
/// of the faces' links, which holds no face's place, is no send and may find one held
/// (`ask_through`).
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
#[inline(always)]
fn send_on<C: ClockSource + 'static, D: ?Sized + DynSink>(
    wire: &impl LendsSession<Session = LinkSession<C, D>>,
    send: &dyn SendTo<C, D>,
) -> Option<bool> {
    let lent = lend_on(wire, send);
    found_held(&lent);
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

#[cfg(all(feature = "advanced", feature = "liveliness", wz_round))]
impl PlainShown for column::TiedShown {}

/// What a liveliness subscriber's callback is shown: where the build holds columns and walks a side
/// row's changes at its dispatch (the round), the column the row carries, with the engine's hold of
/// its place ([`wz_capi_port::LivelinessSink::Column`]).
#[cfg(all(feature = "advanced", feature = "liveliness", wz_round))]
pub(crate) type LivelinessShown = column::TiedShown;
/// A build without columns, or one that walks a side row's changes by its route where it hands the
/// call, shows a liveliness subscriber's callback nothing.
#[cfg(all(not(all(feature = "advanced", wz_round)), feature = "liveliness"))]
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
            // A side row walks its sample as its side, and hands the entry on to no one.
            let (entry, lent) = match row.row().sink.column_route() {
                Some(route) => (wz_capi_port::column::Entry::Side(route.side, sample), None),
                None => (wz_capi_port::column::Entry::Sample(sample), Some(sample)),
            };
            let mut staged = column::RoundStaged::new(&self.round, row.row(), lent);
            // SAFETY: the session's tables are dispatched under the session's lock, which
            // serializes the walks of every column; the column stays attached while its row does.
            unsafe { machine.walk(entry, self.now_ms, &mut staged) };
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
        // A side row walks the change through the column it carries, under the lock, what the
        // walk hands on left to the machine and staged again by the column's own row.
        #[cfg(feature = "advanced")]
        if let Some(machine) = row.row().shown.column() {
            // SAFETY: the session's tables are dispatched under the session's lock, which
            // serializes the walks of every column; the row's hold keeps the column standing.
            unsafe {
                machine.walk(
                    wz_capi_port::column::Entry::Token(&sample),
                    cx.now_ms,
                    &mut column::KeepStaged,
                );
            };
            cx.round.owe(wz_session_core::round::Owing::Columns, true);
            return;
        }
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

/// Whether the hold `tx` says, before any send, that no send through it reaches a link
/// ([`direct::FaceTx::lends_no_link`]): a transfer's turn reads it once and then sends nothing.
/// Where only the send itself finds it out, `false`, and each send answers `None`
/// ([`send_through`]).
#[cfg(not(wz_round))]
#[inline(always)]
fn lends_no_link<C: ClockSource + 'static, D: ?Sized + DynSink>(tx: LinkTx<'_, C, D>) -> bool {
    tx.lends_no_link()
}

/// A send where each record holds its link is lent the link by a try of the record, which
/// alone finds out whether it holds one ([`send_on`]).
#[cfg(wz_round)]
#[inline(always)]
fn lends_no_link<C: ClockSource + 'static, D: ?Sized + DynSink>(_tx: LinkTx<'_, C, D>) -> bool {
    false
}

/// Ask `ask` of the link of the face whose record holds `wire` where the caller may hold none of
/// the faces' places: the take that decides a publish (`CoopEngine::put_on_faces`) asks every
/// face's link how it names the put's key while a leg of another put may hold that face's place,
/// sending on it. Through the held face's wire in `tx` where the caller holds that face's place,
/// else by a try of the place (`lend_on`). `None` while the face's place holds no wire or
/// another holds it: the question goes unanswered, and nothing may be decided on it.
#[cfg(all(feature = "shared-key-ids", not(wz_round)))]
fn ask_through<L: CoopLinks + 'static, C: ClockSource + 'static>(
    wire: &direct::DirectWire<L, C>,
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

/// See the read's form: where each face's record holds its link, the session's lock the caller
/// holds is the only hold of it, so the ask is a send's (`send_through`).
#[cfg(all(feature = "shared-key-ids", wz_round))]
#[inline(always)]
fn ask_through<C: ClockSource + 'static, D: ?Sized + DynSink>(
    wire: &impl LendsSession<Session = LinkSession<C, D>>,
    tx: LinkTx<'_, C, D>,
    ask: &dyn SendTo<C, D>,
) -> Option<bool> {
    send_through(wire, tx, ask)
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
/// listener: only for one that asked them to, and in a build that delivers to them locally.
fn counts_own(plane: FilterPlane, count_local: bool) -> bool {
    let delivers_locally = match plane {
        FilterPlane::Subscribers => cfg!(feature = "local-subscriber"),
        FilterPlane::Queryables { .. } => cfg!(feature = "local-queryable"),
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

/// What the issue of a get keeps of it until it returns (`CoopEngine::get`): the asker's own leg,
/// while no hold has ended it (`LegAsk::get`), and whether a hold of the issue ended a get, the
/// asked one where no leg went out among them, which the issue hands out with no lock held
/// (`CoopEngine::end_gets`).
#[cfg(feature = "query")]
#[derive(Default)]
struct GetIssue {
    asker: Option<PendingGetHandle>,
    ended: core::cell::Cell<bool>,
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
    /// The places of the faces whose link took the request.
    took: core::cell::Cell<registry::GetColumn>,
}

#[cfg(feature = "query")]
impl<C: ClockSource + 'static, D: ?Sized + DynSink> SendTo<C, D> for GetSend<'_> {
    fn send_to(&self, actions: &LinkActions<C, D>) -> bool {
        let rid = self.rid.get();
        get_key_on_link(
            actions,
            self.keyexpr,
            self.abi,
            |mapping_id, suffix| match self.request {
                Some(query) => wz_session_core::wire_key::WireKey::from_parts(mapping_id, suffix)
                    .is_some_and(|key| {
                        actions
                            .send_get_parts(wz_session_core::query_parts::GetParts {
                                rid,
                                key,
                                query,
                            })
                            .map_err(|why| self.refused.set(Some(why)))
                            .is_ok()
                    }),
                #[cfg(feature = "liveliness-get")]
                None => actions
                    .send_interest_liveliness_get(u64::from(rid), mapping_id, suffix)
                    .map_err(|why| self.refused.set(Some(why)))
                    .is_ok(),
                #[cfg(not(feature = "liveliness-get"))]
                None => false,
            },
        )
    }

    fn told(&self, at: usize, took: bool) {
        use wz_session_core::get_legs::LegColumn;
        if took {
            let mut column = self.took.get();
            let _ = column.owe(at, wz_session_core::get_legs::LegOwes::Final);
            self.took.set(column);
        }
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
        took: core::cell::Cell::new(registry::GetColumn::NONE),
    };
    let told = |at, took| {
        <GetSend<'_> as SendTo<wz_runtime_posix::PosixClock, SinkOf<crate::tests::PosixLinks>>>::told(
            &send, at, took,
        )
    };
    told(1, true);
    told(2, false);
    told(3, true);
    let took = send.took.get();
    assert!(
        took.owes(1) && took.owes(3),
        "the faces whose links took it"
    );
    assert!(!took.owes(2), "a face whose link refused it is not noted");
    assert!(!took.owes(0), "CONTROL: a face never told is not noted");
}

/// The leg of the get `get` held at place `at` of its column, whose request or Interest did not go
/// out: what it owed is taken back from the get's row. That count took the asker's own where the
/// leg was the get's last, which then ends the get; any other leaves the asker's own leg keeping
/// the get standing.
#[cfg(feature = "query")]
fn forget_unsent_leg<Rec: 'static>(hand: Dispatch<'_, Rec>, get: PendingGetHandle, at: usize) {
    let _ = tables_mut(&mut hand.state.app).unsent_leg(get, at);
}

/// What came of holding a leg of a get pending (`CoopEngine::hold_leg`).
#[cfg(feature = "query")]
enum LegHeld {
    /// Held under `rid`, owed its Finals, a leg of the get `get` names at place `at` of its
    /// column: its request may go out, under that id.
    Held {
        rid: wz_session_core::wire_id::RequestId,
        get: PendingGetHandle,
        at: usize,
    },
    /// The table is no longer the session's, or the get's asker ended: the leg is asked of nobody.
    Gone,
    /// A group past the groups the get's row counts the members' Finals of
    /// (`arena::GROUP_FACES`): the leg is asked of nobody, and the get is told so when no other
    /// leg goes out (`Declined::GroupsPastBound`).
    PastGroups,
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

/// What one send's failure means for a publish: a link that is down skips it, anything else is
/// a message no link could have carried.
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
/// the session core answers Interests (`wz_interest_answer`) and the build does not
/// answer its links' (`interest-answer` off), as zenoh-pico's unicast session answers none
/// (`vendor/zenoh-pico/src/session/interest.c` @ `// Nothing to do on unicast`).
#[cfg(all(wz_round, wz_interest_answer, not(feature = "interest-answer")))]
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
}

#[cfg(wz_round)]
impl<C: ClockSource + 'static, D: ?Sized + DynSink, Rec: 'static> FaceDispatch<C, D, Rec> {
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
        // A link of a build that answers no link's Interest drops one unread (`lent_interest`).
        #[cfg(all(wz_interest_answer, not(feature = "interest-answer")))]
        if lent_interest(&event) {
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
        // A link of a build that answers no link's Interest drops one unread (`lent_interest`).
        #[cfg(all(wz_interest_answer, not(feature = "interest-answer")))]
        if lent_interest(&event) {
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
/// (`ActionsCell`). None where the tables take their memory on use, whose links' parts are made
/// on the heap ([`LinkCount`]).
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
    #[cfg(wz_face_spans)]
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
/// `max_faces` admits beside its groups, accepted or attached after the open), each port, each
/// group it joins, and the session's wake waited on beside them (`Core::wake`).
pub(crate) fn read_wait_room(config: &CoopConfig<impl EndpointList>) -> usize {
    let groups = config.groups.len();
    crate::arena::faces_beside(config.max_faces, groups)
        .saturating_add(2)
        .saturating_add(config.listen.count())
        .saturating_add(crate::arena::group_rows(groups))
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
            crate::arena::faces_beside(config.max_faces, config.groups.len()),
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
            crate::arena::faces_beside(shape.max_faces, shape.groups),
        )
    }

    /// The tables of a session that joins `groups` groups, dials when `dials` and admits
    /// `max_faces` faces besides: the groups' cells first, as many as the open makes a place for
    /// (`crate::arena::group_rows`), then the links'.
    #[cfg(wz_round)]
    const fn of_counts<C: ClockSource + 'static>(
        groups: usize,
        dials: bool,
        max_faces: usize,
    ) -> Self {
        let groups = crate::arena::group_rows(groups);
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

    /// The tables of a session that joins `groups` groups, as many as the open makes a place for
    /// (`crate::arena::group_rows`), whose links run as no task.
    #[cfg(not(wz_round))]
    const fn of_groups(groups: usize) -> Self {
        Self::holding(crate::arena::group_rows(groups), 0, 0)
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

impl<L: CoopLinks + 'static, C: ClockSource + 'static> EngineHalf<L, C> {
    /// The session's clock, read (`Core::now_us`), each reading counted by a test.
    fn now_us(&self) -> u64 {
        #[cfg(test)]
        self.clock_reads.set(self.clock_reads.get() + 1);
        self.clock.now_us()
    }
}

/// Where the lives of the session's faces lie: in each place's row of its table of faces
/// (`SessionState::look`).
impl<Rec: 'static> FaceLives for CoopSession<Rec> {
    fn life_mut(faces: &mut FaceTable<Rec>, at: usize) -> Option<&mut UnicastLink> {
        faces.get_mut(at).map(|place| &mut place.row.life)
    }
}

/// Whether the departure of the lost link of the face at `at` of `state` is told: told by the
/// hand-out after the read or the step, which the life's next look reads. One body for the I/O of
/// every form of the engine (`FaceIo::departure`).
#[cfg(feature = "connectivity")]
fn departure_of<C: ClockSource + 'static, L: CoopLinks + 'static>(
    state: &SessionState<FaceRec<C, L>>,
    at: usize,
) -> LinkInput {
    state
        .faces
        .place(at)
        .map_or(LinkInput::DepartureTold, |place| {
            place.face.read_departure(place.row, place.told)
        })
}

/// The I/O of a pass over the faces (`SessionState::look`): the face's number `id`, its dial as
/// the step read it, the refusal the pass ends with, and the engine's half of the session's state
/// with the registry's lend, which the look borrows apart from the session's.
#[cfg(wz_round)]
struct RoundIo<'a, L: CoopLinks + 'static, C: ClockSource + 'static> {
    id: FaceId,
    read: &'a mut ReadDial<L::Pump>,
    last: &'a mut Option<TransportRefusal>,
    half: &'a mut EngineHalf<L, C>,
    registry_lend: &'a mut RegistryLend<FaceRec<C, L>>,
}

#[cfg(wz_round)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> FaceIo<CoopSession<FaceRec<C, L>>>
    for RoundIo<'_, L, C>
{
    const TAKES_FACES: bool = cfg!(feature = "listen");

    fn now_us(&mut self) -> u64 {
        self.half.now_us()
    }

    /// A dial the life gave up on before the network answered it is its endpoint's refusal for
    /// want of an answer in time.
    fn give_up_dial(&mut self, state: &mut SessionState<FaceRec<C, L>>, at: usize, row: usize) {
        if let Some(endpoint) = self
            .half
            .transport
            .links
            .end_dial(&mut state.faces, at, row)
        {
            *self.last = Some(TransportRefusal::unreachable(
                EndpointAt::from(&endpoint),
                Refusal::NoAnswerInTime,
            ));
        }
    }

    /// Why the handshake ended is read off its link before the link goes; the link's task, told
    /// to stop, ends in the pass of the tasks before its link goes.
    fn end_handshake(&mut self, state: &mut SessionState<FaceRec<C, L>>, at: usize, row: usize) {
        let why = self.half.transport.end_handshake(&state.faces, at);
        *self.last = Some(TransportRefusal::unreachable(EndpointAt::Dial(row), why));
        self.half.run_tasks(state, self.registry_lend);
        self.half
            .transport
            .links
            .put_link(&mut state.faces, at, Link::Idle);
    }

    /// zenoh-pico's client reopens whatever ended its link: a lease that ran out, a read that
    /// failed, a Close from the router (`vendor/zenoh-pico/src/transport/unicast/read.c` @
    /// `return _zp_unicast_failed_result(ztu, executor);`).
    fn lose(&mut self, state: &mut SessionState<FaceRec<C, L>>, at: usize, ends_session: bool) {
        self.half.lose_face_link(
            state,
            at,
            self.id,
            wz_session_core::link::LinkCause::UNSTATED,
        );
        if ends_session {
            *self.last = Some(TransportRefusal::unreachable(
                EndpointAt::Unnamed,
                Refusal::LinkLost,
            ));
        }
    }

    /// The face table decides whether the node is held already.
    fn bring_up(&mut self, state: &mut SessionState<FaceRec<C, L>>, at: usize, now_us: u64) {
        self.half.bring_up(state, at, now_us);
    }

    /// A session whose table holds the dial role's face alone has no face taken beside it
    /// (`FacePlaces::TAKES`).
    fn take_out(&mut self, state: &mut SessionState<FaceRec<C, L>>, at: usize) {
        #[cfg(feature = "listen")]
        if <registry::FaceTable<FaceRec<C, L>> as FacePlaces<Face<C, L>, LinkCount>>::TAKES {
            self.half.remove_face(state, at);
        }
        #[cfg(not(feature = "listen"))]
        let _ = (state, at);
    }

    fn begin_handshake(&mut self, state: &mut SessionState<FaceRec<C, L>>, at: usize) -> LinkInput {
        self.half
            .begin_handshake(state, self.registry_lend, at, self.id, self.read, self.last)
    }

    fn dial(
        &mut self,
        state: &mut SessionState<FaceRec<C, L>>,
        at: usize,
        row: usize,
    ) -> LinkInput {
        self.half
            .dial_endpoint(state, at, row, self.read, self.last)
    }

    #[cfg(feature = "connectivity")]
    fn departure(&mut self, state: &mut SessionState<FaceRec<C, L>>, at: usize) -> LinkInput {
        departure_of(state, at)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> Core<L, C> {
    /// What a dispatch of a face is handed of the session ([`Dispatch`]): its state and its face
    /// table, each borrowed for the dispatch.
    // A read that keeps the round and lends nothing of its own to the planes dispatches through
    // the round, whose lost links take the session apart from the engine's half.
    // A queryable answers its own session's get only where the build asks too (`local-queryable`,
    // which takes `query`), so a queryable alone calls it nowhere.
    #[cfg(any(not(wz_round), feature = "query", feature = "local-subscriber"))]
    fn hand(&mut self) -> Dispatch<'_, FaceRec<C, L>> {
        Dispatch::over(&mut self.session)
    }
}

/// The place of the session's one group in the face table where the group is the session's
/// transport (no `multicast-beside-unicast`): the first past the dial role's, which no other face
/// takes in such a session, the open having refused a link and a port beside the group.
#[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
const GROUP_PLACE: usize = group::FIRST_GROUP_PLACE;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> Core<L, C> {
    /// The first place past the dial role's no face holds a row at, where the next face taken
    /// beside it goes (a group's place is its row's, `group::group_place`): none where every place
    /// is held, and none in a table of the dial role's face alone.
    #[cfg(feature = "listen")]
    fn free_place(&self) -> Option<usize> {
        let faces = &self.session.faces;
        (1..faces.places()).find(|at| faces.kind(*at).is_none())
    }

    /// The times the life of each of the session's links is counted in: asked of a face taken
    /// beside the dial role's, which only this build holds.
    #[cfg(feature = "listen")]
    fn link_times(&self) -> LinkTimes {
        link_times(&self.engine.config)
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
        let moves = self.engine.transport.links.moves();
        if self.engine.links_settled.is_some_and(|settled| {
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
        self.engine.links_settled = None;
        self.poll_links(redial_ms, now_us, last)?;
        self.engine.links_settled = self.links_settle();
        Ok(())
    }

    /// What the links are settled at after a move: `None` while a face dials, is in its
    /// handshake or stands by for a node, while a face's link ended, while a port is to be asked
    /// for a connection, or while the session holds a group, each of which a step moves on by
    /// what it reads and not by a time or a change counted.
    #[cfg(wz_round)]
    fn links_settle(&self) -> Option<LinksSettled> {
        // A group's place, joined or waiting to be joined again, is moved on by its own step.
        #[cfg(feature = "group")]
        if (0..self.session.faces.places())
            .any(|at| self.session.faces.kind(at) == Some(FaceKind::Group))
        {
            return None;
        }
        let links = &self.engine.transport.links;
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
        Some(LinksSettled {
            moves: links.moves(),
            due_us,
        })
    }

    /// Whether the step's bookkeeping has anything to do at `now_us`: the ledger's deadline
    /// passed or a count it follows moved, the Router holds a chain past its deadline, or a face's
    /// link ended. The Router's chains and a link's end come with the input the step's tasks
    /// read, so they are read as they stand and not kept in the ledger.
    #[cfg(wz_round)]
    fn owes_bookkeeping(&self, now_us: u64) -> bool {
        self.engine
            .ledger
            .owes(now_us, self.engine.seen(&self.session))
            || self.engine.session_time.ms_at(now_us) >= self.engine.transport.router.due_ms()
            || self
                .session
                .faces
                .faces()
                .any(|face| face.link.wire().is_some_and(|wire| wire.finished()))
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
        self.engine.link_polls.set(self.engine.link_polls.get() + 1);
        // Each link's stack is read at the next step, whatever a wait found there since the last
        // move: a run of steps without a wait passes over a link no longer than this.
        #[cfg(any(feature = "listen", feature = "group"))]
        self.engine.transport.links.links_moved(&self.session.faces);
        // The connections that arrived come first, so their handshakes are moved on in this pass.
        #[cfg(feature = "listen")]
        self.accept_links();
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
        if up
            && self.engine.transfer(
                &mut self.session,
                at,
                now_ms,
                &mut Legs::now(core::marker::PhantomData, None),
            ) == TurnEnd::EndsLink
        {
            self.engine
                .transport
                .links
                .abort_link(&self.session.faces, at);
            self.engine
                .run_tasks(&mut self.session, &mut self.registry_lend);
        }
        let mut read = ReadDial::none();
        let step = self.engine.transport.face_step(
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
        let Core {
            engine,
            session,
            registry_lend,
            ..
        } = self;
        let mut io = RoundIo {
            id,
            read: &mut read,
            last,
            half: engine,
            registry_lend,
        };
        // The round reads each face's wake off its life when it plans its wait
        // (`LinkSupervisor::idle_wait`), so the answer's is not kept here.
        session
            .look(at, input, now_us, &mut io)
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
        // (`FaceIo::give_up_dial`).
        if matches!(read.answer, Some(Err(_))) {
            if let Some(Err(refused)) = read.answer.take() {
                *last = Some(TransportRefusal::unreachable(
                    EndpointAt::of_dial(read.dialled.take().as_ref()),
                    Refusal::Link(refused),
                ));
            }
        }
        let Core {
            engine,
            session,
            registry_lend,
            ..
        } = self;
        let mut io = RoundIo {
            id,
            read,
            last,
            half: engine,
            registry_lend,
        };
        // As in `Self::give_face`, the answer's wake is not kept.
        session
            .carry(at, effects, now_us, &mut io)
            .map(|_wake_us| ())
            .map_err(|SessionEnded| SessionEnds)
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
            .engine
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
    /// next pass over the faces takes it as lost (`poll_face`). `legs` is what the caller holds
    /// of the faces, through which each is told. A build that writes plans begins each face's
    /// replay under the lock and tells each its first turn from a plan of its own
    /// (`CoopEngine::redeclare_faces`).
    #[cfg(not(wz_plans))]
    fn redeclare(&mut self, legs: &mut Legs<'_, C, L>) -> usize {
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
    fn redeclare_on(&mut self, at: usize, now_ms: u64, legs: &mut Legs<'_, C, L>) -> bool {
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
    /// `legs` is what the caller holds of the faces and the groups' rows, through which each is
    /// settled: a face whose place the caller holds through its wire, any other by a try of its
    /// place.
    #[cfg(wz_interest_answer)]
    fn settle_faces(&mut self, legs: &mut Legs<'_, C, L>) {
        // A build that does not answer its links' Interests dropped each unread
        // (`lent_interest`), so no link holds one to settle.
        // A group's member is answered once, from the tables, and kept nothing of: what is
        // declared later reaches the group as every declaration does (`Core::tell_groups`).
        #[cfg(feature = "interest-answer")]
        self.settle_links(legs);
        #[cfg(not(feature = "interest-answer"))]
        let _ = legs;
    }

    /// The links' part of [`Self::settle_faces`]: out of line, so a build that answers no link's
    /// Interest is seen by its symbols to link none of it.
    #[cfg(all(wz_interest_answer, feature = "interest-answer"))]
    #[inline(never)]
    fn settle_links(&mut self, legs: &Legs<'_, C, L>) {
        #[cfg(wz_round)]
        let _ = legs;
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
            // The face whose place the caller holds is settled through the wire it holds; a
            // decision that writes a plan holds no face's.
            #[cfg(not(wz_round))]
            if let Some(held) = legs.tx().held_wire(wire).filter(|_| legs.sends_now()) {
                if let Some(link) = held {
                    settle(&link.actions);
                }
                continue;
            }
            // A link another holder has now is settled at its next event.
            let _ = wire.try_session(move |session| settle(&session.actions));
        }
    }

    /// Join the groups the config lists: the session's one group, its transport, at the first place
    /// past the dial role's, unless `multicast-beside-unicast` holds groups beside its links, each
    /// then a face of its own at the first place free, the open having refused a second and a link
    /// beside it (`admit_carrier`). Each join is made in two phases (`Self::join_group_face`), so
    /// a refused join leaves the face table as it was. [`OpenError::Group`] for the first the
    /// network joins no group for, or whose session ended at its first step where it is a task
    /// (its link did not open); a build without `group` answers every group so.
    fn join_groups(
        &mut self,
        mut make_row: impl FnMut(&Self, usize) -> Result<(), OpenError>,
    ) -> Result<(), OpenError> {
        #[cfg(not(feature = "group"))]
        let _ = &mut make_row;
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        if !self.engine.config.groups.is_empty() {
            self.join_group_face(0, GROUP_PLACE, &mut make_row)?;
        }
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        for at in 0..self.engine.config.groups.len() {
            // The open counts a set of tables and a receive buffer for each group up to
            // `GROUP_FACES`, and a task cell too where each group's session is a task
            // (`wz_round`), so a group past them is refused as its spawn would be there, before it
            // takes a set: a set left beside them is a face's that `max_faces` admits, and no
            // buffer is left for the group's datagrams.
            if at >= crate::arena::GROUP_FACES {
                return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
            }
            // The group's place is the one its row of the config's groups names, taken before any
            // other face: the place names the group's row of the table of groups. A place held, or
            // past the table, refuses the group before the stack is asked.
            let Some(at_place) = group::group_place(at).filter(|&place| {
                place < self.session.faces.places() && self.session.faces.kind(place).is_none()
            }) else {
                return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
            };
            self.join_group_face(at, at_place, &mut make_row)?;
        }
        #[cfg(not(feature = "group"))]
        if !self.engine.config.groups.is_empty() {
            return Err(OpenError::Group(EndpointRefusal::new(
                EndpointAt::Group(0),
                Refusal::GroupsNotBuilt,
            )));
        }
        Ok(())
    }

    /// Join the group of the config's row `at` as the face at place `at_place`, in two phases, as
    /// a prepare comes before its commit: first what can refuse the join, the stack's join of the
    /// group, its driver held and its state made in the group's row of the table of groups; then
    /// the face, its row of the reads made by `make_row`, its set made where it lies in the face
    /// table and its record, all of which the open's plan sized. A join refused before its face is
    /// made leaves the face table as it was. Where each group's session is a task, its first step
    /// comes last, as it dispatches to the face's tables, and a session that ended there (its link
    /// did not open) takes its face with it.
    #[cfg(feature = "group")]
    fn join_group_face(
        &mut self,
        at: usize,
        at_place: usize,
        make_row: &mut impl FnMut(&Self, usize) -> Result<(), OpenError>,
    ) -> Result<(), OpenError> {
        // The key of the group's row of the table of groups, made at the open for each group the
        // config states up to `GROUP_FACES`, which the group's place names.
        let Some(key) = self.engine.groups.key_at(at_place) else {
            return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
        };
        let id = self.engine.transport.links.next_face_id();
        let held = HeldFace::new(at_place, id);
        // The group's row of the reads is made before its place is taken.
        make_row(self, at_place)?;
        let group = self.join_group(held, at)?;
        self.make_group_face(at, held)?;
        #[cfg(wz_round)]
        if let Err(refused) = self.first_group_step(&group, at) {
            self.session.departed.remove_face(
                #[cfg(feature = "query")]
                tables_mut(&mut self.session.app),
                &self.session.matching,
                held,
            );
            self.session.faces.let_go(at_place);
            return Err(refused);
        }
        self.hold_group_room(at_place, &group);
        // The group's join is held in its row of the table of groups, which its face names.
        self.engine.groups.hold(key, group);
        self.engine.transport.links.advance_face_id();
        Ok(())
    }

    /// Make the face of the group of the config's row `at`, which `face` names: its set made where
    /// it lies in the session's table of faces, and no record, the place's kind being the group's.
    /// They are the face's for as long as the session holds the group, across its joins, and
    /// answer a query whose key they cannot resolve by the session's policy. Refused only where the
    /// place is held or past the table, which the open's plan and its place rule out.
    #[cfg(feature = "group")]
    fn make_group_face(&mut self, at: usize, face: HeldFace) -> Result<(), OpenError> {
        let at_place = face.at();
        let times = link_times(&self.engine.config);
        let reply_keys = self.engine.config.reply_keys;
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
    fn hold_group_room(&mut self, at: usize, group: &GroupFace<SinkOf<L>, C, GroupOf<L>>) {
        if let Some(on) = group.room() {
            self.engine.rooms.hold(at, on);
        }
    }

    /// The first step of the group of the config's row `row`, joined just now, its session a task
    /// of the session's local set: it opens the group's transport as its link and sends its first
    /// JOIN. [`OpenError::Group`] when the session ended at it (its link did not open).
    #[cfg(all(feature = "group", wz_round))]
    fn first_group_step(
        &mut self,
        group: &GroupFace<SinkOf<L>, C, GroupOf<L>>,
        row: usize,
    ) -> Result<(), OpenError> {
        self.engine
            .run_tasks(&mut self.session, &mut self.registry_lend);
        if group.has_ended() {
            return Err(OpenError::Group(EndpointRefusal::new(
                EndpointAt::Group(row),
                Refusal::GroupLinkDidNotOpen,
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
        let (Some(slot), Some(join)) = (
            self.engine.groups.slot(row),
            self.engine.config.groups.get(row),
        ) else {
            return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
        };
        let halves = self
            .engine
            .transport
            .open_group(&join.endpoint)
            .map_err(|why| OpenError::Group(EndpointRefusal::new(EndpointAt::Group(row), why)))?;
        let params = join.profile.params(
            self.engine.config.whatami,
            self.engine.transport.wire_zid,
            self.engine.config.tx_queue,
            self.engine.config.link_rx,
            self.engine.policy,
            *resolve_limits(&self.engine.config),
        );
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
        >(resolve_limits(&self.engine.config));
        // A message the session puts on the group waits for room by running the session's tasks,
        // the group's among them, on the session's clock; where the read steps the group's session
        // itself, by the group's own write of its stage, on the same clock: the session's one pace.
        let at: NonNull<dyn group::Pace> = NonNull::from(&self.engine.group_pace);
        // SAFETY: the pace lies in the session's state, which does not move while the engine
        // stands, and every join, seat and driver that holds the handle is let go of before it
        // (`EngineHalf::group_pace`).
        let pace = unsafe { PlacedRef::of_place(at) };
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
            policy: self.engine.policy,
            limits: *resolve_limits(&self.engine.config),
            pace,
            gates,
            #[cfg(feature = "queryable")]
            generation,
        })
    }

    /// Join the group the config states in row `row` as the face `face` names, whose
    /// tables the registry holds at its place: the stack joins the group, and its session, with a
    /// fresh dispatcher, is spawned on the session's local set, its first step the caller's
    /// (`Self::first_group_step`). [`OpenError::Group`] when the stack joins no such group.
    #[cfg(all(feature = "group", wz_round))]
    fn join_group(
        &mut self,
        face: HeldFace,
        row: usize,
    ) -> Result<GroupFace<SinkOf<L>, C, GroupOf<L>>, OpenError> {
        let joining = self.group_joining(face, row)?;
        let answering = group::Answering {
            row,
            told: joining.declarations,
        };
        #[cfg(feature = "queryable")]
        let generation = joining.generation;
        #[cfg(feature = "queryable")]
        // SAFETY: the dispatch is held by the group's task, which the engine's links' end stops
        // and runs to its end (`Core::end_links`) before the session's state, which owns the
        // plane, is dropped.
        let dispatch = group::dispatch::<SinkOf<L>, C, GroupOf<L>, _>(
            self.registry_lend.clone(),
            face,
            answering,
            unsafe { self.session.plane.share() },
            generation,
        );
        #[cfg(not(feature = "queryable"))]
        let dispatch = group::dispatch::<SinkOf<L>, C, GroupOf<L>, _>(
            self.registry_lend.clone(),
            face,
            answering,
        );
        GroupFace::join(&self.engine.local, joining, dispatch, L::hold_group)
            .map_err(OpenError::NoTask)
    }

    /// Join the group the config states in row `row` as the face `face` names, whose
    /// tables the registry holds at its place, where the read steps the group's session itself:
    /// the stack joins the group, and the face owes the row of its place in the read slots' table
    /// what the row's slot takes of the join, its session, with a fresh dispatcher, built in the
    /// row by the slot's holder (`CoopEngine::group_look`). Its first step is the read's, which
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
        GroupFace::join(
            joining,
            #[cfg(feature = "queryable")]
            plane,
            L::hold_group,
        )
        .ok_or(OpenError::HeapRefused)
    }

    /// The face of the least id past `after` (any, for none) whose link is up and that `reach`
    /// takes a get to, when `remote`: how a get limited to a set, or a querier's under
    /// `write-filter-scope = link`, walks the faces it asks, in the order
    /// `TransportState::next_up_face` walks them.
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
            .filter(|(_, place)| place.face.up(place.row).is_some() && reach.face(place.row))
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
        let pool = self.engine.rx_shares.as_ref()?;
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
    /// filter counts.
    fn up_wires_on<'r>(
        &'r self,
        reach: Reach<'r>,
    ) -> impl Iterator<Item = (usize, &'r FaceLink<C, L>)> + 'r {
        self.session
            .faces
            .placed()
            .filter(move |(_, place)| reach.face(place.row))
            .filter_map(|(at, place)| Some((at, place.face.up(place.row)?)))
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

    /// `step` on the batch window of each group the session joined, under the session's lock,
    /// which a group's stage is written under where each group's session is a task: how many
    /// groups' windows took it.
    #[cfg(all(feature = "group", wz_round))]
    fn batch_groups(&self, step: BatchStep) -> usize {
        self.engine
            .groups
            .joins()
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
    /// the last that holds it: read while the rows stand. `None` when the entity's key is named by
    /// no declaration, or another entity holds it too. The one reading of a last hold for every
    /// kind of entity and for the key's own release.
    #[inline(never)]
    fn prefix_retraction(&self, prefix: Option<KeyexprHandle>) -> Option<usize> {
        let prefix = prefix.filter(|&prefix| {
            tables(&self.session.app)
                .keyexprs()
                .get(prefix)
                .is_some_and(|row| row.holds() <= 1)
        })?;
        Some(self.place_of(DeclaredRow::of(prefix)))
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
        legs: &mut Legs<'_, C, L>,
    ) -> Option<Option<wz_session_core::session_tables::TakenRow<CoopRows>>> {
        // What the links are told is read while the row stands. A row of an earlier generation
        // stands in no slot, and is retracted by nothing.
        let (id, (prefix, named)) = tables(&self.session.app).entity_of(row)?;
        // The links are asked while the rows stand, which are their places in the replay's order:
        // the entity's, then the declarations', which come before every entity.
        let place = self.place_of(row);
        let keyexpr_place = self.prefix_retraction(prefix);
        let named_place = self.prefix_retraction(named);
        // The faces and groups told it are those its links admit.
        let links = tables(&self.session.app).links_of(row);
        let undeclared = tables_mut(&mut self.session.app).undeclare_row(row)?;
        // The rows went before the links and the groups are told: a send never finds the tables
        // borrowed. The retraction names the key as the row named it, from the facts the row
        // handed as it went, which hold its key past the row.
        let gone = tell
            .then(|| retraction_of(row.table, id, undeclared.retraction.as_ref()))
            .flatten();
        self.retract(place, gone, links, legs);
        self.retract_keyexpr(keyexpr_place, undeclared.keyexpr, legs);
        self.retract_keyexpr(named_place, undeclared.named, legs);
        Some(undeclared.taken)
    }

    /// Give back one hold of the declaration `row` names, the last retracting it: its place read
    /// while it stands, then its row let go of, then the links told. The one body of a key's
    /// release, for a holder the program keeps and for a write filter's row alike.
    fn let_go_of_keyexpr(&mut self, row: KeyexprHandle, legs: &mut Legs<'_, C, L>) {
        let place = self.prefix_retraction(Some(row));
        let retracted = tables_mut(&mut self.session.app).undeclare_keyexpr(row);
        // The row went before the links are told: a send never finds the table borrowed.
        self.retract_keyexpr(place, retracted, legs);
    }

    /// Take back the key expression declaration `row` names, which failed whole as it was announced
    /// (`Core::announce_whole`): its place is read while it stands, its row goes, and every face's
    /// replay is moved past the place it counted it at. No destination is told: none took it, and
    /// no group was told it.
    fn take_back_keyexpr(&mut self, row: KeyexprHandle, legs: &mut Legs<'_, C, L>) {
        let place = self.place_of(DeclaredRow::of(row));
        tables_mut(&mut self.session.app).undeclare_keyexpr(row);
        self.retract(place, None, RowLinks::ANY, legs);
    }

    /// Tell the links whose peers were told of it, and each group the session joined, that the
    /// declaration `mapping_id`, which lay at `place` in the replay's order, is retracted, once the
    /// tables let it go: what its last holder's going sends, after the rows went, so a send never
    /// finds the tables borrowed.
    #[inline(never)]
    fn retract_keyexpr(
        &mut self,
        place: Option<usize>,
        mapping_id: Option<ExprId>,
        legs: &mut Legs<'_, C, L>,
    ) {
        let (Some(place), Some(mapping_id)) = (place, mapping_id) else {
            return;
        };
        self.retract(
            place,
            Some(Delta::KeyexprGone(mapping_id)),
            RowLinks::ANY,
            legs,
        );
    }

    /// Ask each link, through `legs`, and each group the session joined for the tokens of the
    /// liveliness subscriber `handle`, from its row as it stands now. A subscriber its own
    /// history's callback undeclared asks nothing: its row is gone, and so is its place in the
    /// replay's order.
    #[cfg(feature = "liveliness")]
    fn ask_liveliness_subscriber(
        &mut self,
        handle: LivelinessSubscriberHandle,
        legs: &mut Legs<'_, C, L>,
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

    /// Move each group on (`Self::upkeep_group`), where each group's session is a task of the
    /// session's local set: the round's bookkeeping walks the face table for them.
    #[cfg(all(feature = "group", wz_round))]
    fn poll_groups(&mut self, redial_ms: Option<u64>) {
        let now_us = self.engine.clock.now_us();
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
    /// (`CoopEngine::row_turn`), so no read walks the face table again for the groups.
    #[cfg(feature = "group")]
    fn upkeep_group(&mut self, at: usize, now_us: u64, redial_ms: Option<u64>) {
        let again_at = |ms: u64| now_us.saturating_add(ms.saturating_mul(1000));
        let Some(group) = group_at_mut(&self.session.faces, &mut self.engine.groups, at) else {
            return;
        };
        let id = group.id();
        let row = group.row();
        let face = HeldFace::new(group.at(), id);
        #[cfg(wz_round)]
        let outcome = group.take_outcome(&self.engine.local);
        #[cfg(not(wz_round))]
        let outcome = group.take_outcome();
        if let Some(outcome) = outcome {
            // What the join received is retired as its end is read: a join of the group again
            // places its cells in the group's row, the ended join's own let go of.
            #[cfg(feature = "resource-snapshot")]
            self.engine.retired_groups.retire(&group.ended_reading());
            self.engine.lose_link(&mut self.session, id);
            self.members_went(face.at());
            if let (true, Some(ms)) = (outcome.warrants_rejoin(), redial_ms) {
                self.rejoin_group_at(at, again_at(ms));
            }
            return;
        }
        let due = group_at(&self.session.faces, &self.engine.groups, at)
            .is_some_and(|group| group.rejoin_due(now_us));
        if due {
            let joined = self.join_group(face, row);
            #[cfg(wz_round)]
            let joined =
                joined.and_then(|group| self.first_group_step(&group, row).map(|()| group));
            match joined {
                Ok(joined) => {
                    self.hold_group_room(face.at(), &joined);
                    // Where the read steps the group's session itself, the new join's
                    // session is built in the row of the group's place by the turn of the row
                    // that made the join, in the place of the one that ended
                    // (`CoopEngine::group_look`).
                    // The liveliness subscribers ask the group again, as they would have
                    // had it been there when they were declared, as the tokio engine's
                    // group asks again when it comes up. What the session announced is
                    // not told again: neither upstream tells a group that comes up of
                    // the entities a session already holds.
                    // Where each face's session is a task they ask it now, through the join's
                    // stage; where the read steps it, its turn asks once it holds the row's send
                    // place (`Self::ask_group`).
                    #[cfg(all(feature = "liveliness", wz_round))]
                    self.ask_liveliness_of(&joined, &joined.send_tx());
                    #[cfg(all(feature = "liveliness", not(wz_round)))]
                    joined.owe_liveliness_ask();
                    if let Some(ended) =
                        group_at_mut(&self.session.faces, &mut self.engine.groups, at)
                    {
                        // A change of a member untold outlives the join that ended in the
                        // member's peer row of the group's face; what the join received was
                        // retired as its end was read.
                        *ended = joined;
                    }
                }
                Err(_) => {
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
    #[cfg(all(feature = "group", wz_round))]
    fn ask_group_for_keyexprs(&mut self, at: usize) {
        let Some(group) = group_at(&self.session.faces, &self.engine.groups, at) else {
            return;
        };
        if group.owes_keyexpr_ask() {
            if let Some(interest_id) = self.session.take_entity_id() {
                group.ask_keyexprs(&group.send_tx(), u64::from(interest_id));
            }
        }
    }

    /// What the group at place `at` owes its members, asked through `push`, the group's send part
    /// as the read's hold of the group's row's send place reaches it, with the session taken after
    /// that place (`CoopEngine::group_look`): its members' keyexprs once the join's first JOIN has
    /// left, as `Self::ask_group_for_keyexprs` asks them where each face's session is a task,
    /// and, for a join again, the tokens of each of the session's liveliness subscribers.
    #[cfg(all(feature = "group", not(wz_round)))]
    fn ask_group(&mut self, at: usize, push: &dyn group::GroupPush) {
        let Some(group) = group_at(&self.session.faces, &self.engine.groups, at) else {
            return;
        };
        if group.owes_keyexpr_ask() {
            if let Some(interest_id) = self.session.take_entity_id() {
                group.ask_keyexprs(push, u64::from(interest_id));
            }
        }
        #[cfg(feature = "liveliness")]
        if group.take_liveliness_ask() {
            self.ask_liveliness_of(group, push);
        }
    }

    /// Ask `group`, through `push`, for the tokens of each of the session's liveliness subscribers
    /// whose links reach it, each read off its row as a link is told it (`replay::declared_value`)
    /// and told in the group's own words (`GroupFace::tell`): what a join again owes the group. A
    /// subscriber limited to a set asks the groups whose slots it names alone.
    #[cfg(all(feature = "group", feature = "liveliness"))]
    fn ask_liveliness_of<P: group::GroupPush + ?Sized>(
        &self,
        group: &GroupFace<SinkOf<L>, C, GroupOf<L>>,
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

    /// Take the connections that wait on the ports the session listens on, each as a face of its
    /// own. A port that had no socket or buffer for one just now is looked at again on the next
    /// step, and one that is broken for good is let go of.
    #[cfg(all(feature = "listen", wz_round))]
    fn accept_links(&mut self) {
        let mut at = 0;
        while let Some((opened, endpoint, port)) = self.engine.transport.next_accepted(&mut at) {
            self.accept_face(opened, endpoint, port);
        }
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
    /// the bookkeeping's due and a periodic job's, `NO_DUE` for neither: what the end of a read's
    /// pass reads (`CoopEngine::end_pass`), read once for every reading of the clock.
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    fn quiet_due_ms(&self) -> u64 {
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
        #[cfg(feature = "liveliness")]
        let owed = owed || self.session.faces.retracting();
        if owed {
            return DUE_READ_ANEW;
        }
        let due_us = self.engine.ledger.next_due_us();
        #[cfg(feature = "ticker")]
        let due_us = self
            .engine
            .tickers
            .next_due_ms()
            .map_or(due_us, |due_ms| due_us.min(due_ms.saturating_mul(1000)));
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
    #[cfg(all(
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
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
        match self.engine.due_left.get() {
            Some((left, due_ms)) if left == inputs => due_ms,
            _ => {
                let due_ms = self.quiet_due_ms();
                self.engine.due_left.set(Some((inputs, due_ms)));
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
    /// (`direct`): the session keeps no copy of it. A face whose row is `lent` to a step on another
    /// thread is passed over (`direct`).
    fn idle_wait(
        &mut self,
        room: &mut WaitRoom,
        #[cfg(not(wz_round))] faces_due_us: u64,
        #[cfg(not(wz_round))] lent: impl RowsLent,
        most_ms: u32,
    ) -> IdleWait {
        #[cfg(wz_round)]
        let lent = NoRowsLent;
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
        let own = self.left_ms().min(self.engine.config.idle_wait_ms);
        let now_us = self.now_us();
        let timer_us = self.engine.local.runtime().timers().next_deadline_us();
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
        let group_took = TransportState::<L, C>::group_took_input(self.engine.groups.joins());
        let due_ms = [
            #[cfg(feature = "query")]
            self.session.next_get_deadline_ms(),
            self.session
                .faces
                .faces()
                .filter_map(|face| face.replay.next_turn_ms())
                .min(),
            #[cfg(feature = "ticker")]
            self.engine.tickers.next_due_ms(),
            // The one link the read steps itself, by its life and its session's deadlines.
            #[cfg(not(wz_round))]
            (faces_due_us != u64::MAX).then_some(faces_due_us.div_ceil(1000)),
            // Where the read steps each group itself, a group's due is its row's, read above with
            // the faces': its turn writes it, and a send that leaves it due off the lock marks it
            // (`CoopEngine::group_sent`). Where each group is a task, its own.
            #[cfg(all(feature = "group", wz_round))]
            if group_took {
                None
            } else {
                TransportState::<L, C>::groups_due_ms(self.engine.groups.joins())
            },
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
    /// (`group::awaited_alone`): none where the session has no wake, and none where the clock is
    /// one the program moves, whose word that it moved only the wake carries.
    #[cfg(all(feature = "group", not(wz_round)))]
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
                .map(|wake| wz_runtime_coop::session_drive::LinkWait::input(wake.on))
        }
        #[cfg(not(any(feature = "time-base", all(feature = "threads", feature = "query"))))]
        {
            None
        }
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
        let most = if TransportState::<L, C>::group_unwaited(self.engine.groups.joins()) {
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
        let (most, beside) = wake_beside(most, moves, self.engine.wake.as_ref());
        #[cfg(not(any(feature = "time-base", feature = "threads")))]
        let beside = None;
        #[cfg(feature = "group")]
        let groups = TransportState::<L, C>::group_inputs(self.engine.groups.joins());
        #[cfg(not(feature = "group"))]
        let groups = core::iter::empty();
        self.engine.transport.idle_wait(
            room,
            WaitedFaces::beside(&self.session.faces, lent),
            groups,
            most,
            &mut now_us,
            beside,
        )
    }

    /// Whether a link of the session holds input it has already taken from its stack, or a group
    /// took a datagram its next step reads: what makes a read's wait none ([`Self::idle_wait`]).
    fn holds_input(&self) -> bool {
        self.holds_input_beside(NoRowsLent)
    }

    /// [`Self::holds_input`], a face whose row is `lent` to a step on another thread passed over:
    /// what makes the wait of a read that leads others none (`direct`).
    fn holds_input_beside(&self, lent: impl RowsLent) -> bool {
        #[cfg(feature = "group")]
        if TransportState::<L, C>::group_took_input(self.engine.groups.joins()) {
            return true;
        }
        self.engine
            .transport
            .holds_input(WaitedFaces::beside(&self.session.faces, lent))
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
        // A dial under way is let go of: its connection is not made. The ports are let go of
        // first, so no connection is taken while the faces are ended. The one link a read steps
        // itself holds its dial beside it, let go of with it, and no port (`direct`).
        #[cfg(wz_round)]
        self.engine
            .transport
            .links
            .end_dials_and_ports(&mut self.session.faces);
        // Each group's session is asked to stop, and its next step, taken here, tells the group it
        // leaves and lets the group's link go; its tables go with the other faces' below.
        #[cfg(feature = "group")]
        if TransportState::<L, C>::stop_groups(self.engine.groups.joins()) {
            // Where the read steps each group's session itself, the session in each group's row
            // left the group before (`CoopEngine::leave_group_rows`).
            #[cfg(wz_round)]
            self.engine
                .run_tasks(&mut self.session, &mut self.registry_lend);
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
                face.replay.discard();
                // The link a dial made and no handshake took goes with the dial.
                #[cfg(not(wz_round))]
                face.let_go_opened();
            });
        // Every place but the dial role's went with its face's record, its row with it.
        for at in 1..self.session.faces.places() {
            self.session.faces.let_go(at);
        }
        self.engine.rooms.forget_all();
        #[cfg(all(feature = "query", any(feature = "listen", feature = "group")))]
        let gone = 1..self.session.faces.places();
        self.session.departed.faces_ended(
            #[cfg(all(feature = "query", any(feature = "listen", feature = "group")))]
            tables_mut(&mut self.session.app),
            #[cfg(all(feature = "query", any(feature = "listen", feature = "group")))]
            gone,
            &self.session.matching,
        );
        // Each link's task sees its end. The one link a read steps itself is no task: its session
        // goes with the face that holds it (`direct`).
        #[cfg(wz_round)]
        self.engine
            .run_tasks(&mut self.session, &mut self.registry_lend);
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> EngineHalf<L, C> {
    /// Run a session over `opened` as face `face`, in `role`: the handshake begun, its task
    /// spawned on the session's local set and stepped once so that an initiator's InitSyn is sent
    /// now and not after the wait of the next read. The link is the same whichever end opened
    /// it; the role is the handshake's alone. [`TransportRefusal::EntropyUnavailable`] when the
    /// platform gives no cookie key for the attempt.
    #[cfg(wz_round)]
    fn open_wire(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
        registry_lend: &mut RegistryLend<FaceRec<C, L>>,
        face: HeldFace,
        opened: OpenedLink<L::Pump, LinkCount>,
        role: SessionRole,
        endpoint: Option<&DialEndpoint>,
    ) -> Result<WireOf<C, L>, TransportRefusal> {
        let wire = self.start_wire(session, registry_lend, face, opened, role, endpoint)?;
        // Placed in its face by the caller, the one reader of the session: a stack whose waits
        // are registrations takes the link's input once here, for the link's life.
        if let Some(on) = wz_runtime_coop::faces::FaceWire::input_wait(&wire) {
            LinkWaits::attach(self.rooms.waits(), on);
        }
        self.run_tasks(session, registry_lend);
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
        session: &mut SessionState<FaceRec<C, L>>,
        registry_lend: &mut RegistryLend<FaceRec<C, L>>,
        face: HeldFace,
        opened: OpenedLink<L::Pump, LinkCount>,
        role: SessionRole,
        endpoint: Option<&DialEndpoint>,
    ) -> Result<WireOf<C, L>, TransportRefusal> {
        let params = self.link_params()?;
        // A face held has its record, whose slot the link's end owes into: reached where the
        // record lies, in the face's place, which the table's store holds apart from the
        // session's state the link's making borrows.
        let Some(owed) = session
            .faces
            .face(face.at())
            .map(|record| NonNull::from(&record.owed))
        else {
            return Err(TransportRefusal::NoTask(SpawnRefusal::NoTaskCell));
        };
        // The link's session is the transport's to make; what the session's tables keep of the
        // link, its gates and what its task hands its reads to are the session's (`LinkMaking`).
        let mut calls = LinkMaking {
            session: &mut *session,
            face,
            #[cfg(feature = "shared-key-ids")]
            reads_key_ids: false,
            registry_lend,
            limits: resolve_limits(&self.config),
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
            self.link_tables(session, face, reads_key_ids);
        }
        made
    }

    /// Tell the set of face `face`, in its record, what each link it is opened over states: the
    /// answer its session gives a query of its peer whose key its tables cannot resolve, the
    /// session's policy, and, where the link was handed them (`reads_key_ids`), the key ids every
    /// node shares, which its tables read from then on. Before the link carries anything.
    fn link_tables(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
        face: HeldFace,
        reads_key_ids: bool,
    ) {
        let answer = self.policy.query_unanswerable_final();
        let reply_keys = self.config.reply_keys;
        if let Some(set) = session.faces.set_mut(face) {
            set.answer_unresolved_with(answer);
            set.read_reply_keys_in(reply_keys);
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
        };
        Ok(params)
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
        session: &mut SessionState<FaceRec<C, L>>,
        at: usize,
        row: usize,
        read: &mut ReadDial<L::Pump>,
        last: &mut Option<TransportRefusal>,
    ) -> LinkInput {
        match self.transport.dial_row(&mut session.faces, at, row) {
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
        session: &mut SessionState<FaceRec<C, L>>,
        registry_lend: &mut RegistryLend<FaceRec<C, L>>,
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
                    session,
                    registry_lend,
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
                    .put_link(&mut session.faces, at, Link::Wire(wire));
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

    /// The counts of the changes the step's bookkeeping follows, as they stand.
    fn seen(&self, session: &SessionState<FaceRec<C, L>>) -> Seen {
        Seen {
            moves: self.transport.links.moves(),
            written: session.matching.written(),
        }
    }

    /// Settle the ledger after the bookkeeping ran: due at the earliest of the links' due time
    /// and the gets' deadlines, and owed at once while the links are not settled, which a step
    /// moves on by what it reads.
    fn settle_ledger(&mut self, session: &mut SessionState<FaceRec<C, L>>) {
        // The tables keep the earliest deadline of a standing get, a snapshot's among them, read
        // with no walk.
        #[cfg(feature = "query")]
        let gets_due_ms = session.next_get_deadline_ms().unwrap_or(u64::MAX);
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
            session
                .faces
                .faces()
                .filter_map(|face| face.replay.next_turn_ms())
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

    /// What a lost link of the face at `at`, numbered `id`, takes with it: its peer's chains,
    /// its room, what its peer declared, and the face's watchers are told it went, for `told`
    /// when the caller read why off the link's session, else for what the row or the link says.
    fn lose_face_link(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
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
        let facts = session.faces.face(at).and_then(|face| face.facts.as_ref());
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
            face.replay.discard();
            face.facts = None;
        }
        self.rooms.forget(at);
        self.lose_link(session, id);
    }

    /// [`Self::bring_up_with`] where the face's record holds its link's session itself: what the
    /// link says of its peer is read off it in place.
    #[cfg(wz_round)]
    fn bring_up(&mut self, session: &mut SessionState<FaceRec<C, L>>, at: usize, now_us: u64) {
        let facts = match session
            .faces
            .face(at)
            .and_then(|face| face.link.wire())
            .map(|wire| wire.try_session(|session| UpFacts::of(session)))
        {
            Some(Lend::Lent(facts)) => facts,
            _ => return,
        };
        self.bring_up_with(session, at, now_us, facts);
    }

    /// The face at `at`, whose handshake completed, holds its link up, its peer as `facts` says:
    /// what the session holds is
    /// declared over it from here on, and the watchers of the faces are told it came up. The link
    /// was admitted in its handshake (`install_link_admission`), so a link that got this far is
    /// the session's link to its node, and no other link to the node is kept beside it. A first
    /// turn the replay is given up on ends the link at once, and the next pass over the faces
    /// takes it as lost (`poll_face`). Where the read steps the link itself, it reads `facts`
    /// off its own handle on the link's actions, so nothing of the face's send place is lent.
    fn bring_up_with(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
        at: usize,
        now_us: u64,
        facts: UpFacts,
    ) {
        let Some(face) = session.faces.face(at) else {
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
        let told = facts.row.is_some() && session.faces_watched();
        #[cfg(wz_initial_final)]
        let peer_hat = facts.peer_hat;
        if let Some(face) = self.transport.links.face_mut(&mut session.faces, at) {
            // The names the row names are the face's from here on, kept with its place.
            #[cfg(feature = "connectivity")]
            let facts = facts.names_into(&mut face.names);
            face.facts = Some(facts);
        }
        // The link is now one the session's sends go through: what was planned over the links
        // before it no longer holds (`LinkSupervisor::generation`).
        self.transport.links.establish(&session.faces, at);
        #[cfg(wz_initial_final)]
        self.owe_link_initial_final(session, at, peer_hat);
        #[cfg(wz_round)]
        if self.begin_replay(
            session,
            at,
            now_us / 1000,
            &mut Legs::now(core::marker::PhantomData, None),
        ) == TurnEnd::EndsLink
        {
            self.transport.links.abort_link(&session.faces, at);
        }
        // The one link's first turn goes through its wire, which the read takes with the link's
        // place once the look that brought it up has let go of the session's lock
        // (`CoopEngine::turn_replay`).
        #[cfg(not(wz_round))]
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
    fn remove_face(&mut self, session: &mut SessionState<FaceRec<C, L>>, at: usize) {
        // A face still owed its departure untold or its lost link's tokens keeps its place, with
        // its tables, until it is owed nothing.
        #[cfg(any(feature = "connectivity", feature = "liveliness"))]
        if self.keep_departed(session, at) {
            return;
        }
        // The tables go with the face's record, which is dropped where it lies.
        if let Some(id) = session.faces.get(at).map(|place| place.row.id) {
            session.departed.remove_face(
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
    fn lose_link(&mut self, session: &mut SessionState<FaceRec<C, L>>, id: FaceId) {
        Dispatch::over(&mut *session).lose_face(id);
        // A read that steps its one link itself hands the tokens owed after it lets go of the
        // session (`tokens`).
        #[cfg(all(feature = "liveliness", wz_round))]
        self.retract_owed(session);
    }

    /// Retract the tokens the peers of lost links declared, as many as the round of deliveries
    /// takes now, each a record of it, and tell the round whether any is still owed: while one is,
    /// no link is read, so a token's `Delete` comes before anything a link brings after its loss,
    /// and none is dropped. Each `Delete` is a record of a token for every liveliness subscriber
    /// the session's limits admit.
    #[cfg(all(feature = "liveliness", wz_round))]
    fn retract_owed(&mut self, session: &mut SessionState<FaceRec<C, L>>) {
        // A token's record owes a callback to each liveliness subscriber the session admits.
        let callbacks = crate::round::session_liveliness::<{ caps::MAX_LIVELINESS_SUBSCRIPTIONS }>(
            resolve_limits(&self.config),
        )
        .max(1);
        let room = crate::round::ReadRoom { callbacks };
        let mut hand = Dispatch::over(&mut *session);
        // The round the dispatch delivers to, read apart from the dispatch that writes the faces.
        let round = hand.state.delivery.round;
        // SAFETY: `Core` is reached under the session's lock alone, the round writer's lock.
        let mut has_room = || unsafe { round.has_room(room) };
        let done = hand.retract_owed(&mut has_room);
        round.owe(wz_session_core::round::Owing::Retractions, !done);
        #[cfg(feature = "listen")]
        self.let_go_retracted(session);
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
    fn run_tasks(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
        registry_lend: &mut RegistryLend<FaceRec<C, L>>,
    ) {
        #[cfg(all(test, feature = "std"))]
        self.task_clock_reads.set(self.task_clock_reads.get() + 1);
        let now_us = self.clock.now_us();
        self.run_tasks_at(session, registry_lend, Some(now_us));
    }

    /// [`Self::run_tasks`] with no reading of the clock: the timers due by `due_at` are woken
    /// first when it is given, none when it is not ([`CoopLocalSet::run_ready`]).
    /// Out of line: every pass of the session's tasks is made here, the lend around them one body.
    #[cfg(wz_round)]
    #[inline(never)]
    fn run_tasks_at(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
        registry_lend: &mut RegistryLend<FaceRec<C, L>>,
        due_at: Option<u64>,
    ) {
        let Self {
            local,
            transport: TransportState { router, lend, .. },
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
            #[cfg(all(feature = "link-admission", not(wz_on_use)))]
            admission: core::mem::size_of::<Admission<C>>(),
            #[cfg(all(not(wz_round), not(wz_on_use)))]
            direct_face: Self::DIRECT_FACE_BYTES,
            #[cfg(all(feature = "group", not(wz_on_use)))]
            group_row: Self::GROUP_ROW_BYTES,
            #[cfg(all(feature = "group", not(wz_round), not(wz_on_use)))]
            group_reply: Self::GROUP_REPLY_BYTES,
            #[cfg(wz_face_spans)]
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
        // Nothing holds the link up while the program's steps bring it up, so a write made
        // meanwhile goes nowhere: it is refused and counted rather than dropped unseen.
        if until == OpenUntil::DialBegun {
            engine
                .unlinked_writes
                .refused
                .store(true, Ordering::Relaxed);
        }
        engine.open_links(until)?;
        Ok(engine)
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
        let OpenInput { config, endpoints } = input;
        admit_sn_widths(&config)?;
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        admit_carrier(&config)?;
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
        // The rows of the groups the config states, as many as the open makes a place for (one, the
        // session's transport, unless `multicast-beside-unicast` holds groups beside its links),
        // each made where it lies and kept there for the session's life: the arena's, or, where the
        // tables take their memory on use, the allocator's, taken now; with them the replies each
        // group's session queues while another holder has its row's send place, where the read
        // steps it.
        #[cfg(all(feature = "group", not(wz_round)))]
        let reply_shape = lent.group_replies;
        #[cfg(all(feature = "group", wz_round))]
        let reply_shape = group::NO_REPLY_SLOTS;
        #[cfg(all(feature = "group", not(wz_on_use)))]
        let group_rows = group::GroupTable::<SinkOf<L>, C, GroupOf<L>>::lent_in(
            lent.arena.arena_mut(),
            crate::arena::group_rows(config.groups.len()),
            reply_shape,
        )
        .map_err(ArenaRefused::Lend)?;
        #[cfg(all(feature = "group", wz_on_use))]
        let group_rows = group::GroupTable::<SinkOf<L>, C, GroupOf<L>>::counted(
            crate::arena::group_rows(config.groups.len()),
            reply_shape,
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
        // plane lies in the region where the build fixes the session's shape, or in the session's
        // own state where its tables take their memory on use, never in this frame.
        // SAFETY: the state's places were placed by the open's lend and its faces' field is
        // reached by this write alone; the block is held by `Core` after the session's state,
        // which holds the plane's owner, and neither moves nor goes back before it.
        #[cfg(feature = "connectivity")]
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
        // SAFETY: as above, for the places of the faces' rooms.
        let room_places = unsafe { core::ptr::read(&lent.room_places) };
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
                direct::SessionDue::new(
                    clock.clone(),
                    config.idle_wait_ms,
                    Core::<L, C>::left_due_ms,
                ),
            )
        };
        let at = core_at.as_ptr();
        // The one pace every join of a group waits with: made once for the session, each join
        // holding a handle on it, so no join makes one of its own (`Core::group_joining`).
        #[cfg(all(feature = "group", wz_round))]
        let group_pace = group::SessionPace {
            local: local.clone(),
            clock: clock.clone(),
            waits: rooms.waits().clone(),
        };
        #[cfg(all(feature = "group", not(wz_round)))]
        let group_pace = group::ClockPace {
            clock: clock.clone(),
            waits: rooms.waits().clone(),
        };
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
            addr_of_mut!((*at).engine.local).write(local);
            addr_of_mut!((*at).engine.clock).write(clock);
            addr_of_mut!((*at).engine.rooms).write(rooms);
            let transport = addr_of_mut!((*at).engine.transport);
            #[cfg(feature = "listen")]
            addr_of_mut!((*transport).tx_pool_short).write(lent.tx_pool_short);
            // The dial role's row at the first place of the session's table of faces, its set made
            // where it lies: lent its rows from the first place's span, counted, or placed over the
            // rows the region keeps for the place.
            let made = lent.faces.take(0, FaceKind::Dial, |place, sets| {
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
            addr_of_mut!((*transport).endpoints).write(core::ptr::read(&lent.transport.endpoints));
            #[cfg(feature = "group")]
            addr_of_mut!((*at).engine.groups).write(group_rows);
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
            #[cfg(any(feature = "time-base", feature = "threads"))]
            addr_of_mut!((*at).engine.wake).write(wake);
            #[cfg(all(not(wz_round), not(wz_on_use)))]
            addr_of_mut!((*at).engine.rx_shares).write(rx_shares);
            addr_of_mut!((*at).engine.entropy).write(entropy);
            addr_of_mut!((*at).engine.config).write(config);
            addr_of_mut!((*at).engine.policy).write(policy);
            addr_of_mut!((*at).engine.released).write(false);
            addr_of_mut!((*at).engine.seat).write(seat::SeatMark::new());
            #[cfg(all(feature = "resource-snapshot", feature = "group"))]
            addr_of_mut!((*at).engine.retired_groups)
                .write(wz_session_core::resource_snapshot::BuildReceiveLedger::new());
            #[cfg(feature = "group")]
            addr_of_mut!((*at).engine.group_pace).write(group_pace);
            #[cfg(wz_round)]
            addr_of_mut!((*at).engine.links_settled).write(None);
            addr_of_mut!((*at).engine.ledger).write(ledger);
            #[cfg(all(
                not(wz_round),
                feature = "threads",
                any(feature = "listen", feature = "group")
            ))]
            addr_of_mut!((*at).engine.due_left).write(core::cell::Cell::new(None));
            #[cfg(all(
                test,
                all(
                    not(wz_round),
                    feature = "threads",
                    any(feature = "listen", feature = "group")
                )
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
            #[cfg(all(feature = "group", wz_round))]
            addr_of_mut!((*at).engine.group_reads).write(0);
            #[cfg(all(
                test,
                feature = "std",
                feature = "group",
                feature = "app-transport",
                not(feature = "threads")
            ))]
            addr_of_mut!((*at).engine.group_places_made).write(0);
            #[cfg(all(test, feature = "std"))]
            addr_of_mut!((*at).engine.task_clock_reads).write(core::cell::Cell::new(0));
            #[cfg(feature = "ticker")]
            addr_of_mut!((*at).engine.tickers).write(Tickers::reserved(caps::MAX_TICKERS));
            addr_of_mut!((*at).engine.session_time).write(session_time);
            addr_of_mut!((*at).engine.places).write(core::ptr::read(&lent.places));
            #[cfg(wz_on_use)]
            addr_of_mut!((*at)._handle).write(core::ptr::read(&lent.handle_block));
            addr_of_mut!((*at)._steps).write(core::ptr::read(&lent.steps));
            #[cfg(feature = "link-admission")]
            addr_of_mut!((*at)._admission).write(admission);
            #[cfg(all(wz_round, wz_on_use))]
            addr_of_mut!((*at)._row_gates).write(row_gates);
            #[cfg(all(any(feature = "listen", feature = "group"), not(wz_round)))]
            addr_of_mut!((*at).engine.face_chains)
                .write(core::ptr::read(&lent.transport.reassembly));
            addr_of_mut!((*at)._state).write(core::ptr::read(&lent.state));
            #[cfg(not(wz_on_use))]
            addr_of_mut!((*at).arena).write(core::ptr::read(&lent.arena));
        }
        // Each field of the state, of its transport and of its session is written above, one
        // statement each: a field added to any of them and not there fails this pattern.
        let _every_field_is_written = |core: &Core<L, C>| {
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
                                gate_cells: _,
                                actions_cells: _,
                                row_gates: _,
                                #[cfg(feature = "shared-key-ids")]
                                    key_forms: _,
                                router: _,
                                lend: _,
                            },
                        #[cfg(any(feature = "time-base", feature = "threads"))]
                            wake: _,
                        #[cfg(all(not(wz_round), not(wz_on_use)))]
                            rx_shares: _,
                        entropy: _,
                        #[cfg(all(feature = "resource-snapshot", feature = "group"))]
                            retired_groups: _,
                        #[cfg(feature = "group")]
                            group_pace: _,
                        #[cfg(wz_round)]
                            links_settled: _,
                        ledger: _,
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
                            clock_reads: _,
                        #[cfg(test)]
                            link_polls: _,
                        #[cfg(test)]
                            links_let_go: _,
                        #[cfg(test)]
                            epoch_reads: _,
                        #[cfg(all(feature = "group", wz_round))]
                            group_reads: _,
                        #[cfg(all(test, feature = "std"))]
                            task_clock_reads: _,
                        session_time: _,
                        config: _,
                        policy: _,
                        released: _,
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
                        #[cfg(all(any(feature = "listen", feature = "group"), not(wz_round)))]
                            face_chains: _,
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
                #[cfg(wz_on_use)]
                    _handle: _,
                _steps: _,
                #[cfg(feature = "link-admission")]
                    _admission: _,
                #[cfg(all(wz_round, wz_on_use))]
                    _row_gates: _,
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
                room,
            }
        };
        // The handle of the reassembly table no part of the engine keeps, each Router holding one
        // of its own, is let go of where it lies.
        // SAFETY: the field is let go of once, here, and nothing reads it after.
        #[cfg(not(all(any(feature = "listen", feature = "group"), not(wz_round))))]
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
            room,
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
        let wire = core.engine.transport.wire_zid;
        // The links' milliseconds count from this reading: what the faces' rows read their links'
        // due words on.
        #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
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
        let decl_watches = core.session.decl_watches.clone();
        // SAFETY: the engine holds the handle beside the `Core` that owns the rooms, which is
        // dropped before the handle and hands out no `&mut` of them.
        let rooms = unsafe { core.engine.rooms.share() };
        let wait_before_drop_us = core.engine.config.tx_queue.wait_before_drop_us;
        let held_drop = core.engine.config.tx_queue.held_drop;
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
        #[cfg(feature = "threads")]
        let reader_wake = core.engine.wake.as_ref().map(|wake| wake.waker.clone());
        #[cfg(all(wz_leaders, not(any(feature = "listen", feature = "group"))))]
        let lead_clock = core.engine.clock.clone();
        #[cfg(wz_round)]
        let reader_own = room;
        #[cfg(not(wz_round))]
        let reader_own = direct::ReaderOwn::new(room);
        #[cfg(all(not(wz_round), feature = "group"))]
        let joins_groups = !core.engine.config.groups.is_empty();
        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
        let handed_limits = HandedLimits::new(core.engine.config.tx_queue.sizes);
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
            #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
            addr_of_mut!((*at).timers).write(direct::RowsTimers::new());
            #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
            addr_of_mut!((*at).link_timers).write(direct::LinkTimers::new());
            #[cfg(wz_face_places)]
            {
                addr_of_mut!((*at).hold_marks).write(core::sync::atomic::AtomicUsize::new(0));
                addr_of_mut!((*at).put_takes).write(AtomicU64::new(0));
            }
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
            addr_of_mut!((*at).groups_rest_owed).write(AtomicBool::new(false));
            addr_of_mut!((*at).rooms).write(rooms);
            addr_of_mut!((*at).wait_before_drop_us).write(wait_before_drop_us);
            addr_of_mut!((*at).held_drop).write(held_drop);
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
            #[cfg(wz_round)]
            addr_of_mut!((*at).matching_owed).write(AtomicBool::new(false));
            #[cfg(feature = "queryable")]
            addr_of_mut!((*at).plane).write(plane);
            #[cfg(all(feature = "query", wz_round))]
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
                #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
                    timers: _,
                #[cfg(all(not(wz_round), any(feature = "listen", feature = "group")))]
                    link_timers: _,
                #[cfg(wz_face_places)]
                    hold_marks: _,
                #[cfg(wz_face_places)]
                    put_takes: _,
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
                    groups_rest_owed: _,
                core: _,
                rooms: _,
                wait_before_drop_us: _,
                held_drop: _,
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
                seat: _,
                #[cfg(wz_plans)]
                    plans: _,
                #[cfg(feature = "threads")]
                    reader_wake: _,
                #[cfg(wz_leaders)]
                    returned: _,
                #[cfg(all(wz_leaders, not(any(feature = "listen", feature = "group"))))]
                    lead_clock: _,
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
                #[cfg(wz_round)]
                    matching_owed: _,
                #[cfg(feature = "queryable")]
                    plane: _,
                #[cfg(all(feature = "query", wz_round))]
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
        // The open is the session's reader until it returns the engine, which nothing reads before.
        let mut seat = self.seat.sit_when_free(&self.core);
        let mut held = self.core.lock_called();
        let core = &mut held.0;
        core.engine.transport.listen_on_config()?;
        // Each group's link is a task of its own, its place apart from any read's row.
        core.join_groups(|_, _| Ok(()))?;
        // Asked as the arena asked it, so the dial role's face dials exactly when its plan lent
        // it a link.
        if crate::arena::dials_of(
            core.engine.transport.endpoints.dials(),
            core.engine.transport.endpoints.listens(),
            core.engine.config.groups.len(),
        ) {
            // An open that no endpoint answers ends here: the link has not been up, so its life
            // dials none again.
            let mut last = None;
            let now_us = core.now_us();
            if core
                .give_face(0, LinkInput::Open, now_us, &mut last)
                .is_err()
            {
                return Err(walk_ended(last));
            }
            // Open once the dial's link is up, or once the node it reached is held by a face that
            // came first (a peer that listens and dials its own listener's peer).
            while until == OpenUntil::LinkUp
                && !core.engine.transport.dial_settled(&core.session.faces)
            {
                let mut wait = core.idle_wait(&mut seat, NO_STEP_BOUND_MS);
                wait.wait(core.engine.rooms.waits(), sleep_ms);
                core.engine.transport.links.seen(&core.session.faces, &wait);
                seat.put_back(wait);
                core.engine
                    .run_tasks(&mut core.session, &mut core.registry_lend);
                let now_us = core.now_us();
                if core.poll_links(None, now_us, &mut last).is_err() {
                    return Err(walk_ended(last));
                }
            }
        }
        // What the open spawned has its cells: from here a spawn finds a free cell or is refused.
        // The direct read's runtime holds no cell, and has nothing to seal.
        #[cfg(all(feature = "group", wz_round))]
        core.engine.local.runtime().seal();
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
            &self.core.lock().0.engine.transport.gate_cells,
        )
        .map(LentByteCells::in_use)
    }

    /// How many cells of the session's table of links' actions hold a link's actions, and the
    /// halves beside them, now: `None` for a session whose plan laid out no such table.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn link_actions_in_use(&self) -> Option<usize> {
        use wz_runtime_coop::link_cells::{CellSource, CountKind};
        <GateCells as CellSource<<LinkCount as CountKind>::Flag>>::table(
            &self.core.lock().0.engine.transport.actions_cells,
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
        self.core.lock().0.engine.transport.admission
    }

    /// Run `f` on the session's local set under the session's lock, for a test that spawns a
    /// task of the session's: the runtime's cells are reached under that lock (its
    /// `single-context`), so the set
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
        f(&self.core.lock().0.engine.local)
    }

    /// How many places of `kind` the ABI holds now, and how many the session's arena lends at
    /// most.
    #[cfg(all(test, feature = "std"))]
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
        self.core.lock().0.engine.task_clock_reads.get()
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
        self.core.lock().0.engine.due_readings.get()
    }

    /// How often the step's bookkeeping ran since the open (`Self::service`): what a test of the
    /// cost of a stream of input counts. Read under the lock.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn services(&self) -> usize {
        self.core.lock().0.engine.services.get()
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
            .map(|due_ms| Core::<L, C>::wait_until(u32::MAX, due_ms, core.engine.clock.now_us()))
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
        let now_ms = core
            .0
            .engine
            .session_time
            .ms_at(core.0.engine.clock.now_us());
        f(&mut core.0.engine.transport.router, now_ms)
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
        (!guard.0.engine.released).then_some(guard)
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

    /// `decide` on the session's state, telling the faces through `legs`, where no plan is written
    /// (`wz_plans` off): each send made now, through the hold an operation takes
    /// (`Self::live_on_link`), as one thread, or the round under the session's lock, has nothing
    /// to keep waiting behind a face's write. `None` once the session is closed.
    #[cfg(not(wz_plans))]
    #[inline(always)]
    fn planned<U>(
        &self,
        decide: impl FnOnce(&mut Core<L, C>, &mut Legs<'_, C, L>) -> U,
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
        decide: impl FnOnce(&mut Core<L, C>, &mut Legs<'_, C, L>) -> U,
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
        decide: impl FnOnce(&mut Core<L, C>, &mut Legs<'_, C, L>) -> U,
    ) -> Option<(U, bool)> {
        self.planned(decide).map(|decided| (decided, false))
    }

    /// A publish's leg to the faces (`LinkTx`), for one that takes the session's lock its own
    /// way: one leg through nothing, where each face's record holds its link and is reached under
    /// that lock.
    #[cfg(wz_round)]
    #[inline(always)]
    fn on_faces(
        &self,
        _droppable: bool,
        leg: impl FnOnce(LinkTxOf<'_, C, L>) -> Result<usize, FanoutError>,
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
            #[cfg(feature = "transport-stats")]
            self.unsent_drops.fetch_add(1, Ordering::Relaxed);
            return dropped;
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
        let word = ticker::runner_word();
        let mut next = match self.live() {
            Some(mut core) => core.0.engine.tickers.take_next_due(started_ms, word),
            None => return,
        };
        while let Some((id, tick)) = next {
            let goes_on = tick.call();
            let (done, after) = match self.live() {
                Some(mut core) => {
                    let now_ms = core.0.engine.clock.now_us() / 1000;
                    let done = core.0.engine.tickers.rearm(id, tick, goes_on, now_ms);
                    (done, core.0.engine.tickers.take_next_due(started_ms, word))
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
    /// it sets under the session's lock before the queuer's own delivery: a change of the faces, a
    /// declaration watch's event. A read whose records
    /// were handed in its walk (a Push to its subscribers) sets none, and enters no delivery: the
    /// entry reads the thread's word and takes the owner's place, which a read paid for nothing
    /// at each message. A word set by another thread after this read is handed out by that
    /// thread's own delivery, or by the next.
    #[cfg(not(wz_round))]
    #[inline(always)]
    fn owes_delivery(&self) -> bool {
        #[allow(unused_mut)]
        let mut owes = false;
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
            let held = &mut core.0;
            held.engine.retract_owed(&mut held.session);
            drop(core);
            if !self.hand_out() {
                break;
            }
        }
        // The legs that are over, after every reply queued before their ends: each callback is
        // dropped here, with no lock held, which is how the C program learns it (the reply
        // closure's `drop(context)`). A round another delivery still hands out may hold a reply
        // of one of them: that delivery tells the ends once it is through.
        #[cfg(all(feature = "query", wz_round))]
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
            let retired = tables
                .retire_get(handle)
                .map(|removal| removal.map(CoopGet::into_callback));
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
    fn ended_gets(&self, session: &SessionState<FaceRec<C, L>>) -> bool {
        let ended = tables(&session.app).owes_ended_get();
        #[cfg(wz_round)]
        if ended {
            self.gets_ended.store(true, Ordering::Release);
        }
        ended
    }

    /// [`Self::ended_gets`] kept in `ended`, the mark an operation of several holds carries to
    /// the end of its last, where it hands the ends out (`Self::end_gets`).
    #[cfg(feature = "query")]
    fn note_ended_gets(
        &self,
        session: &SessionState<FaceRec<C, L>>,
        ended: &core::cell::Cell<bool>,
    ) {
        if self.ended_gets(session) {
            ended.set(true);
        }
    }

    /// See the build with gets: one without ends none.
    #[cfg(not(feature = "query"))]
    #[inline(always)]
    fn ended_gets(&self, _session: &SessionState<FaceRec<C, L>>) -> bool {
        false
    }

    /// Hand out the gets a hold of this thread ended (`ended`, read under that hold by
    /// [`Self::ended_gets`]), its lock let go of: the producer of a get's end, a Final read, a
    /// deadline swept, a link lost or a leg the issue could not send, makes the get's calls itself,
    /// as zenoh-pico's Final hands a get what it held and drops it where the Final is read
    /// (`vendor/zenoh-pico/src/session/query.c` @
    /// `bool do_finalize = (pen_qry->_remaining_finals == 0);`). No list of ended gets is kept
    /// between the two: the tables mark each get's row, and the walk finds the rows so marked.
    #[cfg(all(feature = "query", not(wz_round)))]
    #[inline(always)]
    fn end_gets(&self, ended: bool) {
        if ended {
            self.hand_ended_gets();
        }
    }

    /// See the build that keeps no round: the round's delivery hands the ends out.
    #[cfg(any(not(feature = "query"), wz_round))]
    #[inline(always)]
    fn end_gets(&self, _ended: bool) {}

    /// [`Self::hand_out_ended_gets`] as a delivery of this thread's, so a callback it calls reads
    /// nothing and finds its own call. Out of line: every producer of a get's end calls this one
    /// body.
    #[cfg(all(feature = "query", not(wz_round)))]
    #[inline(never)]
    fn hand_ended_gets(&self) {
        self.deliveries.within(|_| self.hand_out_ended_gets());
    }

    /// One pass over what the session queued for the program's callbacks, under the delivery
    /// [`Self::deliver`] entered. Whether anything was handed out. The round, the matching changes
    /// and the queries each say without their locks whether they hold anything, so a pass that
    /// finds nothing, which every delivery's last pass is, takes none of their locks.
    fn hand_out(&self) -> bool {
        // The round the session wrote under its lock, in the order it was written. A build that
        // puts nothing in the round hands none out (`wz_round`, the crate's build script).
        #[cfg(wz_round)]
        let handed = self.samples.deliver();
        #[cfg(not(wz_round))]
        let handed = false;
        // A face that came up or went down, a change at a time in the order the face table made
        // them, taken out of its place under the session's lock and told to each watcher after
        // it, each taken out of its lock alone, so a sink that undeclares a watcher does not wait
        // on it. One thread hands them out at a time, so the order holds across threads.
        #[cfg(feature = "connectivity")]
        let handed = self.faces.hand_out(|| self.next_face_change()) | handed;
        // Each listener owed its verdict: without the round, the producer that read it hands it
        // out (`Self::tell_matching`).
        #[cfg(wz_round)]
        let handed = (self.matching_owed.load(Ordering::Acquire) && self.hand_matching()) | handed;
        handed
    }

    /// Each listener owed its verdict, one at a time: its callback is taken out of its row under
    /// the session's lock and called after it, and put back under the lock that looks for the
    /// next. A callback out for a call is not taken again, so two calls of one never overlap, and
    /// the thread that put it back finds the verdict it is owed since. A listener undeclared since
    /// its verdict changed is handed nothing. Whether any was called.
    fn hand_matching(&self) -> bool {
        // Each callback is moved into the walk that puts it back, so this walk itself lets none
        // go: `Self::owed_matching` is where one is.
        let mut handed = false;
        let mut called = None;
        while let Some((handle, matching, sink)) = self.owed_matching(called) {
            handed = true;
            sink.call(matching);
            called = Some((handle, sink));
        }
        handed
    }

    /// Hand out, with no lock held, the verdicts the producer's hold left owed (`owed`): a read of
    /// the listeners that found a change (`Self::read_matching`), or a listener's declaration,
    /// which is owed its first verdict whether or not a filter's status changed. Called by the
    /// producer on its own thread once it let go of that hold, as zenoh-pico calls each callback
    /// where the filter's state changed (`vendor/zenoh-pico/src/net/filtering.c` @
    /// `_z_write_filter_ctx_update_state`).
    #[cfg(not(wz_round))]
    #[inline(never)]
    fn tell_matching(&self, owed: bool) {
        if owed {
            self.deliveries.within(|_| self.hand_matching());
        }
    }

    /// See the form without the round: the round's delivery hands them out (`Self::hand_out`).
    #[cfg(wz_round)]
    #[inline(always)]
    fn tell_matching(&self, _owed: bool) {}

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
                #[cfg(wz_round)]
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
            let answer = query::answering::Answer {
                engine: self as *const Self as usize,
                generation,
                rid: query.rid(),
            };
            query::answering::HEADS.answering(answer, || {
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
    /// nothing sent for a plain put this node does not send plain (no plain way kept, or a
    /// subscriber of the session that wants it), for the caller to send it the general way.
    // Out of line: the doors' three entries send through this one body.
    #[inline(never)]
    fn put_on_links(&self, put: &PutOn<'_>) -> FilteredPut {
        // This engine offers no frame without waiting and reserves none, and honours a set of
        // links only where the build keeps sets and the session's policy admits one, so a
        // publish that states what it does not carry out is refused by name before anything is
        // sent, to a link or to a subscriber of the session: a refusal of the call, whatever its
        // filter answers.
        if let PutBy::Options(opts) = put.by {
            if let Err(refused) = link_sets::refused_of_publish(opts, || self.refuses_links()) {
                return FilteredPut::Sent(Err(refused.into()));
            }
        }
        // Each face's place is taken before the session, as every send on it takes them; one that
        // may be dropped is not held behind another holder of a face's place (`direct`). A plain
        // put's way lies in its filter's row, so it is not known before the take: it is taken as a
        // put that may not be dropped, as it was before it was one body with the publish. Where
        // each face's leg is sent after the take, the legs are judged by the way the take read
        // (`Self::put_on_faces`).
        let (droppable, remote) = match put.by {
            PutBy::Options(opts) => (
                face_send::droppable(
                    opts.reliable_bool(),
                    opts.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
                ),
                opts.allowed_destination.allows_remote(),
            ),
            PutBy::Plain(given) => (
                false,
                given.is_none_or(|params| params.destination.allows_remote()),
            ),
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
                self.on_faces(droppable, |tx| self.put_leg(put, &asked, tx))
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
            Answer::Through(keyexpr) => keyexpr,
        };
        #[cfg(not(feature = "local-subscriber"))]
        match answer {
            Answer::HeldBack => return FilteredPut::Suppressed,
            Answer::NotPlain => return FilteredPut::NotPlain,
            Answer::Through(_) => {}
        }
        let sent = match sent {
            Ok(sent) => sent,
            Err(error) => return FilteredPut::Sent(Err(error)),
        };
        // The session's own subscribers after the link, and nothing local when the link refused
        // it; a plain put one of them wants was answered `NotPlain` for the general publish.
        #[cfg(feature = "local-subscriber")]
        let sent = match put.by {
            PutBy::Options(opts) => match self.publish_to_subscribers(keyexpr, put.payload, opts) {
                Ok(more) => sent.saturating_add(more),
                Err(error) => return FilteredPut::Sent(Err(error)),
            },
            PutBy::Plain(_) => sent,
        };
        FilteredPut::Sent(Ok(sent))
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
        match Self::decide_put(&core.0, put, true) {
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
    fn decide_put<'p>(core: &Core<L, C>, put: &PutOn<'p>, first: bool) -> PutGoes<'p> {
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
        let scope = core.engine.policy.write_filter_scope();
        // A plan sends to every face, too, so a publisher limited to a set is not planned either.
        let plan_at = match (put.by, row) {
            (PutBy::Plain(None), Some(row))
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
        // Under `write-filter-scope = off` nothing is held back: the deployment's peers declare
        // nothing, so the filter's answer would hold every write back for good.
        if first
            && scope != WriteFilterScope::Off
            && !Self::filters_left_unasked(core)
            && row.is_some_and(|row| {
                !tables(&core.session.app).write_filter_row_open(row, &Peers::of(&core.session))
            })
        {
            return PutGoes::Unsent(Answer::HeldBack);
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
            PutBy::Plain(Some(params)) => params,
            PutBy::Plain(None) => match way {
                Some(way) => way.params,
                None => return PutGoes::Unsent(Answer::NotPlain),
            },
        };
        // A put one of the session's own subscribers wants is the general publish's, which sends
        // it and delivers it there.
        #[cfg(feature = "local-subscriber")]
        if first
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
            matching: FilterMatch::under(
                core.engine.policy.write_filter_scope(),
                row.plane(),
                keyexpr,
            ),
            links: row.links(),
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
        core.engine
            .filter_rows
            .set(core.engine.filter_rows.get() + 1);
        tables(&core.session.app).write_filters().get(handle)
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
        // zenoh's `is_droppable` (`face_send::droppable`). A message with no QoS of its own is sent
        // with the default's, as the send reads it. A plain put's facts are read under the take.
        let options = match put.by {
            PutBy::Options(opts) => Some((opts, opts.push_metadata())),
            PutBy::Plain(_) => None,
        };
        let droppable = options.as_ref().is_some_and(|(opts, meta)| {
            face_send::droppable(
                opts.reliable_bool(),
                meta.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
            )
        });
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
                // A put handed off is sent by a later holder, which asks no filter: one the filter
                // holds back is not handed.
                #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
                if let Some((opts, _)) = &options {
                    if matches!(
                        asked.answer_or(|| self.decide_alone(put)),
                        Answer::Through(_)
                    ) {
                        self.hand_off(Self::handed_key(put), put.payload, opts, faces);
                    }
                }
                return if told {
                    Err(FanoutError::HeldConduit)
                } else {
                    Ok(0)
                };
            }
        };
        let first = asked.first();
        let sent = match Self::decide_put(&core.0, put, first) {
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
                if <CoopForm as ThreadForm>::OTHER_THREADS
                    && !face_send::droppable(
                        send.reliable,
                        meta.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
                    )
                {
                    if let Some(alone) = tx.alone_wire() {
                        #[cfg(feature = "listen")]
                        let short = probes(false, core.0.engine.transport.tx_pool_short);
                        #[cfg(not(feature = "listen"))]
                        let short = false;
                        let (up, run) = Self::alone_run(&core.0, tx, short, leg.reach);
                        drop(core);
                        return self.send_leg_alone(&leg, alone, tx, up, run, Ok(0));
                    }
                }
                // Marked as a publish for as long as it holds the session, as every put is.
                let publishing = SendingOn::enter(&self.sending_on, Holder::Publish);
                // A blocking put waits for a face's room with the session let go, as a put the
                // plan does not write does: its first pass asks each face for room without a
                // wait, and what is left is sent again by its key after the wait.
                #[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
                if waits_unheld(send, meta) {
                    let mut run = PublishRun::new(
                        true,
                        true,
                        core.0.engine.config.tx_queue.wait_before_close_us,
                        FIRST_FACE,
                    )
                    .spending_its_wait();
                    let (outcome, stuck) =
                        self.send_on_links(&core.0, &leg, None, run.begin().pass, tx);
                    let fanned = run.fanned(stuck, || core.0.now_us());
                    let Then::WaitForSlots { stuck, left_us } = fanned.then else {
                        return outcome;
                    };
                    let publication = Publication {
                        keyexpr: key.keyexpr,
                        wire: key.wire.get(),
                        payload: put.payload,
                        kind,
                        meta,
                        send,
                        head,
                        reach: Reach::new(link_sets::of_put(put.links(), key.links), key.matching),
                    };
                    let waits = self.slot_waits(&core.0, stuck, &publication);
                    if fanned.hand_after {
                        self.send_handed(&mut core.0);
                    }
                    drop(publishing);
                    drop(core);
                    return self.wait_for_slots(
                        Again::Fan {
                            put: &publication,
                            tx,
                        },
                        run,
                        waits,
                        left_us,
                        outcome,
                    );
                }
                // The key a put is sent again by is read only where a blocking put waits unheld.
                #[cfg(not(all(wz_round, feature = "listen", feature = "tx-probe")))]
                let _ = &key;
                let outcome = self
                    .send_on_links(&core.0, &leg, None, Pass::EVERY_FACE, tx)
                    .0;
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
            reach: Reach::new(link_sets::of_put(put.links(), key.links), key.matching),
        };
        // A blocking leg that holds its face alone is sent with that face's send place held and
        // nothing of the session, as zenoh-pico's blocking put sends under its transmit lock
        // alone: every wait of its send for the link's room (each fragment's of a chain) would
        // otherwise hold up every other face's leg and the read. A session whose links share
        // fewer outbound slots than they are waits for one its own way, below.
        #[cfg(not(wz_round))]
        if !droppable && <CoopForm as ThreadForm>::OTHER_THREADS && options.is_some() {
            #[cfg(feature = "listen")]
            let short = probes(droppable, core.0.engine.transport.tx_pool_short);
            #[cfg(not(feature = "listen"))]
            let short = false;
            if let Some(alone) = tx.alone_wire() {
                return self.publish_alone(core, &publication, alone, tx, short);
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
            core.0.engine.transport.tx_pool_short,
        );
        #[cfg(not(feature = "listen"))]
        let probe = false;
        #[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
        let unheld = waits_unheld(send, meta);
        #[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
        let probe = probe || unheld;
        let mut run = PublishRun::new(
            cfg!(all(wz_round, any(feature = "listen", feature = "group"))),
            probe,
            core.0.engine.config.tx_queue.wait_before_close_us,
            // The faces are sent in the order of their places, the dial role's the first.
            FIRST_FACE,
        );
        #[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
        if unheld {
            run = run.spending_its_wait();
        }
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
            Then::WaitForSlots { stuck, .. } => self.slot_waits(&core.0, stuck, &publication),
            Then::Done => SlotWaits::none(),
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
        // A session whose transport is its group builds no face's leg: its put is the group's one
        // write, and no face's row is looked at.
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        let faces_awake = !self.joins_groups && self.direct.any_awake();
        // A session's groups are rows the take reaches whatever its faces' state.
        #[cfg(not(all(feature = "group", not(feature = "multicast-beside-unicast"))))]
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
            PutBy::Plain(_) => None,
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
                return if told {
                    (None, Err(FanoutError::HeldConduit))
                } else {
                    (None, Ok(0))
                };
            }
        };
        let sent = match Self::decide_put(&core.0, put, true) {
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
        // Whether the put may be dropped, by which each leg's place is tried or waited for
        // (`Self::on_face_legs`, `Self::put_on_group_rows`): a plain put's way is read under the
        // take, which takes it as one that may not be dropped before it knows, so its legs are
        // judged by the way the take read, its reliability and congestion as its send carries
        // them, as a put by options is judged by its options.
        let droppable = match put.by {
            PutBy::Options(_) => droppable,
            PutBy::Plain(_) => face_send::droppable(
                send.reliable,
                meta.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
            ),
        };
        // A session whose faces all rest sends the put to its groups' rows alone, after the take
        // that decided it, its key named nowhere in the session's tables. An empty key is no
        // group's: a plain put is left to the general publish, which refuses it on every leg alike,
        // and a put by options is refused here. A planned put is named by its plan, and is no
        // group's.
        // The faces and groups the put reaches: those of its set, and under
        // `write-filter-scope = link` those its filter sends it to, read under this take.
        let reach = Reach::new(link_sets::of_put(links, key.links()), key.matching());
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
                return if matches!(put.by, PutBy::Plain(_)) {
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
            core.0.engine.transport.tx_pool_short,
        );
        #[cfg(not(feature = "listen"))]
        let probe = false;
        let run = PublishRun::new(
            false,
            probe,
            core.0.engine.config.tx_queue.wait_before_close_us,
            FIRST_FACE,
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
                Some(alone) => self.send_leg_alone(&leg, alone, tx, true, run, Ok(0)),
                None => Ok(0),
            }
        };
        let sent = groups.and(self.on_face_legs(droppable, take, &mut leg_on));
        (Some(Answer::Through(keyexpr)), sent)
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
        // to check is the row's own: no link is asked. A link whose face's place another put's leg
        // holds goes unasked (`ask_through`), and the way is left for a later put to plan.
        #[cfg(feature = "shared-key-ids")]
        if !core.up_wires_at().all(|(_, wire)| {
            #[cfg(all(test, feature = "std"))]
            core.engine.plan_links.set(core.engine.plan_links.get() + 1);
            ask_through(wire, tx, &|actions: &LinkActions<C, SinkOf<L>>| {
                key_on_link(actions, named).wire() == named.wire()
            }) == Some(true)
        }) {
            return;
        }
        #[cfg(not(feature = "shared-key-ids"))]
        let _ = tx;
        row.keep_plan(epoch, named);
    }

    /// What a fan-out of `put` that stopped at the face whose mark is `stuck` waits on once it let go
    /// of the session (`Self::wait_for_slots`), read under the session: the links that owe what
    /// they hold, and, where `put` waits for its room off the session (`waits_unheld`), the room
    /// of that face while its link has none. A face that has room stopped for want of a slot,
    /// which comes back as the owing links write, and a link that names no wait for its room is
    /// waited on as one that owes.
    #[cfg(all(feature = "listen", not(wz_face_places)))]
    fn slot_waits(&self, core: &Core<L, C>, stuck: u64, put: &Publication<'_>) -> SlotWaits {
        let owing = core.engine.transport.links.owing_waits(&core.session.faces);
        #[cfg(all(wz_round, feature = "tx-probe"))]
        {
            let at = place_of_mark(stuck);
            let room = waits_unheld(put.send, put.meta)
                .then(|| core.session.faces.face(at))
                .flatten()
                .and_then(|face| face.link.wire())
                .and_then(|wire| wire.room_wait())
                .filter(|on| !self.rooms.waits().wait_room(*on, 0))
                .map(|on| (at, on));
            SlotWaits { owing, room }
        }
        #[cfg(not(all(wz_round, feature = "tx-probe")))]
        {
            let _ = (stuck, put);
            SlotWaits::owing(owing)
        }
    }

    /// Wait on `waits` with nothing of the session held, within `left_us`: whether anything was
    /// waited on. The room of a face is waited on with the face marked as waited on
    /// (`LinkRooms::waiting`), so a droppable send that reaches it meanwhile is answered as
    /// behind a send that holds it.
    #[cfg(feature = "listen")]
    fn wait_unheld(&self, waits: &SlotWaits, left_us: u64) -> bool {
        #[cfg(all(wz_round, feature = "tx-probe"))]
        if let Some((at, on)) = waits.room {
            let _waiting = self.rooms.waiting(at);
            self.rooms.waits().wait_room(on, left_us);
            return true;
        }
        if waits.owing.is_empty() {
            return false;
        }
        let ms = u32::try_from(left_us.div_ceil(1_000)).unwrap_or(u32::MAX);
        #[cfg(test)]
        self.takes.slot_wait(waits.owing.len(), ms);
        self.rooms.waits().wait(&waits.owing, ms);
        #[cfg(test)]
        self.takes.slot_wakes.fetch_add(1, Ordering::Relaxed);
        true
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
    /// write what it owes. A publish that waits for its room off the session (`waits_unheld`)
    /// waits for the room of the face it stopped at (`Self::slot_waits`), and once its wait is
    /// spent each face is asked for room without another (`FaceSend::Spent`).
    #[cfg(feature = "listen")]
    fn wait_for_slots(
        &self,
        again: Again<'_, '_, C, SinkOf<L>>,
        mut run: PublishRun,
        mut waits: SlotWaits,
        mut left_us: u64,
        mut outcome: Result<usize, FanoutError>,
    ) -> Result<usize, FanoutError> {
        #[cfg(test)]
        let _waiting = SlotWaiting::begin(&self.takes);
        loop {
            let waited = self.wait_unheld(&waits, left_us);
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
            core.0
                .engine
                .transport
                .links
                .write_owed_now(&core.0.session.faces);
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
            waits = match (fanned.then, &again) {
                #[cfg(not(wz_face_places))]
                (Then::WaitForSlots { stuck, .. }, Again::Fan { put, .. }) => {
                    self.slot_waits(&core.0, stuck, put)
                }
                #[cfg(not(wz_round))]
                (Then::WaitForSlots { .. }, Again::Alone { .. }) => SlotWaits::owing(
                    core.0
                        .engine
                        .transport
                        .links
                        .owing_waits(&core.0.session.faces),
                ),
                (Then::Done, _) => SlotWaits::none(),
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
    /// sends it: on a session whose transport is its group, to that group alone; otherwise to the
    /// faces by `pass`, then to each group beside them unless a face's link found no outbound slot
    /// for it.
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
        // A session whose transport is its group has no link to send the put on: the put is the
        // group's one write, on the group whose face lies at its fixed place.
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        if !core.engine.config.groups.is_empty() {
            let group_put = Self::group_put(put, leg.send);
            #[cfg(wz_round)]
            let sent = self.publish_to_carrier(core, group_put, skip, leg.reach);
            #[cfg(not(wz_round))]
            let sent = self.put_on_group_rows_held(core, group_put, leg.reach);
            return (sent, None);
        }
        let (outcome, stuck) = self.send_on_links(core, leg, skip, pass, tx);
        if stuck.is_some() {
            return (outcome, stuck);
        }
        // Each group beside the links is sent the put where the put's reach takes it
        // (`Reach::groups`).
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast", wz_round))]
        if let sent @ Err(_) =
            self.publish_beside_links(core, Self::group_put(put, leg.send), skip, leg.reach)
        {
            return (sent, None);
        }
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast", not(wz_round)))]
        if let sent @ Err(_) =
            self.put_on_group_rows_held(core, Self::group_put(put, leg.send), leg.reach)
        {
            return (sent, None);
        }
        #[cfg(not(all(feature = "group", feature = "multicast-beside-unicast")))]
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

    /// `put` on the session's group where each face's session is a task and the session's
    /// transport is its one group: the group whose face lies at `GROUP_PLACE`, fixed at the open,
    /// read with no walk of the table of groups, and written by the one per-group body
    /// (`Self::publish_on_group`). What the group's send came to, else `Ok(0)`.
    #[cfg(all(feature = "group", wz_round, not(feature = "multicast-beside-unicast")))]
    fn publish_to_carrier(
        &self,
        core: &mut Core<L, C>,
        put: GroupPut<'_>,
        skip: Option<&DroppedOn>,
        reach: Reach<'_>,
    ) -> Result<usize, FanoutError> {
        // Read before the session is lent for the send.
        let reached = core.groups_reached(reach);
        let Core {
            engine: EngineHalf { groups, .. },
            session,
            registry_lend,
            ..
        } = core;
        let Some(group) = group_at(&session.faces, groups, GROUP_PLACE) else {
            return Ok(0);
        };
        self.publish_on_group(group, session, registry_lend, put, skip, reached)
    }

    /// `put` on each group the session joined beside its links where each face's session is a
    /// task, each by the one per-group body (`Self::publish_on_group`). What the last group that
    /// failed came to, else `Ok(0)`.
    #[cfg(all(feature = "group", wz_round, feature = "multicast-beside-unicast"))]
    fn publish_beside_links(
        &self,
        core: &mut Core<L, C>,
        put: GroupPut<'_>,
        skip: Option<&DroppedOn>,
        reach: Reach<'_>,
    ) -> Result<usize, FanoutError> {
        // Read before the session is lent for a send.
        let reached = core.groups_reached(reach);
        // The groups are read by their rows of the table of groups, apart from the face table lent
        // beside the registry.
        let Core {
            engine: EngineHalf { groups, .. },
            session,
            registry_lend,
            ..
        } = core;
        let mut outcome = Ok(0);
        for group in groups.joins() {
            if let sent @ Err(_) =
                self.publish_on_group(group, session, registry_lend, put, skip, reached)
            {
                outcome = sent;
            }
        }
        outcome
    }

    /// `put` on `group` where each face's session is a task, which keeps no send place of a row:
    /// framed and sent by the group's send part under the session's lock (`GroupFace::publish`),
    /// marked at the group's place while it is sent. Nothing is sent to a group a dropped publish
    /// passes over (`skip`), nor to one `reached` leaves out (`Core::groups_reached`). A group
    /// whose socket has no room runs the session's tasks while it waits (`group::SessionPace`),
    /// with the registry and the face table lent for that wait. What the send came to, else
    /// `Ok(0)`.
    #[cfg(all(feature = "group", wz_round))]
    fn publish_on_group(
        &self,
        group: &GroupFace<SinkOf<L>, C, GroupOf<L>>,
        session: &mut SessionState<FaceRec<C, L>>,
        registry_lend: &RegistryLend<FaceRec<C, L>>,
        put: GroupPut<'_>,
        skip: Option<&DroppedOn>,
        reached: Option<filter_scope::GroupPlaces>,
    ) -> Result<usize, FanoutError> {
        let at = group.at();
        if skip.is_some_and(|dropped| self.rooms.skips(dropped, at))
            || reached.is_some_and(|reached| !reached.contains(at))
        {
            return Ok(0);
        }
        let _sending = SendingOn::enter(&self.sending_on, Holder::Sending(mark_of_place(at)));
        // SAFETY: the borrows of the session's state and of the face table stand across the lend
        // below, and nothing else reaches either meanwhile.
        let mut registered = unsafe { Registered::over(session) };
        registry_lend.lend_for(&mut registered, || group.publish(put))
    }

    /// A blocking publish's leg on the one face `tx` holds alone, whose wire is `alone`
    /// (`Self::put_leg`): the key named and the groups sent under `core`, which is
    /// let go of before the face is sent the put, so the send waits for its link's room with
    /// that face's send place held and nothing of the session. The face is sent it while the
    /// session's record of it is up, as a fan-out sends only the faces that are. On a session
    /// whose links share fewer outbound slots than they are (`probe`) the send waits for no
    /// slot, and a link that has none is waited on as [`Self::wait_for_slots`] waits, the
    /// session taken only to read the clock and the links' waits.
    #[cfg(not(any(wz_round, wz_face_places)))]
    #[inline(never)]
    fn publish_alone(
        &self,
        core: LiveCore<'_, L, C>,
        put: &Publication<'_>,
        alone: &WireOf<C, L>,
        tx: LinkTxOf<'_, C, L>,
        probe: bool,
    ) -> Result<usize, FanoutError> {
        let Some(leg) = Self::leg_of(&core.0, put) else {
            return Err(FanoutError::ExceedsCapacity);
        };
        let (up, run) = Self::alone_run(&core.0, tx, probe, leg.reach);
        // Each group is sent the put where the put's reach takes it (`Reach::groups`), where groups
        // lie beside the links: a session whose transport is its links holds no group.
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let groups =
            self.put_on_group_rows_held(&core.0, Self::group_put(put, leg.send), leg.reach);
        drop(core);
        // What the publish came to before the leg: the groups' failure, where groups lie beside
        // the links.
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let outcome = groups.and(Ok(0));
        #[cfg(not(all(feature = "group", feature = "multicast-beside-unicast")))]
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
            core.engine.config.tx_queue.wait_before_close_us,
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
            let waits = SlotWaits::owing(
                core.0
                    .engine
                    .transport
                    .links
                    .owing_waits(&core.0.session.faces),
            );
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
        #[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
        let mut behind = BehindWaiters::new(
            face_send::droppable(
                leg.send.reliable,
                leg.meta.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
            ),
            self.wait_before_drop_us,
        );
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
            #[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
            if behind.drops(&self.rooms, self.held_drop, at) {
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
                // Only a send that may not be dropped stops a fan-out, and none of its faces is
                // passed over behind a waiting publish.
                return (outcome, Some(place));
            }
        }
        #[cfg(all(wz_round, feature = "listen", feature = "tx-probe"))]
        if let Some(told) = behind.dropped() {
            // A publish handed to the session was counted as the drop it is when it was handed.
            #[cfg(feature = "transport-stats")]
            if skip.is_none() {
                self.unsent_drops.fetch_add(1, Ordering::Relaxed);
            }
            if told && outcome.is_ok() {
                outcome = Err(FanoutError::HeldConduit);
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
            // A publish its write filter names is named by the filter's row, read under this take;
            // one whose filter went since is its entity's no more, and is sent nowhere.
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
                        ),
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
        if !opts.allowed_destination.allows_local() {
            return Ok(0);
        }
        let Some(mut core) = self.live() else {
            return Ok(0);
        };
        let sample = opts.loopback_sample(keyexpr, payload);
        // A subscriber's machine walked by the put's dispatch is walked at the put's time.
        #[cfg(feature = "advanced")]
        if core.0.session.delivery.columns != 0 {
            core.0.session.delivery.now_ms = core.0.engine.clock.now_us() / 1000;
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
            .planned(|core, legs| {
                // The place is read while the filter stands.
                let place = {
                    let tables = tables(&core.session.app);
                    tables
                        .ending_filter(what)
                        .and_then(|filter| filter_rank(tables, filter))
                };
                let unwatched = tables_mut(&mut core.session.app).unwatch(what)?;
                // The row went before the links are told: a send never finds the tables borrowed.
                // A listener's own filter asked no group; a filter asked each group by the id its
                // row spent, whether or not the links were asked an Interest by it.
                #[cfg(feature = "group")]
                let asked_groups = match what {
                    WatchedRow::Filter(_) => unwatched.spent,
                    WatchedRow::Listener(_) => None,
                };
                #[cfg(not(feature = "group"))]
                let asked_groups = None;
                core.end_interest(unwatched.interest_final, asked_groups, place, legs);
                // The key expressions come first in the replay's order, so the Interest's end
                // moved no place of theirs.
                if let Some(held) = unwatched.held {
                    core.let_go_of_keyexpr(held, legs);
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
            .is_some_and(|order| counted_locally(order.table()));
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
                RowOrder::Subscriber { wire, origin, sink } => {
                    // A side row walked at its dispatch carries the column its route names.
                    #[cfg(all(feature = "advanced", wz_round))]
                    let carried = match sink.column_route() {
                        Some(route) => Some(
                            carried_column(tables(&core.session.app), route.row)
                                .ok_or(Declined::NotBuilt)?,
                        ),
                        None => None,
                    };
                    let callback = SubscriberRow::new(
                        wire.into_anchor(),
                        sink,
                        exposed_by(&core.engine.policy),
                    );
                    #[cfg(all(feature = "advanced", wz_round))]
                    if let Some((column, hold)) = carried {
                        // SAFETY: the session's lock is held, and the row is not in the tables yet.
                        unsafe { callback.attach(column, hold) };
                    }
                    EntityAsk::Subscriber { origin, callback }
                }
                #[cfg(feature = "queryable")]
                RowOrder::Queryable {
                    wire,
                    origin,
                    complete,
                    sink,
                } => EntityAsk::Queryable {
                    origin,
                    complete,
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
                } => {
                    #[cfg(all(feature = "advanced", wz_round))]
                    let carried = match sink.column_route() {
                        Some(row) => Some(
                            carried_column(tables(&core.session.app), row)
                                .ok_or(Declined::NotBuilt)?,
                        ),
                        None => None,
                    };
                    let callback = LivelinessRow::new(wire.into_anchor(), sink);
                    #[cfg(all(feature = "advanced", wz_round))]
                    if let Some((column, hold)) = carried {
                        // SAFETY: the session's lock is held, and the row is not in the tables yet.
                        unsafe { callback.shown.carry(column, hold) };
                    }
                    EntityAsk::LivelinessSubscriber { history, callback }
                }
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
                        count_local: counts_own(plane, count_local),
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
                wire,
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
            #[cfg(feature = "liveliness")]
            if let Some(handle) = row.handle().filter(|_| interest && asks_now) {
                core.ask_liveliness_subscriber(handle, legs);
            }
            // What a subscriber owes the Interests the peers asked goes now, after the
            // declaration itself.
            #[cfg(wz_interest_answer)]
            if row.table == DeclaredTable::Subscribers {
                core.settle_faces(legs);
                // A face whose link a read holds now is settled by that read's next run.
                #[cfg(all(wz_interest_future, not(wz_round)))]
                self.owe_settles();
            }
            // A matching listener that counts the session's own entities of its kind may now
            // match: it is told, outside the lock.
            if counted_locally(row.table) {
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
        if counted {
            self.tell_matching(matched);
            #[cfg(wz_round)]
            self.deliver();
        }
        Ok(declared)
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
        // Whether the undeclaration moved a matching listener's verdict, told once the lock is let
        // go.
        let mut matched = false;
        let undeclared = self
            .planned(|core, legs| {
                let removed = core.remove_row(row, true, legs);
                // A row that stood in no slot changed nothing more.
                if removed.is_some() {
                    // An aggregate answer a subscriber alone stood for is retracted now, as it
                    // was declared.
                    #[cfg(wz_interest_answer)]
                    if row.table == DeclaredTable::Subscribers {
                        core.settle_faces(legs);
                        // A face whose link a read holds now is settled by that read's next run.
                        #[cfg(all(wz_interest_future, not(wz_round)))]
                        self.owe_settles();
                    }
                    // A listener that counted it may now match no more.
                    if counted_locally(row.table) {
                        matched = self.read_matching(core);
                    }
                }
                removed
            })
            .flatten();
        match undeclared {
            Some(Some(taken)) => drop(taken),
            Some(None) => {
                self.wait_until_let_go(&|tables: &CoopTables| tables.holds_row(row));
            }
            None => {}
        }
        if counted_locally(row.table) {
            self.tell_matching(matched);
            #[cfg(wz_round)]
            self.deliver();
        }
    }

    /// Whether an operation's hold says now, before any send, that no send through it reaches a
    /// link ([`lends_no_link`]); `None` once the session is closed.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn hold_lends_no_link(&self) -> Option<bool> {
        self.live_on_link(|_, tx| lends_no_link(tx))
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
            let now_ms = held.0.engine.clock.now_us() / 1000;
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
        let mut issue = GetIssue::default();
        let issued = self.ask_legs(ask.keyexpr, ask.wire, asked_for, fan, callback, &mut issue);
        if issue.asker.is_some() {
            if let Some(mut core) = self.live() {
                self.end_asker_in(&mut core.0, &mut issue.asker, &issue.ended);
            }
        }
        // What the issue ended it hands out itself, with no lock held.
        self.end_gets(issue.ended.get());
        #[cfg(wz_round)]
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
        issue: &mut GetIssue,
    ) -> Result<usize, Declined> {
        let GetIssue { asker: get, ended } = issue;
        let ended = &*ended;
        // One leg for each face whose link is up, when the destination admits a peer, and for a
        // query one to the session's own queryables, when it admits the session and the build has
        // them (`local-queryable`: zenoh-pico's default build asks none,
        // `Z_FEATURE_LOCAL_QUERYABLE` 0), and one to each group that asks queries. A snapshot asks
        // every face whose link is up and nothing else. A get that reaches nobody, because its
        // destination admits neither or because no link is up, is over at once. Each leg is issued
        // under the session's lock and no lock is held between two of them.
        //
        // A query addressed to one node is refused by that statement, and one limited to some
        // links where the session honours no set: asking every link would widen it.
        if let Some(opts) = asked_for.opts {
            link_sets::refused_of_query(opts, || self.refuses_links())?;
        }
        // The faces and groups the get is asked of: those of its set, and of a querier's under
        // `write-filter-scope = link` those whose peers declared what its filter counts.
        let reach = Reach::new(
            asked_for.links,
            asked_for
                .filtered
                .map(|plane| FilterMatch::counting(plane, keyexpr)),
        );
        // A fan cancelled before a leg is issued issues none: the get reached nobody.
        if fan.is_some_and(CancellableFan::is_cancelled) {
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
            took: core::cell::Cell::new(registry::GetColumn::NONE),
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
            #[cfg(feature = "local-queryable")]
            if asked_for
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
                            None => {
                                *ask.get = None;
                                if let Some(Removal::Taken(row)) =
                                    cancel_get_in(Dispatch::over(&mut core.session), get)
                                {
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
                    // A row begun this hold takes its first leg: never refused here.
                    LegHeld::Gone | LegHeld::NoRoom | LegHeld::PastGroups => {
                        refused = true;
                        return;
                    }
                }
            }
            // The links' legs are the get's last where no group is asked after them: the last of
            // them then takes the asker's own leg as it is held, or the asker's own leg ends in this
            // hold where none is held, so the issue takes no hold of its own to end it. The session's
            // own queryables' leg was held first, and keeps the get standing until its Final.
            let links_last = !asks_groups && ends_in_hold;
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
                    .and_then(|link| legs.own(at, link, &mut entry))
                {
                    // Planned, or taken by its link where the build writes no plan.
                    Some(true) => {
                        let _ = planned.owe(at, wz_session_core::get_legs::LegOwes::Final);
                    }
                    // Refused now, or no wire, or no room in the plan: nothing goes out, and the leg
                    // is over. A last leg took the asker's own, so its end may end the get, which the
                    // delivery after the issue hands out.
                    took => {
                        forget_unsent_leg(core.hand(), get, at);
                        self.note_ended_gets(&core.session, ended);
                        unsent = Some(unsent_refusal(took.and_then(|_| send.refused.get())));
                    }
                }
            }
            if links_last {
                self.end_asker_in(core, &mut *ask.get, ended);
            }
        });
        if refused {
            return Err(Declined::TableFull);
        }
        if decided.is_none() {
            return issued_so_far(issued);
        }
        // The write's report: each face whose link took its leg is a leg issued; each other a plan's
        // write reported (`GetSend::told`) the get takes back under the session's lock
        // (`SessionTables::unsent_leg`), told why when no other leg goes out, not ended as one that
        // reached nobody. Where every leg went out no hold is taken.
        let took = send.took.get();
        let mut untaken = registry::GetColumn::NONE;
        for at in (0..registry::LEG_FACES).filter(|&at| planned.owes(at)) {
            if took.owes(at) {
                issued = issued.saturating_add(1);
            } else {
                let _ = untaken.owe(at, wz_session_core::get_legs::LegOwes::Final);
            }
        }
        if let (Some(get), false) = (planned_get, untaken.is_empty()) {
            let Some(mut guard) = self.live() else {
                return issued_so_far(issued);
            };
            let core = &mut guard.0;
            for at in (0..registry::LEG_FACES).filter(|&at| untaken.owes(at)) {
                forget_unsent_leg(core.hand(), get, at);
            }
            unsent = Some(unsent_refusal(send.refused.get()));
            self.note_ended_gets(&core.session, ended);
        }
        // A fan cancelled while the legs are issued stops the issuing.
        if self.cut_short(fan, *ask.get) {
            return Ok(issued);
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
            let Some(face) = TransportState::<L, C>::next_group_to_ask(
                core.engine.groups.joins(),
                remote,
                asked,
            ) else {
                // The groups' legs are the get's last: the asker's own leg ends in the hold that
                // finds no group left.
                if ends_in_hold {
                    self.end_asker_in(core, &mut *ask.get, ended);
                }
                break;
            };
            asked = Some(face);
            // The groups the get's reach takes it to (`Reach::groups`).
            let reached = core.groups_reached(reach);
            // The groups are read by their field, apart from the face table the leg is held in.
            let Some(group) = core
                .engine
                .groups
                .placed()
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
            if !group.ask(&group.send_tx(), rid, keyexpr, wire, request) {
                // Nothing was queued: the leg goes, and with it its count on the get's row.
                forget_unsent_leg(Dispatch::over(&mut core.session), get, at);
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
                let written = place
                    .tx()
                    .is_some_and(|tx| group.ask(tx, rid, keyexpr, wire, request));
                if !written {
                    // Nothing was queued: the leg goes, and with it its count on the get's row.
                    forget_unsent_leg(Dispatch::over(&mut core.session), get, at);
                    continue;
                }
                drop(guard);
                drop(place);
                issued = issued.saturating_add(1);
                if self.cut_short(fan, *ask.get) {
                    return Ok(issued);
                }
            }
            // The groups' legs are the get's last: the asker's own leg ends in the hold that finds
            // no group left.
            if unbegun.is_none() && ends_in_hold {
                let Some(mut guard) = self.live() else {
                    return issued_so_far(issued);
                };
                self.end_asker_in(&mut guard.0, &mut *ask.get, ended);
            }
        }
        // And the session's own queryables, which a query alone asks, their leg held under the first
        // hold: asked once the legs to the peers were, as zenoh-pico asks them only once the send
        // succeeded. A get whose row no longer holds the leg (cancelled since) asks none.
        #[cfg(feature = "local-queryable")]
        if let (Some(own), Some(opts)) = (own, asked_for.opts) {
            let Some(mut guard) = self.live() else {
                return issued_so_far(issued);
            };
            let core = &mut guard.0;
            let rid = own.rid();
            let asked = registry::own_get_of(tables(&core.session.app), rid)
                .map(|_| self.ask_own_queryables(core, own, keyexpr, opts, ended));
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
                        .owner()
                        .and_then(|owner| column_hold_of(&hand.state.app, owner)),
                );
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
        // A get that ended while its legs were issued (cancelled, or timed out) takes no leg, and
        // neither does a group past the groups its column counts (`arena::GROUP_FACES`, the
        // groups a session joins at most), which the get is refused for as for want of a row. A
        // refused leg changes nothing: the asker's own leg keeps the get standing.
        let tables = tables_mut(&mut hand.state.app);
        if !tables.owe_leg(get, at, owes, last) {
            // A standing get that refuses a group's count has no group's count left.
            let stands = tables
                .pending_get(wz_session_core::session_tables::request_of(get))
                .is_some_and(|(_, row)| row.end() == GetEnd::Standing);
            return match owes {
                wz_session_core::get_legs::LegOwes::Members(_) if stands => LegHeld::PastGroups,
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
    fn end_asker_in(
        &self,
        core: &mut Core<L, C>,
        get: &mut Option<PendingGetHandle>,
        ended: &core::cell::Cell<bool>,
    ) {
        if let Some(get) = get.take() {
            let _ = tables_mut(&mut core.session.app).end_leg(get);
            self.note_ended_gets(&core.session, ended);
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
        // Held from the first reply, so the rest and the Final join its frame and the answer
        // leaves in one send. A hold another turn raised is that turn's to let go of. The reply
        // is the operation's own message: its parts are the caller's, written to the query's
        // face as they lie.
        let hold = !*raised;
        let held = core::cell::Cell::new(false);
        let reply = |actions: &LinkActions<C, SinkOf<L>>| {
            held.set(hold && actions.hold_replies());
            wz_session_core::response_sink::ResponseSink::send_reply_parts(actions, parts);
            true
        };
        let sent = self.planned_with(Some(&reply), |core, legs| -> Result<(), ReplyError> {
            fits(core)?;
            // A query that came in on a group is answered through the group's row's send place,
            // which the operation holds (`through_group`).
            #[cfg(feature = "group")]
            if let Some(group) = group_at(&core.session.faces, &core.engine.groups, at) {
                if !group.answers_as(generation) {
                    self.plane.note_stale();
                    return Ok(());
                }
                let mut answer = Some(parts);
                through_group::<L, C>(group, legs.tx(), |push| {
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
            let _ = legs.own(at, link, &mut None);
            Ok(())
        });
        if held.get() {
            *raised = true;
        }
        sent.unwrap_or(Ok(()))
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
            // The Final may have ended its get, which this release hands out once the lock is
            // let go of.
            let ended = due().1.is_some() && {
                core.0.hand().end_local_leg(rid);
                self.ended_gets(&core.0.session)
            };
            drop(core);
            self.end_gets(ended);
            self.deliver();
            return;
        }
        // The Final joins the frame the turn's replies were held in, and the hold the turn raised is
        // let go of after it, so the replies and the Final leave in one send: the operation's own
        // message, written to the query's face. Whether the Final is owed is read at the decision.
        let due_now = core::cell::Cell::new(None);
        let end = |actions: &LinkActions<C, SinkOf<L>>| {
            if let Some(qos) = due_now.get() {
                actions.send_response_final(rid, qos);
            }
            actions.release_replies(replies);
            true
        };
        let _ = self.planned_with(Some(&end), |core, legs| {
            let (at, due) = due();
            // A query with no row was answered already: its turn holds no reply of the link.
            let Some(at) = at else {
                return;
            };
            due_now.set(due);
            // A query that came in on a group is ended through the group's row's send place,
            // which the operation holds (`through_group`); one whose place holds another session
            // since sends nothing, its Final counted as dropped.
            #[cfg(feature = "group")]
            if let Some(group) = group_at(&core.session.faces, &core.engine.groups, at) {
                if !group.answers_as(generation) {
                    if due.is_some() {
                        self.plane.note_stale();
                    }
                    return;
                }
                through_group::<L, C>(group, legs.tx(), |push| {
                    push.answer(&mut |sink| {
                        if let Some(qos) = due {
                            sink.send_response_final(rid, qos);
                        }
                        sink.release_replies(replies);
                    });
                });
                return;
            }
            let Some(link) = core.answer_wire(at, generation) else {
                if due.is_some() {
                    self.plane.note_stale();
                }
                return;
            };
            let _ = legs.own(at, link, &mut None);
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

    /// Hand `sample` to the liveliness subscriber `call` was begun on, made where this engine hands
    /// the call: a side row's is walked through the column of the row its route names, a callback's
    /// handed to it, neither once the subscriber was undeclared.
    #[cfg(feature = "liveliness")]
    pub(super) fn tell_token(&self, call: &LivelinessCall, sample: LivelinessSample<'_>) {
        #[cfg(feature = "advanced")]
        if let Some(row) = call.route() {
            if !call.retired() {
                wz_capi_port::SessionEngine::walk_column(
                    self,
                    row,
                    wz_capi_port::column::Entry::Token(&sample),
                );
            }
            return;
        }
        call.hand(sample);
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
            self.tell_token(
                &call,
                LivelinessSample {
                    kind: LivelinessSampleKind::Put,
                    keyexpr,
                    token_id,
                },
            );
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
            core.engine.retract_owed(&mut core.session);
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
        let group_going_on = core.engine.group_reads > 0;
        #[cfg(not(feature = "group"))]
        let group_going_on = false;
        let going_on = was_idle
            && (group_going_on
                || core
                    .engine
                    .transport
                    .links
                    .holds_input(WaitedFaces::every(&core.session.faces)));
        // The one reading of a step whose tasks run first, which every bound after them shares.
        let read_us = (!going_on).then(|| core.now_us());
        // A subscriber's machine walked as the tasks dispatch is walked at the step's reading; one
        // that goes on keeps the step before's, as its timers do.
        #[cfg(feature = "advanced")]
        if let Some(now_us) = read_us {
            core.session.delivery.now_ms = now_us / 1000;
        }
        core.engine
            .run_tasks_at(&mut core.session, &mut core.registry_lend, read_us);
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
            if core
                .engine
                .transport
                .links
                .holds_input(WaitedFaces::every(&core.session.faces))
            {
                return Stepped::Read;
            }
            #[cfg(feature = "group")]
            if core.engine.group_reads < core.engine.config.limits.group_reads_per_move()
                && TransportState::<L, C>::group_holds_input(core.engine.groups.joins())
            {
                core.engine.group_reads = core.engine.group_reads.saturating_add(1);
                return Stepped::Read;
            }
        }
        #[cfg(feature = "group")]
        {
            core.engine.group_reads = 0;
        }
        // The timers the steps of this receive passed over, by the step's one reading.
        let now_us = match read_us {
            Some(now_us) => now_us,
            None => {
                let now_us = core.now_us();
                core.engine
                    .run_tasks_at(&mut core.session, &mut core.registry_lend, Some(now_us));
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
        core.engine.services.set(core.engine.services.get() + 1);
        // A link's receive sweeps nothing, so the session ends the chains of its one reassembly
        // Router past their deadline here, once a step and by its reading, whichever link's task
        // ran; on the epoch its links staged them on, which is not the clock's own.
        let chain_ms = core.engine.session_time.ms_at(now_us);
        if chain_ms >= core.engine.transport.router.due_ms() {
            core.engine.transport.router.sweep(chain_ms);
        }
        core.sweep_gets(now_us);
        let redial_ms = core.engine.config.redial_ms;
        // Why the session ends is no reader's here: a handle finds it closed.
        let mut last = None;
        if core.move_links(redial_ms, now_us, &mut last).is_err() {
            // A handle reads the session closed from its row from here on, as after a close.
            #[cfg(any(feature = "engine-rows", test))]
            self.reach.end();
            self.closed.store(true, Ordering::Release);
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
        core.engine.settle_ledger(&mut core.session);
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
    /// One take of the session for a step after `wait`, what it found told to the links: its links, what publishes handed to it,
    /// and whether a periodic job is due by the clock reading the step made. What publishes handed
    /// to the session while it was held leaves on this step too, so a program that only reads its
    /// session sends it; let go of once the session is. What the step came to, and the time a
    /// job is due.
    #[cfg(wz_round)]
    fn step_after(&self, wait: &IdleWait) -> (Stepped, Option<u64>) {
        let Some(mut core) = self.live() else {
            return (Stepped::Closed, None);
        };
        let held: &mut Core<L, C> = &mut core.0;
        held.engine.transport.links.seen(&held.session.faces, wait);
        let stepped = self.step(&mut core.0);
        // A Final the step read, a face it lost or a deadline its bookkeeping passed may have
        // ended a get, handed out by the delivery after the step.
        #[cfg(feature = "query")]
        self.ended_gets(&core.0.session);
        self.input_held.store(
            stepped != Stepped::Closed && core.0.holds_input(),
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
            .engine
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
        let declared = self.planned(|core, legs| -> Result<MatchId, Declined> {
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
                core.announce(DeclaredRow::of(opened.handle), None, legs);
            }
            // A listener that matches already is told so as it is declared, as zenoh-pico tells
            // it (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_ctx_add_callback`):
            // its row is owed its first verdict whether or not a filter's status changed here.
            self.read_matching(core);
            #[cfg(wz_round)]
            self.matching_owed.store(true, Ordering::Release);
            Ok(row_id(watching.handle))
        });
        drop(refused_call);
        match declared {
            Some(Ok(id)) => {
                self.tell_matching(true);
                #[cfg(wz_round)]
                self.deliver();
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
    fn read_matching(&self, core: &Core<L, C>) -> bool {
        let peers = Peers::of(&core.session);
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
        #[cfg(wz_round)]
        if changed {
            self.matching_owed.store(true, Ordering::Release);
        }
        changed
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
        ended: &core::cell::Cell<bool>,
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
        let open = tables(&core.session.app).write_filter_open(handle, &Peers::of(&core.session));
        open.is_some_and(|open| !open)
    }

    /// [`Self::filter_active_in`], except on a session that holds a group the filter does not
    /// ask: such a group is sent a write whatever the filter says, as the tokio engine sends one
    /// (`GroupDeclarations::asks_for_filters`), since on it zenoh-pico sends what its filter would
    /// hold back. Without a group no write must reach anyone regardless.
    ///
    /// Under `write-filter-scope = off` nothing is held back: the deployment's peers declare
    /// nothing, so the filter's answer would hold every write back for good. The filter's own
    /// answer, which a matching status reports, is the same under every scope.
    fn holds_back_in(core: &Core<L, C>, id: FilterId) -> bool {
        core.engine.policy.write_filter_scope() != WriteFilterScope::Off
            && !Self::filters_left_unasked(core)
            && Self::filter_active_in(core, id)
    }

    /// Whether the session holds a group the write filters do not ask, which is sent a write
    /// whatever a filter says ([`Self::holds_back_in`]).
    fn filters_left_unasked(core: &Core<L, C>) -> bool {
        #[cfg(feature = "group")]
        if core
            .engine
            .groups
            .joins()
            .any(|group| !group.declarations().asks_for_filters())
        {
            return true;
        }
        #[cfg(not(feature = "group"))]
        let _ = core;
        false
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
            if task.id == os::current() {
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
        *reader = Some(ReadTask { thread, id });
        Ok(())
    }

    /// Stop the read task, from a thread that is not it.
    #[cfg(feature = "threads")]
    fn stop_reader(&self) -> Result<(), CalledFromReadTask> {
        let task = {
            let mut reader = lock(&self.reader);
            match reader.as_ref() {
                None => return Ok(()),
                Some(task) if task.id == os::current() => return Err(CalledFromReadTask),
                Some(_) => {
                    // The task's run is over: it ends after the step it is in.
                    self.reader_run.fetch_add(1, Ordering::AcqRel);
                    reader.take()
                }
            }
        };
        // A task still waiting for the reader's seat gives the wait up.
        seat::tell_waiting(&self.core);
        if let Some(task) = task {
            // The step it is in ends now, not at its wait's bound, and the task stands up from the
            // reader's seat: its wait is ended by the session's wake, which every read waits on
            // beside its links.
            if let Some(waker) = &self.reader_wake {
                waker.wake_by_ref();
            }
            task.thread.join();
        }
        Ok(())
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
    match key
        .held
        .and_then(|handle| Some((handle, tables.keyexprs().get(handle)?)))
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
        let _ = self.planned(|core, legs| {
            // A row that went names nothing, whichever declaration took its slot or its id since.
            core.let_go_of_keyexpr(row, legs);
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
        let now_ms = core.0.engine.clock.now_us() / 1000;
        // A job a subscriber's column owns holds the column's place in its row while it stands.
        #[cfg(feature = "advanced")]
        let hold = tick
            .owner()
            .and_then(|owner| column_hold_of(&core.0.session.app, owner));
        #[cfg(not(feature = "advanced"))]
        let hold = ticker::JobHold;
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
        let word = ticker::runner_word();
        // Read whether or not the session closed: a job a close found running keeps its row
        // until its runner lets it go (`Tickers::take_all`).
        let stopped = self.core.lock_called().0.engine.tickers.stop(id, word);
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
                    .wait_let_go(|| self.core.lock_called().0.engine.tickers.holds(id));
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
        self.core.lock().0.engine.clock.now_us() / 1000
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
            .engine
            .groups
            .placed()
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
        let mut asked = 0usize;
        for group in core.engine.groups.joins() {
            if !group.ask_join() {
                continue;
            }
            asked = asked.saturating_add(1);
            // The JOIN asked is sent by the turn of the group's row, which a read whose seat
            // another reader holds does not make: the row is due at once, and that reader woken.
            #[cfg(not(wz_round))]
            if let Some(row) = self.direct.get(group.at()) {
                self.mark_group_due(row);
            }
        }
        if asked == 0 {
            return Ok(0);
        }
        #[cfg(wz_round)]
        core.engine
            .run_tasks(&mut core.session, &mut core.registry_lend);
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
        sink: DeclWatchSink,
    ) -> Result<DeclWatchId, Declined> {
        if !decl_watch::hears(plane) {
            return Err(Declined::NotBuilt);
        }
        let Some(mut guard) = self.live() else {
            return Err(Declined::Closed);
        };
        let core = &mut guard.0;
        let added = self.decl_watches.add(&mut core.session.app, plane, sink);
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
        // A session that joined a group holds it, in its row, from the open to the close, so it
        // holds a transport for as long as it is open, read with no take of its lock: the batch
        // doors ask before each step, on the thread of a put that waits for its send.
        #[cfg(all(not(wz_round), feature = "group"))]
        if self.joins_groups {
            return !self.closed.load(Ordering::Acquire);
        }
        self.live().is_some_and(|core| {
            core.0
                .engine
                .transport
                .holds_transport(&core.0.session.faces)
        })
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
            core.0.session.key_ids.is_some()
                || core.0.engine.transport.key_forms.departs_from_declared()
        })
    }

    fn redeclare(&self) -> Result<usize, wz_capi_port::RedeclareRefusal> {
        #[cfg(wz_plans)]
        let told = self.redeclare_faces();
        #[cfg(not(wz_plans))]
        let told = self.live_on_link(|core, tx| core.redeclare(&mut Legs::now(tx, None)));
        told.ok_or(wz_capi_port::RedeclareRefusal::Closed)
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
            if core.0.engine.policy.write_filter_scope() != WriteFilterScope::Link {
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

    // The filter's row holds the words, standing where it was put until it is undeclared. Out of
    // line: each reader of a publisher's key inlined the hold and the lookup.
    #[inline(never)]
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

    #[inline(never)]
    fn acquire_keyexpr(&self, keyexpr: &str) -> Result<KeyHold, Declined> {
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
            let declared =
                tables_mut(&mut core.session.app).declare_keyexpr_where(keyexpr, false, usable)?;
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
                let refused = tables(&core.session.app)
                    .keyexprs()
                    .get(declared.handle)
                    .is_some_and(|row| outbound_key_gate(row.key()).is_err());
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
        // The session's own subscribers count with `local-subscriber` and its own queryables with
        // `local-queryable`, and nothing of its own does otherwise: zenoh-pico's default build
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
                    counts_own(plane, count_local),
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
        if !counts(plane) {
            return Err(Declined::NotBuilt);
        }
        // Its Interest's end names no key: its id alone does. A filter counts every face, so its
        // Interest is asked on every link.
        let declared = self.declare_row(
            keyexpr,
            Retraction::ById,
            LinkRestriction::Any,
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
        Self::holds_back_in(&core.0, id)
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
        // too.
        self.put_on_links(&PutOn {
            named: PutNamed::Row(filter),
            payload,
            by: PutBy::Plain(Some(*params)),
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

    #[inline(never)]
    fn publish_filtered(
        &self,
        filter: FilterId,
        payload: &[u8],
        opts: Option<&PublishOptions>,
    ) -> FilteredPut {
        // A write with options goes the general way, written from its publisher's plain way where
        // the options leave it a plain put; one that brings nothing of its own goes the plain way
        // its filter's row keeps. Either asks its filter under the take its first leg makes.
        let by = match opts {
            Some(opts) => PutBy::Options(opts),
            None => PutBy::Plain(None),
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

    // One walk of the tables carried across the holds of the session, each get of the owner ended
    // one at a time: marked cancelled and retired under the session's lock, and its row dropped
    // with no lock held, or, while a call of it runs, waited for or left to the call's end, whose
    // let-go the session's walk of its tables takes.
    #[cfg(feature = "query")]
    fn cancel_gets_of(&self, owner: *const core::ffi::c_void, wait: bool) {
        let mut cursor = 0;
        while let Some((handle, retired)) = self.live().and_then(|mut guard| {
            cancel_next_get(guard.0.hand(), &mut cursor, |row| row.owned_by(owner))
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
            let now_ms = core.0.engine.clock.now_us() / 1000;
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
        let jobs = core.engine.tickers.take_all();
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
                    cancel_next_get(core.hand(), &mut cursor, |_| true)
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
        lock(&self.reader)
            .as_ref()
            .is_some_and(|task| !task.thread.is_finished())
    }

    #[cfg(not(feature = "threads"))]
    fn read_task_is_running(&self) -> bool {
        false
    }

    fn read(&self, _single: bool) -> Result<(), SessionClosed> {
        self.read_within(NO_STEP_BOUND_MS)
    }

    fn send_keep_alive(&self) -> Result<(), SessionClosed> {
        let keep_alive = |actions: &LinkActions<C, SinkOf<L>>| {
            actions.send_keep_alive();
            true
        };
        self.planned_with(Some(&keep_alive), |core, legs| {
            // A link that is down has no lease to keep; the session is not closed.
            let mut entry = None;
            for (at, wire) in core.up_wires_at() {
                let _ = legs.own(at, wire, &mut entry);
            }
        })
        .ok_or(SessionClosed)
    }

    fn spin_once(&self) -> bool {
        self.read(false).is_ok()
    }

    fn step_once(&self, most_ms: u32) -> Result<(), StepRefused> {
        // The task steps the session itself; a step of the program's beside it would be a second
        // reader the program did not choose at the open. A start made while this step runs waits
        // for the reader's seat until the step stands up from it.
        #[cfg(feature = "threads")]
        if SessionDrive::read_task_is_running(self) {
            return Err(StepRefused::ReadTaskRuns);
        }
        self.read_within(most_ms).map_err(StepRefused::from)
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
    fn sit_to_read(&self, most_ms: u32) -> Option<seat::Seated<'_, ReaderOwn, CoreLock<L, C>>> {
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
        #[cfg(all(test, feature = "threads", not(wz_round)))]
        if seat.is_none() {
            self.takes.seat_refusals.fetch_add(1, Ordering::Relaxed);
        }
        seat
    }

    /// Whether the session holds input its next read takes at once, with no wait: input the last
    /// step left held, or input its links hold that the session's own wait counts as there. What a
    /// program that steps the session reads to know a step now has work, and a simulated world
    /// whether the session rests. Input still in the links' stack is the stack's to tell.
    #[cfg(wz_round)]
    pub fn holds_input(&self) -> bool {
        self.input_held.load(Ordering::Relaxed)
            || self.live().is_some_and(|held| held.0.holds_input())
    }

    /// Whether a link of the session owes its stack the rest of a frame it was handed, which a
    /// step writes as far as the stack takes it. With [`Self::holds_input`], what a simulated world
    /// reads to tell whether the session rests.
    #[cfg(wz_round)]
    pub fn owes_write(&self) -> bool {
        self.live().is_some_and(|held| {
            held.0
                .engine
                .transport
                .links
                .owes_write(&held.0.session.faces)
        })
    }

    /// [`SessionDrive::read`] with its wait for input bounded by `most_ms` as well as by the
    /// config's ([`CoopConfig::idle_wait_ms`]), as in a build whose read steps its faces itself.
    /// The read sits in the reader's seat for its wait and the step after it, and stands up before
    /// it hands out what the step delivered: a callback may step its session again here, under the
    /// session's lock as every step is. A read that finds the seat taken reads nothing: the reader
    /// in it waits on the links and steps what they bring.
    #[cfg(wz_round)]
    fn read_within(&self, most_ms: u32) -> Result<(), SessionClosed> {
        let Some(mut seat) = self.sit_to_read(most_ms) else {
            return if self.closed.load(Ordering::Acquire) {
                Err(SessionClosed)
            } else {
                Ok(())
            };
        };
        // The wait comes first and holds nothing of the session, so what arrives during it is
        // read by this call and a publisher on another thread is not held up by it. Input the last
        // step left held makes it none, which it is then without the session taken to say so:
        // under a stream of batches each read takes the session once, for its step.
        let mut wait = if self.input_held.swap(false, Ordering::Relaxed) {
            IdleWait::None
        } else {
            // Marked as a holder that holds no send, so a droppable publish that finds the session
            // held for the wait tries it again at once (`LinkRooms::for_held`): the mark is let go
            // before the session is.
            self.live().map_or(IdleWait::None, |mut core| {
                let _waiting = SendingOn::enter(&self.sending_on, Holder::Waiting);
                core.0.idle_wait(&mut seat, most_ms)
            })
        };
        #[cfg(test)]
        self.takes.wait(&wait);
        wait.wait(self.rooms.waits(), sleep_ms);
        // One pass of the session's task reads what its link holds, a batch at a time, and does
        // what is due: `single` asks for one message, and a pass is the least this engine reads.
        let (mut stepped, mut jobs_due_ms) = self.step_after(&wait);
        seat.put_back(wait);
        drop(seat);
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
            let (next, due) = self.step_after(&IdleWait::None);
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
/// `with_tls` makes over a secure channel `S` and those `with_groups` makes joining groups by
/// `J`. An ABI names with it the
/// links it opens its sessions over, and so the engine's type, whatever its build adds to the
/// host's.
pub trait ComposedLinks {
    /// The links `with_tls` makes.
    type WithTls<S>;
    /// The links `with_groups` makes.
    type WithGroups<J>;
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

impl<U, D, L, G, N: wz_runtime_coop::link_cells::CountKind, F> ComposedLinks
    for wz_runtime_coop::ip_stack::IpLinks<U, D, L, G, N, F>
where
    G: wz_runtime_coop::group_transport::GroupJoiner,
{
    type WithTls<S> = wz_runtime_coop::ip_stack::IpLinks<U, D, S, G, N, F>;
    type WithGroups<J> = wz_runtime_coop::ip_stack::IpLinks<U, D, L, J, N, F>;
    type Closed = <Self as ComposedLinks>::ClosedOver<wz_runtime_coop::ip_link::NoKinds>;
    #[cfg(not(feature = "group"))]
    type ClosedOver<K> = wz_runtime_coop::ip_stack::IpLinks<
        U,
        D,
        L,
        G,
        N,
        wz_runtime_coop::ip_link::ClosedSet<wz_runtime_coop::ip_link::NoLink, K>,
    >;
    #[cfg(feature = "group")]
    type ClosedOver<K> = wz_runtime_coop::ip_stack::IpLinks<
        U,
        D,
        L,
        G,
        N,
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
    /// only in a build that delivers to them locally; never for one that did not ask.
    #[test]
    fn the_sessions_own_entities_count_only_where_asked_and_built() {
        let querier = FilterPlane::Queryables {
            complete_required: false,
        };
        assert!(!counts_own(FilterPlane::Subscribers, false));
        assert!(!counts_own(querier, false));
        assert_eq!(
            counts_own(FilterPlane::Subscribers, true),
            cfg!(feature = "local-subscriber")
        );
        assert_eq!(counts_own(querier, true), cfg!(feature = "local-queryable"));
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
            #[cfg(wz_initial_final)]
            peer_hat: None,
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
