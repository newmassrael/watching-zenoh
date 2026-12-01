// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's arena: one block of memory its open reserves for what the limits it opened under
//! size, before anything is bound or dialled (`docs/c-abi-no-heap-pools.md`, section 5).
//!
//! # The rows
//!
//! [`ArenaPlan::of`] states what the arena holds as rows, each `count` items of `entry_bytes`,
//! from the limits and the config the open was handed:
//!
//! - the application's tables, once for the session: its subscribers (`MAX_SUBSCRIPTIONS`) and,
//!   with `queryable`, its queryables (`MAX_QUERYABLES`) are rows of the session's one table set
//!   (below), and so, with `liveliness`, are its liveliness subscribers
//!   (`MAX_LIVELINESS_SUBSCRIPTIONS`); with `liveliness` its tokens (`MAX_LOCAL_TOKENS`), and
//!   the lists of the watchers of what a peer declares, two for each plane that has them
//!   (`MAX_DECL_OBSERVERS` rows each), one row of their spans;
//! - the legs of the session's gets, one relation the faces share, a share of it
//!   (`MAX_PENDING_QUERIES`, and with `liveliness-get` `MAX_PENDING_LIVELINESS_GETS`) for each
//!   face the session may hold at once, and with `local-queryable` one for those pending on the
//!   session's own queryables, which no face holds ([`GetTables`]), and with
//!   `query` a row for the end of each get those tables hold, waiting for its delivery;
//! - one table of what a face's peer is owed for each face the session may hold at once, taken
//!   when the face comes and given back when it goes ([`FacePeers`]): the answers staged back to
//!   its interests and to its liveliness interests (`MAX_PENDING_DECLARES`) and the `Final`s owed to
//!   its queries (`MAX_PENDING_FINALS`, none in a build without `queryable`). Its reply stage is
//!   lent no row: the engine's queryable answers into a stage of its own (`peer_rows`);
//! - one pool of each kind of row a peer writes by its own choice, which every face's tables share
//!   ([`PeerPoolRows`]): its aliases (`SESSION_MAX_PEER_KEYEXPR_ALIASES`), its subscribers,
//!   queryables and tokens and the repeats of them (`SESSION_MAX_REMOTE_DECLS`) and, with
//!   `interest-answer`, its subscriber interests (`SESSION_MAX_INBOUND_SUB_INTERESTS`), each the
//!   fewer of the session's value of its limit and what the faces could hold at the bound of each
//!   peer (`MAX_PEER_KEYEXPR_ALIASES`, `MAX_REMOTE_DECLS`, `MAX_INBOUND_SUB_INTERESTS`), each row
//!   the place of its key in the key arena below. A face holds the rows its peer wrote and not the
//!   most it could, as zenoh-pico takes each from its heap as it comes; a session of one face is
//!   the same pools with one face's tables in them. One span more names where each kind's rows
//!   lie, which every face's tables reach them through by the session's key arena;
//! - the buffers of the links the session may hold: a pool of receive buffers of the batch the
//!   session advertises, a streamed batch's length counted inside it, as many as
//!   `RX_POOL_BUFFERS` and no more than the links, which a link holds only while it holds part of
//!   a batch or something it was asked to keep; a pool of slots of that length to encode frames
//!   into, as many as `TX_POOL_SLOTS` and no more than the links, of which a link holds
//!   [`LINK_TX_SLOTS`] at a time from its grant to its send; and a place for each link; each table
//!   with the flags that say which buffers are lent (`TransportRows::links_from`). The batch is
//!   the config's, held to the session's `PICO_UNICAST_BATCH_BYTES` under the build's; these are
//!   the rows lent when the session opens, first. Where the tables take their memory on use none
//!   of them is laid out: each link holds a receive buffer and [`LINK_TX_SLOTS`] slots of the
//!   batch of its own, made of the allocator as it opens and given back with it, as zenoh-pico's
//!   transport takes its buffers (`TransportRows::lent_from`);
//! - with `group`, a receive buffer for each group the session may join, of the largest batch a
//!   group it names sends under the build's `PICO_MULTICAST_BATCH_BYTES`, which a group claims
//!   when it is joined, lent after the links' tables (`TransportRows::group_rx_from`); where the
//!   tables take their memory on use none is laid out, each group taking its own of that length
//!   as it is joined (`HeapGroups`);
//! - with `udp-listen`, for a session that listens on a `udp/` endpoint, the slots its udp ports
//!   read their datagrams into and hold them in until the links of their peers take them
//!   (`UDP_PORT_SLOTS`, under the build's), each a link's batch long, which the ports share, lent
//!   with the ports' rows (`TransportRows::ports_from`); one that listens on `tcp/` alone
//!   binds no port and holds none. Where the tables take their memory on use none of them is laid
//!   out: the ports take rows and buffers of the heap counted to the same (`HeapPorts`);
//! - the buffers the links of the session stage the chains of their fragmented messages in, one
//!   table for the session, as many as its `REASSEMBLY_CHAINS` for each face read where it lies
//!   (under the build's; by default one for each reliability a peer has a chain open in and one for
//!   the rejoined message the round reads where its chain lay, `SESSION_CHAIN_BUFFERS` of
//!   `wz_runtime_coop::reassembly_rx`), a face's chains open at once held to that share, a
//!   first fragment that finds none free refused and counted (`LentStaging::refused` of
//!   `wz_session_core::chain_staging`), each buffer claimed when a chain's first fragment arrives and
//!   given back when the chain ends or the round lets its message go, each as long as the largest message the session
//!   rejoins (`PICO_FRAG_MAX_BYTES`, under the build's, which a chain past it is ended at, as pico
//!   ends one), with the flags that say which are lent (`TransportRows::lent_from`), lent
//!   with the links' tables. Where the tables take their memory on use none is laid out: each
//!   chain takes a buffer of its own of that length at its first fragment, counted against a
//!   table of the same count, which a kept message holds its buffer out of as it holds a lent
//!   cell, a face's chains open at once held to the same share, and a buffer the allocator
//!   refuses is refused and counted as one the table had none free for (`OwnStaging` of
//!   `wz_session_core::chain_staging`);
//! - with `listen` or `group`, the places of the droppable publishes the session keeps for the
//!   faces they were not dropped on while a send holds it (`HANDED_LEG_BYTES`, under the build's),
//!   each a link's batch long, with their flags and a row beside each for the rest of the
//!   publish (`wz_session_core::handed`), lent with the links' tables. Where the tables take their
//!   memory on use none of them is laid out: the rows are the table's own, counted to the same
//!   and taken at its first publish, and each place a link's batch of its own, taken as it is
//!   first needed (`wz_session_core::handed::OwnPlaces`);
//! - the session's one table set, each declaration it announces and announces again over a new
//!   link a row of it ([`EntityRows`]): the key expressions it declares
//!   (`MAX_DECLARED_KEYEXPRS`), the write filters of its publishers (`MAX_PUBLISHERS`) and
//!   queriers (`MAX_QUERIERS`), its matching listeners (`MAX_MATCHING_LISTENERS`), and the
//!   Interests those filters and listeners hold open, at most one for each of them;
//! - the key arena every keyed row of the session keeps its key in (`KEY_ARENA_BYTES`, under the
//!   build's): that record's, the application's tables', each face's pending gets' and what each
//!   face's peer declares and asks, one area of blocks a key takes as long as it is held
//!   ([`wz_session_core::key_arena::KeySpace`]), lent after the record and before the tables
//!   that keep their keys in it. A peer's key that finds no room there is dropped and counted, as
//!   zenoh-pico drops a declaration its heap cannot hold;
//! - with [`ArenaPlan::holding`], last, the place the ABI keeps its own handle of the session in,
//!   and the places it keeps its objects of the session's entities in, one for each row the
//!   session keeps of each kind it names ([`HeldPlaces`]), so what the ABI holds of a session is
//!   reserved with the session, sized by the session's own limits, and takes no memory of its own.
//!
//! A table's entry is the registry's own `ROW_BYTES` as the lent policy lays the row out
//! ([`wz_session_core::bounded::Lent`]), and its count the value of its limit the open resolved,
//! under the build's value ([`Quota::lent_under`]): a stage after the build chooses within the
//! memory the build fixes and never adds to it, so a value over the build's refuses the open.
//!
//! A session holds the dial role's face, a face for each group it joins and as many faces besides
//! as `max_faces` admits, each a link it attaches or accepts, one still in its handshake among them
//! (`Core::accept_face` counts it against `max_faces`): the plan lends a set of a face's tables for
//! each of those and no more. The dial role's face is lent its set and its link's buffers only
//! when the session dials (`dials`): one that only listens or only joins groups never gives that
//! face a link or a peer, so the face holds a set of no rows and the session one link fewer. One
//! that listens holds the buffers of as many links again as `accept_pending` admits. The config's
//! two numbers are held to the session's `MAX_FACES` and
//! `MAX_ACCEPT_PENDING` under the build's, which [`admitted_faces`] and [`admitted_handshakes`]
//! give an ABI to state, and a config over either is refused. A group's face is no link of the
//! session's: it has a set of tables and no buffers. These are the tables whose limits bind at the
//! open (`binding_fixed = "open"`). What a group's members rejoin joins the plan with the unit that
//! lends it from the arena and bounds it by limits of its own (`docs/c-abi-no-heap-pools.md`,
//! section 4.14): reserved before then, it would be memory nothing uses.
//!
//! # The reservation is the report
//!
//! Each row is one span of the arena and every span starts on an [`ARENA_ALIGN`] boundary, so the
//! arena is the sum of its rows' spans ([`ArenaPlan::reserved_bytes`]), and lending every row
//! brings its high-water mark to its size and no further. The plan the open reserves by is the one
//! a report reads.
//!
//! # Where the memory comes from
//!
//! An [`ArenaMemory`], asked once for the whole arena, whose answer of none refuses the open rather
//! than ending the process: the allocator ([`AllocatorMemory`], as the ABI's object pools reserve
//! theirs), the system's fresh pages, zero as handed, that a host ABI reserves its sessions' arenas
//! in (`ArenaMemory::reserves_zeroed`), or a region an image places.

use core::alloc::Layout;
use core::ptr::NonNull;

use wz_runtime_coop::faces::EndpointTexts;
#[cfg(all(feature = "group", wz_on_use))]
use wz_runtime_coop::group_transport::HeapGroups;
#[cfg(not(wz_on_use))]
use wz_runtime_coop::kept::Kept;
use wz_runtime_coop::link_cells::CountKind;
#[cfg(wz_on_use)]
use wz_runtime_coop::link_storage::HeapBuffers;
#[cfg(not(wz_on_use))]
use wz_runtime_coop::link_storage::{LentBuffers, LinkTables};
#[cfg(wz_on_use)]
use wz_runtime_coop::reassembly_rx::HeapChains;
#[cfg(not(wz_on_use))]
use wz_runtime_coop::reassembly_rx::LentChainTable;
use wz_runtime_coop::reassembly_rx::LENT_CHAINS;
#[cfg(all(feature = "udp-listen", wz_on_use))]
use wz_runtime_coop::udp_link::HeapPorts;
#[cfg(all(feature = "udp-listen", not(wz_on_use)))]
use wz_runtime_coop::udp_link::{LentPorts, PortPeerRow, PortRows, QueuedDatagram};
#[cfg(not(wz_on_use))]
use wz_runtime_coop::RuntimePlace;
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::TableLender;
#[cfg(not(any(wz_lent, wz_on_use)))]
use wz_session_core::bounded::ZeroEmpty;
use wz_session_core::bounded::{Arena, LendRefused, ARENA_ALIGN};
#[cfg(wz_lent)]
use wz_session_core::bounded::{RowCount, RowCounts};
#[cfg(wz_on_use)]
use wz_session_core::byte_cells::HeapByteCells;
use wz_session_core::byte_cells::LentByteCells;
#[cfg(not(wz_on_use))]
use wz_session_core::byte_cells::{CountedByteCells, CELL_HEAD};
use wz_session_core::caps;
#[cfg(wz_lent)]
use wz_session_core::key_arena::KeySpace;
use wz_session_core::limit_binding::{Quota, UnlentRows};
use wz_session_core::limits::SessionLimits;
#[cfg(not(wz_on_use))]
use wz_session_core::locator_directory::LocatorText;
use wz_session_core::peer_tables::{PeerPoolRows, PeerRows, KEEPS_INTEREST_ROWS, SHARES_ROWS};
#[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
use wz_session_core::policy::HeldPublishDrop;
use wz_session_core::row_pool::MAX_POOL_ROWS;
use wz_session_core::session_tables::TableRows;
use wz_session_core::slot_observer::RequesterRows;

#[cfg(all(feature = "query", wz_lent))]
use crate::engine::leg_bytes;
use crate::engine::ChainSource;
#[cfg(all(feature = "group", wz_lent))]
use crate::engine::FACE_PEER_ROW_BYTES;
#[cfg(all(wz_lent, wz_round))]
use crate::engine::REGISTRY_LEND_BYTES;
#[cfg(wz_lent)]
use crate::engine::ROOM_PLACE_BYTES;
#[cfg(wz_lent)]
use crate::engine::{registry_bytes, registry_row_bytes, set_peer_bytes, ROUTER_LEND_BYTES};
#[cfg(all(wz_round, wz_lent))]
use crate::form::CoopForm;
#[cfg(not(wz_on_use))]
use crate::form::SessionLock;
use crate::open_source::EndpointList;
#[cfg(all(wz_round, wz_lent))]
use crate::round::CALLBACK_BYTES;
#[cfg(wz_round)]
use crate::round::{RoundRowCounts, RECORD_BYTES};
use crate::CoopConfig;

/// `?` where a const fn reads a result: the value of an `Ok`, or the `Err` handed back as it is.
macro_rules! tried {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(refused) => return Err(refused),
        }
    };
}

/// The fewer of `a` and `b`, where a const fn reads it.
const fn least(a: usize, b: usize) -> usize {
    if a < b {
        a
    } else {
        b
    }
}

/// One part of what an arena holds: `count` items of `entry_bytes` each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArenaRow {
    /// What holds the bytes, and the limit whose number sizes the row.
    pub name: ArenaPart,
    /// How many items the row counts.
    pub count: usize,
    /// The bytes of one item.
    pub entry_bytes: usize,
}

impl ArenaRow {
    /// What holds the bytes ([`ArenaPart::part`]).
    pub const fn part(&self) -> &'static str {
        self.name.part()
    }

    /// The limit whose number sizes the row ([`ArenaPart::basis`]).
    pub const fn basis(&self) -> &'static str {
        self.name.basis()
    }

    /// The row's bytes: its count times its entry. `None` past the address space.
    pub const fn bytes(&self) -> Option<usize> {
        self.count.checked_mul(self.entry_bytes)
    }

    /// The bytes the row takes in an arena, its bytes as one span. `None` past the address space.
    pub const fn span(&self) -> Option<usize> {
        match self.bytes() {
            Some(bytes) => Arena::span(bytes),
            None => None,
        }
    }
}

/// What a row of an arena holds, a table's flags and its entries two parts: a byte for each row a
/// plan lays out, so laying a plan out passes no text, and only what reports a row reads the names
/// [`Self::part`] and [`Self::basis`] give, from the one table of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArenaPart {
    EndpointTexts,
    LinkReceiveFlags,
    LinkReceiveBuffers,
    LinkReceiveHeads,
    LinkTransmitFlags,
    LinkTransmitSlots,
    LinkPlaces,
    LinkGroupReceiveFlags,
    LinkGroupReceiveBuffers,
    LinkPortDatagramFlags,
    LinkPortDatagramSlots,
    UdpPortPeers,
    UdpPortQueue,
    DeliveryRecords,
    DeliveryCallbacks,
    DeliveryKeys,
    DeliveryRound,
    RegistryLend,
    RouterLend,
    DirectFaces,
    GroupRows,
    GroupReplyHeads,
    GroupReplyBodies,
    LinkRooms,
    RoomPlaces,
    ReassemblyFlags,
    ReassemblyBuffers,
    HandedLegFlags,
    HandedLegPlaces,
    HandedLegs,
    DeclarationWatchers,
    PendingGets,
    PeerTables,
    FaceRows,
    FacePeers,
    PeerAliasPool,
    PeerDeclarationPools,
    PeerInterestPool,
    PeerRowDirectory,
    OwedTokens,
    HeldFinals,
    RefusedFinals,
    CacheRingFlag,
    CacheRing,
    SessionTables,
    KeyArena,
    LinkCellFlags,
    LinkCells,
    LinkGateFlags,
    LinkGates,
    LinkActionsFlags,
    LinkActions,
    LinkRowGates,
    SessionHandleFlag,
    SessionHandle,
    QuerierPlaceFlags,
    QuerierPlaces,
    PendingGetPlaceFlags,
    PendingGetPlaces,
    PendingLivelinessGetPlaceFlags,
    PendingLivelinessGetPlaces,
    DeclWatchPlaceFlags,
    DeclWatchPlaces,
    TransportEventsListenerPlaceFlags,
    TransportEventsListenerPlaces,
    AdvancedPublisherPlaceFlags,
    AdvancedPublisherPlaces,
    AdvancedSubscriberPlaceFlags,
    AdvancedSubscriberPlaces,
    LinkEventsListenerPlaceFlags,
    LinkEventsListenerPlaces,
    AbiValueFlag,
    AbiValue,
    ArenaKeep,
    RuntimeState,
    EngineState,
    QueryPlaneState,
    FacePlaneState,
    LinkAdmissionState,
}

impl ArenaPart {
    /// What holds the bytes.
    pub const fn part(self) -> &'static str {
        self.names().0
    }

    /// The limit whose number sizes the row.
    pub const fn basis(self) -> &'static str {
        self.names().1
    }

    /// Each part's name and the limit whose number sizes it, a row each.
    const fn names(self) -> (&'static str, &'static str) {
        const GETS: &str = "MAX_PENDING_QUERIES + MAX_PENDING_LIVELINESS_GETS";
        match self {
            Self::EndpointTexts => ("endpoint texts", "MAX_STATIC_CONNECT + MAX_ADMIN_LOCATORS"),
            Self::LinkReceiveFlags => ("link receive flags", RX_BASIS),
            Self::LinkReceiveBuffers => ("link receive buffers", RX_BASIS),
            Self::LinkReceiveHeads => ("link receive heads", RX_BASIS),
            Self::LinkTransmitFlags => ("link transmit flags", TX_BASIS),
            Self::LinkTransmitSlots => ("link transmit slots", TX_BASIS),
            Self::LinkPlaces => ("link places", LINK_BASIS),
            Self::LinkGroupReceiveFlags => {
                ("link group receive flags", "PICO_MULTICAST_BATCH_BYTES")
            }
            Self::LinkGroupReceiveBuffers => {
                ("link group receive buffers", "PICO_MULTICAST_BATCH_BYTES")
            }
            Self::LinkPortDatagramFlags => ("link port datagram flags", "UDP_PORT_SLOTS"),
            Self::LinkPortDatagramSlots => ("link port datagram slots", "UDP_PORT_SLOTS"),
            Self::UdpPortPeers => ("udp port peers", LINK_BASIS),
            Self::UdpPortQueue => ("udp port queue", "UDP_PORT_SLOTS"),
            Self::DeliveryRecords => ("delivery records", "DELIVERY_LANE_EVENTS"),
            Self::DeliveryCallbacks => ("delivery callbacks", "DELIVERY_LANE_CALLBACKS"),
            Self::DeliveryKeys => ("delivery keys", "MAX_KEYEXPR_BYTES"),
            Self::DeliveryRound => ("delivery round", ""),
            Self::RegistryLend => ("registry lend", ""),
            Self::RouterLend => ("router lend", ""),
            Self::DirectFaces => ("direct faces", "MAX_FACES"),
            Self::GroupRows => ("group rows", "MAX_TASKS"),
            Self::GroupReplyHeads => ("group reply heads", "MAX_MULTICAST_REPLIES"),
            Self::GroupReplyBodies => ("group reply bodies", "PICO_MULTICAST_BATCH_BYTES"),
            Self::LinkRooms => ("link rooms", ""),
            Self::RoomPlaces => ("room places", "MAX_FACES + 1"),
            Self::ReassemblyFlags => ("reassembly flags", "REASSEMBLY_CHAINS"),
            Self::ReassemblyBuffers => ("reassembly buffers", "REASSEMBLY_CHAINS"),
            Self::HandedLegFlags => ("handed leg flags", "HANDED_LEG_BYTES"),
            Self::HandedLegPlaces => ("handed leg places", "HANDED_LEG_BYTES"),
            Self::HandedLegs => ("handed legs", "HANDED_LEG_BYTES"),
            Self::DeclarationWatchers => ("declaration watchers", "MAX_DECL_OBSERVERS"),
            Self::PendingGets => ("pending gets", GETS),
            Self::PeerTables => ("peer tables", "MAX_PENDING_DECLARES + MAX_PENDING_FINALS"),
            Self::FaceRows => ("face rows", "MAX_FACES + 1"),
            Self::FacePeers => ("face peers", "MAX_TASKS * MAX_GROUP_MEMBERS"),
            Self::PeerAliasPool => ("peer alias pool", ALIAS_LIMITS.session.name()),
            Self::PeerDeclarationPools => ("peer declaration pools", DECL_LIMITS.session.name()),
            Self::PeerInterestPool => ("peer interest pool", INTEREST_LIMITS.session.name()),
            Self::PeerRowDirectory => ("peer row directory", ""),
            Self::OwedTokens => ("owed tokens", "SESSION_MAX_REMOTE_DECLS"),
            Self::HeldFinals => ("held finals", "MAX_PENDING_FINALS"),
            Self::RefusedFinals => ("refused finals", "MAX_PENDING_FINALS"),
            Self::CacheRingFlag => ("cache ring flag", "ADVANCED_CACHE_BYTES"),
            Self::CacheRing => ("cache ring", "ADVANCED_CACHE_BYTES"),
            Self::SessionTables => ("session tables", "MAX_DECLARED_KEYEXPRS"),
            Self::KeyArena => ("key arena", "KEY_ARENA_BYTES"),
            Self::LinkCellFlags => ("link cell flags", LINK_BASIS),
            Self::LinkCells => ("link cells", LINK_BASIS),
            Self::LinkGateFlags => ("link gate flags", LINK_BASIS),
            Self::LinkGates => ("link gates", LINK_BASIS),
            Self::LinkActionsFlags => ("link actions flags", LINK_BASIS),
            Self::LinkActions => ("link actions", LINK_BASIS),
            Self::LinkRowGates => ("link row gates", LINK_BASIS),
            Self::SessionHandleFlag => ("session handle flag", ""),
            Self::SessionHandle => ("session handle", ""),
            Self::QuerierPlaceFlags => ("querier place flags", "MAX_QUERIERS"),
            Self::QuerierPlaces => ("querier places", "MAX_QUERIERS"),
            Self::PendingGetPlaceFlags => ("pending get place flags", "MAX_PENDING_QUERIES"),
            Self::PendingGetPlaces => ("pending get places", "MAX_PENDING_QUERIES"),
            Self::PendingLivelinessGetPlaceFlags => (
                "pending liveliness get place flags",
                "MAX_PENDING_LIVELINESS_GETS",
            ),
            Self::PendingLivelinessGetPlaces => (
                "pending liveliness get places",
                "MAX_PENDING_LIVELINESS_GETS",
            ),
            Self::DeclWatchPlaceFlags => ("declaration watch place flags", "MAX_DECL_WATCHES"),
            Self::DeclWatchPlaces => ("declaration watch places", "MAX_DECL_WATCHES"),
            Self::TransportEventsListenerPlaceFlags => (
                "transport events listener place flags",
                "MAX_TRANSPORT_EVENTS_LISTENERS",
            ),
            Self::TransportEventsListenerPlaces => (
                "transport events listener places",
                "MAX_TRANSPORT_EVENTS_LISTENERS",
            ),
            Self::AdvancedPublisherPlaceFlags => {
                ("advanced publisher place flags", "MAX_ADVANCED_PUBLISHERS")
            }
            Self::AdvancedPublisherPlaces => {
                ("advanced publisher places", "MAX_ADVANCED_PUBLISHERS")
            }
            Self::AdvancedSubscriberPlaceFlags => (
                "advanced subscriber place flags",
                "MAX_ADVANCED_SUBSCRIBERS",
            ),
            Self::AdvancedSubscriberPlaces => {
                ("advanced subscriber places", "MAX_ADVANCED_SUBSCRIBERS")
            }
            Self::LinkEventsListenerPlaceFlags => (
                "link events listener place flags",
                "MAX_LINK_EVENTS_LISTENERS",
            ),
            Self::LinkEventsListenerPlaces => {
                ("link events listener places", "MAX_LINK_EVENTS_LISTENERS")
            }
            Self::AbiValueFlag => ("ABI value flag", ""),
            Self::AbiValue => ("ABI value", ""),
            Self::ArenaKeep => ("arena keep", ""),
            Self::RuntimeState => ("runtime state", "MAX_TASKS + MAX_TIMERS"),
            Self::EngineState => ("engine state", ""),
            Self::QueryPlaneState => ("query plane", ""),
            Self::FacePlaneState => ("face plane", ""),
            Self::LinkAdmissionState => ("link admission", ""),
        }
    }
}

// The rows of a plan, group by group, each counted where the group's rows are put and under the
// same features: a group that gains or loses a row changes its own count, and the plan's length
// follows ([`ARENA_ROWS`]).

/// The texts of the endpoints the session dials and listens on: one row of both tables, none where
/// the tables take their memory on use, whose texts take their own rows as they are written.
const ENDPOINT_ROWS: usize = !cfg!(wz_on_use) as usize;
/// The links' receive flags, buffers and the heads that count each buffer's holders, their
/// transmit flags and slots, and with `listen` their places: none where the tables take their
/// memory on use, whose links take their own as they open.
const LINK_ROWS: usize = (5 + cfg!(feature = "listen") as usize) * !cfg!(wz_on_use) as usize;
/// The round's records where the arena lends them, the callbacks they owe, its keys and the round
/// itself, where the open places them in the arena (`wz_lent`); a region holds them otherwise:
/// the round keeps no area, since every record is read where it lies, and a round of one thread
/// keeps its records in itself.
#[cfg(wz_round)]
const LANE_ROWS: usize = ((RECORD_BYTES != 0) as usize + 3) * cfg!(wz_lent) as usize;
/// A build that puts nothing in the round (`wz_round`) places none, nor any of its tables.
#[cfg(not(wz_round))]
const LANE_ROWS: usize = 0;
/// The places the session lends its Router and, where its links run as tasks, its registry in for
/// a step, where the open places them in the arena (`wz_lent`); a region holds them otherwise.
const STEP_LEND_ROWS: usize = cfg!(wz_lent) as usize * (1 + cfg!(wz_round) as usize);
/// The reassembly buffers' flags and the buffers: none where the tables take their memory on use,
/// whose chains each take a buffer of their own at their first fragment.
const REASSEMBLY_ROWS: usize = 2 * !cfg!(wz_on_use) as usize;
/// The read slots and send places of the faces, where each face is read where it lies
/// (`crate::engine::direct`) and the session has places past the dial role's (`TAKES_FACES`): a
/// build whose links run as tasks (`wz_round`) has none, nor does one of the dial role's face
/// alone, whose one row lies inline in the engine's place. A session whose tables take their
/// memory on use makes each such face at its place's first face, in an allocation of its own.
const DIRECT_FACE_ROWS: usize = (!cfg!(wz_round) && TAKES_FACES && !cfg!(wz_on_use)) as usize;
/// The receive buffers of the groups the session may join and their flags (`group`): none where
/// the tables take their memory on use, whose groups take their own as they are joined.
const GROUP_RX_ROWS: usize = 2 * cfg!(all(feature = "group", not(wz_on_use))) as usize;
/// The rows of the groups the session may join (`group`), laid out at the open
/// ([`ArenaPlan::lay_group_rows`]): none where the tables take their memory on use, whose table
/// of groups the open takes of the allocator.
const GROUP_ROW_ROWS: usize = cfg!(all(feature = "group", not(wz_on_use))) as usize;
/// The heads and the bodies of the replies each group's session queues while its row's send place
/// is held by another (`group`, where the read steps each group's session itself), laid out at
/// the open ([`ArenaPlan::lay_group_replies`]): none where the tables take their memory on use,
/// whose table of groups takes them of the allocator, nor where each face's session is a task.
const GROUP_REPLY_ROWS: usize =
    2 * cfg!(all(feature = "group", not(wz_round), not(wz_on_use))) as usize;
/// The slots of the datagrams the udp ports of a session that listens hold and their flags, and the
/// rows of the peers the ports took and of the datagrams sorted for them (`udp-listen`): none
/// where the tables take their memory on use, whose ports take theirs of the heap.
const PORT_RX_ROWS: usize = 4 * cfg!(all(feature = "udp-listen", not(wz_on_use))) as usize;
/// The places of the publishes the session keeps for its other faces, their flags and the rows
/// beside them (`listen` or `group`, in the work form, `wz_round`): a build of the dial face
/// alone owes no other face, nor does one that sends each face its own leg (`direct`). None where
/// the tables take their memory on use, whose table takes its own as publishes are kept.
const HANDED_ROWS: usize = 3 * cfg!(all(
    wz_round,
    any(feature = "listen", feature = "group"),
    not(wz_on_use)
)) as usize;
/// The application's tables apart from the session's one table set: the declaration watchers,
/// where the arena lends them (`wz_lent`).
const OBSERVER_ROWS: usize = cfg!(wz_lent) as usize;
/// The faces' tables of the legs of the pending gets, of a build that asks (`query`), where the
/// arena lends them (`wz_lent`): one that asks nothing holds no table of legs, and a region
/// holds them otherwise. A get, its callback and the replies it holds back are rows of the
/// session's tables (`ENTITY_ROWS`).
const GET_ROWS: usize = cfg!(all(feature = "query", wz_lent)) as usize;
/// The faces' rooms, laid out at the open ([`ArenaPlan::holding_rooms`]), and their places, one
/// for each set of face tables, where the arena lends them (`wz_lent`); a region holds its
/// one set's place otherwise.
const ROOM_ROWS: usize = 1 + cfg!(wz_lent) as usize;
/// The peers' tables, and the pools their rows lie in where the faces share them with the one span
/// naming where those rows lie, where the arena lends them (`wz_lent`): the aliases' and the
/// declarations' pools, and the interests' where the build keeps a peer's (`KEEPS_INTEREST_ROWS`).
const PEER_ROWS: usize =
    cfg!(wz_lent) as usize * (1 + (3 + KEEPS_INTEREST_ROWS as usize) * SHARES_ROWS as usize);
/// The session's table of its faces, a place's row, told column and the engine's record of its face
/// for each set of face tables, where the arena lends them (`wz_lent`; `ArenaPlan::lay_face_rows`).
const FACE_TABLE_ROWS: usize = cfg!(wz_lent) as usize;
/// The rows of the face table's peers, the members of the groups the session may join
/// (`group`), lent apart from the table where the arena lends the tables (`wz_lent`); a session
/// whose tables take their memory on use takes them at its first member.
const FACE_PEER_ROWS: usize = cfg!(all(feature = "group", wz_lent)) as usize;
/// The tokens the faces that went still owe (`liveliness` with `listen` or `group`), where the
/// arena lends them: put only for a session whose faces share their pools, so counted where a build
/// shares them at all. A session whose tables take their memory on use counts its relation of
/// them instead.
const OWED_ROWS: usize = (cfg!(all(
    wz_lent,
    feature = "liveliness",
    any(feature = "listen", feature = "group")
)) && SHARES_ROWS) as usize;
/// The session's declarations, the session's one table set and the key arena, where the arena
/// lends them (`wz_lent`; `ArenaPlan::put_entities`).
const ENTITY_ROWS: usize = 2 * cfg!(wz_lent) as usize;
/// The links' cells, their gates' and their sessions' actions', with the halves those hold beside
/// them, each a table of flags and cells ([`ArenaPlan::holding_cells`]).
const CELL_ROWS: usize = 6 + ROW_GATE_ROWS;
/// The gates of the links that run as tasks, one for each link, in the session's gate table
/// (`TransportState::row_gates`): only where links run as tasks and the arena lends them.
const ROW_GATE_ROWS: usize = (cfg!(wz_round) && !cfg!(wz_on_use)) as usize;
/// The ABI's handle's flag and place ([`ArenaPlan::holding`]): none where the tables take their
/// memory on use, whose handle's place is an allocation of its own (`OwnHandle`).
const HANDLE_ROWS: usize = 2 * !cfg!(wz_on_use) as usize;
/// The flags and the places the ABI keeps its objects of the session's entities in, of each kind
/// the build keeps rows of ([`build_keeps`]) and that keeps a place of its own
/// ([`ArenaPlan::holding`], [`EntityKind::keeps_place`]), as many as the ABI asks places of, at
/// most these. Read off the two rules the plan lays the places by, so the count and the plan name
/// the same kinds. None where the tables take their memory on use, whose places are each an
/// allocation of their own, taken as the ABI claims it (`EntityPlaces`).
const ENTITY_PLACE_ROWS: usize = if cfg!(wz_on_use) {
    0
} else {
    kinds_with_places().saturating_mul(2)
};

/// How many kinds the build keeps rows of that keep a place of their own.
const fn kinds_with_places() -> usize {
    let mut kinds: &[EntityKind] = &EntityKind::ALL;
    let mut count = 0usize;
    while let Some((kind, rest)) = kinds.split_first() {
        if kind.keeps_place() && build_keeps(*kind) {
            count = count.saturating_add(1);
        }
        kinds = rest;
    }
    count
}

/// Whether the build keeps rows of `kind` at all: a kind whose feature the build leaves out keeps
/// none, whatever the session's limits say ([`entity_rows`]).
pub(crate) const fn build_keeps(kind: EntityKind) -> bool {
    match kind {
        EntityKind::Publisher
        | EntityKind::Subscriber
        | EntityKind::Querier
        | EntityKind::MatchingListener => true,
        EntityKind::Queryable => cfg!(feature = "queryable"),
        EntityKind::Token | EntityKind::LivelinessSubscriber => cfg!(feature = "liveliness"),
        EntityKind::PendingGet => cfg!(feature = "query"),
        EntityKind::PendingLivelinessGet => cfg!(feature = "liveliness-get"),
        EntityKind::DeclWatch => cfg!(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        )),
        EntityKind::TransportEventsListener | EntityKind::LinkEventsListener => {
            cfg!(feature = "connectivity")
        }
        EntityKind::AdvancedPublisher | EntityKind::AdvancedSubscriber => {
            cfg!(feature = "advanced")
        }
    }
}

/// The most rows a plan holds: every row of the build, the cells', the ABI's handle's and its
/// entities' places among them, the sum of the groups' counts.
pub const ARENA_ROWS: usize = ENDPOINT_ROWS
    + LINK_ROWS
    + LANE_ROWS
    + STEP_LEND_ROWS
    + REASSEMBLY_ROWS
    + DIRECT_FACE_ROWS
    + GROUP_RX_ROWS
    + GROUP_ROW_ROWS
    + GROUP_REPLY_ROWS
    + PORT_RX_ROWS
    + HANDED_ROWS
    + OBSERVER_ROWS
    + GET_ROWS
    + ROOM_ROWS
    + PEER_ROWS
    + FACE_TABLE_ROWS
    + FACE_PEER_ROWS
    + OWED_ROWS
    + ENTITY_ROWS
    + CELL_ROWS
    + HANDLE_ROWS
    + ENTITY_PLACE_ROWS
    + ABI_VALUE_ROWS
    + CACHE_RING_ROWS
    + FINAL_ROWS
    + RUNTIME_ROWS
    + ENGINE_STATE_ROWS
    + PLANE_ROWS
    + ADMISSION_ROWS;

/// The flag and the place of the ABI's one value the engine keeps for its life
/// ([`HeldPlaces::with_abi_value`]): none where the tables take their memory on use, whose value
/// takes a place of its own at the open.
const ABI_VALUE_ROWS: usize = 2 * !cfg!(wz_on_use) as usize;
/// The flag and the span of the ring the advanced publishers' caches keep their samples in
/// (`advanced-cache`): none where the tables take their memory on use, whose ring takes its own
/// bytes at the caches' first use.
const CACHE_RING_ROWS: usize = 2 * cfg!(all(feature = "advanced-cache", not(wz_on_use))) as usize;
/// The Finals the queryables' plane holds and the requests a dispatch refused (`queryable`), where
/// the arena lends them (`wz_lent`); a region holds them otherwise.
const FINAL_ROWS: usize = 2 * cfg!(all(feature = "queryable", wz_lent)) as usize;
/// The count the arena is kept by and the span the session's runtime is placed in
/// (`ArenaPlan::holding_runtime`): none where the tables take their memory on use, which reserves
/// no arena.
const RUNTIME_ROWS: usize = 2 * !cfg!(wz_on_use) as usize;
/// The place the session's engine lies in ([`ArenaPlan::holding_engine`]).
const ENGINE_STATE_ROWS: usize = 1;
/// The planes the session's queryables and watchers of its faces share, each where its feature is
/// ([`ArenaPlan::lay_planes`]), where the arena holds them (`wz_lent`).
const PLANE_ROWS: usize = cfg!(wz_lent) as usize
    * (cfg!(feature = "queryable") as usize + cfg!(feature = "connectivity") as usize);
/// The admission the links of a session that listens ask while their handshakes run
/// (`ArenaPlan::lay_admission`, `link-admission`): a build without it lays none out, nor does a
/// session whose tables take their memory on use, whose admission lies in an allocation of its own.
const ADMISSION_ROWS: usize = cfg!(all(feature = "link-admission", not(wz_on_use))) as usize;

pub use wz_capi_port::{EntityKind, EntityPlace, ENTITY_KINDS};

/// The two parts of `kind`'s places, the flags and the places; none for a kind that keeps no
/// place ([`EntityKind::keeps_place`]).
#[cfg(not(wz_on_use))]
const fn place_parts(kind: EntityKind) -> Option<[ArenaPart; 2]> {
    Some(match kind {
        EntityKind::Publisher
        | EntityKind::Subscriber
        | EntityKind::Queryable
        | EntityKind::Token
        | EntityKind::LivelinessSubscriber
        | EntityKind::MatchingListener => return None,
        EntityKind::Querier => [ArenaPart::QuerierPlaceFlags, ArenaPart::QuerierPlaces],
        EntityKind::PendingGet => [ArenaPart::PendingGetPlaceFlags, ArenaPart::PendingGetPlaces],
        EntityKind::PendingLivelinessGet => [
            ArenaPart::PendingLivelinessGetPlaceFlags,
            ArenaPart::PendingLivelinessGetPlaces,
        ],
        EntityKind::DeclWatch => [ArenaPart::DeclWatchPlaceFlags, ArenaPart::DeclWatchPlaces],
        EntityKind::TransportEventsListener => [
            ArenaPart::TransportEventsListenerPlaceFlags,
            ArenaPart::TransportEventsListenerPlaces,
        ],
        EntityKind::AdvancedPublisher => [
            ArenaPart::AdvancedPublisherPlaceFlags,
            ArenaPart::AdvancedPublisherPlaces,
        ],
        EntityKind::AdvancedSubscriber => [
            ArenaPart::AdvancedSubscriberPlaceFlags,
            ArenaPart::AdvancedSubscriberPlaces,
        ],
        EntityKind::LinkEventsListener => [
            ArenaPart::LinkEventsListenerPlaceFlags,
            ArenaPart::LinkEventsListenerPlaces,
        ],
    })
}

/// What an ABI keeps of its own in a session's arena, laid out after every table of the session
/// ([`ArenaPlan::holding`]): a place for its handle of the session, and for each kind of entity it
/// names, a place of that layout for each row the session keeps of the kind. What it holds there is
/// reserved with the session and takes no memory of its own, and an open whose arena cannot hold it
/// opens nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldPlaces {
    handle: Option<Layout>,
    entities: [Option<Layout>; ENTITY_KINDS],
    /// The place of the ABI's one value the engine keeps for its life ([`Self::with_abi_value`]).
    abi_value: Option<Layout>,
}

impl Default for HeldPlaces {
    /// No place at all.
    fn default() -> Self {
        Self::NONE
    }
}

/// Where an open's arena comes from and where its rows come from
/// ([`CoopEngine::open_made_in`](crate::CoopEngine::open_made_in)), the regions it may open by
/// of type `S` ([`PlanFrom`]).
pub struct OpenStorage<S: ?Sized + 'static = OpenRegions> {
    /// The memory the session's one block is reserved from: its arena, after the region where the
    /// build fixes the session's shape, or, where the tables take their memory on use, the state
    /// its own values lie in, the tables taking theirs of the allocator at their first row.
    pub memory: &'static dyn ArenaMemory,
    /// Where the rows of the session's tables, and those of the places held after them, come
    /// from.
    pub plan: PlanFrom<S>,
}

/// Where the rows of an open's arena come from ([`OpenStorage::plan`]): the rows of the session's
/// tables and after them the links' cells, the faces' rooms, the ABI's places, the runtime's span
/// and the engine's place ([`ArenaPlan::holding_cells`], [`ArenaPlan::holding`]).
///
/// `S` is the type of the regions the build laid out ([`RegionSet`]): a set of a number of them
/// the type states ([`OpenRegions`] of an array), so the open that asks them is made for that
/// number and a build of one shape admits its config by one comparison, or one region alone
/// ([`OpenRegion`]).
#[derive(Debug)]
pub enum PlanFrom<S: ?Sized + 'static = OpenRegions> {
    /// The regions the build laid out when it was compiled, one for each shape of session it
    /// opens, their places with them: the open takes whole the first region whose shape admits
    /// its config and lays out no row. An open of a config that dials more endpoints than the
    /// regions hold rows for, or whose other numbers or limits are not a region's, is refused
    /// under the limit that differs ([`RegionSet::region_of`]).
    Regions(&'static S),
    /// The config the open is handed, its rows laid out at the open ([`ArenaPlan::count`]) and
    /// after them the engine's places and the ABI's places named here: a build with
    /// `runtime-plan`, whose image carries the walk of the rows. The places are named where they
    /// lie, a constant of the ABI as the region is one of the build, so what an open is handed
    /// is a word and a tag whichever way its rows come, and no image copies them on the way.
    #[cfg(any(feature = "runtime-plan", test))]
    Config(&'static HeldPlaces),
    /// [`Self::Regions`] where a region admits the config, and otherwise the config's own rows
    /// laid out at the open and after them the ABI's places `held` names, as [`Self::Config`]
    /// lays them out: a build whose config may state a limit or a policy, whose sessions of the
    /// shapes and limits it knows are laid out once, when it is compiled, and every other at its
    /// open. `held` is the ABI's places the regions were laid out with.
    #[cfg(feature = "runtime-plan")]
    RegionsElseConfig {
        /// The regions of the shapes and the limits the build knows.
        regions: &'static S,
        /// The ABI's places, laid out after the rows of a config no region admits.
        held: &'static HeldPlaces,
    },
}

// By hand: a derive would ask `S: Clone`, which a set of no stated number of regions is not, and
// the plan holds only references.
impl<S: ?Sized + 'static> Clone for PlanFrom<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: ?Sized + 'static> Copy for PlanFrom<S> {}

#[cfg(any(feature = "runtime-plan", test))]
impl PlanFrom {
    /// [`Self::Config`]: an open by its config's rows alone, which asks no region, so the type of
    /// the regions it names is the default one.
    pub const fn config(held: &'static HeldPlaces) -> Self {
        Self::Config(held)
    }
}

/// The rows of a session's tables a build knows when it is compiled: the plan of a session of
/// `shape` under `limits` ([`ArenaPlan::planned`]), evaluated where the region is a constant,
/// so an open by it runs none of the walk.
#[derive(Debug, PartialEq, Eq)]
pub struct ArenaRegion {
    plan: RegionPlan,
    shape: PlanShape,
    limits: SessionLimits,
}

/// The plan a region keeps. Where the open lays its plans out (`runtime-plan`) the one reader of a
/// region's plan is the open, which takes it on into a plan that lists no row ([`OpenPlan`]), so
/// the region lists none either and a build's constant holds its sums and its layers' rows alone.
#[cfg(feature = "runtime-plan")]
pub(crate) type RegionPlan = OpenPlan;
#[cfg(not(feature = "runtime-plan"))]
pub(crate) type RegionPlan = ArenaPlan;

/// A plan of no rows of the form a region keeps ([`RegionPlan`]).
#[cfg(feature = "runtime-plan")]
const fn region_plan() -> RegionPlan {
    OpenPlan::blank()
}
#[cfg(not(feature = "runtime-plan"))]
const fn region_plan() -> RegionPlan {
    ArenaPlan::vacant()
}

/// Lay a region's plan `laid` over `plan`, a plan a test made, as a plan laid out for the region's
/// config would hold it: every sum and every layer's rows of it, and nothing of what `plan` held.
/// Read by the host's tests alone (`crate::tests`, `std`).
#[cfg(all(test, feature = "std", feature = "runtime-plan"))]
fn lay_region_plan<const ROWS: usize>(plan: &mut ArenaPlan<ROWS>, laid: &RegionPlan) {
    plan.take_on(laid);
}
#[cfg(all(test, feature = "std", not(feature = "runtime-plan")))]
fn lay_region_plan(plan: &mut ArenaPlan, laid: &RegionPlan) {
    // The region keeps a plan of the form the test's is: stored whole over it.
    plan.clone_from(laid);
}

/// Whether a session of `shape` opens in a region laid out for `laid`. A region holds a row of
/// text for each endpoint it may dial, so a config that dials fewer leaves rows unwritten, and one
/// that dials more is refused under `MAX_STATIC_CONNECT`; any other number not the region's is
/// refused under [`ArenaLimit::ShapeDiffersFromBuild`], whose rows would be sized for another
/// session.
fn admit_shape(laid: &PlanShape, shape: PlanShape) -> Result<(), ArenaRefused> {
    hold(ArenaLimit::MaxStaticConnect, shape.dials, laid.dials)?;
    // The handshakes a config admits size nothing for a session that listens on nothing
    // (`links_for`), which a region of no listener lays out for any.
    let accept_pending = if shape.listens == 0 {
        laid.accept_pending
    } else {
        shape.accept_pending
    };
    let undialled = PlanShape {
        dials: laid.dials,
        accept_pending,
        ..shape
    };
    if undialled != *laid {
        return Err(ArenaRefused::Limit {
            limit: ArenaLimit::ShapeDiffersFromBuild,
            why: UnlentRows::NoCeiling,
        });
    }
    Ok(())
}

/// Whether a session of `stated` limits opens in a region laid out under `laid`: limits not the
/// region's are refused under [`ArenaLimit::LimitsDifferFromBuild`], whose rows would be sized for
/// another session.
fn admit_limits(laid: &SessionLimits, stated: &SessionLimits) -> Result<(), ArenaRefused> {
    if stated == laid {
        Ok(())
    } else {
        Err(ArenaRefused::Limit {
            limit: ArenaLimit::LimitsDifferFromBuild,
            why: UnlentRows::NoCeiling,
        })
    }
}

impl ArenaRegion {
    /// The region of a session of `shape` under `limits`, refused as [`ArenaPlan::planned`]
    /// refuses it: the rows of its tables, which an open by it takes once the engine's places are
    /// laid out after them ([`OpenRegion`]).
    pub const fn of(shape: PlanShape, limits: SessionLimits) -> Result<Self, ArenaRefused> {
        let mut plan = region_plan();
        match plan.lay_out(shape, &limits) {
            Ok(()) => Ok(Self {
                plan,
                shape,
                limits,
            }),
            Err(refused) => Err(refused),
        }
    }

    /// The rows of the session's tables the region lays out ([`ArenaPlan::tables`]).
    pub const fn tables(&self) -> TableRows {
        self.plan.tables()
    }

    /// The limits a session of the region opens under, and no other.
    pub const fn limits(&self) -> &SessionLimits {
        &self.limits
    }

    /// The numbers of the config the region was laid out for; a config that dials fewer
    /// endpoints opens in it too ([`Self::admit`]).
    pub const fn shape(&self) -> &PlanShape {
        &self.shape
    }

    /// Lay out on `plan`, an open's plan or [`ArenaPlan::vacant`] as made, this region's rows for
    /// an open of `config`, refused as [`Self::admit`] refuses the config: what an open lays out
    /// by the region before the engine's places are laid out after its tables, which the tests
    /// read a region's rows by, on a host (`std`). An open takes the region with its places
    /// ([`OpenRegion`]).
    #[cfg(all(test, feature = "std", feature = "runtime-plan"))]
    pub(crate) fn lay_out_on<E: EndpointList, const ROWS: usize>(
        &self,
        plan: &mut ArenaPlan<ROWS>,
        config: &CoopConfig<E>,
    ) -> Result<(), ArenaRefused> {
        self.admit(config)?;
        lay_region_plan(plan, &self.plan);
        Ok(())
    }

    /// See the form of a build that lays its plans out at the open.
    #[cfg(all(test, feature = "std", not(feature = "runtime-plan")))]
    pub(crate) fn lay_out_on<E: EndpointList>(
        &self,
        plan: &mut ArenaPlan,
        config: &CoopConfig<E>,
    ) -> Result<(), ArenaRefused> {
        self.admit(config)?;
        lay_region_plan(plan, &self.plan);
        Ok(())
    }

    /// Whether a session of `config` opens in this region: its shape (`admit_shape`), then its
    /// limits (`admit_limits`). What an open whose rows are a type's fields asks in place of a
    /// plan: it lays out nothing.
    pub fn admit<E: EndpointList>(&self, config: &CoopConfig<E>) -> Result<(), ArenaRefused> {
        admit_shape(&self.shape, PlanShape::of(config))?;
        admit_limits(&self.limits, &config.limits)
    }
}

/// The region of one shape of session an open by it lays out nothing for: the rows of the
/// session's tables and after them every place the session's engine keeps beside those tables
/// (its links' cells, its faces' rooms, the ABI's places, its runtime's span, its own place and its
/// planes'), laid out as an open over a config lays them out ([`ArenaPlan::holding_cells`],
/// [`ArenaPlan::holding`]), and the shape it was laid out for. The limits it was laid out under
/// are its holder's: one region's ([`OpenRegion`]), or one set of them for every region of a
/// build ([`OpenRegions`]).
#[derive(Debug, PartialEq, Eq)]
pub struct ShapeRegion {
    plan: RegionPlan,
    shape: PlanShape,
    places: OpenPlaces,
}

impl ShapeRegion {
    /// The numbers of the config the region was laid out for.
    pub const fn shape(&self) -> &PlanShape {
        &self.shape
    }

    /// The bytes the arena of an open by the region reserves: its tables' rows and its places'.
    /// `None` past the address space.
    pub const fn reserved_bytes(&self) -> Option<usize> {
        self.plan.reserved_bytes()
    }

    /// The region's plan, its places among its rows, which an open whose config the region's holder
    /// admitted ([`RegionSet::admitted`]) reads where the region keeps it: the admission is asked
    /// once, where the open chose the region, and the open copies no plan.
    pub(crate) const fn plan(&self) -> &RegionPlan {
        &self.plan
    }

    /// The bytes of the runtime's span and of the engine's place the region laid out.
    pub(crate) const fn places(&self) -> OpenPlaces {
        self.places
    }

    /// The bytes of each link's cells the region laid out, `0` for a table it holds none of.
    #[cfg(not(wz_on_use))]
    pub(crate) const fn cell_bytes(&self) -> LinkCells<usize> {
        self.plan.transport.cell_bytes
    }
}

/// The region an open by it lays out nothing for, and the limits it was laid out under: a region
/// of one shape ([`ShapeRegion`]), made by the engine that opens by it
/// ([`CoopEngine::open_region`](crate::CoopEngine::open_region)) from the rows of its tables
/// ([`ArenaRegion`]). Each place is the size of a type of the engine or a constant of the ABI, so
/// a build that states its region as a constant has every row laid out when it is compiled; an
/// open by it compares the config with the region ([`Self::admit`]) and takes the plan whole.
#[derive(Debug, PartialEq, Eq)]
pub struct OpenRegion {
    region: ShapeRegion,
    limits: SessionLimits,
}

/// The bytes of the two places an open lends by their size after its tables: the span its
/// runtime is placed in, where the arena holds it (a session whose tables take their memory on use
/// makes its runtime of the allocator), and the place its engine lies in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OpenPlaces {
    #[cfg(not(wz_on_use))]
    pub(crate) runtime: usize,
    pub(crate) engine: usize,
}

impl OpenRegion {
    /// `rows` with the places `holds` names laid out after its tables, as an open over a config
    /// lays them out (`crate::engine::lay_out_open`), and refused as that refuses them.
    pub(crate) const fn laid(
        rows: ArenaRegion,
        holds: &crate::engine::OpenHolds<'_>,
    ) -> Result<Self, ArenaRefused> {
        let ArenaRegion {
            mut plan,
            shape,
            limits,
        } = rows;
        match crate::engine::lay_out_open(&mut plan, holds) {
            Ok(()) => Ok(Self {
                region: ShapeRegion {
                    plan,
                    shape,
                    places: OpenPlaces {
                        #[cfg(not(wz_on_use))]
                        runtime: holds.runtime,
                        engine: holds.engine,
                    },
                },
                limits,
            }),
            Err(refused) => Err(refused),
        }
    }

    /// The rows of the session's tables the region lays out ([`ArenaPlan::tables`]).
    pub const fn tables(&self) -> TableRows {
        self.region.plan.tables()
    }

    /// The limits a session of the region opens under, and no other.
    pub const fn limits(&self) -> &SessionLimits {
        &self.limits
    }

    /// The bytes the arena of an open by the region reserves: its tables' rows and its places'.
    /// `None` past the address space.
    pub const fn reserved_bytes(&self) -> Option<usize> {
        self.region.reserved_bytes()
    }

    /// Whether a session of `config` opens in this region: its shape, then its limits, as
    /// [`ArenaRegion::admit`] asks them and an open by the region asks them
    /// ([`RegionSet::admitted`]).
    pub fn admit<E: EndpointList>(&self, config: &CoopConfig<E>) -> Result<(), ArenaRefused> {
        self.admitted(config).map(|_| ())
    }

    /// The region of its shape, as an open that admitted its config takes it.
    pub const fn region(&self) -> &ShapeRegion {
        &self.region
    }

    /// The region of its shape alone, its limits left to the holder of a set of regions laid out
    /// under them ([`OpenRegions`]).
    pub(crate) const fn into_region(self) -> ShapeRegion {
        let Self { region, limits: _ } = self;
        region
    }
}

/// The regions of every shape of session a build opens, laid out when it is compiled under the one
/// set of limits each of its sessions opens under: a region of each shape ([`ShapeRegion`]) and
/// the limits once, so a build of several shapes holds one copy of them. A shape whose region its
/// limits or the engine's places refuse keeps that refusal in its place, which an open of a config
/// of that shape is refused under. Made by the engine that opens by them
/// ([`CoopEngine::open_regions`](crate::CoopEngine::open_regions)); an open by them takes the first
/// region that admits its config ([`RegionSet::admitted`]).
#[derive(Debug)]
pub struct OpenRegions<R: ?Sized = [Result<ShapeRegion, ArenaRefused>]> {
    limits: SessionLimits,
    regions: R,
}

impl<const N: usize> OpenRegions<[Result<ShapeRegion, ArenaRefused>; N]> {
    /// `regions`, each laid out under `limits`.
    pub(crate) const fn laid(
        limits: SessionLimits,
        regions: [Result<ShapeRegion, ArenaRefused>; N],
    ) -> Self {
        Self { limits, regions }
    }

    /// What the first region the build's limits or the engine's places refused was refused under,
    /// `None` where every shape has its region: a build that opens by its regions alone asks it
    /// when it is compiled, so a shape it cannot lay out is refused then and not at an open.
    pub const fn refused(&self) -> Option<ArenaRefused> {
        let mut at = 0;
        while let Some((_, [region, ..])) = self.regions.split_at_checked(at) {
            if let Err(refused) = region {
                return Some(*refused);
            }
            at = at.saturating_add(1);
        }
        None
    }
}

impl OpenRegions {
    /// The limits every region was laid out under, and a session of them opens under.
    pub const fn limits(&self) -> &SessionLimits {
        &self.limits
    }

    /// The region of each shape, or what it was refused under, in the order an open asks them.
    pub const fn regions(&self) -> &[Result<ShapeRegion, ArenaRefused>] {
        &self.regions
    }
}

/// The regions an open by them takes its region from ([`PlanFrom::Regions`]): a set of them laid
/// out under one set of limits ([`OpenRegions`]), or one region alone ([`OpenRegion`]). The open
/// asks it once, the numbers of its config read once.
pub trait RegionSet {
    /// The region a session of `shape` under `limits` opens in: the first whose shape admits it
    /// (`admit_shape`), `limits` then held to those the region was laid out under
    /// (`admit_limits`). A session no region admits is refused under what the first region
    /// refused it for, that region's own refusal where the build could not lay it out; a set of
    /// no region refuses every session as of another shape.
    fn region_of(
        &self,
        shape: PlanShape,
        limits: &SessionLimits,
    ) -> Result<&ShapeRegion, ArenaRefused>;

    /// [`Self::region_of`] a session of `config`, its numbers read once ([`PlanShape::of`]).
    fn admitted<E: EndpointList>(
        &self,
        config: &CoopConfig<E>,
    ) -> Result<&ShapeRegion, ArenaRefused> {
        self.region_of(PlanShape::of(config), &config.limits)
    }
}

/// Asked over as many regions as `R` holds: where `R` is an array the open is made for its
/// number, so a build of one shape admits a session by one comparison of shapes and one of limits,
/// and walks no list.
impl<R: AsRef<[Result<ShapeRegion, ArenaRefused>]> + ?Sized> RegionSet for OpenRegions<R> {
    #[inline]
    fn region_of(
        &self,
        shape: PlanShape,
        limits: &SessionLimits,
    ) -> Result<&ShapeRegion, ArenaRefused> {
        let mut first = None;
        for held in self.regions.as_ref() {
            let tried = match held {
                Ok(region) => admit_shape(&region.shape, shape).map(|()| region),
                Err(refused) => Err(*refused),
            };
            match tried {
                Ok(region) => return admit_limits(&self.limits, limits).map(|()| region),
                Err(refused) => {
                    if first.is_none() {
                        first = Some(refused);
                    }
                }
            }
        }
        Err(first.unwrap_or(ArenaRefused::Limit {
            limit: ArenaLimit::ShapeDiffersFromBuild,
            why: UnlentRows::NoCeiling,
        }))
    }
}

impl RegionSet for OpenRegion {
    fn region_of(
        &self,
        shape: PlanShape,
        limits: &SessionLimits,
    ) -> Result<&ShapeRegion, ArenaRefused> {
        admit_shape(&self.region.shape, shape)?;
        admit_limits(&self.limits, limits)?;
        Ok(&self.region)
    }
}

impl HeldPlaces {
    /// No place at all.
    pub const NONE: Self = Self {
        handle: None,
        entities: [None; ENTITY_KINDS],
        abi_value: None,
    };

    /// A place of `layout` for the ABI's handle of the session, and none for its entities.
    pub const fn handle(layout: Layout) -> Self {
        Self {
            handle: Some(layout),
            ..Self::NONE
        }
    }

    /// These places, with a place of `layout` for the one value of the ABI's the engine keeps for
    /// its life ([`wz_capi_port::SessionEngine::keep_abi_value`]). A `const fn`, as
    /// [`Self::with_entity`].
    pub const fn with_abi_value(mut self, layout: Layout) -> Self {
        self.abi_value = Some(layout);
        self
    }

    /// These places, with a place of `layout` for each row the session keeps of `kind`; the same
    /// places for a kind that keeps none ([`EntityKind::keeps_place`]), whose handle is its row.
    /// A `const fn`, so an ABI whose places are known when it is built states them as a constant
    /// and its open lays none of them out at run time.
    pub const fn with_entity(mut self, kind: EntityKind, layout: Layout) -> Self {
        if !kind.keeps_place() {
            return self;
        }
        // The kind's place is the first past the places of the kinds before it.
        if let Some((_, [place, ..])) = self.entities.split_at_mut_checked(kind as usize) {
            *place = Some(layout);
        }
        self
    }

    /// The first kind at or after the place `from` in [`EntityKind::ALL`] these places name a
    /// layout for: its place there and the layout. A walk by it ends on the places named.
    const fn next_entity(&self, from: usize) -> Option<(usize, Layout)> {
        let mut at = from;
        while let Some((_, [place, ..])) = self.entities.split_at_checked(at) {
            if let Some(layout) = *place {
                return Some((at, layout));
            }
            at = at.saturating_add(1);
        }
        None
    }
}

/// What sizes the links' receive rows: the pool's limit in a build that listens, the batch in one
/// that only dials, whose every link has a buffer of its own.
#[cfg(feature = "listen")]
const RX_BASIS: &str = "RX_POOL_BUFFERS";
#[cfg(not(feature = "listen"))]
const RX_BASIS: &str = "PICO_UNICAST_BATCH_BYTES";
/// What sizes the links' transmit rows, as [`RX_BASIS`] for the receive rows.
#[cfg(feature = "listen")]
const TX_BASIS: &str = "TX_POOL_SLOTS";
#[cfg(not(feature = "listen"))]
const TX_BASIS: &str = "PICO_UNICAST_BATCH_BYTES";

/// The slots each link holds at once to encode its frames into, from the pool its session's links
/// share (`TX_POOL_SLOTS`): one, as zenoh-pico keeps one write buffer
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `static z_result_t _z_transport_tx_send_t_msg_inner(_z_transport_common_t *ztc, const _z_transport_message_t *t_msg,`).
/// The batch a session holds open is sent before a message that does not join it takes the slot:
/// a transport message drains the open batch first (`send_close_with_reason`, `send_keep_alive`),
/// and a frame of the other reliability closes it. A stream link keeps the slot of a frame it has
/// not written whole until it has, so the next frame asks for room within its message's wait,
/// which writes it (`wait_for_room`), and a message that asks for a slot meanwhile writes it first
/// (`StreamDriver::tx_slot_acquire` in `wz-runtime-coop`).
pub const LINK_TX_SLOTS: usize = 1;

// A link of a pool holds one slot at a time (`wz_runtime_coop::link_storage::PooledTx`).
const _: () = assert!(LINK_TX_SLOTS == 1);

/// A limit an arena is sized by, as a refusal names it ([`ArenaRefused::Limit`]): a byte, so
/// laying a plan out passes no text, and only what reports a refusal reads [`Self::name`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArenaLimit {
    MaxFaces,
    MaxStaticConnect,
    MaxAdminLocators,
    MaxAcceptPending,
    PicoFragMaxBytes,
    DeliveryLaneEvents,
    DeliveryLaneCallbacks,
    MaxKeyexprBytes,
    KeyArenaBytes,
    UdpPortSlots,
    HandedLegBytes,
    MaxDeclObservers,
    MaxPendingQueries,
    MaxPendingLivelinessGets,
    MaxPendingReplies,
    MaxPendingFinals,
    AdvancedCacheBytes,
    PicoUnicastBatchBytes,
    MaxSubscriptions,
    MaxQueryables,
    MaxLocalTokens,
    MaxLivelinessSubscriptions,
    MaxDeclaredKeyexprs,
    MaxPublishers,
    MaxQueriers,
    MaxMatchingListeners,
    MaxDeclWatches,
    MaxTransportEventsListeners,
    MaxAdvancedPublishers,
    MaxAdvancedSubscribers,
    MaxLinkEventsListeners,
    MaxPeerKeyexprAliases,
    SessionMaxPeerKeyexprAliases,
    MaxRemoteDecls,
    SessionMaxRemoteDecls,
    MaxInboundSubInterests,
    SessionMaxInboundSubInterests,
    MaxReplyPayloadBytes,
    MaxPendingDeclares,
    MaxMulticastReplies,
    RxPoolBuffers,
    TxPoolSlots,
    ReassemblyChains,
    /// The config's limits are not those of the region the build laid out when it was compiled
    /// ([`ArenaRegion`]): the build lays out no arena for any other.
    LimitsDifferFromBuild,
    /// A number of the config besides the endpoints it dials ([`PlanShape`]) is not that of the
    /// region the build laid out when it was compiled ([`ArenaRegion`]): the build lays out no
    /// arena for any other.
    ShapeDiffersFromBuild,
}

impl ArenaLimit {
    /// The limit's id, as the build and a session's limits name it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::MaxFaces => "MAX_FACES",
            Self::MaxStaticConnect => "MAX_STATIC_CONNECT",
            Self::MaxAdminLocators => "MAX_ADMIN_LOCATORS",
            Self::MaxAcceptPending => "MAX_ACCEPT_PENDING",
            Self::PicoFragMaxBytes => "PICO_FRAG_MAX_BYTES",
            Self::DeliveryLaneEvents => "DELIVERY_LANE_EVENTS",
            Self::DeliveryLaneCallbacks => "DELIVERY_LANE_CALLBACKS",
            Self::MaxKeyexprBytes => "MAX_KEYEXPR_BYTES",
            Self::KeyArenaBytes => "KEY_ARENA_BYTES",
            Self::UdpPortSlots => "UDP_PORT_SLOTS",
            Self::HandedLegBytes => "HANDED_LEG_BYTES",
            Self::MaxDeclObservers => "MAX_DECL_OBSERVERS",
            Self::MaxPendingQueries => "MAX_PENDING_QUERIES",
            Self::MaxPendingLivelinessGets => "MAX_PENDING_LIVELINESS_GETS",
            Self::MaxPendingReplies => "MAX_PENDING_REPLIES",
            Self::MaxPendingFinals => "MAX_PENDING_FINALS",
            Self::AdvancedCacheBytes => "ADVANCED_CACHE_BYTES",
            Self::PicoUnicastBatchBytes => "PICO_UNICAST_BATCH_BYTES",
            Self::MaxSubscriptions => "MAX_SUBSCRIPTIONS",
            Self::MaxQueryables => "MAX_QUERYABLES",
            Self::MaxLocalTokens => "MAX_LOCAL_TOKENS",
            Self::MaxLivelinessSubscriptions => "MAX_LIVELINESS_SUBSCRIPTIONS",
            Self::MaxDeclaredKeyexprs => "MAX_DECLARED_KEYEXPRS",
            Self::MaxPublishers => "MAX_PUBLISHERS",
            Self::MaxQueriers => "MAX_QUERIERS",
            Self::MaxMatchingListeners => "MAX_MATCHING_LISTENERS",
            Self::MaxDeclWatches => "MAX_DECL_WATCHES",
            Self::MaxTransportEventsListeners => "MAX_TRANSPORT_EVENTS_LISTENERS",
            Self::MaxAdvancedPublishers => "MAX_ADVANCED_PUBLISHERS",
            Self::MaxAdvancedSubscribers => "MAX_ADVANCED_SUBSCRIBERS",
            Self::MaxLinkEventsListeners => "MAX_LINK_EVENTS_LISTENERS",
            Self::MaxPeerKeyexprAliases => "MAX_PEER_KEYEXPR_ALIASES",
            Self::SessionMaxPeerKeyexprAliases => "SESSION_MAX_PEER_KEYEXPR_ALIASES",
            Self::MaxRemoteDecls => "MAX_REMOTE_DECLS",
            Self::SessionMaxRemoteDecls => "SESSION_MAX_REMOTE_DECLS",
            Self::MaxInboundSubInterests => "MAX_INBOUND_SUB_INTERESTS",
            Self::SessionMaxInboundSubInterests => "SESSION_MAX_INBOUND_SUB_INTERESTS",
            Self::MaxReplyPayloadBytes => "MAX_REPLY_PAYLOAD_BYTES",
            Self::MaxPendingDeclares => "MAX_PENDING_DECLARES",
            Self::RxPoolBuffers => "RX_POOL_BUFFERS",
            Self::TxPoolSlots => "TX_POOL_SLOTS",
            Self::ReassemblyChains => "REASSEMBLY_CHAINS",
            Self::MaxMulticastReplies => "MAX_MULTICAST_REPLIES",
            Self::LimitsDifferFromBuild => "LIMITS_DIFFER_FROM_BUILD",
            Self::ShapeDiffersFromBuild => "SHAPE_DIFFERS_FROM_BUILD",
        }
    }
}

/// Why a session's open reserved no arena, and so bound, joined and dialled nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArenaRefused {
    /// A limit the arena is sized by gives no length under the build's value: it is over it, or
    /// the build states none.
    Limit {
        /// The limit's id.
        limit: ArenaLimit,
        /// Why.
        why: UnlentRows,
    },
    /// The arena is past the address space.
    TooLarge,
    /// The memory had none to give.
    NoMemory {
        /// The bytes asked for.
        bytes: usize,
    },
    /// A table of the plan was not lent from the arena reserved by it: the plan and the tables
    /// the open lends disagree, which no build should reach.
    Lend(LendRefused),
}

/// A table whose rows are made on use the allocator found no room for is memory the open could
/// not be given.
#[cfg(wz_on_use)]
impl From<wz_runtime_coop::once_rows::OnceRowsRefused> for ArenaRefused {
    fn from(refused: wz_runtime_coop::once_rows::OnceRowsRefused) -> Self {
        Self::NoMemory {
            bytes: refused.bytes,
        }
    }
}

/// How many rows each table the engine keeps of the session's own declarations is lent: the
/// values of their limits the open resolved, under the build's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EntityRows {
    /// The rows of each kind an ABI's place may be for, at the kind's place in
    /// [`EntityKind::ALL`], each the value of the kind's limit (named on [`EntityKind`]): none for
    /// a kind the build has not. The advanced publishers and subscribers are the ABI's places only,
    /// which the engine keeps no row of. A kind is read at its place, so what reads a count by kind
    /// asks no question of the kind first.
    kinds: [usize; ENTITY_KINDS],
    /// The key expressions declared (`MAX_DECLARED_KEYEXPRS`).
    pub keyexprs: usize,
}

/// The legs of the session's pending gets a session's arena lends, as shares of one relation: how
/// many rows of each kind one holder of legs takes, and how many holders there are, one for each
/// face the session may hold at once and, with `local-queryable`, one for the gets its own
/// queryables answer. A get has at most one leg on each holder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GetTables {
    /// The rows of one holder's share: the gets of each kind the session holds pending.
    pub rows: RequesterRows,
    /// How many holders.
    pub tables: usize,
}

impl GetTables {
    /// The rows of the session's relations of legs (`engine::registry::Legs`): one holder's share
    /// for each holder.
    pub const fn legs(&self) -> RequesterRows {
        RequesterRows {
            queries: self.rows.queries.saturating_mul(self.tables),
            liveliness_gets: self.rows.liveliness_gets.saturating_mul(self.tables),
        }
    }
}

/// The tables of what a face's peer writes and is owed that a session's arena lends: how many rows
/// each table of one is lent, and how many there are, one for each face the session may hold at
/// once; and how many rows each pool the faces' tables share holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FacePeers {
    /// The rows of each table of one face's.
    pub rows: PeerRows,
    /// How many faces' tables.
    pub tables: usize,
    /// Whether the first of the tables is the dial role's face's: `false` for a session that
    /// dials nothing (`dials`), whose dial face never has a peer, so every table is for the
    /// faces to come.
    pub dial: bool,
    /// The rows of each pool of what the faces' peers write, which the faces share.
    pub pools: PeerPoolRows,
}

impl FacePeers {
    /// The sets of face tables the session's arena lends: one for each face counted, and one of
    /// no rows for the dial face of a session that dials nothing, which holds the first place of
    /// the faces as every session's dial face does (`engine::registry::PartsAt::init`).
    pub const fn sets(&self) -> usize {
        Self::sets_of(self.tables, self.dial)
    }

    /// [`Self::sets`] of `tables` faces' tables, the first the dial role's face's when `dial`.
    const fn sets_of(tables: usize, dial: bool) -> usize {
        let sets = if dial {
            tables
        } else {
            tables.saturating_add(1)
        };
        if sets == 0 {
            1
        } else {
            sets
        }
    }

    /// The rows of the table of what the faces that went still owe the liveliness subscribers
    /// (the registry's tokens owed): one for each row of the session's token pool, as a face owes
    /// apart only while its tokens hold a row of the pool at least, so the faces owing at once
    /// are never more. None for a session of its dial role's face alone, which never goes.
    pub const fn owed_tokens(&self) -> usize {
        if self.sets() > 1 {
            self.pools.remote_decls
        } else {
            0
        }
    }
}

impl EntityRows {
    /// No row of any kind: a vacant plan's, or one whose limits were refused.
    const NONE: Self = Self {
        kinds: [0; ENTITY_KINDS],
        keyexprs: 0,
    };

    /// The rows the engine keeps of `kind`, each of which an ABI's place of the kind is for.
    pub const fn of_kind(&self, kind: EntityKind) -> usize {
        // Every kind has its place among `kinds`, so the read always finds one.
        match self.kinds.split_at_checked(kind as usize) {
            Some((_, [rows, ..])) => *rows,
            _ => 0,
        }
    }

    /// The write filters the matching listeners declared on a key judge through, one each: none
    /// in a build that keeps no such listener (`key-matching-listener`).
    pub const fn key_listeners(&self) -> usize {
        if cfg!(feature = "key-matching-listener") {
            self.of_kind(EntityKind::MatchingListener)
        } else {
            0
        }
    }

    /// The rows of the write filters' one table: a publisher's and a querier's each, and a key
    /// listener's.
    pub const fn filters(&self) -> Option<usize> {
        match self
            .of_kind(EntityKind::Publisher)
            .checked_add(self.of_kind(EntityKind::Querier))
        {
            Some(entities) => entities.checked_add(self.key_listeners()),
            None => None,
        }
    }
}

/// One of each table of a cell for each link: the link's driver's, its gates' and its session's
/// actions', with the two halves those actions hold beside them. A plan holds each table's cell
/// bytes ([`ArenaPlan::holding_cells`]); an open, the tables the session's arena lends it
/// (`TransportRows::lent_from`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkCells<T> {
    /// The cells of the stack's drivers of the links.
    pub driver: T,
    /// The cells of the gates each link's pump runs behind.
    pub gate: T,
    /// The cells of the bundle of each link's session actions, and beside them in each the two
    /// halves they hold: the link's own state and the session's kernel.
    pub actions: T,
}

impl<T> LinkCells<T> {
    /// The three in the order their tables are laid out and lent: the driver's, the gate's, the
    /// actions'.
    pub fn into_array(self) -> [T; 3] {
        [self.driver, self.gate, self.actions]
    }

    /// The three from [`Self::into_array`]'s order.
    pub fn from_array([driver, gate, actions]: [T; 3]) -> Self {
        Self {
            driver,
            gate,
            actions,
        }
    }
}

/// The parts of the two rows of each table of [`LinkCells`], in [`LinkCells::into_array`]'s
/// order: its flags, then its cells.
const CELL_PARTS: [[ArenaPart; 2]; 3] = [
    [ArenaPart::LinkCellFlags, ArenaPart::LinkCells],
    [ArenaPart::LinkGateFlags, ArenaPart::LinkGates],
    [ArenaPart::LinkActionsFlags, ArenaPart::LinkActions],
];

/// The limits a table of a row for each link is sized by.
const LINK_BASIS: &str = "MAX_FACES + MAX_ACCEPT_PENDING";

/// The rows of a session's transport ([`ArenaPlan::transport`]): its links' buffers and the
/// cells of their drivers, gates and actions, the reassembly buffers its links share, and the
/// texts of its endpoints. The transport lends its tables from them (`TransportRows::lent_from`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TransportRows {
    /// The links whose buffers the arena holds.
    links: usize,
    /// The receive buffers of the pool those links share (`RX_POOL_BUFFERS`, at most one for each
    /// link). None where the tables take their memory on use, whose links hold their own.
    #[cfg(not(wz_on_use))]
    rx_buffers: usize,
    /// The outbound slots of the pool those links share (`TX_POOL_SLOTS`, at most one for each
    /// link): where the tables take their memory on use, each link holds its own slot and this
    /// counts how many of them may hold a frame at once, so the bound is the same in both forms.
    #[cfg(any(not(wz_on_use), feature = "listen"))]
    tx_slots: usize,
    /// The length of a link's receive buffer and of each of its slots.
    link_bytes: usize,
    /// The length of each buffer a link stages a fragmented message's chain in.
    reassembly_bytes: usize,
    /// How many such buffers, in the one table the session's links share (`REASSEMBLY_CHAINS`).
    reassembly_chains: usize,
    /// The most chains one face's Router holds open at once (`face_chains`).
    face_chains: usize,
    /// The rows of the texts of the endpoints the session dials, and of those it listens on.
    endpoint_rows: (usize, usize),
    /// The bytes of the cell each link's driver, its gates and its actions are placed in, none
    /// for a table the plan does not hold ([`ArenaPlan::holding_cells`]).
    cell_bytes: LinkCells<usize>,
    /// The tables of `cell_bytes` the plan holds, by their place in `LinkCells::into_array`:
    /// what the lend walks.
    cells_held: HeldBits,
    /// How many publishes the session keeps for its other faces at once, each in a place of a
    /// link's batch (`HANDED_LEG_BYTES`).
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    handed_legs: usize,
    /// The receive buffers of the groups the session may join: how many, and the bytes of each.
    #[cfg(feature = "group")]
    group_rx: (usize, usize),
    /// How many replies each group's session queues at most while its row's send place is held
    /// (`MAX_MULTICAST_REPLIES`), each of a group's batch (`group_rx`).
    #[cfg(all(feature = "group", not(wz_round)))]
    group_replies: usize,
    /// The slots of the datagrams the session's udp ports hold: how many, and the bytes of each.
    #[cfg(feature = "udp-listen")]
    port_rx: (usize, usize),
    /// The rows of the peers the session's udp ports take, one for each link it may hold.
    #[cfg(feature = "udp-listen")]
    port_peers: usize,
}

/// The flag of a cell of the links' tables: the session's lock kind's
/// (`wz_runtime_coop::sync::LockKind::Flag`), which the handles placed in it are counted by.
#[cfg(not(wz_on_use))]
pub(crate) type LinkCellFlag = <SessionLock as wz_runtime_coop::sync::LockKind>::Flag;

/// A gate of the session's gate table: a word of the session's lock kind
/// (`wz_runtime_coop::sync::LockKind::Word`).
#[cfg(wz_round)]
pub(crate) type RowGateOf = wz_session_core::row_link::RowGate<
    <crate::form::SessionLock as wz_runtime_coop::sync::LockKind>::Word,
>;

/// The flag of the count of the outbound slots a listening session's links share where the tables
/// take their memory on use: the links' kind's (`TransportRows::bound_links`).
#[cfg(all(wz_on_use, feature = "listen"))]
pub(crate) type LinkSlotFlag = <crate::LinkCount as CountKind>::Flag;

/// What the session's links take their buffers through: the source their kind names
/// (`wz_runtime_coop::link_cells::CountKind::Buffers`), the tables the arena lends, or the heap
/// where the tables take their memory on use.
type LinkSource = <crate::LinkCount as CountKind>::Buffers;

/// The tables a session's transport is lent (`TransportRows::lent_from`), or, where the tables take
/// their memory on use, counted from its rows (`TransportRows::counted`).
pub(crate) struct TransportTables {
    /// Where the links take their buffers (`SessionLinks::lend_buffers`): the tables of their
    /// buffers and, where the links share pools, their places; where the tables take their memory
    /// on use, the heap, each link a buffer and slots of the session's batch of its own.
    pub(crate) links: LinkSource,
    /// Where the receive buffers of the groups the session may join come from, as the links' kind
    /// names it (`wz_runtime_coop::link_cells::CountKind::Groups`): a buffer of the arena for each
    /// group the plan counts, none for a plan that counts no group; where the tables take their
    /// memory on use, each group's own of the plan's group batch, taken as it is joined.
    #[cfg(feature = "group")]
    pub(crate) groups: <crate::LinkCount as CountKind>::Groups,
    /// The cells of the links' drivers, their gates and their actions, each `None` for a plan
    /// with no such table: each cell's flag the one the session's lock kind counts a link's
    /// handles by, so a handle let go of on any thread that may hold it gives its cell back. None
    /// where the tables take their memory on use, whose links' parts are made on the heap.
    #[cfg(not(wz_on_use))]
    pub(crate) cells: LinkCells<Option<LentByteCells<LinkCellFlag>>>,
    /// What each of the session's reassembly Routers stages its chains as, with the most chains
    /// one holds open at once: the table of buffers the links share, lent; where the tables take
    /// their memory on use, the length of a chain's own buffer, taken at its first fragment.
    pub(crate) reassembly: ChainSource,
    /// The rows of the endpoints' texts, none written: lent, or, where the tables take their
    /// memory on use, counted to the endpoints the config names and taken at the first written.
    pub(crate) endpoints: EndpointTexts<crate::StatePolicy>,
    /// The places of the publishes the session keeps for its other faces: lent, or, where the
    /// tables take their memory on use, its own, counted to the plan's.
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    pub(crate) handed: HandedTable,
    /// The session's gate table, one gate for each link that runs as a task: lent after the links'
    /// cells where the plan laid out the table of their actions, empty otherwise.
    #[cfg(all(wz_round, not(wz_on_use)))]
    pub(crate) row_gates: wz_session_core::row_link::GateTable<
        <SessionLock as wz_runtime_coop::sync::LockKind>::Word,
    >,
}

impl TransportRows {
    /// The rows of no transport: a vacant plan's.
    const NONE: Self = Self {
        links: 0,
        #[cfg(not(wz_on_use))]
        rx_buffers: 0,
        #[cfg(any(not(wz_on_use), feature = "listen"))]
        tx_slots: 0,
        link_bytes: 0,
        reassembly_bytes: 0,
        reassembly_chains: 0,
        face_chains: 0,
        endpoint_rows: (0, 0),
        cell_bytes: NO_CELLS,
        cells_held: HeldBits(0),
        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
        handed_legs: 0,
        #[cfg(feature = "group")]
        group_rx: (0, 0),
        #[cfg(all(feature = "group", not(wz_round)))]
        group_replies: 0,
        #[cfg(feature = "udp-listen")]
        port_rx: (0, 0),
        #[cfg(feature = "udp-listen")]
        port_peers: 0,
    };

    /// The transport's tables, lent by `lend` in the order the plan laid them out: each made in
    /// its field of the value handed back, whose fields are made in the order they are written.
    #[cfg(not(wz_on_use))]
    pub(crate) fn lent_from(&self, lend: &mut TableLender<'_>) -> TransportTables {
        let (dials, listens) = self.endpoint_rows;
        TransportTables {
            links: LentBuffers::lent(self.links_from(lend)),
            #[cfg(feature = "group")]
            groups: self.group_rx_from(lend),
            cells: self.cells_from(lend),
            #[cfg(wz_round)]
            row_gates: self.row_gates_from(lend),
            // A chain's buffer is claimed when its first fragment arrives and given back when it
            // ends; the session holds the table for its life.
            reassembly: LentChainTable::over(
                lend.byte_cells(self.reassembly_bytes, self.reassembly_chains),
                self.face_chains,
            ),
            endpoints: EndpointTexts::over(lend.table(dials), lend.table(listens)),
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            handed: HandedTable::over(
                lend.byte_cells(self.link_bytes, self.handed_legs),
                lend.table(self.handed_legs),
            ),
        }
    }

    /// The transport's tables where they take their memory on use: each sized or counted to the
    /// rows the plan counts and laid out in none, so no lender is asked. Each link takes its
    /// buffers as it opens, each group its buffer as it is joined, the ports their rows and
    /// buffers as they use them, each chain a buffer of its own at its first fragment, counted
    /// against a table of the lent table's count, each role's texts their rows as the first is
    /// written, and the kept publishes their rows at the first kept, each place a link's batch as
    /// it is first needed. Refused where the allocator has no room for the chains' count, the one
    /// thing taken now.
    #[cfg(wz_on_use)]
    pub(crate) fn counted(&self) -> Result<TransportTables, ArenaRefused> {
        let (dials, listens) = self.endpoint_rows;
        let reassembly = HeapChains::try_sized(
            self.reassembly_bytes,
            self.reassembly_chains,
            self.face_chains,
        )
        .ok_or(ArenaRefused::NoMemory {
            bytes: HeapByteCells::COUNT_BYTES,
        })?;
        Ok(TransportTables {
            links: HeapBuffers::sized(self.link_bytes, LINK_TX_SLOTS),
            #[cfg(feature = "group")]
            groups: self.groups_sized(),
            reassembly,
            endpoints: EndpointTexts::counted(dials, listens),
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            handed: HandedTable::counted(self.link_bytes, self.handed_legs),
        })
    }

    /// The source of a listening session's links where the tables take their memory on use,
    /// bounded by the count of the outbound slots they share where those are fewer than the links
    /// (`TX_POOL_SLOTS`), the count's flags at `slots`: each link then sends from its own slot
    /// only while it holds one of the count, as a link of the arena's pool sends from a slot of
    /// it, so a publish finds every slot held where it would in the lent form.
    ///
    /// # Safety
    /// `slots` points at `caps::TX_POOL_SLOTS` flags, each free, used by nothing else, which stay
    /// where they are while the source, a copy of it or a link it bounds lives.
    #[cfg(all(wz_on_use, feature = "listen"))]
    pub(crate) unsafe fn bound_links(
        &self,
        links: LinkSource,
        slots: NonNull<LinkSlotFlag>,
    ) -> LinkSource {
        if self.tx_slots >= self.links {
            return links;
        }
        // SAFETY: the caller's contract, for `tx_slots` of the flags (`pooled_buffers` holds it to
        // `TX_POOL_SLOTS`), cells of no bytes, at a place of no bytes.
        let count = unsafe { LentByteCells::over(slots, NonNull::dangling(), 0, self.tx_slots) };
        links.bounded(count, self.links)
    }

    /// The cells of the links' drivers, their gates and their actions, lent by `lend` after the
    /// links' buffers, the groups' and the ports' slots: `None` for a table the plan holds no
    /// cells for.
    #[cfg(not(wz_on_use))]
    fn cells_from(
        &self,
        lend: &mut TableLender<'_>,
    ) -> LinkCells<Option<LentByteCells<LinkCellFlag>>> {
        let sizes = self.cell_bytes.into_array();
        let mut cells = [None, None, None];
        for at in self.cells_held.places() {
            if let (Some(lent), Some(&bytes)) = (cells.get_mut(at), sizes.get(at)) {
                *lent = Some(lend.byte_cells_of::<LinkCellFlag>(bytes, self.links));
            }
        }
        LinkCells::from_array(cells)
    }

    /// The session's gate table, lent by `lend` after the links' cells: a gate for each link the
    /// session may hold where the plan laid out the table of their actions, which a link that runs
    /// as a task is made with; no gate where it laid out none.
    #[cfg(all(wz_round, not(wz_on_use)))]
    fn row_gates_from(
        &self,
        lend: &mut TableLender<'_>,
    ) -> wz_session_core::row_link::GateTable<<SessionLock as wz_runtime_coop::sync::LockKind>::Word>
    {
        if !self.cells_held.places().any(|at| at == 2) {
            return wz_session_core::row_link::GateTable::EMPTY;
        }
        // SAFETY: the rows are the arena's, lent for the session's life to the gate table alone,
        // which the session keeps beside every link that holds a place on its gates.
        unsafe {
            wz_session_core::row_link::GateTable::of_lent(
                lend.table::<RowGateOf, { usize::MAX }>(self.links),
            )
        }
    }

    /// The tables of the links' buffers, lent by `lend`: the pool of receive buffers the links
    /// share, each held by a link only while it holds something of its own in it, the pool of
    /// outbound slots they share, each held by a link from its grant to its send
    /// ([`LINK_TX_SLOTS`] at a time), and a place for each link the session may hold, which the
    /// session's links claim as they open and give back as they go.
    #[cfg(not(wz_on_use))]
    pub(crate) fn links_from(&self, lend: &mut TableLender<'_>) -> LinkTables<LinkCellFlag> {
        let rx = lend.counted_cells_of::<LinkCellFlag>(self.link_bytes, self.rx_buffers);
        let tx = lend.byte_cells_of::<LinkCellFlag>(self.link_bytes, self.tx_slots);
        #[cfg(feature = "listen")]
        {
            LinkTables::pooled(rx, tx, lend.byte_cells_of(0, self.links))
        }
        #[cfg(not(feature = "listen"))]
        {
            LinkTables::new(rx, tx, self.link_bytes)
        }
    }

    /// The receive buffers of the groups the session may join, lent by `lend` after the links'
    /// tables: a buffer of the groups' batch for each group the plan counts, which a group claims
    /// when it is joined, so a joined group's datagram is read where the session's memory holds
    /// it. `None` for a plan that counts no group, which laid no table of them out.
    #[cfg(all(feature = "group", not(wz_on_use)))]
    pub(crate) fn group_rx_from(&self, lend: &mut TableLender<'_>) -> Option<LentByteCells> {
        let (buffers, bytes) = self.group_rx;
        (buffers > 0).then(|| lend.byte_cells(bytes, buffers))
    }

    /// The groups' buffers where the tables take their memory on use: each group's own, as long
    /// as the buffer the arena would lend it (`Self::group_rx_from`), the plan's group batch;
    /// unsized for a plan that counts no group, which joins none.
    #[cfg(all(feature = "group", wz_on_use))]
    pub(crate) fn groups_sized(&self) -> HeapGroups {
        let (buffers, bytes) = self.group_rx;
        if buffers > 0 {
            HeapGroups::sized(bytes)
        } else {
            HeapGroups::default()
        }
    }

    /// The slots the session's udp ports read their datagrams into and hold them in until the
    /// links of their peers take them, and the rows of their peers and of those datagrams, lent by
    /// `lend` after the groups' buffers: the ports share them, a slot of the links' batch for each
    /// datagram, a peer's row for each link the session may hold. `None` for a plan that listens
    /// on no `udp/` endpoint, which laid none of them out.
    #[cfg(all(feature = "udp-listen", not(wz_on_use)))]
    pub(crate) fn ports_from(&self, lend: &mut TableLender<'_>) -> Option<LentPorts<LinkCellFlag>> {
        let (slots, bytes) = self.port_rx;
        (slots > 0).then(|| {
            let read = lend.byte_cells_of::<LinkCellFlag>(bytes, slots);
            let rows = PortRows::over(lend.table(self.port_peers), lend.table(slots));
            LentPorts::new(rows, read)
        })
    }

    /// The ports' memory where the tables take theirs on use: the heap's, counted to the rows and
    /// the slots the arena would lend (`Self::ports_from`), each port's read buffer a link's batch;
    /// unsized, which opens no port, for a plan that listens on no `udp/` endpoint.
    #[cfg(all(feature = "udp-listen", wz_on_use))]
    pub(crate) fn ports_sized(&self) -> HeapPorts {
        let (slots, bytes) = self.port_rx;
        if slots > 0 {
            HeapPorts::sized(self.port_peers, slots, bytes)
        } else {
            HeapPorts::default()
        }
    }
}

/// The rows of a session's state ([`ArenaPlan::session`]): its round of deliveries, the
/// engine's record of its own declarations, the application's tables, its pending gets and what
/// its faces' peers write and are owed, and the key arena every keyed row keeps its key in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionRows {
    /// The rows of the round's tables, none in a build that puts nothing in the round
    /// (`wz_round`).
    #[cfg(wz_round)]
    round: RoundRowCounts,
    /// The rows of the engine's record of the session's declarations.
    entities: EntityRows,
    /// The tables of pending gets, and the rows of each.
    gets: GetTables,
    /// The tables of what each face's peer writes and is owed, and the rows of each.
    peers: FacePeers,
    /// The queries held for the queryables' callbacks at once (`MAX_PENDING_FINALS`).
    held_queries: usize,
    /// The bytes of blocks of the key arena (`KEY_ARENA_BYTES`).
    key_bytes: usize,
    /// The bytes of the ring the session's advanced publishers' caches keep their samples in
    /// (`ADVANCED_CACHE_BYTES`), none for no ring.
    #[cfg(feature = "advanced-cache")]
    cache_bytes: usize,
    /// The replies the gets that consolidate hold to their Finals, a row each, shared by every get
    /// of the session (`MAX_PENDING_REPLIES`).
    #[cfg(feature = "query")]
    held_replies: usize,
}

impl SessionRows {
    /// The rows of no session: a vacant plan's.
    const NONE: Self = Self {
        #[cfg(wz_round)]
        round: RoundRowCounts {
            records: 0,
            callbacks: 0,
            longest_key: 0,
        },
        entities: EntityRows::NONE,
        gets: GetTables {
            rows: RequesterRows {
                queries: 0,
                liveliness_gets: 0,
            },
            tables: 0,
        },
        peers: FacePeers {
            rows: NO_PEER_ROWS,
            tables: 0,
            dial: false,
            pools: NO_POOL_ROWS,
        },
        held_queries: 0,
        key_bytes: 0,
        #[cfg(feature = "advanced-cache")]
        cache_bytes: 0,
        #[cfg(feature = "query")]
        held_replies: 0,
    };

    /// How many rows each table of the engine's record of the session's declarations is lent.
    pub fn entities(&self) -> EntityRows {
        self.entities
    }

    /// The tables of pending gets the arena lends, and the rows of each.
    pub fn gets(&self) -> GetTables {
        self.gets
    }

    /// The bytes of blocks of the key arena every keyed row of the session keeps its key in
    /// (`KEY_ARENA_BYTES`).
    pub fn key_bytes(&self) -> usize {
        self.key_bytes
    }

    /// How many queries the session holds for its queryables' callbacks at once
    /// (`MAX_PENDING_FINALS`): the rows of the Finals held and of the requests refused.
    pub fn held_queries(&self) -> usize {
        self.held_queries
    }

    /// The bytes of the ring the session's advanced publishers' caches keep their samples in
    /// (`ADVANCED_CACHE_BYTES`): one table of one buffer, claimed for the session's life
    /// (`CacheSpan::claimed`), or, where the tables take their memory on use, the bytes the ring
    /// takes at the caches' first use.
    #[cfg(feature = "advanced-cache")]
    pub fn cache_bytes(&self) -> usize {
        self.cache_bytes
    }

    /// How many replies the gets that consolidate hold to their Finals at once, of every get of the
    /// session (`MAX_PENDING_REPLIES`).
    #[cfg(feature = "query")]
    pub fn held_replies(&self) -> usize {
        self.held_replies
    }
}

/// The rows of the places the ABI keeps its handle of the session and its objects in
/// ([`ArenaPlan::places`], [`ArenaPlan::holding`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlaceRows {
    /// The bytes of the place the ABI keeps its handle of the session in, none for no place.
    handle_bytes: usize,
    /// The bytes of each place the ABI keeps an entity of a kind in, by [`EntityKind`], none for
    /// no place.
    entity_bytes: [usize; ENTITY_KINDS],
    /// The kinds of `entity_bytes` the plan holds places of, by their place in
    /// [`EntityKind::ALL`]: what the lend walks.
    held: HeldBits,
    /// The bytes of the place of the ABI's one value the engine keeps ([`HeldPlaces::with_abi_value`]),
    /// `0` for none.
    abi_value_bytes: usize,
}

/// The places a session's arena lent the ABI ([`PlaceRows::lent_from`]).
#[cfg(not(wz_on_use))]
pub(crate) struct PlaceTables {
    /// The place of the ABI's handle, a table of one buffer, `None` for a plan with no place.
    pub(crate) handle: Option<LentByteCells>,
    /// The places of the ABI's entities, a table of each kind the plan holds places of.
    pub(crate) entities: EntityPlaces,
    /// The place of the ABI's one value the engine keeps, a table of one buffer, `None` for a plan
    /// with no place.
    pub(crate) abi_value: Option<LentByteCells>,
}

impl PlaceRows {
    /// The places of none: a vacant plan's.
    const NONE: Self = Self {
        handle_bytes: 0,
        entity_bytes: [0; ENTITY_KINDS],
        held: HeldBits(0),
        abi_value_bytes: 0,
    };

    /// The places, lent by `lend` in the order the plan laid them out: the handle's first, then
    /// each kind's in the order of [`EntityKind::ALL`], a place for each row `rows` counts of
    /// the kind, the session's own count, which the plan reads rather than keeps a second copy of.
    #[cfg(not(wz_on_use))]
    pub(crate) fn lent_from(&self, lend: &mut TableLender<'_>, rows: EntityRows) -> PlaceTables {
        let handle = (self.handle_bytes != 0).then(|| lend.byte_cells(self.handle_bytes, 1));
        let mut entities = EntityPlaces::NONE;
        for at in self.held.places() {
            if let (Some(cells), Some(&bytes)) =
                (entities.cells.get_mut(at), self.entity_bytes.get(at))
            {
                let count = rows.kinds.get(at).copied().unwrap_or(0);
                *cells = Some(lend.byte_cells(bytes, count));
            }
        }
        let abi_value =
            (self.abi_value_bytes != 0).then(|| lend.byte_cells(self.abi_value_bytes, 1));
        PlaceTables {
            handle,
            entities,
            abi_value,
        }
    }
}

/// The places of a row of tables a plan holds, a bit at each table's place in the row: the walk
/// that lends them ends on the mask. A walk over the row's places, or one that scans the row for
/// the next table held, steps one place at a time on every path, so the compiler sees a loop of
/// the row's constant length and unrolls it into a copy of the lend for each place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HeldBits(u32);

// Every kind of entity has a bit of the mask its places are walked by.
const _: () = assert!(
    ENTITY_KINDS <= u32::BITS as usize,
    "a kind of entity past the bits of the places' mask would never be lent its places"
);

impl HeldBits {
    /// These places and `at`; a place past the mask's bits adds none.
    const fn with(self, at: usize) -> Self {
        // A place past the bits shifts by the width itself, which `checked_shl` refuses.
        let shift = if at < u32::BITS as usize {
            at as u32
        } else {
            u32::BITS
        };
        let bit = match 1u32.checked_shl(shift) {
            Some(bit) => bit,
            None => 0,
        };
        Self(self.0 | bit)
    }

    /// The places held, the lowest first.
    fn places(self) -> HeldPlacesWalk {
        HeldPlacesWalk(self.0)
    }
}

/// The walk of [`HeldBits::places`]: the bits not yet walked.
struct HeldPlacesWalk(u32);

impl Iterator for HeldPlacesWalk {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        if self.0 == 0 {
            return None;
        }
        let at = self.0.trailing_zeros();
        // The lowest bit set is cleared: the walk ends once each place held was handed out.
        self.0 &= self.0.wrapping_sub(1);
        usize::try_from(at).ok()
    }
}

/// What a session's arena holds, row by row, and the rows each layer lends its tables from
/// ([`Self::transport`], [`Self::session`], [`Self::places`]). The arena is the sum of the rows'
/// spans whatever order they are lent in, so each layer lends its own in an order of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArenaPlan<const ROWS: usize = ARENA_ROWS> {
    /// The rows laid out, in order, the first `len` of them: a row is written when it is laid
    /// out, and the rows past `len` are [`UNLAID_ROW`] in every plan, so two plans of the same rows
    /// are equal. Kept where a plan is read row by row, a build that lays its plans out at the
    /// open and the tests: an open by a region reads `reserved` and the rows of each layer alone,
    /// so a region carries no table of rows.
    #[cfg(any(feature = "runtime-plan", test))]
    rows: [ArenaRow; ROWS],
    /// How many rows were laid out.
    len: usize,
    /// The bytes the rows laid out take together, each row's span added as it is laid out;
    /// `None` past the address space.
    reserved: Option<usize>,
    /// The first refusal met while the plan was laid out, kept as it came (the limit it names, or
    /// the address space), and the one its maker is told once the plan is settled
    /// ([`Self::settled`]): every row and every limit is put and read in one pass with no exit of
    /// its own, and nothing after the first refusal replaces it.
    refused: Option<ArenaRefused>,
    /// The rows the session's transport lends its tables from.
    transport: TransportRows,
    /// The rows the session's state lends its tables from.
    session: SessionRows,
    /// The rows of the ABI's places.
    places: PlaceRows,
    /// The bytes of the span the session's runtime is placed in, `0` for none
    /// ([`Self::holding_runtime`]). None where the tables take their memory on use, whose runtime
    /// is made of the allocator.
    #[cfg(not(wz_on_use))]
    runtime_bytes: usize,
}

impl ArenaPlan {
    /// A plan of no rows that lists every row it lays out (`rows`, where a build keeps a list): the
    /// plan a report and a test read row by row, and the place an open of a build without
    /// `runtime-plan` lays its plan out in ([`Self::count`]). Out of line, so the plan is made
    /// where its caller keeps it.
    #[inline(never)]
    pub const fn vacant() -> Self {
        Self {
            #[cfg(any(feature = "runtime-plan", test))]
            rows: [UNLAID_ROW; ARENA_ROWS],
            len: 0,
            reserved: Some(0),
            refused: None,
            transport: TransportRows::NONE,
            session: SessionRows::NONE,
            places: PlaceRows::NONE,
            #[cfg(not(wz_on_use))]
            runtime_bytes: 0,
        }
    }

    /// The rows of a session `config` opens under `limits` (see the module), as a value: a
    /// [`Self::vacant`] plan [`Self::count`] lays out. Refused as `count` refuses it.
    pub fn of<E: EndpointList>(
        config: &CoopConfig<E>,
        limits: &SessionLimits,
    ) -> Result<Self, ArenaRefused> {
        let mut plan = Self::vacant();
        plan.count(config, limits)?;
        Ok(plan)
    }

    /// The plan of a session of `shape` under `limits`, laid out as [`Self::lay_out`] lays it out:
    /// a constant where both are, so a build that states them has its plan when it is compiled
    /// and runs none of the walk.
    pub const fn planned(shape: PlanShape, limits: &SessionLimits) -> Result<Self, ArenaRefused> {
        let mut plan = Self::vacant();
        match plan.lay_out(shape, limits) {
            Ok(()) => Ok(plan),
            Err(refused) => Err(refused),
        }
    }
}

/// The plan an open lays out and reserves by where the build lays its plans out at the open
/// (`lend_session`): every sum and every layer's rows of a listed plan, and no list of the rows,
/// which only a report reads, so the open's frame holds no table of them and its walk writes none.
/// A build without `runtime-plan` lists no rows in any plan and opens by [`ArenaPlan::vacant`], so
/// it has no second kind of plan to make.
#[cfg(feature = "runtime-plan")]
pub(crate) type OpenPlan = ArenaPlan<0>;

impl<const ROWS: usize> ArenaPlan<ROWS> {
    /// A plan of no rows, the place an open lays its plan out in ([`Self::count`]), listing the
    /// first `ROWS` rows it lays out: out of line, so the plan is made where its caller keeps it.
    #[cfg(feature = "runtime-plan")]
    #[inline(never)]
    pub(crate) const fn blank() -> Self {
        Self {
            rows: [UNLAID_ROW; ROWS],
            len: 0,
            reserved: Some(0),
            refused: None,
            transport: TransportRows::NONE,
            session: SessionRows::NONE,
            places: PlaceRows::NONE,
            #[cfg(not(wz_on_use))]
            runtime_bytes: 0,
        }
    }

    /// Lay out on this plan, [`ArenaPlan::vacant`] or an open's blank plan as made, the rows of a
    /// session `config` opens under `limits` (see the module), where the plan lies: an open that
    /// keeps its plan in its own frame moves no plan out of a returned value. Refused when a limit
    /// is over the build's value or the arena is past the address space; a refused plan is no plan
    /// to open by. The numbers of the config are read once ([`PlanShape::of`]) and laid out as
    /// [`Self::lay_out`] lays out a build's constants.
    #[inline(never)]
    pub fn count<E: EndpointList>(
        &mut self,
        config: &CoopConfig<E>,
        limits: &SessionLimits,
    ) -> Result<(), ArenaRefused> {
        self.lay_out(PlanShape::of(config), limits)
    }

    /// Take on the rows `laid` laid out and every sum of them, as this plan would have laid them
    /// out itself, listing as many of its listed rows as this plan lists: a plan of one form read
    /// in another, as a test compares a region's plan with one an open laid out. Built where its
    /// readers are, the host's tests (`crate::tests`, `std`).
    #[cfg(all(test, feature = "std", feature = "runtime-plan"))]
    pub(crate) fn take_on<const LAID: usize>(&mut self, laid: &ArenaPlan<LAID>) {
        let ArenaPlan {
            rows,
            len,
            reserved,
            refused,
            transport,
            session,
            places,
            #[cfg(not(wz_on_use))]
            runtime_bytes,
        } = laid;
        let rows = {
            let mut listed = [UNLAID_ROW; ROWS];
            let shared = ROWS.min(LAID);
            listed[..shared].copy_from_slice(&rows[..shared]);
            listed
        };
        let taken = Self {
            rows,
            len: *len,
            reserved: *reserved,
            refused: *refused,
            transport: *transport,
            session: *session,
            places: *places,
            #[cfg(not(wz_on_use))]
            runtime_bytes: *runtime_bytes,
        };
        // Made apart and stored whole, as `clone_from` stores a plan, so that no byte of the plan
        // it replaces outlives this store.
        *self = taken;
    }

    /// Lay out on this plan, [`Self::vacant`] as made, the rows of a session of `shape` under
    /// `limits` (see the module). The one walk of the rows: evaluated when a build is compiled
    /// where the shape and the limits are its constants ([`Self::planned`]), and at the open
    /// otherwise ([`Self::count`]). Refused when a limit is over the build's value or the arena is
    /// past the address space; a refused plan is no plan to open by.
    #[inline(never)]
    pub const fn lay_out(
        &mut self,
        shape: PlanShape,
        limits: &SessionLimits,
    ) -> Result<(), ArenaRefused> {
        tried!(hold(
            ArenaLimit::MaxFaces,
            shape.max_faces,
            tried!(admitted_faces(limits)),
        ));
        tried!(hold_under::<{ caps::MAX_STATIC_CONNECT }>(
            ArenaLimit::MaxStaticConnect,
            shape.dials,
        ));
        tried!(hold(
            ArenaLimit::MaxAdminLocators,
            shape.listens,
            caps::MAX_ADMIN_LOCATORS,
        ));
        if shape.listens > 0 {
            tried!(hold(
                ArenaLimit::MaxAcceptPending,
                shape.accept_pending,
                tried!(admitted_handshakes(limits)),
            ));
        }
        let Some(links) = shape.links() else {
            return Err(ArenaRefused::TooLarge);
        };
        // A buffer and a slot of the batch hold a whole batch of either link: a stream link's
        // length is counted inside the batch it negotiates (`STREAM_BATCH_LENGTH_BYTES`).
        let link_bytes = tried!(link_batch(shape.batch, limits));
        self.transport = TransportRows {
            links,
            #[cfg(not(wz_on_use))]
            rx_buffers: links,
            #[cfg(any(not(wz_on_use), feature = "listen"))]
            tx_slots: links,
            link_bytes,
            reassembly_bytes: 0,
            reassembly_chains: 0,
            face_chains: 0,
            endpoint_rows: (shape.dials, shape.listens),
            cell_bytes: NO_CELLS,
            cells_held: HeldBits(0),
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            handed_legs: 0,
            #[cfg(feature = "group")]
            group_rx: (0, 0),
            #[cfg(all(feature = "group", not(wz_round)))]
            group_replies: 0,
            #[cfg(feature = "udp-listen")]
            port_rx: (0, 0),
            #[cfg(feature = "udp-listen")]
            port_peers: 0,
        };
        // The largest message a link rejoins is decided before the lane that hands it on, so a
        // value over the build's is refused under its own name.
        self.transport.reassembly_bytes = self.lent_to::<{ caps::PICO_FRAG_MAX_BYTES }>(
            ArenaLimit::PicoFragMaxBytes,
            limits.pico_frag_max_bytes(),
        );
        // A face's share of the session's one table of chains, which bounds the chains its Router
        // holds open; the table is laid out once the faces are counted.
        let share = match reassembly_chains(limits) {
            Ok(share) => share,
            Err(refused) => {
                self.refuse(refused);
                0
            }
        };
        self.transport.face_chains = face_chains(share);
        // The links' receive buffers and outbound slots, as a report reads them (`link_buffers`).
        #[cfg(not(wz_on_use))]
        match pooled_buffers(links, limits) {
            Ok((rx_buffers, tx_slots)) => {
                self.transport.rx_buffers = rx_buffers;
                self.transport.tx_slots = tx_slots;
            }
            Err(refused) => self.refuse(refused),
        }
        // Where the tables take their memory on use each link holds its buffers, and what is
        // counted is the bound of the outbound slots the links share.
        #[cfg(all(wz_on_use, feature = "listen"))]
        match pooled_buffers(links, limits) {
            Ok((_, tx_slots)) => self.transport.tx_slots = tx_slots,
            Err(refused) => self.refuse(refused),
        }
        #[cfg(wz_round)]
        {
            self.session.round = RoundRowCounts {
                records: self.lent_to::<{ caps::DELIVERY_LANE_EVENTS }>(
                    ArenaLimit::DeliveryLaneEvents,
                    limits.delivery_lane_events(),
                ),
                callbacks: self.lent_to::<{ caps::DELIVERY_LANE_CALLBACKS }>(
                    ArenaLimit::DeliveryLaneCallbacks,
                    limits.delivery_lane_callbacks(),
                ),
                longest_key: self.lent_to::<{ caps::MAX_KEYEXPR_BYTES }>(
                    ArenaLimit::MaxKeyexprBytes,
                    limits.max_keyexpr_bytes(),
                ),
            };
        }
        self.session.key_bytes = self.lent_to::<{ caps::KEY_ARENA_BYTES }>(
            ArenaLimit::KeyArenaBytes,
            Quota::at_most(limits.key_arena_bytes()),
        );
        let faces = self.sized(shape.faces());
        // The table of chains, as a report reads it (`link_buffers`).
        match chain_table(share, FacePeers::sets_of(faces, shape.dial_role())) {
            Some(chains) => self.transport.reassembly_chains = chains,
            None => self.refuse(ArenaRefused::TooLarge),
        }
        // The texts of the endpoints the session dials and listens on, a text a row of one table
        // each, written once when it opens and named by place after
        // (`TransportRows::lent_from`): one row of the plan, the two tables' spans. Where the
        // tables take their memory on use the texts take their own rows, and none is laid out.
        #[cfg(not(wz_on_use))]
        {
            let (dial_rows, listen_rows) = self.transport.endpoint_rows;
            let texts = self.sized(
                match (
                    Arena::table_bytes::<LocatorText>(dial_rows),
                    Arena::table_bytes::<LocatorText>(listen_rows),
                ) {
                    (Some(dial), Some(listen)) => dial.checked_add(listen),
                    _ => None,
                },
            );
            self.put(ArenaPart::EndpointTexts, 1, texts);
        }
        // The links' rows are lent when the session opens, in this order
        // (`TransportRows::links_from`). Where the tables take their memory on use each link
        // takes its own as it opens, and none is laid out.
        #[cfg(not(wz_on_use))]
        {
            // Each receive buffer lies behind the head that counts its holders, the two one cell
            // of the table as it is lent (`Arena::counted_cells_bytes`). The plan reads the cell
            // as its two parts: the buffer, the batch up to the next head (the batch itself where
            // it is a whole number of heads), and the head, so the buffers' row is the batch the
            // session advertises and the two rows' spans are the cells' span whatever the batch.
            let buffer = match CountedByteCells::<core::cell::Cell<bool>>::stride_for(link_bytes) {
                Some(cell) => cell.saturating_sub(CELL_HEAD),
                None => usize::MAX,
            };
            self.put_table(
                [ArenaPart::LinkReceiveFlags, ArenaPart::LinkReceiveBuffers],
                self.transport.rx_buffers,
                buffer,
            );
            self.put(
                ArenaPart::LinkReceiveHeads,
                self.transport.rx_buffers,
                CELL_HEAD,
            );
            self.put_table(
                [ArenaPart::LinkTransmitFlags, ArenaPart::LinkTransmitSlots],
                self.transport.tx_slots,
                link_bytes,
            );
            // A place for each link, which bounds the links that open where the slots are a
            // pool: the flags of a table of buffers of no bytes.
            #[cfg(feature = "listen")]
            self.put(ArenaPart::LinkPlaces, links, LentByteCells::FLAG_BYTES);
        }
        // A receive buffer for each group the session may join, lent after the links' tables
        // (`TransportRows::group_rx_from`): as many as the plan counts groups, each of the largest
        // batch a group the config names sends, held to the build's multicast batch. A group's
        // datagram longer than it is dropped and counted by its transport. A config that names no
        // group has no table of them in its plan.
        #[cfg(feature = "group")]
        if shape.groups > 0 {
            let buffers = least(shape.groups, caps::MAX_TASKS);
            let bytes = least(shape.group_batch, limits.pico_multicast_batch_bytes());
            self.transport.group_rx = (buffers, bytes);
            // A row of the face table's peers for each member each group may hold, lent apart
            // from the table (`Self::face_peer_rows`).
            #[cfg(wz_lent)]
            self.put(
                ArenaPart::FacePeers,
                self.face_peer_rows(),
                FACE_PEER_ROW_BYTES,
            );
            // The replies a group's session queues while another holder has its row's send
            // place, each of the groups' batch (`ArenaPlan::lay_group_replies`).
            #[cfg(not(wz_round))]
            {
                self.transport.group_replies = self.lent_to::<{ caps::MAX_MULTICAST_REPLIES }>(
                    ArenaLimit::MaxMulticastReplies,
                    limits.max_multicast_replies_held().get(),
                );
            }
            // Where the tables take their memory on use none is laid out: each group takes its
            // own buffer of the batch as it is joined (`TransportRows::groups_sized`).
            #[cfg(not(wz_on_use))]
            self.put_table(
                [
                    ArenaPart::LinkGroupReceiveFlags,
                    ArenaPart::LinkGroupReceiveBuffers,
                ],
                buffers,
                bytes,
            );
        }
        // The slots the udp ports of a session that listens read their datagrams into and hold
        // them in until the links of their peers take them, lent after the groups' buffers
        // (`TransportRows::ports_from`): the ports share them, each a link's batch long. A
        // session that listens on no `udp/` endpoint binds no port and holds none, nor does a
        // build without the udp listener (`udp-listen`), whose links refuse such an endpoint.
        #[cfg(feature = "udp-listen")]
        {
            let slots = self.lent_to::<{ caps::UDP_PORT_SLOTS }>(
                ArenaLimit::UdpPortSlots,
                Quota::at_most(limits.udp_port_slots()),
            );
            // A plan of a session with no udp port counts none of the ports' rows, as one that
            // names no group counts no group's: its links are given no memory for a port and open
            // none (`TransportRows::ports_from`). The ports' book holds a row of a peer for each
            // link the session may hold, and of a datagram sorted for it for each slot a datagram
            // holds while it waits.
            if shape.udp_listens > 0 {
                self.transport.port_rx = (slots, link_bytes);
                self.transport.port_peers = links;
                // Where the tables take their memory on use none of them is laid out: the ports
                // take their rows and buffers of the heap, counted to these, as they use them
                // (`TransportRows::ports_sized`).
                #[cfg(not(wz_on_use))]
                {
                    self.put_table(
                        [
                            ArenaPart::LinkPortDatagramFlags,
                            ArenaPart::LinkPortDatagramSlots,
                        ],
                        slots,
                        link_bytes,
                    );
                    let peer_rows = self.sized(Arena::table_bytes::<PortPeerRow>(links));
                    self.put(ArenaPart::UdpPortPeers, 1, peer_rows);
                    let queue_rows = self.sized(Arena::table_bytes::<QueuedDatagram>(slots));
                    self.put(ArenaPart::UdpPortQueue, 1, queue_rows);
                }
            }
        }
        // The round's tables (`crate::round::RoundRows::lent`): its records only where the arena
        // lends them, as a round of one thread keeps them in itself and is lent no byte of them.
        // A build that puts nothing in the round (`wz_round`) lays out none of them, and where the
        // build fixes the session's shape the tables and the round lie in the session's region
        // instead (`StatePlaces::round`).
        #[cfg(all(wz_round, wz_lent))]
        {
            if RECORD_BYTES != 0 {
                self.put(
                    ArenaPart::DeliveryRecords,
                    self.session.round.records,
                    RECORD_BYTES,
                );
            }
            self.put(
                ArenaPart::DeliveryCallbacks,
                self.session.round.callbacks,
                CALLBACK_BYTES,
            );
            self.put(
                ArenaPart::DeliveryKeys,
                1,
                self.session.round.key_bytes::<CoopForm>(),
            );
            // The round itself, placed beside its tables (`Round::placed_over`): its one owner
            // and the handles of it that count nothing.
            self.put(
                ArenaPart::DeliveryRound,
                1,
                core::mem::size_of::<crate::round::Round>(),
            );
        }
        // The places the session lends its registry and its Router in for a step, a place each
        // (`crate::engine::StepPlaces`); a read that steps its one link itself dispatches under the
        // session's lock and lends no registry.
        #[cfg(all(wz_lent, wz_round))]
        self.put(ArenaPart::RegistryLend, 1, REGISTRY_LEND_BYTES);
        #[cfg(wz_lent)]
        self.put(ArenaPart::RouterLend, 1, ROUTER_LEND_BYTES);
        // The session's reassembly buffers, which its links share (`TransportRows::lent_from`).
        // Where the tables take their memory on use each chain takes its own, and none is laid
        // out.
        #[cfg(not(wz_on_use))]
        self.put_table(
            [ArenaPart::ReassemblyFlags, ArenaPart::ReassemblyBuffers],
            self.transport.reassembly_chains,
            self.transport.reassembly_bytes,
        );
        // The publishes the session keeps for its other faces while a send holds it, each in a
        // place of a link's batch: a publish longer than one is dropped on every face, as one
        // that finds every place held is. Under `every-face` a publish that finds the session
        // held is dropped on every face, and the session reserves no place for one.
        #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
        {
            let bytes = self.lent_to::<{ caps::HANDED_LEG_BYTES }>(
                ArenaLimit::HandedLegBytes,
                Quota::at_most(limits.handed_leg_bytes()),
            );
            let legs = match (shape.keeps_handed, bytes.checked_div(link_bytes)) {
                (true, Some(legs)) => legs,
                _ => 0,
            };
            self.transport.handed_legs = legs;
            // Counted in both forms; laid out only where the arena lends them.
            #[cfg(not(wz_on_use))]
            {
                self.put_table(
                    [ArenaPart::HandedLegFlags, ArenaPart::HandedLegPlaces],
                    legs,
                    link_bytes,
                );
                let rows = self.sized(Arena::table_bytes::<Handed>(legs));
                self.put(ArenaPart::HandedLegs, 1, rows);
            }
        }
        // The rows of the session's own declarations, read once: the registries' rows below and
        // the declaration tables after them count the same limits.
        self.session.entities = match entity_rows(limits) {
            Ok(rows) => rows,
            Err(refused) => {
                self.refuse(refused);
                EntityRows::NONE
            }
        };
        // The watchers' lists of the application's observer, lent with its tables
        // (`SlotObserverOf::lent`): one row of their spans, as a face's gets are one of theirs.
        let watchers = self.lent_to::<{ caps::MAX_DECL_OBSERVERS }>(
            ArenaLimit::MaxDeclObservers,
            limits.max_decl_observers(),
        );
        // A build of the region's form lays the lists out in its region, at the build's bound; the
        // limit is still held, so a config over the build's is refused under its name either way.
        #[cfg(wz_lent)]
        {
            // The registry's lines of the lists' count: the engine's own observer's, whose sinks
            // are the watches' rows, and whose own tokens are rows of the session's table set.
            let watcher_bytes = self.sized(registry_bytes(
                &RowCounts::NONE.with(RowCount::DeclWatchers, watchers),
            ));
            self.put(ArenaPart::DeclarationWatchers, 1, watcher_bytes);
        }
        #[cfg(not(wz_lent))]
        let _laid_out_in_the_region = watchers;
        // A build that asks no query registers no get, so its tables of them hold no row.
        let queries = if cfg!(feature = "query") {
            self.lent_to::<{ caps::MAX_PENDING_QUERIES }>(
                ArenaLimit::MaxPendingQueries,
                limits.max_pending_queries(),
            )
        } else {
            0
        };
        let liveliness_gets = if cfg!(feature = "liveliness-get") {
            self.lent_to::<{ caps::MAX_PENDING_LIVELINESS_GETS }>(
                ArenaLimit::MaxPendingLivelinessGets,
                limits.max_pending_liveliness_gets(),
            )
        } else {
            0
        };
        let tables = self.sized(faces.checked_add(cfg!(feature = "local-queryable") as usize));
        self.session.gets = GetTables {
            rows: RequesterRows {
                queries,
                liveliness_gets,
            },
            tables,
        };
        // The legs of the session's gets, one relation the state's gets' part is lent at the open
        // (`GetTables::legs`, `PartsAt::init`), counted as a share for each holder of legs: the
        // shares' spans hold the one span of all of them. A build that asks no query holds no leg,
        // and its plan no row of them. A build of the region's form holds them in its region
        // (`RegistryRegion`).
        #[cfg(all(feature = "query", wz_lent))]
        {
            let share_bytes = self.sized(leg_bytes(self.session.gets.rows));
            self.put(
                ArenaPart::PendingGets,
                self.session.gets.tables,
                share_bytes,
            );
        }
        // The replies the gets that consolidate hold to their ends: a row for each reply, in one
        // table of the session's tables shared by every get, each tagged with its get's handle,
        // laid out with the tables (`Self::tables`). The limit is held either way, so a config
        // over the build's is refused under its name.
        #[cfg(feature = "query")]
        {
            self.session.held_replies = self.lent_to::<{ caps::MAX_PENDING_REPLIES }>(
                ArenaLimit::MaxPendingReplies,
                limits.max_pending_replies(),
            );
        }
        // A row of tables, each what one face's peer is owed: a face takes one whole. What the
        // peers write by their own choice lies in pools the faces share, one area each.
        let rows = match peer_rows(limits) {
            Ok(rows) => rows,
            Err(refused) => {
                self.refuse(refused);
                NO_PEER_ROWS
            }
        };
        let pools = match pool_rows(limits, faces, member_alias_groups(shape.groups)) {
            Ok(pools) => pools,
            Err(refused) => {
                self.refuse(refused);
                NO_POOL_ROWS
            }
        };
        self.session.peers = FacePeers {
            rows,
            tables: faces,
            pools,
            dial: shape.dial_role(),
        };
        // Each face's set is a column of its record in the face table, which the face table's rows
        // carry (`engine::registry::RowHold`): no table of sets or of marks is laid out apart. What
        // each set's tables hold is the span of its place (`PeerTables`, `PendingGets`).
        // What the face holding each set names for a wait for its room, a place for each set
        // (`crate::engine::LinkRooms`); a build of the region's form holds its one set's place in
        // its region (`crate::engine::StatePlaces`).
        #[cfg(wz_lent)]
        self.put(
            ArenaPart::RoomPlaces,
            self.session.peers.sets(),
            ROOM_PLACE_BYTES,
        );
        #[cfg(wz_lent)]
        {
            let peer_bytes = self.sized(set_peer_bytes(self.session.peers.rows));
            self.put(ArenaPart::PeerTables, self.session.peers.tables, peer_bytes);
        }
        // Each kind one area: a pool every face shares (`pool_rows`); none in a build whose faces
        // keep those rows inline, as a build of the region's form does.
        #[cfg(wz_lent)]
        if SHARES_ROWS {
            let pools = self.session.peers.pools;
            let aliases = self.sized(pools.alias_bytes());
            self.put(ArenaPart::PeerAliasPool, 1, aliases);
            let declarations = self.sized(pools.decl_bytes());
            self.put(ArenaPart::PeerDeclarationPools, 1, declarations);
            // A build that answers no peer's Interest keeps none of their rows and is lent no span
            // of them (`KEEPS_INTEREST_ROWS`): its plan lays out no row of them, as one that binds
            // no udp port lays out none of a port's.
            if KEEPS_INTEREST_ROWS {
                let interests = self.sized(pools.interest_bytes());
                self.put(ArenaPart::PeerInterestPool, 1, interests);
            }
            // `lend_peer_pools` lends one span past the three, the directory the session's key
            // arena names them by: a plan without it leaves the arena a span short of the open's
            // last place.
            let directory = self.sized(pools.directory_bytes());
            self.put(ArenaPart::PeerRowDirectory, 1, directory);
        }
        // The tokens the faces that went still owe, a table of the registry where it describes one
        // (a build whose faces go and whose peers declare tokens), lent a row for each row of the
        // session's pool of its peers' tokens.
        #[cfg(wz_lent)]
        if let Some(owed_bytes) = registry_row_bytes(RowCount::OwedTokens) {
            let owed = self.session.peers.owed_tokens();
            if owed > 0 {
                self.put(ArenaPart::OwedTokens, owed, owed_bytes);
            }
        }
        self.session.held_queries = if cfg!(feature = "queryable") {
            self.lent_to::<{ caps::MAX_PENDING_FINALS }>(
                ArenaLimit::MaxPendingFinals,
                limits.max_pending_finals(),
            )
        } else {
            0
        };
        // The Finals held for those queries and the requests a dispatch refused for want of a
        // row, a row of each for each query held (`wz_session_core::query_plane::FinalHolds`),
        // where the arena lends them; a build of the region's form holds them in its region.
        #[cfg(all(feature = "queryable", wz_lent))]
        {
            let held = self.session.held_queries;
            self.put(
                ArenaPart::HeldFinals,
                held,
                core::mem::size_of::<crate::engine::FinalHold>(),
            );
            self.put(
                ArenaPart::RefusedFinals,
                held,
                core::mem::size_of::<crate::engine::RefusedFinal>(),
            );
        }
        #[cfg(feature = "advanced-cache")]
        {
            self.session.cache_bytes = self.lent(
                ArenaLimit::AdvancedCacheBytes,
                Quota::at_most(caps::ADVANCED_CACHE_BYTES),
                caps::ADVANCED_CACHE_BYTES,
            );
            // Where the tables take their memory on use the ring takes its own bytes at the caches'
            // first use, and none is laid out.
            #[cfg(not(wz_on_use))]
            if self.session.cache_bytes != 0 {
                self.put_table(
                    [ArenaPart::CacheRingFlag, ArenaPart::CacheRing],
                    1,
                    self.session.cache_bytes,
                );
            }
        }
        // A build of the region's form holds the session's tables and its key arena in its region
        // (`crate::region::StateRegion`).
        #[cfg(wz_lent)]
        self.put_entities();
        self.settled()
    }

    /// The rows the session's transport lends its tables from.
    pub fn transport(&self) -> &TransportRows {
        &self.transport
    }

    /// The rows the session's state lends its plain tables from.
    pub fn session(&self) -> &SessionRows {
        &self.session
    }

    /// The rows of the ABI's places.
    pub fn places(&self) -> &PlaceRows {
        &self.places
    }

    /// The one buffer of `handle`, a table of one buffer the plan's lender lent whole
    /// ([`PlaceTables::handle`]), claimed for the session's life: the handle's place when the plan
    /// holds one. The claim is never given back: what holds the buffer holds it until the session
    /// is let go, and a buffer dropped then would write its cell's flag into an arena given back
    /// before it. Refused as an arena with no room for a table lent no buffer.
    /// The place of the ABI's one value the engine keeps ([`PlaceTables::abi_value`]) is claimed
    /// the same way, beside it.
    #[cfg(not(wz_on_use))]
    pub(crate) fn claim_handle(
        &self,
        handle: Option<LentByteCells>,
        abi_value: Option<LentByteCells>,
    ) -> Result<ClaimedPlaces, ArenaRefused> {
        Ok(ClaimedPlaces {
            handle: claimed_place(handle, self.places.handle_bytes)?,
            abi_value: claimed_place(abi_value, self.places.abi_value_bytes)?,
        })
    }

    /// The rows of the session's declarations ([`EntityRows`]).
    #[cfg(wz_lent)]
    const fn put_entities(&mut self) {
        // The session's one table set, holding the kinds moved onto it so far: the write filters,
        // the matching listeners and the Interests they hold among them.
        let tables = self.sized(registry_bytes(&crate::engine::CoopTables::row_counts(
            &self.tables(),
        )));
        self.put(ArenaPart::SessionTables, 1, tables);
        // The keys of those rows and of every other keyed row of the session, in one area that a
        // key takes a block of as long as it is held (`TableLender::keys`), not a row of
        // each.
        let keys = self.sized(KeySpace::span_bytes(self.session.key_bytes));
        self.put(ArenaPart::KeyArena, 1, keys);
    }

    /// How many rows each table of the session's round of deliveries is lent.
    #[cfg(wz_round)]
    pub fn round(&self) -> RoundRowCounts {
        self.session.round
    }

    /// The links the session may hold at once ([`links_of`]), whose buffers the plan holds: the
    /// rows of the session's link admission too.
    pub fn links(&self) -> usize {
        self.transport.links
    }

    /// The bytes of each link's receive buffer and of each of its slots: the batch the session
    /// advertises, whether the arena lends the links their buffers or each link takes its own of
    /// the heap as it opens.
    pub const fn link_bytes(&self) -> usize {
        self.transport.link_bytes
    }

    /// Whether the outbound slots the links share are fewer than the links (`TX_POOL_SLOTS`), so
    /// that a link may find every slot held: a slot of the arena's pool, or, where the tables take
    /// their memory on use, one of the count a link's own slot is sent from under.
    #[cfg(feature = "listen")]
    pub fn tx_pool_short(&self) -> bool {
        self.transport.tx_slots < self.transport.links
    }

    /// How many rows each table of the engine's record of the session's declarations is lent.
    pub fn entities(&self) -> EntityRows {
        self.session.entities()
    }

    /// The rows of the session's one table set: those of the kinds moved onto it, none of the
    /// others.
    pub const fn tables(&self) -> TableRows {
        let rows = &self.session.entities;
        // Each get the ABI holds pending, a query's or a liveliness snapshot's, is a row of the
        // tables' gets, each kind held to its own count there, and the replies the gets hold back
        // rows of the tables' held replies.
        let pending_queries = rows.of_kind(EntityKind::PendingGet);
        let pending_snapshots = rows.of_kind(EntityKind::PendingLivelinessGet);
        #[cfg(feature = "query")]
        let held_replies = self.session.held_replies;
        #[cfg(not(feature = "query"))]
        let held_replies = 0;
        TableRows {
            keyexprs: rows.keyexprs,
            subscribers: rows.of_kind(EntityKind::Subscriber),
            queryables: rows.of_kind(EntityKind::Queryable),
            tokens: rows.of_kind(EntityKind::Token),
            liveliness_subscribers: rows.of_kind(EntityKind::LivelinessSubscriber),
            publishers: rows.of_kind(EntityKind::Publisher),
            queriers: rows.of_kind(EntityKind::Querier),
            matching_listeners: rows.of_kind(EntityKind::MatchingListener),
            key_listeners: rows.key_listeners(),
            pending_queries,
            pending_snapshots,
            held_replies,
        }
    }

    /// The bytes of blocks of the key arena every keyed row of the session keeps its key in
    /// (`KEY_ARENA_BYTES`).
    pub fn key_bytes(&self) -> usize {
        self.session.key_bytes()
    }

    /// The tables of pending gets the arena lends, and the rows of each.
    pub fn gets(&self) -> GetTables {
        self.session.gets()
    }

    /// The tables of what each face's peer writes and is owed the arena lends, and the rows of
    /// each.
    pub fn peers(&self) -> FacePeers {
        self.session.peers
    }

    /// The rows of the face table's peers: a row for each member (`MAX_GROUP_MEMBERS`) of each
    /// group the plan counts, none for a plan that counts no group.
    #[cfg(feature = "group")]
    pub const fn face_peer_rows(&self) -> usize {
        self.transport
            .group_rx
            .0
            .saturating_mul(caps::MAX_GROUP_MEMBERS)
    }

    /// The length of each buffer a link stages a fragmented message's chain in, and how many
    /// buffers the session's one table holds, which its links share.
    pub fn reassembly(&self) -> (usize, usize) {
        (
            self.transport.reassembly_bytes,
            self.transport.reassembly_chains,
        )
    }

    /// How many queries the session holds for its queryables' callbacks at once
    /// (`MAX_PENDING_FINALS`), resolved as the arena's rows are and none in a build without
    /// `queryable`. Their Finals lie in rows of the arena, a row each, as do the requests a
    /// dispatch refused for want of one.
    pub fn held_queries(&self) -> usize {
        self.session.held_queries
    }

    /// Add a row. A plan has room for every row of the build with every feature (`ARENA_ROWS`);
    /// a row past them is refused as an arena past what the plan can lay out, which the plan keeps
    /// as its refusal unless it holds an earlier one ([`Self::settled`]).
    #[inline(never)]
    const fn put(&mut self, name: ArenaPart, count: usize, entry_bytes: usize) {
        let row = ArenaRow {
            name,
            count,
            entry_bytes,
        };
        if self.len >= ARENA_ROWS {
            self.refuse(ArenaRefused::TooLarge);
            return;
        }
        #[cfg(any(feature = "runtime-plan", test))]
        if let Some((_, [slot, ..])) = self.rows.split_at_mut_checked(self.len) {
            *slot = row;
        }
        // Below `ARENA_ROWS`, checked above.
        self.len = self.len.saturating_add(1);
        self.reserved = match (self.reserved, row.span()) {
            (Some(sum), Some(span)) => sum.checked_add(span),
            _ => None,
        };
    }

    /// Add the two rows of a table of `count` entries of `entry_bytes`, the parts `flags` and
    /// `entries`: its flags, then its entries, as an arena lends a table of cells.
    #[inline(never)]
    const fn put_table(
        &mut self,
        [flags, entries]: [ArenaPart; 2],
        count: usize,
        entry_bytes: usize,
    ) {
        self.put(flags, count, LentByteCells::FLAG_BYTES);
        self.put(entries, count, entry_bytes);
    }

    /// Keep `refused` as the plan's refusal unless it holds an earlier one.
    #[inline(never)]
    const fn refuse(&mut self, refused: ArenaRefused) {
        if self.refused.is_none() {
            self.refused = Some(refused);
        }
    }

    /// The rows a table of the limit `limit` is lent (`lent_under`): `value` under `ceiling`,
    /// the build's value of the limit. A value over it is kept as the plan's refusal, under the
    /// limit's own name, and answers `0`.
    #[inline(never)]
    const fn lent(&mut self, limit: ArenaLimit, value: Quota, ceiling: usize) -> usize {
        match lent_under(limit, value, ceiling) {
            Ok(rows) => rows,
            Err(refused) => {
                self.refuse(refused);
                0
            }
        }
    }

    /// [`Self::lent`] under `CEILING`, the build's value of the limit: the most rows the build
    /// sizes the table's storage for, a const of the caller's as every ceiling of storage is
    /// ([`lent`]), so the build's value is read as that and nothing else.
    const fn lent_to<const CEILING: usize>(&mut self, limit: ArenaLimit, value: Quota) -> usize {
        self.lent(limit, value, CEILING)
    }

    /// `bytes`, a size `None` past the address space, which is then kept as the plan's refusal
    /// and answers `0`.
    #[inline(never)]
    const fn sized(&mut self, bytes: Option<usize>) -> usize {
        match bytes {
            Some(bytes) => bytes,
            None => {
                self.refuse(ArenaRefused::TooLarge);
                0
            }
        }
    }

    /// Whether the plan as laid out so far holds: the first refusal met while it was laid out,
    /// or refused as past the address space when the rows' spans together are. Read where the
    /// plan lies, which stays there.
    #[inline(never)]
    pub(crate) const fn settled(&self) -> Result<(), ArenaRefused> {
        if let Some(refused) = self.refused {
            return Err(refused);
        }
        match self.reserved_bytes() {
            Some(_) => Ok(()),
            None => Err(ArenaRefused::TooLarge),
        }
    }

    /// Lay out the places `held` names, lent after every other row: the ABI's handle of the
    /// session first, then each kind of entity in the order of [`EntityKind::ALL`], a place for
    /// each row the session keeps of the kind; then the place of the ABI's one value the engine
    /// keeps for its life ([`HeldPlaces::with_abi_value`]). What the ABI keeps there takes no
    /// memory of its own, and an open whose arena cannot hold it reserves nothing, as for any other
    /// row. A place of no bytes, and a kind the session keeps no row of, take none, and a place the
    /// plan holds already is not laid out again. Refused as past the address space when a place
    /// asks for more alignment than a span of the arena starts on ([`ARENA_ALIGN`]), or the arena
    /// with the places is. The plan is laid out where it lies; a refused one is no plan to open by.
    pub fn holding(&mut self, held: &HeldPlaces) -> Result<(), ArenaRefused> {
        self.lay_held(held)?;
        self.settled()
    }

    /// The places of `Self::holding`, the plan not settled: refused here only for a place that
    /// asks for more alignment than a span starts on, and otherwise as the plan keeps it.
    pub(crate) const fn lay_held(&mut self, held: &HeldPlaces) -> Result<(), ArenaRefused> {
        if let Some(handle) = held.handle {
            if handle.align() > ARENA_ALIGN {
                return Err(ArenaRefused::TooLarge);
            }
            if handle.size() != 0 && self.places.handle_bytes == 0 {
                self.places.handle_bytes = handle.size();
                // Where the tables take their memory on use the place is taken at the open apart
                // from the arena (`OwnHandle`), and none is laid out.
                #[cfg(not(wz_on_use))]
                self.put_table(
                    [ArenaPart::SessionHandleFlag, ArenaPart::SessionHandle],
                    1,
                    handle.size(),
                );
            }
        }
        // Read where `held` lies, kind by kind, rather than copied whole into the walk.
        let mut from = 0;
        while let Some((at, place)) = held.next_entity(from) {
            // An index of the held places, which never reaches `usize::MAX`.
            from = at.saturating_add(1);
            if place.align() > ARENA_ALIGN {
                return Err(ArenaRefused::TooLarge);
            }
            let Some((_, &[kind, ..])) = EntityKind::ALL.split_at_checked(at) else {
                break;
            };
            let count = self.session.entities.of_kind(kind);
            if place.size() == 0 || count == 0 || self.entity_bytes(kind) != 0 {
                continue;
            }
            // Where the tables take their memory on use each place is taken as it is claimed
            // (`EntityPlaces::claim`), and none is laid out.
            #[cfg(not(wz_on_use))]
            if let Some(parts) = place_parts(kind) {
                self.put_table(parts, count, place.size());
            }
            if let Some((_, [bytes, ..])) = self.places.entity_bytes.split_at_mut_checked(at) {
                *bytes = place.size();
                self.places.held = self.places.held.with(at);
            }
        }
        if let Some(value) = held.abi_value {
            if value.align() > ARENA_ALIGN {
                return Err(ArenaRefused::TooLarge);
            }
            if value.size() != 0 && self.places.abi_value_bytes == 0 {
                self.places.abi_value_bytes = value.size();
                // Where the tables take their memory on use the place is taken at the open apart
                // from the arena (`OwnHandle`), as the handle's is, and none is laid out.
                #[cfg(not(wz_on_use))]
                self.put_table(
                    [ArenaPart::AbiValueFlag, ArenaPart::AbiValue],
                    1,
                    value.size(),
                );
            }
        }
        Ok(())
    }

    /// Lay out a table of a cell for each link of each kind `bytes` sizes: the links'
    /// drivers, which the stack places them in (`wz_runtime_coop::link_cells`, its
    /// `SessionLinks::link_cell_bytes`), and their gates and their actions, which the session
    /// places them in when it makes the link: a link the session opens then takes cells and no
    /// memory of the heap. Laid out before the ABI's handle ([`Self::holding`]). A size of `0`
    /// adds no table, as a stack that places its links on the heap asks. The plan is laid out
    /// where it lies; a refused one is no plan to open by.
    pub fn holding_cells(&mut self, bytes: LinkCells<usize>) -> Result<(), ArenaRefused> {
        self.lay_cells(bytes);
        self.settled()
    }

    /// The tables of `Self::holding_cells`, the plan not settled, in [`LinkCells::into_array`]'s
    /// order.
    pub(crate) const fn lay_cells(&mut self, bytes: LinkCells<usize>) {
        let laid = self.transport.cell_bytes;
        let [driver, gate, actions] = CELL_PARTS;
        self.transport.cell_bytes = LinkCells {
            driver: self.lay_cell_table(0, driver, laid.driver, bytes.driver),
            gate: self.lay_cell_table(1, gate, laid.gate, bytes.gate),
            actions: self.lay_cell_table(2, actions, laid.actions, bytes.actions),
        };
        // A link that runs as a task sends through a gate of the session's gate table, laid out
        // with the table of the actions it sends: one for each link the session may hold.
        #[cfg(wz_round)]
        if laid.actions == 0 && bytes.actions != 0 {
            let rows = self.sized(Arena::table_bytes::<RowGateOf>(self.transport.links));
            self.put(ArenaPart::LinkRowGates, 1, rows);
        }
    }

    /// The bytes of the table of cells at `at` of [`LinkCells::into_array`]'s order, of the parts
    /// `parts`: `laid` where the plan holds the table already, and otherwise `asked`, laid out as a
    /// cell of that many bytes for each link; a size of `0` adds no table.
    const fn lay_cell_table(
        &mut self,
        at: usize,
        parts: [ArenaPart; 2],
        laid: usize,
        asked: usize,
    ) -> usize {
        if laid != 0 || asked == 0 {
            return laid;
        }
        self.transport.cells_held = self.transport.cells_held.with(at);
        self.put_table(parts, self.transport.links, asked);
        asked
    }

    /// Lay out the place of the faces' rooms, `bytes` large: what each face that is up names for a
    /// wait for its room, which the open places in the arena (`crate::engine::LinkRooms`). Their
    /// size is the stack's waits', which the plan of the session's limits does not know, so it is
    /// laid out at the open, once, as the links' cells are ([`Self::holding_cells`]). The plan is
    /// laid out where it lies; a refused one is no plan to open by.
    pub fn holding_rooms(&mut self, bytes: usize) -> Result<(), ArenaRefused> {
        self.lay_rooms(bytes);
        self.settled()
    }

    /// The place of `Self::holding_rooms`, the plan not settled.
    pub(crate) const fn lay_rooms(&mut self, bytes: usize) {
        self.put(ArenaPart::LinkRooms, 1, bytes);
    }

    /// Lay out the span of `bytes` the session's runtime is placed in, and the count its arena is
    /// kept by beside it (`SessionArena::runtime_place`): its state, its task table and its timer
    /// table lie in the arena, and the arena's memory is given back once the session and the
    /// runtime's last holder (a waker or a join handle kept past the session among them) have let
    /// go. Laid out after every other row, once; a size of `0` adds none. The plan is laid out
    /// where it lies; a refused one is no plan to open by. None where the tables take their memory
    /// on use: no arena is reserved, and the runtime is made of the allocator.
    #[cfg(not(wz_on_use))]
    pub fn holding_runtime(&mut self, bytes: usize) -> Result<(), ArenaRefused> {
        self.lay_runtime(bytes);
        self.settled()
    }

    /// The span and the count of `Self::holding_runtime`, the plan not settled.
    #[cfg(not(wz_on_use))]
    pub(crate) const fn lay_runtime(&mut self, bytes: usize) {
        if bytes != 0 && self.runtime_bytes == 0 {
            self.runtime_bytes = bytes;
            self.put(ArenaPart::ArenaKeep, 1, core::mem::size_of::<ArenaKept>());
            self.put(ArenaPart::RuntimeState, 1, bytes);
        }
    }

    /// Lay out the place of `bytes` the session's engine lies in, counted by its holders, which
    /// keeps the arena's memory until the last of them lets go (`SessionArena::engine_place`).
    /// Laid out after every other row, once, at the open. The plan is laid out where it lies; a
    /// refused one is no plan to open by.
    pub fn holding_engine(&mut self, bytes: usize) -> Result<(), ArenaRefused> {
        self.lay_engine(bytes);
        self.settled()
    }

    /// The place of `Self::holding_engine`, the plan not settled.
    pub(crate) const fn lay_engine(&mut self, bytes: usize) {
        self.put(ArenaPart::EngineState, 1, bytes);
    }

    /// Lay out the place of each plane the session's state owns and its tasks and its engine
    /// reach by handles that count nothing (`crate::engine::SessionPlanes`): the queryables',
    /// the gets' and the watchers' of the faces, each where its feature is. Laid out once, at the
    /// open, the plan not settled: a refusal is kept for `Self::settled`.
    pub(crate) const fn lay_planes(&mut self, planes: crate::engine::SessionPlanes) {
        // Where the build fixes the session's shape these lie in its region
        // (`crate::engine::StatePlaces`).
        #[cfg(all(feature = "queryable", wz_lent))]
        self.put(ArenaPart::QueryPlaneState, 1, planes.queries);
        #[cfg(all(feature = "connectivity", wz_lent))]
        self.put(ArenaPart::FacePlaneState, 1, planes.faces);
        let _ = planes;
    }

    /// Lay out the table of the faces' read slots and send places where it is lent, a row of
    /// `bytes` for each place of the face table, the dial role's first: a session with places past
    /// the dial role's (`TAKES_FACES`), each a link's a port gave or an attach dialled, or a
    /// group's, whose row holds the group's session. Elsewhere the table is the dial role's one row,
    /// inline in the engine's place, and nothing is laid out. Laid out once, at the open, the plan
    /// not settled.
    #[cfg(all(not(wz_round), not(wz_on_use)))]
    pub(crate) const fn lay_direct_faces(&mut self, bytes: usize) {
        if TAKES_FACES {
            self.put(ArenaPart::DirectFaces, self.session.peers.sets(), bytes);
        }
    }

    /// Lay out the table of the groups' rows where the arena lends it, a row of `bytes` for each
    /// group the plan counts (`group`): each row holds its group's joins, the transport, transmit
    /// state and cells each join places there, and the group's member table, for the session's life
    /// (`crate::engine::group::GroupTable`). A plan that counts no group lays none out. Laid out
    /// once, at the open, the plan not settled.
    #[cfg(all(feature = "group", not(wz_on_use)))]
    pub(crate) const fn lay_group_rows(&mut self, bytes: usize) {
        let (groups, _) = self.transport.group_rx;
        if groups > 0 {
            self.put(ArenaPart::GroupRows, groups, bytes);
        }
    }

    /// Lay out the replies each group's session queues while another holder has its row's send
    /// place, where the arena lends them: for each group the plan counts, as many heads of
    /// `head_bytes` as the session's `MAX_MULTICAST_REPLIES`, then as many bodies of the groups'
    /// batch (`crate::engine::group::GroupTable`). A plan that counts no group, or no reply, lays
    /// none out. Laid out once, at the open, right after the rows of the groups.
    #[cfg(all(feature = "group", not(wz_round), not(wz_on_use)))]
    pub(crate) const fn lay_group_replies(&mut self, head_bytes: usize) {
        let (groups, bytes) = self.transport.group_rx;
        let slots = groups.saturating_mul(self.transport.group_replies);
        if slots > 0 {
            self.put(ArenaPart::GroupReplyHeads, slots, head_bytes);
            self.put(ArenaPart::GroupReplyBodies, slots, bytes);
        }
    }

    /// How many replies each group's session queues while another holder has its row's send
    /// place, and the bytes of each (`Self::lay_group_replies`).
    #[cfg(all(feature = "group", not(wz_round)))]
    pub(crate) const fn group_replies(&self) -> (usize, usize) {
        (self.transport.group_replies, self.transport.group_rx.1)
    }

    /// Lay out the session's table of its faces, a span of one place of `bytes` for each place, the
    /// dial role's first (`engine::registry::FaceTable`): a place holds the face's row, its told
    /// column and the engine's record of the face, whose bytes the engine names, so the open lays
    /// the places out with its holds. Laid out once, at the open, the plan not settled.
    #[cfg(wz_lent)]
    pub(crate) const fn lay_face_rows(&mut self, bytes: usize) {
        let place_bytes = self.sized(Arena::span(bytes));
        self.put(ArenaPart::FaceRows, self.session.peers.sets(), place_bytes);
    }

    /// Lay out the place of `bytes` the admission of a session that listens lies in, which the
    /// session's state owns and its links' leases reach by handles that count nothing. Laid out
    /// once, at the open, the plan not settled: a refusal is kept for `Self::settled`.
    #[cfg(all(feature = "link-admission", not(wz_on_use)))]
    pub(crate) const fn lay_admission(&mut self, bytes: usize) {
        self.put(ArenaPart::LinkAdmissionState, 1, bytes);
    }

    /// The bytes of the place the plan holds for the ABI's handle, `0` for none.
    pub fn handle_bytes(&self) -> usize {
        self.places.handle_bytes
    }

    /// The bytes of the place the plan holds for the ABI's one value the engine keeps, `0` for
    /// none.
    pub fn abi_value_bytes(&self) -> usize {
        self.places.abi_value_bytes
    }

    /// The bytes of each place the plan holds for an entity of `kind`, `0` for none.
    pub const fn entity_bytes(&self, kind: EntityKind) -> usize {
        match self.places.entity_bytes.split_at_checked(kind as usize) {
            Some((_, [bytes, ..])) => *bytes,
            _ => 0,
        }
    }

    /// The rows, in the order the plan laid them out.
    #[cfg(any(feature = "runtime-plan", test))]
    pub fn rows(&self) -> impl Iterator<Item = &ArenaRow> + '_ {
        self.rows.iter().take(self.len)
    }

    /// The bytes the arena reserves: the sum of the rows' spans, added as each was laid out.
    /// `None` past the address space.
    pub const fn reserved_bytes(&self) -> Option<usize> {
        self.reserved
    }
}

/// The rows a table of the limit `limit` is lent: `value`, the one the session's creator resolved
/// into its limits at the open, under `CEILING`, the build's value of the limit, which is the
/// capacity the build gives the table's type (a `BoundedVec<T, CEILING, Lent>` is lent at most
/// that many rows): the build sizes the storage and the snapshot chooses within it.
#[inline]
const fn lent<const CEILING: usize>(
    limit: ArenaLimit,
    value: Quota,
) -> Result<usize, ArenaRefused> {
    lent_under(limit, value, CEILING)
}

/// [`lent`] with the build's value a value: one body for every limit, the ceiling a const of the
/// caller's alone.
#[inline(never)]
const fn lent_under(
    limit: ArenaLimit,
    value: Quota,
    ceiling: usize,
) -> Result<usize, ArenaRefused> {
    match value.lent_under(Quota::at_most(ceiling)) {
        Ok(rows) => Ok(rows),
        Err(why) => Err(ArenaRefused::Limit { limit, why }),
    }
}

/// Whether a session's links share a pool of receive buffers and one of outbound slots, as a build
/// that listens lends them (`RX_POOL_BUFFERS`, `TX_POOL_SLOTS`), rather than each link holding a
/// buffer and a slot of its own, as a link does where the tables take their memory on use; there
/// the outbound slots still bound the links, as a count (`TransportRows::bound_links`).
pub const LINKS_SHARE_POOLS: bool = cfg!(all(feature = "listen", not(wz_on_use)));

/// The buffers a session's links read their batches into and encode their frames into, and the
/// buffers they stage the chains of fragmented messages in, as the session's plan lays them out
/// ([`link_buffers`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkBuffers {
    /// The receive buffers the plan lends the links.
    pub receive: usize,
    /// The outbound slots the plan lends the links.
    pub transmit: usize,
    /// The bytes of each receive buffer and of each slot: the batch the session advertises.
    pub bytes: usize,
    /// The reassembly buffers of the session's one table, which its links share: its stated
    /// share for each face read where it lies.
    pub chains: usize,
}

/// The buffers of the links of a session that holds `links` links at most, admits `beside` faces
/// besides its dial role's (its [`CoopConfig::max_faces`] and the groups it joins) and
/// advertises `batch` under `limits`: what its plan lays out for them, from the same reckoning
/// ([`ArenaPlan::lay_out`]), so a report of the session's memory reads what its open reserves.
/// Refused as the plan refuses the batch, a pool's limit or the table of chains.
pub const fn link_buffers(
    links: usize,
    beside: usize,
    batch: u16,
    limits: &SessionLimits,
) -> Result<LinkBuffers, ArenaRefused> {
    let bytes = tried!(link_batch(batch, limits));
    let (receive, transmit) = tried!(pooled_buffers(links, limits));
    let share = tried!(reassembly_chains(limits));
    // The face table's places: the dial role's, whether or not it dials, and one for each face
    // besides (`FacePeers::sets`).
    let Some(chains) = chain_table(share, beside.saturating_add(1)) else {
        return Err(ArenaRefused::TooLarge);
    };
    Ok(LinkBuffers {
        receive,
        transmit,
        bytes,
        chains,
    })
}

/// A face's share of the session's one table of chains under `limits`: its `REASSEMBLY_CHAINS`,
/// held under the build's value, which a session lowers and never raises, so a value over it is
/// refused under its own name. However many links the face holds, as a chain is claimed from the
/// table and not from a link's own buffers.
const fn reassembly_chains(limits: &SessionLimits) -> Result<usize, ArenaRefused> {
    lent::<{ caps::REASSEMBLY_CHAINS }>(ArenaLimit::ReassemblyChains, limits.reassembly_chains())
}

/// The receive buffers and the outbound slots of `links` links under `limits`. A build that
/// listens lends pools the links share, each holding a buffer only while it holds part of a batch
/// or something it was asked to keep (`wz_runtime_coop::link_storage::PooledRx`) and a slot from
/// its grant to its send, or until a frame its stream took in part is written
/// (`wz_runtime_coop::link_storage::PooledTx`): the pool's limit, and no more than the links, as a
/// buffer no link can take is memory nothing uses. A build that only dials holds its dial and the
/// faces it attaches, and lends each link a buffer and a slot of its own.
const fn pooled_buffers(
    links: usize,
    limits: &SessionLimits,
) -> Result<(usize, usize), ArenaRefused> {
    let rx = if LINKS_SHARE_POOLS {
        least(
            tried!(lent::<{ caps::RX_POOL_BUFFERS }>(
                ArenaLimit::RxPoolBuffers,
                Quota::at_most(limits.rx_pool_buffers()),
            )),
            links,
        )
    } else {
        links
    };
    // The outbound slots bound a listening session's links in either form: lent as a pool, or,
    // where the tables take their memory on use, a count each link's own slot is sent under.
    let tx = if cfg!(feature = "listen") {
        least(
            tried!(lent::<{ caps::TX_POOL_SLOTS }>(
                ArenaLimit::TxPoolSlots,
                Quota::at_most(limits.tx_pool_slots()),
            )),
            links,
        )
    } else {
        links
    };
    Ok((rx, tx))
}

/// The length of each link's receive buffer and of each of its slots: the batch `batch` a session
/// advertises, which is the most a peer sends once the two have negotiated, held to the batch the
/// session's `limits` state (`PICO_UNICAST_BATCH_BYTES`) under the build's. A batch over either
/// is refused, as a stage after the build only lowers the memory the build fixes.
const fn link_batch(batch: u16, limits: &SessionLimits) -> Result<usize, ArenaRefused> {
    let ceiling = tried!(lent::<{ caps::PICO_UNICAST_BATCH_BYTES }>(
        ArenaLimit::PicoUnicastBatchBytes,
        Quota::at_most(limits.pico_unicast_batch_bytes()),
    ));
    let advertised = batch as usize;
    if advertised > ceiling {
        return Err(ArenaRefused::Limit {
            limit: ArenaLimit::PicoUnicastBatchBytes,
            why: UnlentRows::OverCeiling {
                value: advertised,
                ceiling,
            },
        });
    }
    Ok(advertised)
}

/// The rows of each table of the engine's record of the session's declarations, under `limits`.
const fn entity_rows(limits: &SessionLimits) -> Result<EntityRows, ArenaRefused> {
    let subscribers = tried!(lent::<{ caps::MAX_SUBSCRIPTIONS }>(
        ArenaLimit::MaxSubscriptions,
        limits.max_subscriptions(),
    ));
    let queryables = if build_keeps(EntityKind::Queryable) {
        tried!(lent::<{ caps::MAX_QUERYABLES }>(
            ArenaLimit::MaxQueryables,
            limits.max_queryables()
        ))
    } else {
        0
    };
    let tokens = if build_keeps(EntityKind::Token) {
        tried!(lent::<{ caps::MAX_LOCAL_TOKENS }>(
            ArenaLimit::MaxLocalTokens,
            limits.max_local_tokens()
        ))
    } else {
        0
    };
    let liveliness_subscribers = if build_keeps(EntityKind::LivelinessSubscriber) {
        tried!(lent::<{ caps::MAX_LIVELINESS_SUBSCRIPTIONS }>(
            ArenaLimit::MaxLivelinessSubscriptions,
            limits.max_liveliness_subscriptions(),
        ))
    } else {
        0
    };
    let keyexprs = tried!(lent::<{ caps::MAX_DECLARED_KEYEXPRS }>(
        ArenaLimit::MaxDeclaredKeyexprs,
        limits.max_declared_keyexprs(),
    ));
    let publishers = tried!(lent::<{ caps::MAX_PUBLISHERS }>(
        ArenaLimit::MaxPublishers,
        limits.max_publishers()
    ));
    let queriers = tried!(lent::<{ caps::MAX_QUERIERS }>(
        ArenaLimit::MaxQueriers,
        limits.max_queriers()
    ));
    let matching_listeners = tried!(lent::<{ caps::MAX_MATCHING_LISTENERS }>(
        ArenaLimit::MaxMatchingListeners,
        limits.max_matching_listeners(),
    ));
    // As many as the session's table of pending gets holds rows of each (`GetTables`): a get the
    // ABI holds pending takes one row of it, so no more are pending at once.
    let pending_gets = if build_keeps(EntityKind::PendingGet) {
        tried!(lent::<{ caps::MAX_PENDING_QUERIES }>(
            ArenaLimit::MaxPendingQueries,
            limits.max_pending_queries(),
        ))
    } else {
        0
    };
    let pending_liveliness_gets = if build_keeps(EntityKind::PendingLivelinessGet) {
        tried!(lent::<{ caps::MAX_PENDING_LIVELINESS_GETS }>(
            ArenaLimit::MaxPendingLivelinessGets,
            limits.max_pending_liveliness_gets(),
        ))
    } else {
        0
    };
    let decl_watches = if build_keeps(EntityKind::DeclWatch) {
        tried!(lent::<{ caps::MAX_DECL_WATCHES }>(
            ArenaLimit::MaxDeclWatches,
            limits.max_decl_watches()
        ))
    } else {
        0
    };
    let transport_events_listeners = if build_keeps(EntityKind::TransportEventsListener) {
        tried!(lent::<{ caps::MAX_TRANSPORT_EVENTS_LISTENERS }>(
            ArenaLimit::MaxTransportEventsListeners,
            limits.max_transport_events_listeners(),
        ))
    } else {
        0
    };
    let advanced_publishers = if build_keeps(EntityKind::AdvancedPublisher) {
        tried!(lent::<{ caps::MAX_ADVANCED_PUBLISHERS }>(
            ArenaLimit::MaxAdvancedPublishers,
            limits.max_advanced_publishers(),
        ))
    } else {
        0
    };
    let advanced_subscribers = if build_keeps(EntityKind::AdvancedSubscriber) {
        tried!(lent::<{ caps::MAX_ADVANCED_SUBSCRIBERS }>(
            ArenaLimit::MaxAdvancedSubscribers,
            limits.max_advanced_subscribers(),
        ))
    } else {
        0
    };
    let link_events_listeners = if build_keeps(EntityKind::LinkEventsListener) {
        tried!(lent::<{ caps::MAX_LINK_EVENTS_LISTENERS }>(
            ArenaLimit::MaxLinkEventsListeners,
            limits.max_link_events_listeners(),
        ))
    } else {
        0
    };
    Ok(EntityRows {
        kinds: [
            publishers,
            subscribers,
            queryables,
            tokens,
            liveliness_subscribers,
            queriers,
            pending_gets,
            pending_liveliness_gets,
            matching_listeners,
            decl_watches,
            transport_events_listeners,
            advanced_publishers,
            advanced_subscribers,
            link_events_listeners,
        ],
        keyexprs,
    })
}

/// The rows of each kind of what the peers of a session of `faces` faces write, under `limits`.
///
/// A session lends a pool of each kind its faces share, a session of one face among them: the
/// session's value of the kind's limit under the build's, and no more than the faces could hold
/// together, each at the bound of one peer the session resolved, and `groups` of them, the faces
/// of groups whose members' keyexprs are each their own, at `GROUP_FACE_ALIASES` aliases.
///
/// A pool names its rows by `u16`, so a count past [`MAX_POOL_ROWS`] refuses the open by the limit
/// that set it. Refused too when a limit is over the build's value.
const fn pool_rows(
    limits: &SessionLimits,
    faces: usize,
    groups: usize,
) -> Result<PeerPoolRows, ArenaRefused> {
    if !SHARES_ROWS {
        // A build whose faces keep what their peers write inline lends no pool and no span.
        return Ok(NO_POOL_ROWS);
    }
    let face_aliases = tried!(limit_rows::<{ caps::MAX_PEER_KEYEXPR_ALIASES }>(
        ALIAS_LIMITS.face,
        limits.max_peer_keyexpr_aliases(),
    ));
    Ok(PeerPoolRows {
        aliases: tried!(rows_within(
            faces_aliases(faces, groups, face_aliases.1),
            faces,
            face_aliases,
            tried!(limit_rows::<{ caps::SESSION_MAX_PEER_KEYEXPR_ALIASES }>(
                ALIAS_LIMITS.session,
                limits.session_max_peer_keyexpr_aliases(),
            )),
        )),
        remote_decls: tried!(kind_rows(
            faces,
            tried!(limit_rows::<{ caps::MAX_REMOTE_DECLS }>(
                DECL_LIMITS.face,
                limits.max_remote_decls()
            )),
            tried!(limit_rows::<{ caps::SESSION_MAX_REMOTE_DECLS }>(
                DECL_LIMITS.session,
                limits.session_max_remote_decls(),
            )),
        )),
        interests: tried!(kind_rows(
            faces,
            tried!(limit_rows::<{ caps::MAX_INBOUND_SUB_INTERESTS }>(
                INTEREST_LIMITS.face,
                limits.max_inbound_sub_interests(),
            )),
            tried!(limit_rows::<{ caps::SESSION_MAX_INBOUND_SUB_INTERESTS }>(
                INTEREST_LIMITS.session,
                limits.session_max_inbound_sub_interests(),
            )),
        )),
    })
}

/// The limit `limit` and the rows [`lent`] gives its value under `CEILING`, as [`kind_rows`]
/// takes each of its two.
#[inline]
const fn limit_rows<const CEILING: usize>(
    limit: ArenaLimit,
    value: Quota,
) -> Result<(ArenaLimit, usize), ArenaRefused> {
    Ok((limit, tried!(lent::<CEILING>(limit, value))))
}

/// The two limits that bound one kind of what the peers of a session write, by id: one face's, and
/// all the faces' together.
struct PoolLimit {
    face: ArenaLimit,
    session: ArenaLimit,
}

/// The limits of the peers' keyexpr aliases.
const ALIAS_LIMITS: PoolLimit = PoolLimit {
    face: ArenaLimit::MaxPeerKeyexprAliases,
    session: ArenaLimit::SessionMaxPeerKeyexprAliases,
};

/// The aliases the face of a group holds where each member's keyexprs are its own
/// (`multicast-declarations`): `MAX_MEMBER_KEYEXPRS` for each of the `MAX_GROUP_MEMBERS` members, so
/// the session's pool reserves at its open what every member may declare and none runs out after.
#[cfg(feature = "multicast-declarations")]
pub(crate) const GROUP_FACE_ALIASES: usize =
    caps::MAX_GROUP_MEMBERS.saturating_mul(caps::MAX_MEMBER_KEYEXPRS);

/// The groups of a session that joins `groups` whose faces hold `GROUP_FACE_ALIASES`: each one a
/// task cell holds, as [`PlanShape::faces`] counts them, in a build whose members' keyexprs are their own,
/// and none in another.
const fn member_alias_groups(groups: usize) -> usize {
    if cfg!(feature = "multicast-declarations") {
        least(groups, caps::MAX_TASKS)
    } else {
        0
    }
}

/// The aliases `faces` faces hold together at most, `face` each, `groups` of them a group's
/// `GROUP_FACE_ALIASES` instead.
pub(crate) const fn faces_aliases(faces: usize, groups: usize, face: usize) -> usize {
    #[cfg(feature = "multicast-declarations")]
    {
        face.saturating_mul(faces.saturating_sub(groups))
            .saturating_add(GROUP_FACE_ALIASES.saturating_mul(groups))
    }
    #[cfg(not(feature = "multicast-declarations"))]
    {
        let _ = groups;
        face.saturating_mul(faces)
    }
}

/// The limits of the peers' declarations of one kind.
const DECL_LIMITS: PoolLimit = PoolLimit {
    face: ArenaLimit::MaxRemoteDecls,
    session: ArenaLimit::SessionMaxRemoteDecls,
};

/// The limits of the peers' subscriber interests.
const INTEREST_LIMITS: PoolLimit = PoolLimit {
    face: ArenaLimit::MaxInboundSubInterests,
    session: ArenaLimit::SessionMaxInboundSubInterests,
};

/// The rows of one kind of what the peers of a session of `faces` faces write: the fewer of the
/// session's limit and the faces' bounds together, `face` and `session` each a limit's id and the
/// value the open resolved of it. Refused, by the id of the limit that set the count, past the
/// most rows a pool names ([`MAX_POOL_ROWS`]): a session's limit for a session of many
/// faces, the face's for one of one face, unless the session's is the lower.
pub(crate) const fn kind_rows(
    faces: usize,
    face: (ArenaLimit, usize),
    session: (ArenaLimit, usize),
) -> Result<usize, ArenaRefused> {
    rows_within(face.1.saturating_mul(faces), faces, face, session)
}

/// [`kind_rows`] of `faces` faces that hold `all` rows together at most.
const fn rows_within(
    all: usize,
    faces: usize,
    face: (ArenaLimit, usize),
    session: (ArenaLimit, usize),
) -> Result<usize, ArenaRefused> {
    let (limit, rows) = if session.1 < all {
        session
    } else if faces > 1 {
        (session.0, all)
    } else {
        (face.0, all)
    };
    if rows > MAX_POOL_ROWS {
        return Err(ArenaRefused::Limit {
            limit,
            why: UnlentRows::OverCeiling {
                value: rows,
                ceiling: MAX_POOL_ROWS,
            },
        });
    }
    Ok(rows)
}

/// The rows of each table of what one face's peer is owed, under `limits`.
///
/// The face's reply stage is lent no row. This engine's queryable answers outside the session's
/// lock into a stage of its own, held to the same limits (the engine's `answer`): the sink it
/// registers copies the query out and leaves the responder the dispatch hands it over the face's
/// stage unwritten, so rows lent there would be memory nothing reads. A reply staged there anyway
/// is refused and counted as one past a full stage is. The reply limits are still held to the
/// build's here, so a value over it refuses the open by its name as before.
const fn peer_rows(limits: &SessionLimits) -> Result<PeerRows, ArenaRefused> {
    if cfg!(feature = "queryable") {
        tried!(lent::<{ caps::MAX_PENDING_REPLIES }>(
            ArenaLimit::MaxPendingReplies,
            limits.max_pending_replies(),
        ));
        tried!(lent::<{ caps::MAX_REPLY_PAYLOAD_BYTES }>(
            ArenaLimit::MaxReplyPayloadBytes,
            limits.max_reply_payload_bytes(),
        ));
    }
    Ok(PeerRows {
        pending_declares: tried!(lent::<{ caps::MAX_PENDING_DECLARES }>(
            ArenaLimit::MaxPendingDeclares,
            limits.max_pending_declares(),
        )),
        replies: 0,
        reply_bytes: 0,
        finals: if cfg!(feature = "queryable") {
            tried!(lent::<{ caps::MAX_PENDING_FINALS }>(
                ArenaLimit::MaxPendingFinals,
                limits.max_pending_finals(),
            ))
        } else {
            0
        },
    })
}

/// The faces besides the dial role's that `limits` admit: the session's `MAX_FACES`, under the
/// build's. What an ABI states as [`CoopConfig::max_faces`] for a session that takes faces besides
/// its dial, which [`ArenaPlan::of`] holds the config to. Refused when the session's value is over
/// the build's. None in a build that takes no face beside its dial role's (`TAKES_FACES`),
/// whatever the session's value: such a session holds its dial role's face alone, so a config that
/// states one more is refused by the limit's name rather than lent places no face can take.
pub const fn admitted_faces(limits: &SessionLimits) -> Result<usize, ArenaRefused> {
    if !TAKES_FACES {
        return Ok(0);
    }
    lent::<{ caps::MAX_FACES }>(ArenaLimit::MaxFaces, limits.max_faces())
}

/// Whether the build takes faces beside its dial role's: the links a listener accepts and the
/// faces it attaches (`listen`), and the groups it joins (`group`). A build of neither holds
/// its dial role's face alone, in a table of one place (`wz_runtime_coop::faces::OneRow`).
pub(crate) const TAKES_FACES: bool = cfg!(any(feature = "listen", feature = "group"));

/// The faces of the face table's `sets` places that are read where they lie, each with a read
/// slot, a send place and a share of the chain buffers of its own (`crate::engine::direct`):
/// every place where the session listens, whose ports' connections and attaches take the places
/// past the dial role's, and the dial role's alone otherwise. A group's session stages its chains
/// itself, so its place is lent no share, its row of the read slots' table
/// (`ArenaPlan::lay_direct_faces`) holding that session. Where the links are tasks (`wz_round`)
/// they stage into the session's one Router, which reads them all.
const fn read_faces(sets: usize) -> usize {
    if cfg!(feature = "listen") && !cfg!(wz_round) {
        sets
    } else {
        1
    }
}

/// The buffers of the session's one table of chains: `share` for each face read where it lies
/// among the face table's `sets` places (`read_faces`), so the chains of one face never take
/// another's buffers. `None` past the address space. The one reckoning of the plan's table and of
/// a report's (`link_buffers`).
const fn chain_table(share: usize, sets: usize) -> Option<usize> {
    share.checked_mul(read_faces(sets))
}

/// The most chains one face's Router holds open at once where its share of the session's one
/// table is `share` buffers: the share, up to the chains a Router stages at once
/// (`LENT_CHAINS`). The build's share is one more than those, for the rejoined message a face's
/// read keeps out of the table while it reads it where it lies (`SESSION_CHAIN_BUFFERS` of
/// `wz_runtime_coop::reassembly_rx`); a share a session lowers bounds the chains themselves, so
/// a session that states one rejoins one chain at a time.
const fn face_chains(share: usize) -> usize {
    least(share, LENT_CHAINS)
}

/// The inbound links in their handshake at once that `limits` admit: the session's
/// `MAX_ACCEPT_PENDING`, under the build's. What an ABI states as
/// [`CoopConfig::accept_pending`], which [`ArenaPlan::of`] holds the config of a session that
/// listens to. Refused when the session's value is over the build's.
pub const fn admitted_handshakes(limits: &SessionLimits) -> Result<usize, ArenaRefused> {
    lent::<{ caps::MAX_ACCEPT_PENDING }>(ArenaLimit::MaxAcceptPending, limits.max_accept_pending())
}

/// `asked`, what a session's config states of the limit `limit`, held to `admitted`, the session's
/// value of it under the build's: a config over it is refused, as a stage after the build only
/// lowers the memory the build fixes.
const fn hold(limit: ArenaLimit, asked: usize, admitted: usize) -> Result<(), ArenaRefused> {
    if asked > admitted {
        return Err(ArenaRefused::Limit {
            limit,
            why: UnlentRows::OverCeiling {
                value: asked,
                ceiling: admitted,
            },
        });
    }
    Ok(())
}

/// [`hold`] under `CEILING`, the build's value of the limit: the most rows the build sizes the
/// table for, where no session's value of it is in reach, a const of the caller's as a ceiling of
/// storage is ([`lent`]).
const fn hold_under<const CEILING: usize>(
    limit: ArenaLimit,
    asked: usize,
) -> Result<(), ArenaRefused> {
    hold(limit, asked, CEILING)
}

/// Whether a session `config` opens gives its dial role's face a link: it does when it lists an
/// endpoint to dial, and when it lists none and has neither a port to listen on nor a group to
/// join, whose open then fails for want of an endpoint (`CoopEngine::open_links`, which asks
/// this). A session that only listens or only joins groups never dials from that face: a face it
/// attaches later is one of `max_faces`.
pub(crate) fn dials(config: &CoopConfig<impl EndpointList>) -> bool {
    dials_of(
        config.endpoints.count(),
        config.listen.count(),
        config.groups.len(),
    )
}

/// [`dials`] of a session by its counts: the endpoints it dials, those it listens on and the
/// groups it joins, which an open session reads from its endpoint texts once the config's are
/// gone.
pub(crate) const fn dials_of(endpoints: usize, listens: usize, groups: usize) -> bool {
    !(endpoints == 0 && (listens > 0 || groups > 0))
}

/// The most faces a session's plan counts ([`PlanShape::faces`]), and so the most sets of face tables
/// its arena lends: the dial role's, each face the build admits besides it (`MAX_FACES`), and in
/// a build that joins groups one for each group the session's task cells hold (`MAX_TASKS`). A
/// session that dials nothing counts no dial face but is lent a set of no rows for it
/// ([`FacePeers::sets`]), so the bound is the same.
pub(crate) const MAX_FACE_SETS: usize = 1 + caps::MAX_FACES + GROUP_FACES;

/// The words of a set of the places of a session's rooms, a bit for each face a session holds at
/// most ([`MAX_FACE_SETS`]).
pub(crate) const FACE_SLOT_WORDS: usize = MAX_FACE_SETS.div_ceil(u64::BITS as usize);

/// The faces a droppable publish that found the session held was dropped on.
pub(crate) type DroppedOn = wz_session_core::handed::FaceSlots<FACE_SLOT_WORDS>;

/// The publishes a session keeps for the faces they were not dropped on, of the storage of the
/// session's state (`crate::StatePolicy`): lent from its arena, or taken on use.
#[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
pub(crate) type HandedTable =
    wz_session_core::handed::HandedLegs<FACE_SLOT_WORDS, crate::StatePolicy>;

/// One publish a session keeps for its other faces, in a row its arena lends.
#[cfg(all(wz_round, any(feature = "listen", feature = "group"), not(wz_on_use)))]
pub(crate) type Handed = wz_session_core::handed::HandedLeg<FACE_SLOT_WORDS>;

/// The groups a session's plan counts at most: as many as its task cells hold in a build that
/// joins groups, none in one that does not.
pub(crate) const GROUP_FACES: usize = if cfg!(feature = "group") {
    caps::MAX_TASKS
} else {
    0
};

/// The links a session `config` opens may hold at once, whose buffers its open reserves: the dial
/// role's when it dials (the endpoints it lists, or none with neither a port nor a group), as many
/// besides as `max_faces` admits (each a link it attaches or accepts), and for a listener as many
/// in their handshake as `accept_pending` admits. `None` past the address space. The one count
/// of them: the plan's link rows are sized by it, and an ABI that reports the session's memory
/// reads it here. A link in its handshake past the faces holds buffers only, to be taken off its
/// port and closed; the runtime's task cells are reserved for the faces (`engine::RuntimeTables`).
pub fn links_of(config: &CoopConfig<impl EndpointList>) -> Option<usize> {
    links_for(
        dials(config),
        config.max_faces,
        config.listen.count(),
        config.accept_pending,
    )
}

/// [`links_of`] of a session by its numbers: whether it dials, the faces it admits besides, the
/// endpoints it listens on and the handshakes it admits at once while it listens.
const fn links_for(
    dials: bool,
    max_faces: usize,
    listens: usize,
    accept_pending: usize,
) -> Option<usize> {
    let handshakes = if listens == 0 { 0 } else { accept_pending };
    match (dials as usize).checked_add(max_faces) {
        Some(faces) => faces.checked_add(handshakes),
        None => None,
    }
}

/// The numbers of a session's config its arena is laid out by ([`ArenaPlan::lay_out`]): read
/// from the config at an open ([`Self::of`]), or stated as constants by a build that knows them
/// ([`Self::dial_only`]), whose plan is then laid out when the build is compiled
/// ([`ArenaPlan::planned`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanShape {
    /// The endpoints the session dials (at most `MAX_STATIC_CONNECT`).
    pub dials: usize,
    /// The endpoints it listens on (at most `MAX_ADMIN_LOCATORS`).
    pub listens: usize,
    /// How many of those are `udp/` ones, each a udp port the stack binds, which read into the
    /// datagram slots the arena lends (`UDP_PORT_SLOTS`): a session that listens on `tcp/` alone
    /// binds no port and is lent none. Only a build with the udp listener (`udp-listen`) binds
    /// one.
    #[cfg(feature = "udp-listen")]
    pub udp_listens: usize,
    /// The multicast groups it joins.
    pub groups: usize,
    /// The faces it admits besides the dial role's ([`CoopConfig::max_faces`]).
    pub max_faces: usize,
    /// The inbound links in their handshake at once ([`CoopConfig::accept_pending`]).
    pub accept_pending: usize,
    /// The batch it advertises ([`CoopConfig::batch_size`]).
    pub batch: u16,
    /// The largest batch a group it joins sends, `0` for none.
    #[cfg(feature = "group")]
    pub group_batch: usize,
    /// Whether its policy keeps a publish that found the session held for the faces it was not
    /// dropped on (`held-faces`), which a place of the arena then holds.
    #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
    pub keeps_handed: bool,
}

impl PlanShape {
    /// The numbers of `config`, under the policy its open resolves.
    pub fn of<E: EndpointList>(config: &CoopConfig<E>) -> Self {
        Self {
            dials: config.endpoints.count(),
            listens: config.listen.count(),
            #[cfg(feature = "udp-listen")]
            udp_listens: config.listen.udp(),
            groups: config.groups.len(),
            max_faces: config.max_faces,
            accept_pending: config.accept_pending,
            batch: config.batch_size,
            #[cfg(feature = "group")]
            group_batch: config
                .groups
                .iter()
                .map(|join| usize::from(join.profile.batch_size))
                .max()
                .unwrap_or(0),
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            keeps_handed: keeps_handed(&crate::engine::resolve_policy(config)),
        }
    }

    /// A session that dials `dials` endpoints, advertises `batch`, listens on nothing, joins no
    /// group and admits no face besides its dial, under `policy`: what a client of an ABI holds.
    /// The policy is the creator's, as [`Self::of`] takes the one its open resolves; a build that
    /// states no policy hands the build's.
    pub const fn dial_only(
        dials: usize,
        batch: u16,
        policy: &wz_session_core::policy::SessionPolicy,
    ) -> Self {
        #[cfg(not(all(wz_round, any(feature = "listen", feature = "group"))))]
        let _ = policy;
        Self {
            dials,
            listens: 0,
            #[cfg(feature = "udp-listen")]
            udp_listens: 0,
            groups: 0,
            max_faces: 0,
            accept_pending: 0,
            batch,
            #[cfg(feature = "group")]
            group_batch: 0,
            #[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
            keeps_handed: keeps_handed(policy),
        }
    }

    /// A session that listens on one stream endpoint, admitting `max_faces` faces besides its dial
    /// role's and `accept_pending` handshakes at once, and dials `dials` endpoints, advertising
    /// `batch`, joining no group, under `policy`: what a peer of an ABI that listens holds.
    /// [`Self::over_udp`] makes the endpoint a `udp/` one.
    pub const fn listening(
        dials: usize,
        max_faces: usize,
        accept_pending: usize,
        batch: u16,
        policy: &wz_session_core::policy::SessionPolicy,
    ) -> Self {
        Self {
            listens: 1,
            max_faces,
            accept_pending,
            ..Self::dial_only(dials, batch, policy)
        }
    }

    /// This session with every endpoint it listens on a `udp/` one, each a port the stack binds.
    #[cfg(feature = "udp-listen")]
    pub const fn over_udp(self) -> Self {
        Self {
            udp_listens: self.listens,
            ..self
        }
    }

    /// A session that joins one group whose largest batch is `group_batch`, advertising `batch`,
    /// dialling and listening on nothing and admitting no face besides the group's, under
    /// `policy`: what a member of a group of an ABI holds.
    #[cfg(feature = "group")]
    pub const fn joining(
        batch: u16,
        group_batch: usize,
        policy: &wz_session_core::policy::SessionPolicy,
    ) -> Self {
        Self {
            groups: 1,
            group_batch,
            ..Self::dial_only(0, batch, policy)
        }
    }

    /// Whether the session gives its dial role's face a link ([`dials`]).
    const fn dial_role(&self) -> bool {
        dials_of(self.dials, self.listens, self.groups)
    }

    /// The faces the session may hold at once: the dial role's when it dials, as many besides as
    /// `max_faces` admits, a link still in its handshake among them, and one for each group it
    /// joins. A group past the task cells has no task to join it on, and the open refuses it at
    /// its join (`OpenError::NoTask`), as a build without `group` refuses any by name, so neither
    /// is counted. `None` past the address space.
    const fn faces(&self) -> Option<usize> {
        let groups = if cfg!(feature = "group") {
            least(self.groups, caps::MAX_TASKS)
        } else {
            0
        };
        match (self.dial_role() as usize).checked_add(self.max_faces) {
            Some(faces) => faces.checked_add(groups),
            None => None,
        }
    }

    /// The links the session may hold at once ([`links_of`]).
    const fn links(&self) -> Option<usize> {
        links_for(
            self.dial_role(),
            self.max_faces,
            self.listens,
            self.accept_pending,
        )
    }
}

/// Whether `policy` keeps a publish that found the session held for the faces it was not dropped
/// on.
#[cfg(all(wz_round, any(feature = "listen", feature = "group")))]
const fn keeps_handed(policy: &wz_session_core::policy::SessionPolicy) -> bool {
    matches!(policy.held_publish_drop(), HeldPublishDrop::HeldFaces)
}

/// A row of a plan not laid out: what a plan holds past the rows it laid out.
#[cfg(any(feature = "runtime-plan", test))]
const UNLAID_ROW: ArenaRow = ArenaRow {
    name: ArenaPart::EndpointTexts,
    count: 0,
    entry_bytes: 0,
};

/// The cells of no link: a plan holds none until it is told the links' ([`ArenaPlan::holding_cells`]).
const NO_CELLS: LinkCells<usize> = LinkCells {
    driver: 0,
    gate: 0,
    actions: 0,
};

/// What a face's peer is owed, no row of it: a plan's before it is laid out, or after a refusal.
const NO_PEER_ROWS: PeerRows = PeerRows {
    pending_declares: 0,
    replies: 0,
    reply_bytes: 0,
    finals: 0,
};

/// What the peers write, no row of it: a build whose faces keep it inline, or a refused plan.
const NO_POOL_ROWS: PeerPoolRows = PeerPoolRows {
    aliases: 0,
    remote_decls: 0,
    interests: 0,
};

/// Where a session's arena is reserved from.
pub trait ArenaMemory: Sync {
    /// `layout.size()` bytes aligned to `layout.align()`, or `None` when there are none to give.
    /// Never asked for zero bytes.
    fn reserve(&self, layout: Layout) -> Option<NonNull<u8>>;

    /// Whether every block [`Self::reserve`] gives is zero in every byte as it is given, written
    /// by nothing: the system's fresh pages (an anonymous `mmap`, `VirtualAlloc`) or a region
    /// of `.bss` no one used before. The arena of such a memory is laid over its block as it lies
    /// (`Arena::over_zeroed`): its rows are empty as all-zero bytes, so the open writes none of
    /// them, and a page no row of the session uses is never written, nor on a host with paging
    /// resident. Any other memory's block is written where a row must read empty (the head of a
    /// region, the tables of buffers) and nowhere else. `false` unless the memory says so.
    fn reserves_zeroed(&self) -> bool {
        false
    }

    /// Give back what [`Self::reserve`] gave.
    ///
    /// # Safety
    /// `base` is what [`Self::reserve`] gave for `layout`, it is given back once, and nothing
    /// uses it after.
    unsafe fn release(&self, base: NonNull<u8>, layout: Layout);
}

/// The allocator, asked once for the whole arena and given it back when the session is let go:
/// the memory of a host library until the operating system's layer reserves it
/// (`docs/c-abi-engine-and-memory.md`, phase P4). An allocator with none to give is an answer,
/// not the end of the process. Not said to give zeroed blocks (`ArenaMemory::reserves_zeroed`):
/// a block it hands from memory given back to it before is not zero, and its zeroed allocation
/// (`calloc`) writes all of such a block where the open writes only the rows that need it.
pub struct AllocatorMemory;

impl ArenaMemory for AllocatorMemory {
    fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
        // SAFETY: the layout is not of zero bytes, which the trait's contract rules out.
        NonNull::new(unsafe { alloc::alloc::alloc(layout) })
    }

    unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
        // SAFETY: the caller's contract: the allocator gave `base` for `layout`, given back once.
        unsafe { alloc::alloc::dealloc(base.as_ptr(), layout) }
    }
}

/// An arena of `bytes` over memory of the allocator the test leaks, so it outlives every table and
/// value lent from it: what a test of the round lends from where no session's arena is at hand, in
/// every form, a session whose tables take their memory on use reserving none.
// Built where `crate::round::leaked_placed` is, the one other reader being the round's host tests.
#[cfg(all(
    test,
    wz_round,
    any(
        feature = "std",
        wz_lent,
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )
))]
pub(crate) fn leaked_arena(bytes: usize) -> &'static mut Arena {
    let layout =
        Layout::from_size_align(bytes.max(ARENA_ALIGN), ARENA_ALIGN).expect("a test's arena");
    let base = AllocatorMemory
        .reserve(layout)
        .expect("the host has the memory");
    // SAFETY: the allocator gave `layout` to this call alone, aligned as an arena's spans start
    // and at least `bytes` long; it is never given back, so it outlives everything lent from it.
    alloc::boxed::Box::leak(alloc::boxed::Box::new(unsafe { Arena::over(base, bytes) }))
}

/// The place a session's arena lends the ABI's handle of the session in
/// ([`ArenaPlan::holding`]): `bytes` bytes aligned to [`ARENA_ALIGN`], zeroed at the open, which
/// the engine never reads or writes. It stands while the engine does, so whatever the ABI keeps
/// there must not keep the engine past its own drop: the ABI moves its handle out before it lets
/// the handle go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandlePlace {
    base: NonNull<u8>,
    bytes: usize,
}

// SAFETY: a place is an address in the session's arena and its length; the engine never touches
// the bytes, and the ABI that writes them keeps its own rule for who may, so handing the address to
// another thread shares nothing.
unsafe impl Send for HandlePlace {}
// SAFETY: as for `Send`: the place itself is read only as an address.
unsafe impl Sync for HandlePlace {}

impl HandlePlace {
    /// Where the place starts, aligned to [`ARENA_ALIGN`].
    pub fn as_ptr(&self) -> NonNull<u8> {
        self.base
    }

    /// How many bytes it holds: at least the size of the layout the plan was given.
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

/// The places a session's arena lent for the ABI's entities ([`HeldPlaces`]), a table of each kind
/// it holds places of. A place is lent to the ABI by its address and given back by it, each under
/// the session's lock, which every table of the arena is reached under.
#[cfg(not(wz_on_use))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct EntityPlaces {
    cells: [Option<LentByteCells>; ENTITY_KINDS],
}

#[cfg(not(wz_on_use))]
impl EntityPlaces {
    /// No place of any kind.
    pub(crate) const NONE: Self = Self {
        cells: [None; ENTITY_KINDS],
    };

    /// The table of `kind`'s places, if the arena holds one.
    fn of(&self, kind: EntityKind) -> Option<LentByteCells> {
        self.cells.get(kind as usize).copied().flatten()
    }

    /// A free place for an entity of `kind`, or `None` when every one is lent or the arena holds
    /// none of the kind. The place is the ABI's until it gives it back ([`Self::give_back`]).
    pub(crate) fn claim(&self, kind: EntityKind) -> Option<EntityPlace> {
        let buffer = self.of(kind)?.claim()?;
        let (base, _) = buffer.raw();
        // The claim is held by the place from here and ended by `give_back`, not by the buffer's
        // drop.
        core::mem::forget(buffer);
        // SAFETY: the cell at `base` was lent for `kind` just now, and this is its one token.
        Some(unsafe { EntityPlace::lent(NonNull::new(base)?, kind) })
    }

    /// Give back `place`, or hand it back when it is no place these tables lent: one of another
    /// session, which only that session takes back.
    pub(crate) fn give_back(&self, place: EntityPlace) -> Result<(), EntityPlace> {
        // SAFETY: the place is consumed, so the claim it held ends here, once; what the ABI kept
        // at its address it let go of before it gave the place up.
        let taken = self
            .of(place.kind())
            .is_some_and(|cells| unsafe { cells.release_at(place.as_ptr()) });
        if taken {
            Ok(())
        } else {
            Err(place)
        }
    }

    /// How many places of `kind` are lent, and how many the arena holds.
    #[cfg(test)]
    pub(crate) fn counts(&self, kind: EntityKind) -> (usize, usize) {
        self.of(kind)
            .map_or((0, 0), |cells| (cells.in_use(), cells.capacity()))
    }
}

/// One kind's places where the tables take their memory on use: the bytes of each, how many the
/// session's limit of the kind admits, and how many are lent.
#[cfg(wz_on_use)]
#[derive(Debug, Default)]
struct OwnKind {
    bytes: usize,
    count: usize,
    lent: core::cell::Cell<usize>,
}

/// The ABI's places for the session's entities where the tables take their memory on use: each
/// place an allocation of its own, taken as the ABI claims it and given back with it, as many of a
/// kind at once as the session keeps rows of the kind, as the arena's table of the kind holds. A
/// place starts [`ARENA_ALIGN`] bytes into its allocation, past the address of the table that
/// lent it, so a place is taken back by the session that lent it alone. Lent and given back under
/// the session's lock, as the arena's places are; the table lies in the session's state, which
/// does not move while a place is lent.
#[cfg(wz_on_use)]
#[derive(Debug, Default)]
pub(crate) struct EntityPlaces {
    kinds: [OwnKind; ENTITY_KINDS],
}

#[cfg(wz_on_use)]
impl EntityPlaces {
    /// The places the plan names (`places`), as many of a kind as `rows` counts of it. Nothing
    /// is taken now.
    pub(crate) fn counted(places: &PlaceRows, rows: EntityRows) -> Self {
        let mut made = Self::default();
        for at in places.held.places() {
            if let (Some(kind), Some(&bytes), Some(&count)) = (
                made.kinds.get_mut(at),
                places.entity_bytes.get(at),
                rows.kinds.get(at),
            ) {
                kind.bytes = bytes;
                kind.count = count;
            }
        }
        made
    }

    /// The allocation of a place of `bytes`, with the owner's address before it.
    fn layout(bytes: usize) -> Option<Layout> {
        Layout::from_size_align(bytes.checked_add(ARENA_ALIGN)?, ARENA_ALIGN).ok()
    }

    /// The address a place's allocation records its lender by.
    fn owner(&self) -> *const Self {
        self
    }

    /// A place for an entity of `kind`, or `None` when as many as the session keeps rows of the
    /// kind are lent, the plan names no place of it, or the allocator refuses it. The place is the
    /// ABI's until it gives it back ([`Self::give_back`]).
    pub(crate) fn claim(&self, kind: EntityKind) -> Option<EntityPlace> {
        let of = self.kinds.get(kind as usize)?;
        if of.bytes == 0 || of.lent.get() >= of.count {
            return None;
        }
        let layout = Self::layout(of.bytes)?;
        // SAFETY: the layout's size is not zero, the owner's address before the place.
        let block = NonNull::new(unsafe { alloc::alloc::alloc(layout) })?;
        // SAFETY: the block is aligned to `ARENA_ALIGN`, as a pointer's alignment divides, and
        // the place starts `ARENA_ALIGN` bytes in, inside the block and aligned as it is.
        let base = unsafe {
            block.cast::<*const Self>().as_ptr().write(self.owner());
            NonNull::new_unchecked(block.as_ptr().add(ARENA_ALIGN))
        };
        // Below the count, so below `usize::MAX`.
        of.lent.set(of.lent.get().wrapping_add(1));
        // SAFETY: the place at `base` was taken for `kind` just now, and this is its one token.
        Some(unsafe { EntityPlace::lent(base, kind) })
    }

    /// Give back `place`, or hand it back when it is no place this table lent: one of another
    /// session, which only that session takes back.
    pub(crate) fn give_back(&self, place: EntityPlace) -> Result<(), EntityPlace> {
        let Some(of) = self.kinds.get(place.kind() as usize) else {
            return Err(place);
        };
        let Some(layout) = Self::layout(of.bytes) else {
            return Err(place);
        };
        // SAFETY: an `EntityPlace` is a place a session lent and holds now; one this form lent
        // starts `ARENA_ALIGN` bytes past its allocation, which records its lender first.
        let block = unsafe { place.as_ptr().as_ptr().sub(ARENA_ALIGN) };
        // SAFETY: as above: the word before the place is its lender's address.
        let owner = unsafe { block.cast::<*const Self>().read() };
        if owner != self.owner() || of.lent.get() == 0 {
            return Err(place);
        }
        // SAFETY: the block was taken by `claim` for this kind's layout, and the place is
        // consumed, so it goes back once; what the ABI kept there it let go of before.
        unsafe { alloc::alloc::dealloc(block, layout) };
        of.lent.set(of.lent.get().saturating_sub(1));
        Ok(())
    }

    /// How many places of `kind` are lent, and how many the session keeps rows for.
    #[cfg(test)]
    pub(crate) fn counts(&self, kind: EntityKind) -> (usize, usize) {
        self.kinds
            .get(kind as usize)
            .map_or((0, 0), |of| (of.lent.get(), of.count))
    }
}

/// The place of the ABI's handle of the session where the tables take their memory on use: an
/// allocation of its own of the plan's bytes, zeroed and aligned to [`ARENA_ALIGN`] as the arena's
/// place is, taken at the open and given back when the session's state is let go.
#[cfg(wz_on_use)]
#[derive(Debug)]
pub(crate) struct OwnHandle {
    place: HandlePlace,
}

#[cfg(wz_on_use)]
impl OwnHandle {
    /// A place of `bytes`, `None` for no bytes; refused when the allocator has no room for it.
    pub(crate) fn taken(bytes: usize) -> Result<Option<Self>, ArenaRefused> {
        if bytes == 0 {
            return Ok(None);
        }
        let layout =
            Layout::from_size_align(bytes, ARENA_ALIGN).map_err(|_| ArenaRefused::TooLarge)?;
        // SAFETY: the layout's size is not zero.
        let base = NonNull::new(unsafe { alloc::alloc::alloc_zeroed(layout) })
            .ok_or(ArenaRefused::NoMemory { bytes })?;
        Ok(Some(Self {
            place: HandlePlace { base, bytes },
        }))
    }

    /// The place, which stands while this does.
    pub(crate) fn place(&self) -> HandlePlace {
        self.place
    }
}

#[cfg(wz_on_use)]
impl Drop for OwnHandle {
    fn drop(&mut self) {
        let HandlePlace { base, bytes } = self.place;
        if let Ok(layout) = Layout::from_size_align(bytes, ARENA_ALIGN) {
            // SAFETY: `taken` took the block for this layout, given back once, here.
            unsafe { alloc::alloc::dealloc(base.as_ptr(), layout) };
        }
    }
}

/// The places an open claims from its arena for the session's life (`ArenaPlan::claim_handle`).
#[cfg(not(wz_on_use))]
pub(crate) struct ClaimedPlaces {
    /// The place of the ABI's handle, `None` for a plan with no place.
    pub(crate) handle: Option<HandlePlace>,
    /// The place of the ABI's one value the engine keeps, `None` for a plan with no place.
    pub(crate) abi_value: Option<HandlePlace>,
}

/// The place of `cells`, a table of one buffer of `bytes` the plan laid out, claimed for the
/// session's life; `None` for no table. Refused as an arena with no room for a table lent no
/// buffer.
#[cfg(not(wz_on_use))]
fn claimed_place(
    cells: Option<LentByteCells>,
    bytes: usize,
) -> Result<Option<HandlePlace>, ArenaRefused> {
    match cells.map(claimed) {
        None => Ok(None),
        Some(Some((base, bytes))) => Ok(Some(HandlePlace { base, bytes })),
        Some(None) => Err(ArenaRefused::Lend(LendRefused::Exhausted {
            asked: Some(bytes),
            left: 0,
        })),
    }
}

/// The one buffer of `cells`, a table of one buffer, claimed and never given back:
/// its place and length, `None` for a table lent no buffer.
#[cfg(not(wz_on_use))]
fn claimed(cells: LentByteCells) -> Option<(NonNull<u8>, usize)> {
    let buffer = cells.claim()?;
    let (base, len) = buffer.raw();
    core::mem::forget(buffer);
    Some((NonNull::new(base)?, len))
}

/// The span of a session's arena its advanced publishers' caches keep their ring in
/// ([`SessionRows::cache_bytes`]): claimed at the open for the session's life, zero as its table
/// was lent, so it holds an empty ring, and lent under the engine's lock of its own
/// (`wz_capi_port::CacheBytes`).
#[cfg(all(feature = "advanced-cache", not(wz_on_use)))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct CacheSpan {
    base: NonNull<u8>,
    len: usize,
}

// SAFETY: a span is an address in a session's arena and its length; its bytes are reached only
// through the engine's lock of the span, so handing the span to another thread shares nothing.
#[cfg(all(feature = "advanced-cache", not(wz_on_use)))]
unsafe impl Send for CacheSpan {}

#[cfg(all(feature = "advanced-cache", not(wz_on_use)))]
impl CacheSpan {
    /// The one buffer of `cells`, a table of one buffer of `bytes`, claimed and never given back.
    /// Its bytes are as the table was lent them, zero (`Arena::lend_byte_cells`), and the open
    /// claims it before anything writes it, so the claim writes none of them and a ring the caches
    /// never fill is never written. Refused as an arena with no room for a table lent no buffer.
    pub(crate) fn claimed(cells: LentByteCells, bytes: usize) -> Result<Self, ArenaRefused> {
        let (base, len) = claimed(cells).ok_or(ArenaRefused::Lend(LendRefused::Exhausted {
            asked: Some(bytes),
            left: 0,
        }))?;
        Ok(Self { base, len })
    }

    /// The span's bytes.
    ///
    /// # Safety
    /// The caller holds the span alone for as long as the bytes are borrowed, and the arena the
    /// span lies in stands that long.
    pub(crate) unsafe fn bytes<'a>(self) -> &'a mut [u8] {
        // SAFETY: the caller's; the span is `len` bytes of the arena.
        unsafe { core::slice::from_raw_parts_mut(self.base.as_ptr(), self.len) }
    }
}

/// A session's arena: the memory its open reserved by its plan, given back when the session is let
/// go. None where the tables take their memory on use: each takes its own at its first row, and
/// the open reserves the session's state alone (`crate::engine`'s `OwnBlock`).
#[cfg(not(wz_on_use))]
pub(crate) struct SessionArena {
    arena: Arena,
    base: NonNull<u8>,
    layout: Layout,
    memory: &'static dyn ArenaMemory,
    /// The count the arena's memory is kept by once a value placed in it may outlive the session
    /// (`Self::runtime_place`): the session's, which the drop gives back, and one for each such
    /// value. `None` until then, the memory given back by the drop.
    kept: Option<NonNull<Kept>>,
}

/// Where a session's engine is written at its open ([`SessionArena::engine_place`]): a place of
/// the arena lent to the engine alone, and the count of the arena's memory it takes one of. An
/// engine whose tables take their memory on use lies in an allocation of its own instead.
#[cfg(not(wz_on_use))]
#[derive(Clone, Copy)]
pub(crate) struct EnginePlace {
    pub(crate) at: NonNull<u8>,
    pub(crate) memory: NonNull<Kept>,
}

/// The count a session's arena is kept by, and what its last holder gives back: lent from the arena
/// itself, the count first, so a pointer to the count is a pointer to the whole.
#[cfg(not(wz_on_use))]
#[repr(C)]
struct ArenaKept {
    kept: Kept,
    base: NonNull<u8>,
    layout: Layout,
    memory: &'static dyn ArenaMemory,
}

/// The last holder of a session's arena let go: its memory goes back to what reserved it.
///
/// # Safety
/// `kept` is the count of an `ArenaKept` `SessionArena::keep` placed, which no holder is left of.
#[cfg(not(wz_on_use))]
unsafe fn give_arena_back(kept: NonNull<Kept>) {
    let held = kept.cast::<ArenaKept>().as_ptr();
    // SAFETY: the caller's: the count's place is read whole before the memory that holds it goes,
    // and the memory is given back once, here; every value lent from it was dropped first.
    unsafe {
        let (base, layout, memory) = ((*held).base, (*held).layout, (*held).memory);
        memory.release(base, layout);
    }
}

#[cfg(not(wz_on_use))]
impl SessionArena {
    /// Reserve the arena `plan` lays out from `memory`. Refused, having taken nothing, when the
    /// arena is past the address space or the memory has none to give.
    #[cfg(any(wz_lent, test))]
    pub(crate) fn reserve<const ROWS: usize>(
        plan: &ArenaPlan<ROWS>,
        memory: &'static dyn ArenaMemory,
    ) -> Result<Self, ArenaRefused> {
        Self::of_bytes(plan.reserved_bytes().ok_or(ArenaRefused::TooLarge)?, memory)
    }

    /// The arena `plan` lays out and, before it, a `T` of all zero bytes, reserved from `memory`
    /// as one block: the region the build lays a session's state out in and the arena of what the
    /// session's open sizes at run time take one reservation, given back whole by the arena's last
    /// holder (`Self::keep`), so the region's owner drops the `T` in place and gives back nothing.
    /// Refused as an arena alone is, having taken nothing.
    #[cfg(not(any(wz_lent, wz_on_use)))]
    pub(crate) fn reserve_after<T: ZeroEmpty>(
        plan: &ArenaPlan,
        memory: &'static dyn ArenaMemory,
    ) -> Result<(Self, NonNull<T>), ArenaRefused> {
        let bytes = plan.reserved_bytes().ok_or(ArenaRefused::TooLarge)?;
        let (arena, base) = Self::of_bytes_after(Layout::new::<T>(), bytes, memory)?;
        Ok((arena, base.cast::<T>()))
    }

    /// Reserve an arena of `bytes` from `memory`. Refused, having taken nothing, when the memory has
    /// none to give.
    #[cfg(any(wz_lent, test))]
    pub(crate) fn of_bytes(
        bytes: usize,
        memory: &'static dyn ArenaMemory,
    ) -> Result<Self, ArenaRefused> {
        Self::of_bytes_after(Layout::new::<()>(), bytes, memory).map(|(arena, _)| arena)
    }

    /// An arena of `bytes` reserved from `memory` after a head of `head`'s layout, every byte of
    /// the head zero, and where the block starts: the head's place. One body for an arena alone
    /// (a head of no bytes) and for one beside a region. A memory that gives its blocks zero
    /// ([`ArenaMemory::reserves_zeroed`]) has its block written by none of this, so its pages
    /// are written only by the rows the session uses; any other has its head written zero and its
    /// arena's tables written as they are lent. Refused, having taken nothing, when the block is
    /// past the address space or the memory has none to give.
    fn of_bytes_after(
        head: Layout,
        bytes: usize,
        memory: &'static dyn ArenaMemory,
    ) -> Result<(Self, NonNull<u8>), ArenaRefused> {
        // At least one span, so the memory is never asked for nothing.
        let (layout, offset) = Layout::from_size_align(bytes.max(ARENA_ALIGN), ARENA_ALIGN)
            .and_then(|tail| head.extend(tail))
            .map_err(|_| ArenaRefused::TooLarge)?;
        let base = memory.reserve(layout).ok_or(ArenaRefused::NoMemory {
            bytes: offset.saturating_add(bytes),
        })?;
        // SAFETY: the memory gave `layout` to this call alone, every byte of it zero where it says
        // so: the head's `head.size()` bytes at its start are inside it, and its arena starts
        // `offset` bytes in, aligned to `ARENA_ALIGN` (`Layout::extend`), at least `bytes` long,
        // used by nothing else until the block is given back (`Drop`, or the last count of
        // `Self::keep`).
        let arena = unsafe {
            let at = NonNull::new_unchecked(base.as_ptr().add(offset));
            if memory.reserves_zeroed() {
                Arena::over_zeroed(at, bytes)
            } else {
                base.as_ptr().write_bytes(0, head.size());
                Arena::over(at, bytes)
            }
        };
        Ok((
            Self {
                arena,
                base,
                layout,
                memory,
                kept: None,
            },
            base,
        ))
    }

    /// The count the arena's memory is kept by, lent from the arena on the first ask: the session
    /// holds one, given back when it lets the arena go, and each value placed in the arena that
    /// may outlive the session takes one of its own (`Self::runtime_place`, `Self::engine_place`).
    pub(crate) fn keep(&mut self) -> Result<NonNull<Kept>, LendRefused> {
        if let Some(kept) = self.kept {
            return Ok(kept);
        }
        let held = ArenaKept {
            kept: Kept::new(give_arena_back),
            base: self.base,
            layout: self.layout,
            memory: self.memory,
        };
        // The count is the arena's own, ended by its last holder and not by an owner: it has
        // nothing to drop.
        let placed = self.arena.place(held)?;
        let kept = NonNull::from(&*placed).cast::<Kept>();
        core::mem::forget(placed);
        self.kept = Some(kept);
        Ok(kept)
    }

    /// The span of `bytes` a session's runtime is placed in ([`ArenaPlan::holding_runtime`]), on
    /// the arena's alignment, and the count that keeps the arena's memory for it: the memory goes
    /// back once the session lets the arena go and the runtime's last holder lets go, whichever
    /// is last. Refused past what the arena has left.
    pub(crate) fn runtime_place(&mut self, bytes: usize) -> Result<RuntimePlace, LendRefused> {
        let (at, memory) = self.kept_span(bytes)?;
        // SAFETY: the span is `bytes` of the arena's memory, lent to the runtime alone, and the
        // memory stands while a count of `memory` is held, which the session holds until it lets
        // the arena go, after the runtime is made.
        Ok(unsafe { RuntimePlace::new(at, bytes, memory) })
    }

    /// The place of `bytes` a session's engine lies in ([`ArenaPlan::holding_engine`]), on the
    /// arena's alignment, and the count that keeps the arena's memory: the engine takes one of
    /// its own when it is written there, so the memory goes back once the engine's last holder
    /// lets go, whichever of them is last. Refused past what the arena has left.
    pub(crate) fn engine_place(&mut self, bytes: usize) -> Result<EnginePlace, LendRefused> {
        let (at, memory) = self.kept_span(bytes)?;
        Ok(EnginePlace { at, memory })
    }

    /// A span of `bytes` of the arena, on its alignment, and the count that keeps the arena's
    /// memory for what is placed there. Refused past what the arena has left. Out of line: the
    /// runtime's place and the engine's are both lent by it, and a copy in each would carry the
    /// placing of the count twice.
    #[inline(never)]
    fn kept_span(&mut self, bytes: usize) -> Result<(NonNull<u8>, NonNull<Kept>), LendRefused> {
        let memory = self.keep()?;
        let at = self.arena.lend_span(Some(bytes))?;
        Ok((at, memory))
    }

    /// The bytes reserved: the plan's.
    pub(crate) fn bytes(&self) -> usize {
        self.arena.bytes()
    }

    /// One lender of the arena's tables ([`TableLender`]): the tables of the plan are lent through
    /// it whole, a table refused leaving the ones after it rowless, and the first refusal is asked
    /// once, after them all.
    pub(crate) fn lender(&mut self) -> TableLender<'_> {
        TableLender::new(&mut self.arena)
    }

    /// The arena, to lend from: by the open, where it lends the arena more than its lender's
    /// tables, and by the tests that lend its rows.
    pub(crate) fn arena_mut(&mut self) -> &mut Arena {
        &mut self.arena
    }

    /// Whether `at` is a byte of the arena's memory.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn holds(&self, at: *const u8) -> bool {
        // The arena is the tail of the block, after a region's head where there is one, and its
        // span at least `ARENA_ALIGN` long (`Self::of_bytes_after`).
        let start =
            self.base.as_ptr() as usize + self.layout.size() - self.bytes().max(ARENA_ALIGN);
        (start..start + self.bytes()).contains(&(at as usize))
    }
}

#[cfg(not(wz_on_use))]
impl Drop for SessionArena {
    fn drop(&mut self) {
        match self.kept {
            // SAFETY: the session's count, given back once; the memory goes with the last count.
            Some(kept) => unsafe { Kept::release(kept) },
            // SAFETY: `base` is what the memory gave for `layout`, given back here once, and the
            // session that held the arena dropped every table lent from it first.
            None => unsafe { self.memory.release(self.base, self.layout) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_plan() -> ArenaPlan {
        ArenaPlan::vacant()
    }

    /// The allocator, its reservations written over with a byte that is not zero.
    #[cfg(not(any(wz_lent, wz_on_use)))]
    struct Dirty;

    /// The byte [`Dirty`] writes over what it reserves.
    #[cfg(not(any(wz_lent, wz_on_use)))]
    const DIRTY: u8 = 0xa5;

    #[cfg(not(any(wz_lent, wz_on_use)))]
    impl ArenaMemory for Dirty {
        fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
            let base = AllocatorMemory.reserve(layout)?;
            // SAFETY: the allocator gave `layout.size()` bytes at `base` to this call alone.
            unsafe { core::ptr::write_bytes(base.as_ptr(), DIRTY, layout.size()) };
            Some(base)
        }

        unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
            // SAFETY: the caller's contract: the allocator gave `base` for `layout`.
            unsafe { AllocatorMemory.release(base, layout) }
        }
    }

    /// The byte [`Marked`] and [`Plain`] write over what they reserve.
    const MARK: u8 = 0x5a;

    /// A memory that says its blocks are zero and breaks that on purpose: each is written over
    /// with [`MARK`], so a byte the arena's owner writes after the reservation is a byte that is
    /// no longer the mark. Only the raw bytes of what it gives are read, never a value laid over
    /// them.
    struct Marked;

    impl ArenaMemory for Marked {
        fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
            Plain.reserve(layout)
        }

        fn reserves_zeroed(&self) -> bool {
            true
        }

        unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
            // SAFETY: the caller's contract, handed on to the memory that reserved it.
            unsafe { Plain.release(base, layout) }
        }
    }

    /// [`Marked`]'s blocks from a memory that does not say they are zero, as the allocator's.
    struct Plain;

    impl ArenaMemory for Plain {
        fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
            let base = AllocatorMemory.reserve(layout)?;
            // SAFETY: the allocator gave `layout.size()` bytes at `base` to this call alone.
            unsafe { core::ptr::write_bytes(base.as_ptr(), MARK, layout.size()) };
            Some(base)
        }

        unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
            // SAFETY: the caller's contract: the allocator gave `base` for `layout`.
            unsafe { AllocatorMemory.release(base, layout) }
        }
    }

    /// The bytes of the block `arena` was reserved in.
    #[cfg(not(wz_on_use))]
    fn block_of(arena: &SessionArena) -> &[u8] {
        // SAFETY: the block is the arena's, `layout.size()` bytes from `base`, read while the
        // arena holds it and lends nothing.
        unsafe { core::slice::from_raw_parts(arena.base.as_ptr(), arena.layout.size()) }
    }

    /// Whether every byte of the block `arena` was reserved in is still [`MARK`].
    #[cfg(not(wz_on_use))]
    fn still_marked(arena: &SessionArena) -> bool {
        block_of(arena).iter().all(|byte| *byte == MARK)
    }

    /// The block of a region's head and its arena, from a memory that says its blocks are zero, is
    /// laid out as it lies and written by none of the reservation: every byte is as the memory
    /// gave it. The CONTROL is the same reservation from a memory that does not say so, whose head
    /// is written zero and whose arena after it is not. Turned red by a reservation that writes
    /// the block of a zeroed memory, or by one that leaves the head of any other as it lay.
    #[cfg(not(wz_on_use))]
    #[test]
    fn an_arena_of_zeroed_memory_is_written_by_none_of_its_reservation() {
        let head = Layout::new::<[u8; 41]>();
        let (arena, base) =
            SessionArena::of_bytes_after(head, 256, &Marked).expect("the memory answers");
        assert_eq!(base, arena.base, "the head is the block's start");
        assert!(still_marked(&arena), "the reservation wrote a byte");
        drop(arena);

        let (control, _) =
            SessionArena::of_bytes_after(head, 256, &Plain).expect("the allocator answers");
        let block = block_of(&control);
        assert!(
            block[..head.size()].iter().all(|byte| *byte == 0),
            "CONTROL: the head of a memory not said zero is written zero"
        );
        let arena_start = block.len() - 256_usize.max(ARENA_ALIGN);
        assert!(
            block[arena_start..].iter().all(|byte| *byte == MARK),
            "the reservation wrote the arena of a memory not said zero"
        );
    }

    /// The allocator is not said to give zeroed blocks: a block it hands from memory given back
    /// before is not zero, and its `calloc` would write all of it where the open writes only the
    /// rows that need it. Turned red by `AllocatorMemory` said zeroed.
    #[test]
    fn the_allocator_is_not_said_to_give_zeroed_blocks() {
        assert!(!AllocatorMemory.reserves_zeroed());
        assert!(Marked.reserves_zeroed(), "CONTROL: a memory can say so");
    }

    /// A session's arena over zeroed memory lends its tables of buffers as the block lies: the
    /// lend writes none of their flags or bytes, so a buffer no link claims is never written.
    /// Turned red by the arena made over its block as memory not said to be zero (`Arena::over`),
    /// whose lend writes them.
    #[cfg(not(wz_on_use))]
    #[test]
    fn a_session_arena_lends_its_buffers_without_writing_them() {
        let (mut arena, _) = SessionArena::of_bytes_after(Layout::new::<()>(), 4096, &Marked)
            .expect("the memory answers");
        let mut lend = arena.lender();
        let _cells = lend.byte_cells(1024, 3);
        lend.finish().expect("the arena holds the table");
        assert!(arena.arena.high_water() > 3 * 1024, "the table was lent");
        assert!(still_marked(&arena), "the lend wrote the table");
    }

    /// The caches' span is claimed as its table lent it and written by nothing more: bytes put in
    /// the table's one buffer before the claim are still there after it (a buffer of a fresh table
    /// is lent zero, which the claim then keeps). Turned red by a claim that writes the span over.
    #[cfg(all(feature = "advanced-cache", not(wz_on_use)))]
    #[test]
    fn the_caches_span_is_claimed_as_its_table_lent_it() {
        let mut arena = SessionArena::of_bytes(4096, &AllocatorMemory).expect("the host has it");
        let mut lend = arena.lender();
        let cells = lend.byte_cells(64, 1);
        lend.finish().expect("the arena holds the table");
        {
            let mut buffer = cells.claim().expect("the table's one buffer");
            assert!(buffer.as_mut_slice().iter().all(|b| *b == 0), "lent zero");
            buffer.as_mut_slice().fill(MARK);
        }
        let span = CacheSpan::claimed(cells, 64).expect("the buffer is free again");
        // SAFETY: the span is this test's alone, and the arena it lies in stands past its use.
        let bytes = unsafe { span.bytes() };
        assert_eq!(bytes.len(), 64, "the table's one buffer");
        assert!(bytes.iter().all(|b| *b == MARK), "the claim wrote the span");
    }

    /// A plan lays out `ARENA_ROWS` rows and refuses the one past them, keeping those it holds.
    /// Turned red by a row written past the table, or a plan settled with a row it could not hold.
    #[test]
    fn a_row_past_the_plan_is_refused_and_the_rows_it_holds_stay() {
        let mut plan = empty_plan();
        for _ in 0..ARENA_ROWS {
            plan.put(ArenaPart::EndpointTexts, 1, 8);
        }
        assert_eq!(plan.refused, None);
        plan.put(ArenaPart::KeyArena, 1, 8);
        assert_eq!(plan.rows().count(), ARENA_ROWS);
        assert_eq!(plan.settled(), Err(ArenaRefused::TooLarge));
    }

    /// The bytes a plan reserves, summed as each row is laid out, are the sum of the spans of the
    /// rows it holds, a row it refused adding none, and none past the address space once a row's
    /// span is. A region, which keeps no row, reserves by that sum alone. Turned red by a row whose
    /// span is not added, or one added that the plan refused.
    #[test]
    fn the_bytes_a_plan_reserves_are_the_spans_of_the_rows_it_holds() {
        let summed = |plan: &ArenaPlan| {
            plan.rows()
                .try_fold(0_usize, |sum, row| sum.checked_add(row.span()?))
        };
        let mut plan = empty_plan();
        assert_eq!(plan.reserved_bytes(), Some(0));
        plan.put(ArenaPart::EndpointTexts, 3, 8);
        plan.put(ArenaPart::KeyArena, 1, 1);
        assert_eq!(plan.reserved_bytes(), summed(&plan));
        assert!(plan.reserved_bytes() > Some(24), "both rows are counted");
        for _ in 2..ARENA_ROWS {
            plan.put(ArenaPart::EndpointTexts, 1, 8);
        }
        let full = plan.reserved_bytes();
        assert_eq!(full, summed(&plan));
        plan.put(ArenaPart::KeyArena, 1, 4096);
        assert_eq!(plan.reserved_bytes(), full, "a refused row adds nothing");
        let mut past = empty_plan();
        past.put(ArenaPart::KeyArena, 2, usize::MAX);
        assert_eq!(past.reserved_bytes(), None);
        past.put(ArenaPart::EndpointTexts, 1, 8);
        assert_eq!(
            past.reserved_bytes(),
            None,
            "past the address space stays past it"
        );
    }

    /// The refusal a settled plan answers is the first one met, as it came: a limit over the
    /// build's value under the limit's own name, though a row past the plan and a size past the
    /// address space come after it. Turned red by a later refusal replacing the first, or by a
    /// refusal that loses the limit it names.
    #[test]
    fn a_settled_plan_answers_the_first_refusal_with_its_limit() {
        let mut plan = empty_plan();
        assert_eq!(plan.lent(ArenaLimit::MaxFaces, Quota::at_most(9), 4), 0);
        assert_eq!(plan.sized(None), 0);
        for _ in 0..=ARENA_ROWS {
            plan.put(ArenaPart::EndpointTexts, 1, 8);
        }
        assert_eq!(
            plan.settled(),
            Err(ArenaRefused::Limit {
                limit: ArenaLimit::MaxFaces,
                why: UnlentRows::OverCeiling {
                    value: 9,
                    ceiling: 4,
                },
            })
        );
    }

    /// A kind's place lies at the kind's own index, the first kind's and the last's alike, in a
    /// constant as at run time, and a kind that keeps no place is named none. Turned red by a place
    /// laid at a neighbour's index, at none, or for a kind whose handle is its row.
    #[test]
    fn each_kinds_place_lies_at_its_own_index() {
        const PLACE: Layout = Layout::new::<[u64; 3]>();
        const LAST: HeldPlaces =
            HeldPlaces::NONE.with_entity(EntityKind::LinkEventsListener, PLACE);
        for (at, kind) in EntityKind::ALL.into_iter().enumerate() {
            let held = HeldPlaces::NONE.with_entity(kind, PLACE);
            for (index, place) in held.entities.iter().enumerate() {
                assert_eq!(
                    *place,
                    (index == at && kind.keeps_place()).then_some(PLACE),
                    "{kind:?} at {index}"
                );
            }
        }
        assert!(
            !EntityKind::Publisher.keeps_place() && EntityKind::Querier.keeps_place(),
            "CONTROL: a publisher's handle is its filter's row, a querier keeps a place"
        );
        assert_eq!(LAST.entities[ENTITY_KINDS - 1], Some(PLACE));
        assert_eq!(LAST.entities[..ENTITY_KINDS - 1], [None; ENTITY_KINDS - 1]);
    }

    /// Each kind's places are laid out under the kind's own part, as many as the rows the session
    /// keeps of that kind and as large as the layout given for it, and a kind's rows are read at
    /// its own index; a kind the build keeps no row of, or one whose handle is its row, is laid out
    /// nothing, though the ABI names a place for it. The plan holds the rows of the build's kinds alone (`ENTITY_PLACE_ROWS`),
    /// so only those are given rows. Turned red by a count read at a neighbour's index, a kind's
    /// places laid out under another kind's part, or places laid out for a kind of no row.
    #[cfg(not(wz_on_use))]
    #[test]
    fn each_kinds_places_take_its_own_rows_and_part() {
        const NAMES: [Option<&str>; ENTITY_KINDS] = [
            None,
            None,
            None,
            None,
            None,
            Some("querier places"),
            Some("pending get places"),
            Some("pending liveliness get places"),
            None,
            Some("declaration watch places"),
            Some("transport events listener places"),
            Some("advanced publisher places"),
            Some("advanced subscriber places"),
            Some("link events listener places"),
        ];
        let built = entity_rows(&SessionLimits::defaults()).expect("the build's limits");
        let mut plan = empty_plan();
        let mut held = HeldPlaces::NONE;
        for (at, kind) in EntityKind::ALL.into_iter().enumerate() {
            if built.of_kind(kind) != 0 {
                plan.session.entities.kinds[at] = at + 1;
            }
            let place = Layout::from_size_align(8 * (at + 1), 8).expect("a small layout");
            held = held.with_entity(kind, place);
        }
        plan.holding(&held).expect("the places fit");
        for (at, kind) in EntityKind::ALL.into_iter().enumerate() {
            let laid = plan
                .rows()
                .find(|row| Some(row.part()) == NAMES[at])
                .map(|row| (row.count, row.entry_bytes));
            if built.of_kind(kind) == 0 || !kind.keeps_place() {
                assert_eq!(laid, None, "{kind:?}: a kind of no row or no place");
                assert_eq!(plan.entity_bytes(kind), 0, "{kind:?}");
                continue;
            }
            assert_eq!(plan.entities().of_kind(kind), at + 1, "{kind:?}");
            assert_eq!(laid, Some((at + 1, 8 * (at + 1))), "{kind:?}");
            assert_eq!(plan.entity_bytes(kind), 8 * (at + 1), "{kind:?}");
        }
    }

    /// The places are laid out and lent for each kind named and for no other, past a run of kinds
    /// with none and up to the last kind, each table as many places as the rows the session keeps
    /// of its kind; a layout past the arena's alignment is refused though kinds with none lie
    /// before it. Turned red by a walk of the kinds that stops at the first kind with no places,
    /// never reaches the last, or lends a kind's table at a neighbour's place.
    #[cfg(not(wz_on_use))]
    #[test]
    fn the_places_of_each_kind_named_are_laid_out_and_lent_past_the_kinds_with_none() {
        const NAMED: [EntityKind; 3] = [
            EntityKind::Querier,
            EntityKind::PendingGet,
            EntityKind::LinkEventsListener,
        ];
        let place = Layout::new::<[u64; 2]>();
        let mut plan = empty_plan();
        for (at, rows) in plan.session.entities.kinds.iter_mut().enumerate() {
            *rows = at + 2;
        }
        let held = NAMED
            .into_iter()
            .fold(HeldPlaces::NONE, |held, kind| held.with_entity(kind, place));
        plan.holding(&held).expect("the places fit");
        let parts: alloc::vec::Vec<_> = plan.rows().map(ArenaRow::part).collect();
        let named = [
            "querier place flags",
            "querier places",
            "pending get place flags",
            "pending get places",
            "link events listener place flags",
            "link events listener places",
        ];
        assert_eq!(parts, named);
        let mut arena = SessionArena::reserve(&plan, &AllocatorMemory).expect("an arena");
        let mut lend = arena.lender();
        let places = plan.places().lent_from(&mut lend, plan.entities());
        assert!(places.handle.is_none());
        for (at, kind) in EntityKind::ALL.into_iter().enumerate() {
            let lent = if NAMED.contains(&kind) { at + 2 } else { 0 };
            assert_eq!(places.entities.counts(kind), (0, lent), "{kind:?}");
        }

        let wide = Layout::from_size_align(ARENA_ALIGN * 2, ARENA_ALIGN * 2).expect("a layout");
        let mut plan = empty_plan();
        plan.session.entities.kinds[EntityKind::Querier as usize] = 1;
        let held = HeldPlaces::NONE
            .with_entity(EntityKind::Querier, place)
            .with_entity(EntityKind::AdvancedSubscriber, wide);
        assert_eq!(plan.holding(&held), Err(ArenaRefused::TooLarge));
    }

    /// The ABI's handle is laid out on the plan where the plan lies, once: its flag before its
    /// place, and a second ask of the same place adds no row. Turned red by a place laid out
    /// again, or a plan the ask leaves without the place it laid.
    #[cfg(not(wz_on_use))]
    #[test]
    fn a_plan_lays_out_the_handle_it_holds_once_where_it_lies() {
        let mut plan = empty_plan();
        let place = Layout::new::<[u64; 3]>();
        plan.holding(&HeldPlaces::handle(place))
            .expect("the handle fits");
        plan.holding(&HeldPlaces::handle(place))
            .expect("held already");
        let parts: alloc::vec::Vec<_> = plan.rows().map(ArenaRow::part).collect();
        assert_eq!(parts, ["session handle flag", "session handle"]);
        assert_eq!(plan.handle_bytes(), place.size());
    }

    /// A plan lays out each table of cells once, its flags before its cells, in the order of
    /// `LinkCells::into_array`, and none for a size of `0`. Turned red by a table laid out twice,
    /// or the gate's table laid out before the driver's.
    #[test]
    fn a_plan_lays_out_each_table_of_cells_once_in_order() {
        let mut plan = empty_plan();
        plan.transport.links = 3;
        let asked = LinkCells {
            driver: 40,
            gate: 0,
            actions: 56,
        };
        plan.holding_cells(asked).expect("the cells fit");
        plan.holding_cells(asked).expect("held already");
        let parts: alloc::vec::Vec<_> = plan.rows().map(ArenaRow::part).collect();
        // Where links run as tasks the session's gate table is laid out with the actions' cells.
        let gate_table: &[&str] = if cfg!(wz_round) {
            &["link row gates"]
        } else {
            &[]
        };
        let expected: alloc::vec::Vec<&str> = [
            "link cell flags",
            "link cells",
            "link actions flags",
            "link actions",
        ]
        .into_iter()
        .chain(gate_table.iter().copied())
        .collect();
        assert_eq!(parts, expected);
        assert_eq!(plan.rows().nth(1).map(|row| row.entry_bytes), Some(40));
        assert_eq!(plan.rows().nth(1).map(|row| row.count), Some(3));
        assert_eq!(plan.rows().nth(3).map(|row| row.entry_bytes), Some(56));
        assert_eq!(plan.rows().nth(3).map(|row| row.count), Some(3));
    }

    /// The tables of cells are lent for each kind of cell the plan holds and for no other, past a
    /// kind with none and up to the last, a cell of its size for each link. Turned red by a walk
    /// of the kinds that stops at the first with none, or never reaches the actions'.
    #[cfg(not(wz_on_use))]
    #[test]
    fn the_cells_of_each_kind_held_are_lent_past_the_kinds_with_none() {
        let mut plan = empty_plan();
        plan.transport.links = 3;
        let asked = LinkCells {
            driver: 48,
            gate: 0,
            actions: 64,
        };
        plan.holding_cells(asked).expect("the cells fit");
        let mut arena = SessionArena::reserve(&plan, &AllocatorMemory).expect("an arena");
        let mut lend = arena.lender();
        let lent = plan.transport().cells_from(&mut lend).into_array();
        let held: alloc::vec::Vec<_> = lent
            .iter()
            .map(|cells| cells.as_ref().map(|cells| (cells.size(), cells.capacity())))
            .collect();
        assert_eq!(held, [Some((48, 3)), None, Some((64, 3))]);
    }

    /// Where the tables take their memory on use the plan holds the ABI's places, the handle's bytes
    /// and each kind's, and lays none out; each kind's places are counted to the rows the session
    /// keeps of it, each lent an allocation of its own aligned as a span starts, none past the
    /// count, a place given back lent again, a place another table lent refused; the handle's place
    /// is taken zeroed at the plan's bytes, none for none. Turned red by a row laid out for them
    /// (`ArenaPlan::lay_held`), a count read off another kind or limit (`EntityPlaces::counted`),
    /// a give-back that takes another table's place, or a handle's place not zeroed.
    #[cfg(wz_on_use)]
    #[test]
    fn an_on_use_plan_holds_the_abis_places_and_lends_each_of_its_own() {
        let mut plan = empty_plan();
        plan.session.entities.kinds[EntityKind::Querier as usize] = 2;
        let place = Layout::new::<[u64; 3]>();
        let held = HeldPlaces::handle(place)
            .with_entity(EntityKind::Querier, place)
            .with_entity(EntityKind::Token, place);
        plan.holding(&held).expect("the places fit");
        assert_eq!(plan.rows().count(), 0, "no row is laid out for them");
        assert_eq!(plan.handle_bytes(), place.size());
        assert_eq!(plan.entity_bytes(EntityKind::Querier), place.size());

        let places = EntityPlaces::counted(plan.places(), plan.entities());
        assert_eq!(places.counts(EntityKind::Querier), (0, 2));
        assert_eq!(places.counts(EntityKind::Token), (0, 0), "a kind of no row");
        assert!(places.claim(EntityKind::Token).is_none());
        let first = places.claim(EntityKind::Querier).expect("a place");
        let second = places.claim(EntityKind::Querier).expect("another place");
        assert!(
            places.claim(EntityKind::Querier).is_none(),
            "none past the rows"
        );
        assert_eq!(first.as_ptr().as_ptr() as usize % ARENA_ALIGN, 0);
        assert_eq!(places.counts(EntityKind::Querier), (2, 2));
        let other = EntityPlaces::counted(plan.places(), plan.entities());
        let first = other
            .give_back(first)
            .expect_err("a table takes back no place another lent");
        assert_eq!(places.give_back(first), Ok(()));
        assert_eq!(places.counts(EntityKind::Querier), (1, 2));
        let again = places
            .claim(EntityKind::Querier)
            .expect("a place given back is lent again");
        assert_eq!(places.give_back(again), Ok(()));
        assert_eq!(places.give_back(second), Ok(()));
        assert_eq!(places.counts(EntityKind::Querier), (0, 2));

        let handle = OwnHandle::taken(plan.handle_bytes())
            .expect("the allocator answers")
            .expect("a place of the plan's bytes");
        let at = handle.place();
        assert_eq!(at.bytes(), place.size());
        assert_eq!(at.as_ptr().as_ptr() as usize % ARENA_ALIGN, 0);
        // SAFETY: the place is this test's, `bytes` bytes long, and stands while `handle` does.
        let bytes = unsafe { core::slice::from_raw_parts(at.as_ptr().as_ptr(), at.bytes()) };
        assert!(bytes.iter().all(|byte| *byte == 0), "zeroed at its taking");
        assert!(OwnHandle::taken(0).expect("nothing asked").is_none());
    }

    /// A mask walks the places set in it once each, the lowest first, the first bit and the last
    /// alike, and none of an empty mask; a place past its bits adds none. Turned red by a walk
    /// that skips a place, hands one out twice, or ends before the last bit.
    #[test]
    fn a_mask_walks_each_place_set_in_it_once_in_order() {
        let held = HeldBits::default()
            .with(0)
            .with(5)
            .with(31)
            .with(5)
            .with(32);
        let walked: alloc::vec::Vec<_> = held.places().collect();
        assert_eq!(walked, [0, 5, 31]);
        assert_eq!(HeldBits::default().places().next(), None);
        assert_eq!(HeldBits::default().with(usize::MAX), HeldBits::default());
    }

    /// A plan reads the rows it laid out and none past them, in order, and two plans that laid
    /// out the same rows are equal. Turned red by a row read before it is put, or rows past the
    /// ones put read as rows.
    #[test]
    fn a_plan_reads_the_rows_it_put_and_none_past_them() {
        let mut plan = empty_plan();
        assert_eq!(plan.rows().count(), 0);
        plan.put(ArenaPart::EndpointTexts, 1, 8);
        plan.put(ArenaPart::DeliveryRecords, 2, 16);
        let parts: alloc::vec::Vec<_> = plan.rows().map(|row| (row.part(), row.count)).collect();
        assert_eq!(parts, [("endpoint texts", 1), ("delivery records", 2)]);
        assert_eq!(
            plan.reserved_bytes(),
            plan.rows()
                .try_fold(0usize, |sum, row| sum.checked_add(row.span()?))
        );
        let mut same = empty_plan();
        same.put(ArenaPart::EndpointTexts, 1, 8);
        same.put(ArenaPart::DeliveryRecords, 2, 16);
        assert_eq!(plan, same);
        same.put(ArenaPart::DeliveryKeys, 1, 8);
        assert_ne!(plan, same);
    }

    /// Two plans of the same rows differ when one kept a refusal the other did not: a plan's
    /// equality reads every part of it, not its rows alone. Turned red by an equality of the rows
    /// alone.
    #[test]
    fn plans_of_the_same_rows_differ_by_their_refusal() {
        let mut plan = empty_plan();
        plan.put(ArenaPart::EndpointTexts, 1, 8);
        let mut refused = empty_plan();
        refused.put(ArenaPart::EndpointTexts, 1, 8);
        assert_eq!(plan, refused);
        refused.refuse(ArenaRefused::TooLarge);
        assert_ne!(plan, refused);
    }

    /// A limit's name is its id as the build states it, the variant's own name in the build's
    /// case, and no two limits share one: a refusal names the limit it was refused by. Turned red
    /// by an arm that names another limit or misspells one.
    #[test]
    fn each_limit_names_its_own_id() {
        use ArenaLimit::*;
        let all = [
            MaxFaces,
            MaxStaticConnect,
            MaxAdminLocators,
            MaxAcceptPending,
            PicoFragMaxBytes,
            DeliveryLaneEvents,
            DeliveryLaneCallbacks,
            MaxKeyexprBytes,
            KeyArenaBytes,
            UdpPortSlots,
            HandedLegBytes,
            MaxDeclObservers,
            MaxPendingQueries,
            MaxPendingLivelinessGets,
            MaxPendingReplies,
            MaxPendingFinals,
            AdvancedCacheBytes,
            PicoUnicastBatchBytes,
            MaxSubscriptions,
            MaxQueryables,
            MaxLocalTokens,
            MaxLivelinessSubscriptions,
            MaxDeclaredKeyexprs,
            MaxPublishers,
            MaxQueriers,
            MaxMatchingListeners,
            MaxDeclWatches,
            MaxTransportEventsListeners,
            MaxAdvancedPublishers,
            MaxAdvancedSubscribers,
            MaxLinkEventsListeners,
            MaxPeerKeyexprAliases,
            SessionMaxPeerKeyexprAliases,
            MaxRemoteDecls,
            SessionMaxRemoteDecls,
            MaxInboundSubInterests,
            SessionMaxInboundSubInterests,
            MaxReplyPayloadBytes,
            MaxPendingDeclares,
            RxPoolBuffers,
            TxPoolSlots,
            ReassemblyChains,
            LimitsDifferFromBuild,
            ShapeDiffersFromBuild,
        ];
        let mut names = alloc::vec::Vec::new();
        for limit in all {
            let mut id = alloc::string::String::new();
            for (at, c) in alloc::format!("{limit:?}").char_indices() {
                if at > 0 && c.is_ascii_uppercase() {
                    id.push('_');
                }
                id.push(c.to_ascii_uppercase());
            }
            assert_eq!(limit.name(), id);
            names.push(limit.name());
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all.len(), "two limits share a name");
    }

    /// What `a_region_and_its_arena_are_one_reservation_given_back_whole` reserves from: the
    /// allocator, its reservations written over as [`Dirty`]'s are, counting what it gives and
    /// what it is given back.
    #[cfg(not(any(wz_lent, wz_on_use)))]
    struct OneBlock {
        reserves: core::sync::atomic::AtomicUsize,
        reserved: core::sync::atomic::AtomicUsize,
        releases: core::sync::atomic::AtomicUsize,
        released: core::sync::atomic::AtomicUsize,
    }

    #[cfg(not(any(wz_lent, wz_on_use)))]
    impl ArenaMemory for OneBlock {
        fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
            let base = Dirty.reserve(layout)?;
            self.reserves
                .fetch_add(1, core::sync::atomic::Ordering::SeqCst);
            self.reserved
                .fetch_add(layout.size(), core::sync::atomic::Ordering::SeqCst);
            Some(base)
        }

        unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
            self.releases
                .fetch_add(1, core::sync::atomic::Ordering::SeqCst);
            self.released
                .fetch_add(layout.size(), core::sync::atomic::Ordering::SeqCst);
            // SAFETY: the caller's contract, handed on to the memory that reserved it.
            unsafe { Dirty.release(base, layout) }
        }
    }

    /// A region and the arena after it are one reservation from a memory whose reservations are
    /// not zero: the region at the block's start, every byte of it zero, the arena after it of the
    /// plan's bytes, and the block given back once, whole, when the arena is let go. Turned red by
    /// a region reserved apart from its arena, by a head left as the memory wrote it, or by a
    /// release of a layout other than the one reserved.
    #[cfg(not(any(wz_lent, wz_on_use)))]
    #[test]
    fn a_region_and_its_arena_are_one_reservation_given_back_whole() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        static BLOCK: OneBlock = OneBlock {
            reserves: AtomicUsize::new(0),
            reserved: AtomicUsize::new(0),
            releases: AtomicUsize::new(0),
            released: AtomicUsize::new(0),
        };
        /// A head of an odd length, so the arena after it starts past a pad.
        struct Head([u8; 41]);
        // SAFETY: a head of zero bytes is one of zeros, which holds nothing to drop.
        unsafe impl ZeroEmpty for Head {}

        let control = Layout::new::<Head>();
        let base = Dirty.reserve(control).expect("the allocator answers");
        // SAFETY: the memory gave `control.size()` bytes at `base`, read once and given back.
        let dirty = unsafe {
            let read = core::slice::from_raw_parts(base.as_ptr(), control.size())
                .iter()
                .all(|byte| *byte == DIRTY);
            Dirty.release(base, control);
            read
        };
        assert!(dirty, "CONTROL: the memory's own reservation is not zero");

        let mut plan = ArenaPlan::vacant();
        plan.holding_runtime(64).expect("the span fits");
        let bytes = plan.reserved_bytes().expect("within the address space");
        let (arena, head) =
            SessionArena::reserve_after::<Head>(&plan, &BLOCK).expect("the host has it");
        // SAFETY: the head is the block's first bytes, which nothing else reaches.
        let zeroed = unsafe { head.as_ref() }.0.iter().all(|byte| *byte == 0);
        assert!(zeroed, "the region is zero in every byte");
        assert_eq!(arena.bytes(), bytes, "the arena holds the plan's bytes");
        let reserved = BLOCK.reserved.load(Ordering::SeqCst);
        assert!(
            reserved >= Arena::span(core::mem::size_of::<Head>()).expect("a small span") + bytes,
            "the arena lies after the region, aligned"
        );
        assert_eq!(BLOCK.reserves.load(Ordering::SeqCst), 1, "one reservation");
        drop(arena);
        assert_eq!(BLOCK.releases.load(Ordering::SeqCst), 1, "given back once");
        assert_eq!(BLOCK.released.load(Ordering::SeqCst), reserved, "whole");
    }

    /// What the arena of `an_arena_a_runtime_is_placed_in_goes_back_after_its_last_holder` is
    /// reserved from: the allocator, counting what it is given back.
    #[cfg(not(wz_on_use))]
    struct CountedReleases;

    #[cfg(not(wz_on_use))]
    static RELEASES: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

    #[cfg(not(wz_on_use))]
    impl ArenaMemory for CountedReleases {
        fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
            AllocatorMemory.reserve(layout)
        }

        unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
            RELEASES.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
            // SAFETY: the caller's contract, handed on to the allocator that reserved it.
            unsafe { AllocatorMemory.release(base, layout) }
        }
    }

    /// A clock that does not move.
    #[cfg(not(wz_on_use))]
    struct Still;

    #[cfg(not(wz_on_use))]
    impl wz_runtime_coop::ClockSource for Still {
        fn now_us(&self) -> u64 {
            0
        }
    }

    /// A plan holds the runtime's span and the arena's count once, and an arena a runtime is placed
    /// in is given back once, after both the session and the runtime's last holder let go: the
    /// session letting go first gives nothing back. Turned red by a session that gives the arena
    /// back while the runtime still lies in it, by a runtime that never gives its count back, or by
    /// a plan that lays the rows out twice. A session whose tables take their memory on use makes
    /// its runtime of the allocator, and its arena lends no span for it.
    #[cfg(not(wz_on_use))]
    #[test]
    fn an_arena_a_runtime_is_placed_in_goes_back_after_its_last_holder() {
        use wz_runtime_coop::{CoopRuntime, RuntimeForm, RuntimeRows};
        let rows = RuntimeRows {
            tasks: 2,
            task_bytes: 64,
            timers: 0,
        };
        let bytes = CoopRuntime::<Still>::placed_layout(rows, RuntimeForm::Reserved)
            .expect("a span of these rows")
            .size();
        let mut plan = ArenaPlan::vacant();
        plan.holding_runtime(bytes).expect("the span fits");
        plan.holding_runtime(bytes).expect("held already");
        assert_eq!(plan.rows().count(), 2, "the count and the span, once");
        let mut arena = SessionArena::reserve(&plan, &CountedReleases).expect("the host has it");
        let place = arena.runtime_place(bytes).expect("the plan holds the span");
        let (runtime, local) =
            CoopRuntime::placed(Still, rows, RuntimeForm::Reserved, place).expect("the span fits");
        let before = RELEASES.load(core::sync::atomic::Ordering::SeqCst);
        drop(arena);
        assert_eq!(
            RELEASES.load(core::sync::atomic::Ordering::SeqCst),
            before,
            "the runtime keeps the arena"
        );
        drop(runtime);
        assert_eq!(
            RELEASES.load(core::sync::atomic::Ordering::SeqCst),
            before,
            "the local set's owner, placed in it, keeps the arena too"
        );
        drop(local);
        assert_eq!(
            RELEASES.load(core::sync::atomic::Ordering::SeqCst),
            before + 1,
            "its last holder gives it back, once"
        );
    }
}
