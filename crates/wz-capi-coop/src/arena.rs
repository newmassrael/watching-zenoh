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
//!   face the session may hold at once, and with `local-queryable` or `liveliness-to-self` with `liveliness-get` one for
//!   those pending on the session itself, which no face holds ([`GetTables`]), and with
//!   `query` a row for the end of each get those tables hold, waiting for its delivery;
//! - one table of what a face's peer is owed for each face the session may hold at once, taken
//!   when the face comes and given back when it goes ([`FacePeers`]): the `Final`s owed to its
//!   queries (`MAX_PENDING_FINALS`, none in a build without `queryable`). Its reply stage is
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
//!   a batch or something it was asked to keep; and a transmit ring for each link, [`LINK_TX_SLOTS`]
//!   buffers of that length its frames are encoded into and written from in the order they were
//!   lent, which the link claims as it opens and no other link takes, so a peer that reads slowly
//!   fills its own ring and none of another link's; each table with the record of which buffers
//!   are free (`TransportRows::links_from`). The batch is
//!   the config's, held to the session's `PICO_UNICAST_BATCH_BYTES` under the build's; these are
//!   the rows lent when the session opens, first. Where the tables take their memory on use none
//!   of them is laid out: each link holds a receive buffer and [`LINK_TX_SLOTS`] slots of the
//!   batch of its own, made of the allocator as it opens and given back with it, as zenoh-pico's
//!   transport takes its buffers (`TransportRows::laid`);
//! - with `group`, a receive buffer for each group the session may join, of the largest batch a
//!   group it names sends, which a group claims when it is joined, lent after the links' tables (`TransportRows::group_rx_from`); where the
//!   tables take their memory on use none is laid out, each group taking its own of that length
//!   as it is joined (`HeapGroups`);
//! - with `udp-listen`, for a session that listens on a `udp/` endpoint, the slots its udp ports
//!   read their datagrams into and hold them in until the links of their peers take them
//!   (`UDP_PORT_SLOTS`, under the build's), each a link's batch long, which the ports share, lent
//!   with the ports' rows (`TransportRows::ports_from`); one that listens on `tcp/` alone
//!   binds no port and holds none. Where the tables take their memory on use none of them is laid
//!   out: the ports take rows and buffers of the heap counted to the same (`HeapPorts`);
//! - the buffers the links of the session stage the chains of their fragmented messages in, one
//!   pool for the session of its `REASSEMBLY_CHAINS` (under the build's), and no more than its
//!   links and groups claim at once, as each claimant declares (`chains_claimed`): a link's own
//!   buffers one for each reliability, a Router its slots and the rejoined message the read hands
//!   out where its chain lay (`SESSION_CHAIN_BUFFERS` of `wz_runtime_coop::reassembly_rx`, the
//!   default). Each face's Router claims from the pool and holds at most
//!   `face_chains` open at once, so one face never takes the whole of it. A reliable first
//!   fragment that finds none free is left unread where its link keeps it until a buffer is
//!   given back (`wz_session_core::drive`, `DatagramPath::FragmentHeld`); a best-effort one is
//!   refused and counted (`LentStaging::refused` of `wz_session_core::chain_staging`) and its
//!   message dropped, the link kept either way. Each buffer is claimed when a chain's first
//!   fragment arrives and given back when the chain ends, times out or the read lets its message
//!   go, and when its face's link is lost; each as long as the
//!   largest message the session rejoins (`PICO_FRAG_MAX_BYTES`, under the build's, which a
//!   chain past it is ended at, as pico ends one), with the record of which are free
//!   (`TransportRows::laid`), lent with the links' tables. Where the tables take their
//!   memory on use none is laid out: each chain takes a buffer of its own of that length at its
//!   first fragment, counted against a table of the same count, which a kept message holds its
//!   buffer out of as it holds a lent cell, a face's chains open at once held to the same
//!   `face_chains`, and a buffer the allocator refuses is refused and counted as one the table had
//!   none free for (`OwnStaging` of `wz_session_core::chain_staging`);
//! - with `listen` or `group`, the places of the droppable publishes the session keeps for the
//!   faces they were not dropped on while a send holds it (`HANDED_LEG_BYTES`, under the build's),
//!   each a link's batch long, with their record and a row beside each for the rest of the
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
//! - with [`ArenaPlan::holding_places`], last, the tables the ABI keeps of its own (its handle of
//!   the session, its objects of the session's entities: [`wz_capi_port::AbiPlaces`]), each a
//!   place for the session or one for each row the session keeps of a kind, so what the ABI holds
//!   of a session is reserved with the session, sized by the session's own limits, and takes no
//!   memory of its own.
//!
//! A table's entry is the registry's own `ROW_BYTES` as the lent policy lays the row out
//! ([`wz_session_core::bounded::Lent`]), and its count the value of its limit the open resolved,
//! under the build's value ([`Quota::lent_under`]): a stage after the build chooses within the
//! memory the build fixes and never adds to it, so a value over the build's refuses the open.
//!
//! A session holds the dial role's face, a face for each group it joins and as many faces besides
//! as `max_faces` admits, each a link it attaches or accepts, one still in its handshake among them
//! (`AddedFaces::take_face` counts it against `max_faces`): the plan lends a set of a face's tables for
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
use core::ffi::CStr;
use core::ptr::NonNull;

#[cfg(not(wz_on_use))]
use wz_runtime_coop::faces::EndpointRow;
use wz_runtime_coop::faces::EndpointTexts;
#[cfg(all(feature = "group", wz_on_use))]
use wz_runtime_coop::group_transport::HeapGroups;
#[cfg(any(feature = "group", wz_on_use, wz_link_pipeline))]
use wz_runtime_coop::link_cells::CountKind;
#[cfg(all(wz_on_use, not(wz_link_pipeline)))]
use wz_runtime_coop::link_storage::HeapBuffers;
#[cfg(wz_link_pipeline)]
use wz_runtime_coop::link_storage::PipelineBuffers;
#[cfg(any(wz_on_use, feature = "grow-with-peers"))]
use wz_runtime_coop::reassembly_rx::HeapChains;
#[cfg(all(not(wz_on_use), not(feature = "grow-with-peers")))]
use wz_runtime_coop::reassembly_rx::LentChainTable;
use wz_runtime_coop::reassembly_rx::LENT_CHAINS;
#[cfg(all(feature = "udp-listen", wz_on_use))]
use wz_runtime_coop::udp_link::HeapPorts;
#[cfg(all(feature = "udp-listen", not(wz_on_use)))]
use wz_runtime_coop::udp_link::{LentPorts, PortPeerRow, PortRows, QueuedDatagram};
#[cfg(not(wz_on_use))]
use wz_runtime_coop::RuntimePlace;
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::Laid;
use wz_session_core::bounded::{Arena, At, LendRefused, ARENA_ALIGN};
#[cfg(any(wz_on_use, feature = "grow-with-peers"))]
use wz_session_core::byte_cells::HeapByteCells;
use wz_session_core::byte_cells::LentByteCells;

// A table's record takes whole spans of the arena, so its two rows take the one span the arena
// lends the table.
const _: () = assert!(LentByteCells::RECORD_BYTES % ARENA_ALIGN == 0);
#[cfg(feature = "commit-rows")]
use wz_heap::late_commit::CommitDoor;
#[cfg(not(wz_on_use))]
use wz_runtime_coop::kept::KeptHold;
#[cfg(all(feature = "app-transport", not(wz_on_use)))]
use wz_runtime_coop::session_drive::LentRows;
#[cfg(all(feature = "app-transport", not(wz_on_use)))]
use wz_session_core::app_link_table::LentQueues;
#[cfg(feature = "app-transport")]
use wz_session_core::app_link_table::LinkQueueMemory;
#[cfg(wz_links_lent)]
use wz_session_core::byte_cells::{CountedByteCells, CELL_HEAD};
use wz_session_core::caps;
use wz_session_core::handshake_bound::HANDSHAKE_MESSAGE_MAX_BYTES;
use wz_session_core::limit_binding::{Quota, UnlentRows};
use wz_session_core::limits::SessionLimits;
#[cfg(wz_links_lent)]
use wz_session_core::link::records::{LinkRecords, LinkRows};
use wz_session_core::link::UDP_LINK_MTU;
use wz_session_core::peer_tables::{PeerPoolRows, PeerRows, KEEPS_INTEREST_ROWS, SHARES_ROWS};
use wz_session_core::policy::HeldPublishDrop;
use wz_session_core::policy_binding::PolicyValue;
use wz_session_core::row_pool::MAX_POOL_ROWS;
use wz_session_core::session_tables::TableRows;
use wz_session_core::slot_observer::RequesterRows;

#[cfg(wz_gossip_rows)]
use crate::engine::gossip::held as gossip_rows;
use crate::engine::ChainSource;
use crate::form::SessionLock;
#[cfg(not(wz_on_use))]
use crate::image::ImageTail;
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

/// The more of `a` and `b`, where a const fn reads it.
const fn most(a: usize, b: usize) -> usize {
    if a > b {
        a
    } else {
        b
    }
}

/// The text of a name of this module's, each of them ASCII.
const fn text_of(name: &'static CStr) -> &'static str {
    match name.to_str() {
        Ok(text) => text,
        Err(_) => "",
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

    /// The row of the record of a table whose entries this row is ([`ArenaPart::record`]): the one
    /// span ahead of them, none of it for a table of no entry. `None` for a row of anything else.
    #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
    pub(crate) const fn record(&self) -> Option<Self> {
        match self.name.record() {
            Some(name) => Some(Self {
                name,
                count: (self.count != 0) as usize,
                entry_bytes: LentByteCells::head_bytes(self.count),
            }),
            None => None,
        }
    }
}

/// A count or a size as a list of rows keeps it ([`ListedRows`]): as it is, where a config states
/// the limits of a plan.
#[cfg(feature = "runtime-plan")]
mod listed_word_planned {
    pub(super) type ListedWord = usize;

    /// `value` as a list keeps it.
    pub(super) const fn kept(value: usize) -> Option<ListedWord> {
        Some(value)
    }

    /// The count or the size a list keeps as `word`.
    pub(super) const fn stated(word: ListedWord) -> usize {
        word
    }
}

/// A count or a size as a list of rows keeps it ([`ListedRows`]): in 32 bits, where the build states
/// the limits, whose regions each carry a list of their own in the image.
#[cfg(all(any(wz_rows_held, test), not(feature = "runtime-plan")))]
mod listed_word_built {
    pub(super) type ListedWord = u32;

    /// `value` as a list keeps it, `None` past what it can state.
    pub(super) const fn kept(value: usize) -> Option<ListedWord> {
        let word = value as ListedWord;
        if stated(word) == value {
            Some(word)
        } else {
            None
        }
    }

    /// The count or the size a list keeps as `word`.
    pub(super) const fn stated(word: ListedWord) -> usize {
        word as usize
    }
}
#[cfg(all(any(wz_rows_held, test), not(feature = "runtime-plan")))]
use listed_word_built::{kept, stated, ListedWord};
#[cfg(feature = "runtime-plan")]
use listed_word_planned::{kept, stated, ListedWord};

/// The rows a plan lists, a column for each of their parts, so a row takes no padding: a build that
/// reports its sessions' memory carries a list for each region it lays out. A table's record and
/// its entries are one row of a list, read as two ([`ArenaRow::record`]).
#[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ListedRows<const ROWS: usize> {
    names: [ArenaPart; ROWS],
    counts: [ListedWord; ROWS],
    entry_bytes: [ListedWord; ROWS],
}

#[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
impl<const ROWS: usize> ListedRows<ROWS> {
    /// A list of rows not laid out, each of no item.
    const UNLAID: Self = Self {
        names: [ArenaPart::EndpointTexts; ROWS],
        counts: [0; ROWS],
        entry_bytes: [0; ROWS],
    };

    /// Keep `row` as row `at`, where the list is that long. False for a row of a count or a size
    /// past what the list states, which is not kept.
    const fn list(&mut self, at: usize, row: &ArenaRow) -> bool {
        let (Some((_, [name, ..])), Some((_, [count, ..])), Some((_, [entry_bytes, ..]))) = (
            self.names.split_at_mut_checked(at),
            self.counts.split_at_mut_checked(at),
            self.entry_bytes.split_at_mut_checked(at),
        ) else {
            return true;
        };
        match (kept(row.count), kept(row.entry_bytes)) {
            (Some(items), Some(bytes)) => {
                *name = row.name;
                *count = items;
                *entry_bytes = bytes;
                true
            }
            _ => false,
        }
    }

    /// Every row of the list in order, those past the rows laid out among them.
    pub(crate) fn iter(&self) -> impl Iterator<Item = ArenaRow> + '_ {
        self.names
            .iter()
            .zip(&self.counts)
            .zip(&self.entry_bytes)
            .map(|((name, count), entry_bytes)| ArenaRow {
                name: *name,
                count: stated(*count),
                entry_bytes: stated(*entry_bytes),
            })
    }

    /// State `entry_bytes` as the size of an item of each row of `name`, in place of what the plan
    /// laid out; a size past what the list states leaves the plan's.
    #[cfg(all(feature = "app-transport", wz_rows_held))]
    pub(crate) fn resize(&mut self, name: ArenaPart, entry_bytes: usize) {
        let Some(entry_bytes) = kept(entry_bytes) else {
            return;
        };
        for (listed, bytes) in self.names.iter().zip(&mut self.entry_bytes) {
            if *listed == name {
                *bytes = entry_bytes;
            }
        }
    }
}

/// What a row of an arena holds, a table's record and its entries two parts: a byte for each row a
/// plan lays out, so laying a plan out passes no text, and only what reports a row reads the names
/// [`Self::part`] and [`Self::basis`] give, from the one table of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArenaPart {
    EndpointTexts,
    LinkReceiveBuffers,
    LinkReceiveHeads,
    LinkTransmitRecord,
    LinkTransmitSlots,
    LinkGroupReceiveRecord,
    LinkGroupReceiveBuffers,
    LinkPortDatagramRecord,
    LinkPortDatagramSlots,
    UdpPortPeers,
    UdpPortQueue,
    GroupRows,
    PortRows,
    LinkRooms,
    /// The waits a session's read makes at once ([`PlanShape::read_waits`]).
    #[cfg(not(wz_on_use))]
    ReadWaits,
    ReassemblyRecord,
    ReassemblyBuffers,
    HandedLegRecord,
    HandedLegPlaces,
    HandedLegs,
    FaceRows,
    PeerAliasPool,
    PeerDeclarationPools,
    PeerInterestPool,
    PeerRowDirectory,
    KeptRequests,
    GossipNodes,
    GossipFaces,
    GossipOwed,
    LinkCellRecord,
    LinkCells,
    /// The record of a table of the ABI's places ([`ArenaPlan::holding_places`]), and what counts
    /// its places.
    AbiPlaceRecord(PlacesPer),
    /// The places of a table of the ABI's, and what counts them.
    AbiPlaces(PlacesPer),
    #[cfg(feature = "lookup-walk")]
    LookupRecord,
    #[cfg(feature = "lookup-walk")]
    Lookup,
    RuntimeState,
    LinkAdmissionState,
    /// The rows of the link admission, one for each link the session may hold at once
    /// ([`ArenaPlan::lay_admission`]).
    LinkAdmissionRows,
    /// The place of the claim of each face a read that leads a pass claims
    /// ([`ArenaPlan::lay_claims`]).
    FaceClaims,
    /// The cell of the session's entropy source ([`ArenaPlan::lay_entropy`]).
    #[cfg(not(wz_on_use))]
    EntropyCell,
    /// The queues of the links over a program's transport ([`ArenaPlan::lay_program_queues`]).
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    ProgramLinkQueues,
    /// The one wake the session's links park on ([`ArenaPlan::lay_links_wake`]).
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    LinksWake,
}

impl ArenaPart {
    /// What holds the bytes.
    pub const fn part(self) -> &'static str {
        text_of(self.names().0)
    }

    /// The limit whose number sizes the row.
    pub const fn basis(self) -> &'static str {
        text_of(self.names().1)
    }

    /// The part that holds the record of a table whose entries are this part, the record being
    /// what lies ahead of them: `None` for a part that is no table's entries.
    #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
    const fn record(self) -> Option<Self> {
        match self {
            Self::LinkTransmitSlots => Some(Self::LinkTransmitRecord),
            Self::LinkGroupReceiveBuffers => Some(Self::LinkGroupReceiveRecord),
            Self::LinkPortDatagramSlots => Some(Self::LinkPortDatagramRecord),
            Self::ReassemblyBuffers => Some(Self::ReassemblyRecord),
            Self::HandedLegPlaces => Some(Self::HandedLegRecord),
            Self::LinkCells => Some(Self::LinkCellRecord),
            Self::AbiPlaces(per) => Some(Self::AbiPlaceRecord(per)),
            #[cfg(feature = "lookup-walk")]
            Self::Lookup => Some(Self::LookupRecord),
            _ => None,
        }
    }

    /// Each part's name and the limit whose number sizes it, a row each: as C text, which a
    /// C ABI's report hands over as it is.
    pub(crate) const fn names(self) -> (&'static CStr, &'static CStr) {
        match self {
            Self::EndpointTexts => (
                c"endpoint texts",
                c"MAX_STATIC_CONNECT + MAX_ADMIN_LOCATORS",
            ),
            Self::LinkReceiveBuffers => (c"link receive buffers", RX_BASIS),
            Self::LinkReceiveHeads => (c"link receive heads", RX_BASIS),
            Self::LinkTransmitRecord => (c"link transmit record", TX_BASIS),
            Self::LinkTransmitSlots => (c"link transmit slots", TX_BASIS),
            Self::LinkGroupReceiveRecord => {
                (c"link group receive record", c"PICO_MULTICAST_BATCH_BYTES")
            }
            Self::LinkGroupReceiveBuffers => {
                (c"link group receive buffers", c"PICO_MULTICAST_BATCH_BYTES")
            }
            Self::LinkPortDatagramRecord => (c"link port datagram record", c"UDP_PORT_SLOTS"),
            Self::LinkPortDatagramSlots => (c"link port datagram slots", c"UDP_PORT_SLOTS"),
            Self::UdpPortPeers => (c"udp port peers", LINK_BASIS),
            Self::UdpPortQueue => (c"udp port queue", c"UDP_PORT_SLOTS"),
            Self::GroupRows => (c"group rows", c"MAX_TASKS"),
            Self::PortRows => (c"port rows", c"MAX_ADMIN_LOCATORS"),
            Self::LinkRooms => (c"link rooms", c""),
            #[cfg(not(wz_on_use))]
            Self::ReadWaits => (c"read waits", c"MAX_FACES + MAX_ADMIN_LOCATORS + groups"),
            Self::ReassemblyRecord => (c"reassembly record", c"REASSEMBLY_CHAINS"),
            Self::ReassemblyBuffers => (c"reassembly buffers", c"REASSEMBLY_CHAINS"),
            Self::HandedLegRecord => (c"handed leg record", c"HANDED_LEG_BYTES"),
            Self::HandedLegPlaces => (c"handed leg places", c"HANDED_LEG_BYTES"),
            Self::HandedLegs => (c"handed legs", c"HANDED_LEG_BYTES"),
            Self::FaceRows => (c"face rows", c"MAX_FACES + 1"),
            Self::PeerAliasPool => (c"peer alias pool", ALIAS_LIMITS.session.c_name()),
            Self::PeerDeclarationPools => (c"peer declaration pools", DECL_LIMITS.session.c_name()),
            Self::PeerInterestPool => (c"peer interest pool", INTEREST_LIMITS.session.c_name()),
            Self::PeerRowDirectory => (c"peer row directory", c""),
            Self::KeptRequests => (c"kept requests", c""),
            Self::GossipNodes => (c"gossip nodes", c"MAX_GOSSIP_NODES + 1"),
            Self::GossipFaces => (c"gossip faces", c"MAX_FACES + 1"),
            Self::GossipOwed => (c"gossip owed", c"MAX_GOSSIP_NODES + 1, MAX_GOSSIP_LOCATORS"),
            Self::LinkCellRecord => (c"link cell record", LINK_BASIS),
            Self::LinkCells => (c"link cells", LINK_BASIS),
            Self::AbiPlaceRecord(per) => (c"ABI place record", places_basis(per)),
            Self::AbiPlaces(per) => (c"ABI places", places_basis(per)),
            #[cfg(feature = "lookup-walk")]
            Self::LookupRecord => (c"lookup sockets record", c""),
            #[cfg(feature = "lookup-walk")]
            Self::Lookup => (c"lookup sockets", c""),
            Self::RuntimeState => (c"runtime state", c"MAX_TASKS + MAX_TIMERS"),
            Self::LinkAdmissionState => (c"link admission", c""),
            Self::LinkAdmissionRows => (c"link admission rows", LINK_BASIS),
            Self::FaceClaims => (c"face claims", c"MAX_FACES + 1"),
            #[cfg(not(wz_on_use))]
            Self::EntropyCell => (c"entropy cell", c""),
            #[cfg(all(feature = "app-transport", not(wz_on_use)))]
            Self::ProgramLinkQueues => (
                c"program link rows",
                c"MAX_FACES + MAX_ACCEPT_PENDING + groups + listens, APP_LINK_QUEUE_BYTES",
            ),
            #[cfg(all(feature = "app-transport", not(wz_on_use)))]
            Self::LinksWake => (c"links wake", c""),
        }
    }
}

// The rows of a plan, group by group, each counted where the group's rows are put and under the
// same features: a group that gains or loses a row changes its own count, and the plan's length
// follows ([`ARENA_ROWS`]).

/// The texts of the endpoints the session dials and listens on: one row of both tables, none where
/// the tables take their memory on use, whose texts take their own rows as they are written.
const ENDPOINT_ROWS: usize = !cfg!(wz_on_use) as usize;
/// The links' receive buffers, the heads that count each buffer's holders and their transmit rings,
/// a table's record and its entries one row here as everywhere below: none where the links take their buffers of the heap (the
/// tables' memory on use, or the links' pipeline), each link taking its own as it opens.
const LINK_ROWS: usize = 3 * cfg!(wz_links_lent) as usize;
/// The reassembly buffers: none where the tables take their memory on use
/// or chains grow (`grow-with-peers`), whose chains each take a buffer of their own at their first
/// fragment.
const REASSEMBLY_ROWS: usize = !(cfg!(wz_on_use) || cfg!(feature = "grow-with-peers")) as usize;
/// The receive buffers of the groups the session may join (`group`): none where
/// the tables take their memory on use, whose groups take their own as they are joined.
const GROUP_RX_ROWS: usize = cfg!(all(feature = "group", not(wz_on_use))) as usize;
/// The rows of the groups the session may join (`group`), laid out at the open
/// ([`ArenaPlan::lay_group_rows`]): none where the tables take their memory on use, whose table
/// of groups the open takes of the allocator.
const GROUP_ROW_ROWS: usize = cfg!(all(feature = "group", not(wz_on_use))) as usize;
/// The rows of the ports the session listens on, laid out at the open
/// ([`ArenaPlan::lay_port_rows`]): none where the tables take their memory on use, whose ports
/// take their rows of the allocator at the first.
const PORT_TABLE_ROWS: usize = cfg!(all(feature = "listen", not(wz_on_use))) as usize;
/// The slots of the datagrams the udp ports of a session that listens hold, and the rows of the peers the ports took and of the datagrams sorted for them (`udp-listen`): none
/// where the tables take their memory on use, whose ports take theirs of the heap.
const PORT_RX_ROWS: usize = 3 * cfg!(all(feature = "udp-listen", not(wz_on_use))) as usize;
/// The places of the publishes the session keeps for its other faces and the rows beside them (`listen` or `group`, in the one-lock form, `wz_one_lock`): a build of the dial
/// face alone owes no other face, nor does one that sends each face under its own lock. None where
/// the tables take their memory on use, whose table takes its own as publishes are kept.
const HANDED_ROWS: usize = 2 * cfg!(all(
    wz_one_lock,
    any(feature = "listen", feature = "group"),
    not(wz_on_use)
)) as usize;
/// The faces' rooms, laid out at the open ([`ArenaPlan::holding_rooms`]); the region holds each
/// set's place of its room.
const ROOM_ROWS: usize = 1;
/// The waits a session's read makes at once, a row for each (`ArenaPlan::lay_out`): none where the
/// tables take their memory on use, whose read takes its room of the heap at the open.
const WAIT_ROWS: usize = !cfg!(wz_on_use) as usize;
/// The pools the peers' rows lie in where the faces share them, with the one span naming where those
/// rows lie, where faces come and go (`wz_face_spans`): the aliases' and the declarations' pools,
/// and the interests' where the build keeps a peer's (`KEEPS_INTEREST_ROWS`).
const PEER_ROWS: usize =
    cfg!(wz_face_spans) as usize * (3 + KEEPS_INTEREST_ROWS as usize) * SHARES_ROWS as usize;
/// The session's table of its faces, a place's row, told column and the engine's record of its face
/// for each set of face tables, where the arena lends them (`ArenaPlan::lay_face_rows`): where
/// faces come and go the places lie in one run.
const FACE_TABLE_ROWS: usize = cfg!(wz_face_spans) as usize;
/// The links' drivers' cells ([`ArenaPlan::holding_cells`]).
const CELL_ROWS: usize = 1;
/// The most rows the build keeps of `kind`: its limit's build value ([`entity_rows`] holds the
/// session's under it), none for a kind the build keeps none of ([`build_keeps`]). The tests'
/// reference: a table reads its count from the plan its creator's snapshot made.
#[cfg(test)]
const fn kind_bound(kind: EntityKind) -> usize {
    if !build_keeps(kind) {
        return 0;
    }
    match kind {
        EntityKind::Publisher => caps::MAX_PUBLISHERS,
        EntityKind::Subscriber => caps::MAX_SUBSCRIPTIONS,
        EntityKind::Queryable => caps::MAX_QUERYABLES,
        EntityKind::Token => caps::MAX_LOCAL_TOKENS,
        EntityKind::LivelinessSubscriber => caps::MAX_LIVELINESS_SUBSCRIPTIONS,
        EntityKind::Querier => caps::MAX_QUERIERS,
        EntityKind::PendingGet => caps::MAX_PENDING_QUERIES,
        EntityKind::PendingLivelinessGet => caps::MAX_PENDING_LIVELINESS_GETS,
        EntityKind::MatchingListener => caps::MAX_MATCHING_LISTENERS,
        EntityKind::DeclWatch => caps::MAX_DECL_WATCHES,
        EntityKind::TransportEventsListener => caps::MAX_TRANSPORT_EVENTS_LISTENERS,
        EntityKind::AdvancedPublisher => caps::MAX_ADVANCED_PUBLISHERS,
        EntityKind::AdvancedSubscriber => caps::MAX_ADVANCED_SUBSCRIBERS,
        EntityKind::LinkEventsListener => caps::MAX_LINK_EVENTS_LISTENERS,
    }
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

/// The most rows a plan holds: every row of the build, the cells' and the ABI's tables among them,
/// the sum of the groups' counts. A table is one row, its record read off its entries'
/// ([`ArenaPlan::rows`]).
pub const ARENA_ROWS: usize = ENDPOINT_ROWS
    + LINK_ROWS
    + REASSEMBLY_ROWS
    + GROUP_RX_ROWS
    + GROUP_ROW_ROWS
    + PORT_TABLE_ROWS
    + PORT_RX_ROWS
    + HANDED_ROWS
    + ROOM_ROWS
    + WAIT_ROWS
    + PEER_ROWS
    + FACE_TABLE_ROWS
    + CELL_ROWS
    + ABI_PLACE_ROWS
    + LOOKUP_ROWS
    + KEPT_REQUEST_ROWS
    + GOSSIP_ROWS
    + RUNTIME_ROWS
    + ADMISSION_ROWS
    + CLAIM_ROWS
    + ENTROPY_ROWS
    + PROGRAM_QUEUE_ROWS
    + LINKS_WAKE_ROWS;

/// The places of each row of the ABI's places ([`ArenaPlan::holding_places`]), as
/// many as an ABI states at most: none where the tables take their memory on use, whose ABI takes
/// each place of its own as it fills its tables.
const ABI_PLACE_ROWS: usize = MOST_PLACE_ROWS * !cfg!(wz_on_use) as usize;
/// The place of the sockets a dial walk that looks its node up asks by, which a
/// plan lays out where no transmit slot of its links' holds them ([`ArenaPlan::lay_lookup`]): none
/// where the tables take their memory on use, whose lookup takes a place of the allocator at the
/// open.
const LOOKUP_ROWS: usize = cfg!(all(feature = "lookup-walk", not(wz_on_use))) as usize;
/// The place of the Requests a session that may open a stream keeps while its links owe answers
/// (`SessionRows::kept_bytes`): none where each send waits in place and owes none
/// (`wz_owes_answers`), nor where the tables take their memory on use, whose Requests lie in a
/// place of their own taken at the open.
const KEPT_REQUEST_ROWS: usize = cfg!(all(wz_owes_answers, not(wz_on_use))) as usize;
/// The rows of a session's gossip where it is held in rows (`wz_gossip_rows`): its nodes, its
/// faces and the span it owes in. None where the tables take their memory on use, whose gossip
/// takes its rows of the allocator at the open.
const GOSSIP_ROWS: usize = 3 * cfg!(all(wz_gossip_rows, not(wz_on_use))) as usize;
/// The span the session's runtime is placed in (`ArenaPlan::holding_runtime`): none where the
/// tables take their memory on use, which reserves no arena. The count the arena is kept by lies
/// in the session's image, and so does the engine (`crate::image`).
const RUNTIME_ROWS: usize = !cfg!(wz_on_use) as usize;
/// The admission the links of a session that listens ask while their handshakes run, and its rows
/// (`ArenaPlan::lay_admission`, `link-admission`): a build without it lays none out, nor does a
/// session whose tables take their memory on use, whose admission lies in an allocation of its own
/// and its rows in one of the heap.
const ADMISSION_ROWS: usize = 2 * cfg!(all(feature = "link-admission", not(wz_on_use))) as usize;
/// The places of the faces' claims, where reads lead passes (`ArenaPlan::lay_claims`,
/// `wz_leaders`): none where no read leads one, nor where the tables take their memory on use,
/// whose claims lie in an allocation of their own.
const CLAIM_ROWS: usize = cfg!(all(wz_leaders, not(wz_on_use))) as usize;
/// The cell of the session's entropy source (`ArenaPlan::lay_entropy`): none where the tables take
/// their memory on use, whose source lies in a cell of the heap.
const ENTROPY_ROWS: usize = !cfg!(wz_on_use) as usize;
/// The queues of the links over a program's transport (`ArenaPlan::lay_program_queues`): a build
/// without one lays none out, nor does a session whose tables take their memory on use, whose
/// links take their queues of the heap as they open.
const PROGRAM_QUEUE_ROWS: usize = cfg!(all(feature = "app-transport", not(wz_on_use))) as usize;
/// The one wake the session's links park on (`ArenaPlan::lay_links_wake`): a build without a
/// program's transport, whose links make no wake of their own, lays none out, nor does a session
/// whose tables take their memory on use, whose links' wake lies in a cell of the heap.
const LINKS_WAKE_ROWS: usize = cfg!(all(feature = "app-transport", not(wz_on_use))) as usize;

use wz_capi_port::{KindRows, PlaceRow, PlacesPer, MOST_PLACE_ROWS};

/// The limits a row of the ABI's places is counted by, as a report names them: none for the
/// session's one place.
const fn places_basis(per: PlacesPer) -> &'static CStr {
    match per {
        PlacesPer::Session => c"",
        PlacesPer::RowOf(kind) => kind_limit(kind).c_name(),
        PlacesPer::SessionCache => c"ADVANCED_CACHE_BYTES, MAX_ADVANCED_SUBSCRIBERS",
    }
}

/// The limit that counts the rows of `kind`.
const fn kind_limit(kind: EntityKind) -> ArenaLimit {
    match kind {
        EntityKind::Publisher => ArenaLimit::MaxPublishers,
        EntityKind::Subscriber => ArenaLimit::MaxSubscriptions,
        EntityKind::Queryable => ArenaLimit::MaxQueryables,
        EntityKind::Token => ArenaLimit::MaxLocalTokens,
        EntityKind::LivelinessSubscriber => ArenaLimit::MaxLivelinessSubscriptions,
        EntityKind::Querier => ArenaLimit::MaxQueriers,
        EntityKind::PendingGet => ArenaLimit::MaxPendingQueries,
        EntityKind::PendingLivelinessGet => ArenaLimit::MaxPendingLivelinessGets,
        EntityKind::MatchingListener => ArenaLimit::MaxMatchingListeners,
        EntityKind::DeclWatch => ArenaLimit::MaxDeclWatches,
        EntityKind::TransportEventsListener => ArenaLimit::MaxTransportEventsListeners,
        EntityKind::AdvancedPublisher => ArenaLimit::MaxAdvancedPublishers,
        EntityKind::AdvancedSubscriber => ArenaLimit::MaxAdvancedSubscribers,
        EntityKind::LinkEventsListener => ArenaLimit::MaxLinkEventsListeners,
    }
}
use wz_session_core::session_tables::{EntityKind, ENTITY_KINDS};

/// What a region lays out for the sockets a dial walk that looks its node up asks by, after the
/// ABI's tables: the walk's place, which the face lifecycle's walk is to own. An open that lays
/// its rows out from its config reads that place off the config and is handed none of these. The ABI's own tables are its callbacks' type's ([`wz_capi_port::AbiPlaces`]), not these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldPlaces {
    /// The place of the sockets a dial walk that looks its node up asks by
    /// ([`Self::with_lookup`]).
    #[cfg(feature = "lookup-walk")]
    lookup: Option<Layout>,
}

impl Default for HeldPlaces {
    /// No place at all.
    fn default() -> Self {
        Self::NONE
    }
}

/// Where an open's arena comes from and where its rows come from
/// ([`Session::open_made_in`](crate::Session::open_made_in)), the regions it may open by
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
/// ([`ArenaPlan::holding_cells`], [`ArenaPlan::holding_places`]).
///
/// `S` is the type of the regions the build laid out ([`RegionSet`]): a set of a number of them
/// the type states ([`OpenRegions`] of an array), so the open that asks them is made for that
/// number and a build of one shape admits its config by one comparison, or one region alone
/// ([`OpenRegion`]); or none ([`NoRegions`]), where every open lays its rows out from its config
/// and the open's image holds no admission of a region.
#[derive(Debug)]
pub enum PlanFrom<S: ?Sized + 'static = OpenRegions> {
    /// The regions the build laid out when it was compiled, one for each shape of session it
    /// opens, their places with them, and the place among them of the region of the open's kind of
    /// session, which the build names ([`Self::at`]): the open takes that region whole if its
    /// shape admits the config and lays out no row. An open of a config that dials more endpoints
    /// than the region holds rows for, or whose other numbers or limits are not the region's, is
    /// refused under the limit that differs ([`RegionSet::region_at`]).
    Regions {
        /// The build's regions.
        regions: &'static S,
        /// The place of the open's region among them.
        at: usize,
    },
    /// The config the open is handed, its rows laid out at the open ([`ArenaPlan::count`]) and
    /// after them the engine's places and the ABI's: a build with `runtime-plan`, whose image
    /// carries the walk of the rows. Every place is the engine's types', the ABI's
    /// ([`wz_capi_port::AbiPlaces`]) or the config's, so the open is handed none.
    #[cfg(any(feature = "runtime-plan", test))]
    Config,
}

// By hand: a derive would ask `S: Clone`, which a set of no stated number of regions is not, and
// the plan holds only references.
impl<S: ?Sized + 'static> Clone for PlanFrom<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: ?Sized + 'static> Copy for PlanFrom<S> {}

impl<S: ?Sized + 'static> PlanFrom<S> {
    /// This plan for an open whose region lies at `at` among the build's: the build knows the
    /// shape of each kind of session it opens and lays their regions out in an order it states, so
    /// an open names its region and no region is searched for. A plan of the config's rows is
    /// this one.
    pub fn at(self, at: usize) -> Self {
        match self {
            Self::Regions { regions, at: _ } => Self::Regions { regions, at },
            #[cfg(any(feature = "runtime-plan", test))]
            Self::Config => Self::Config,
        }
    }
}

#[cfg(any(feature = "runtime-plan", test))]
impl PlanFrom<NoRegions> {
    /// [`Self::Config`]: an open by its config's rows alone, which asks no region, so the regions
    /// it names are of the type that has none and the open it is handed to links no admission of
    /// one: a session's config lays out one plan, by one path.
    pub const fn config() -> Self {
        Self::Config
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
/// that dials more is refused under `MAX_STATIC_CONNECT`, and one that admits more faces than
/// the region holds under `MAX_FACES`, each naming the number asked and the region's; any other
/// number not the region's is refused under [`ArenaLimit::ShapeDiffersFromBuild`], whose rows
/// would be sized for another session.
fn admit_shape(laid: &PlanShape, shape: PlanShape) -> Result<(), ArenaRefused> {
    hold(ArenaLimit::MaxStaticConnect, shape.dials, laid.dials)?;
    hold(ArenaLimit::MaxFaces, shape.max_faces, laid.max_faces)?;
    // The handshakes a config admits size nothing for a session that listens on nothing
    // (`links_for`), which a region of no listener lays out for any.
    let accept_pending = if shape.listens == 0 {
        laid.accept_pending
    } else {
        shape.accept_pending
    };
    // A region laid out for a session that may gossip holds its rows for one that does not.
    #[cfg(wz_gossip_rows)]
    if shape.gossips && !laid.gossips {
        return Err(ArenaRefused::Limit {
            limit: ArenaLimit::ShapeDiffersFromBuild,
            why: UnlentRows::NoCeiling,
        });
    }
    // A region laid out for a session that looks its node up has room for the place of the lookup's
    // sockets, which one that dials the endpoints its config lists leaves unused.
    #[cfg(feature = "lookup-walk")]
    if shape.looks_up && !laid.looks_up {
        return Err(ArenaRefused::Limit {
            limit: ArenaLimit::ShapeDiffersFromBuild,
            why: UnlentRows::NoCeiling,
        });
    }
    // A region laid out for a session that may open a stream holds slots of the whole batch,
    // which one of datagrams alone fills to UDP's link MTU; the other way, a stream would frame
    // less than its batch in each.
    if shape.streams && !laid.streams {
        return Err(ArenaRefused::Limit {
            limit: ArenaLimit::ShapeDiffersFromBuild,
            why: UnlentRows::NoCeiling,
        });
    }
    // A region whose links' buffers hold the config's handshake, its credentials' extension
    // with it, holds them for a config whose handshake is shorter; the batch is compared below.
    #[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
    if capacity(shape.batch, shape.handshake) > capacity(laid.batch, laid.handshake) {
        return Err(ArenaRefused::Limit {
            limit: ArenaLimit::ShapeDiffersFromBuild,
            why: UnlentRows::NoCeiling,
        });
    }
    let undialled = PlanShape {
        dials: laid.dials,
        accept_pending,
        #[cfg(wz_gossip_rows)]
        gossips: laid.gossips,
        #[cfg(feature = "lookup-walk")]
        looks_up: laid.looks_up,
        streams: laid.streams,
        #[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
        handshake: laid.handshake,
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
    pub(crate) fn lay_out_on<const ROWS: usize>(
        &self,
        plan: &mut ArenaPlan<ROWS>,
        config: &CoopConfig,
    ) -> Result<(), ArenaRefused> {
        self.admit(config)?;
        lay_region_plan(plan, &self.plan);
        Ok(())
    }

    /// See the form of a build that lays its plans out at the open.
    #[cfg(all(test, feature = "std", not(feature = "runtime-plan")))]
    pub(crate) fn lay_out_on(
        &self,
        plan: &mut ArenaPlan,
        config: &CoopConfig,
    ) -> Result<(), ArenaRefused> {
        self.admit(config)?;
        lay_region_plan(plan, &self.plan);
        Ok(())
    }

    /// Whether a session of `config` opens in this region: its shape (`admit_shape`), then its
    /// limits (`admit_limits`). What an open whose rows are a type's fields asks in place of a
    /// plan: it lays out nothing.
    pub fn admit(&self, config: &CoopConfig) -> Result<(), ArenaRefused> {
        admit_shape(&self.shape, PlanShape::of(config))?;
        admit_limits(&self.limits, &config.limits)
    }
}

/// The region of one shape of session an open by it lays out nothing for: the rows of the
/// session's tables and after them every place the session's engine keeps beside those tables
/// (its links' cells, its faces' rooms, the ABI's places, its runtime's span and its planes'; its
/// own place lies in the session's image), laid out as an open over a config lays them out ([`ArenaPlan::holding_cells`],
/// `ArenaPlan::holding`), and the shape it was laid out for. The limits it was laid out under
/// are its holder's: one region's ([`OpenRegion`]), or one set of them for every region of a
/// build ([`OpenRegions`]).
#[derive(Debug, PartialEq, Eq)]
pub struct ShapeRegion {
    plan: RegionPlan,
    shape: PlanShape,
    /// The bytes of the span the session's runtime is placed in, where the arena holds it.
    #[cfg(not(wz_on_use))]
    runtime: usize,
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

    /// The bytes of the runtime's span the region laid out.
    #[cfg(not(wz_on_use))]
    pub(crate) const fn runtime_bytes(&self) -> usize {
        self.runtime
    }

    /// The bytes of each link's driver's cell the region laid out, `0` where it holds none.
    #[cfg(not(wz_on_use))]
    pub(crate) const fn cell_bytes(&self) -> usize {
        self.plan.transport.cell_bytes
    }

    /// The bytes of each cell the region would lay out for links of `bytes` a cell, each written
    /// in its holder's place where `links_in_place` says so ([`ArenaPlan::lay_cells`]): `bytes`,
    /// or `0` where it would lay out no table.
    #[cfg(not(wz_on_use))]
    pub(crate) const fn cells_for(&self, bytes: usize, links_in_place: bool) -> usize {
        let mut transport = self.plan.transport;
        transport.links_in_place = links_in_place;
        if transport.cell_count() == 0 {
            0
        } else {
            bytes
        }
    }
}

/// The region an open by it lays out nothing for, and the limits it was laid out under: a region
/// of one shape ([`ShapeRegion`]), made by the engine that opens by it
/// ([`Session::open_region`](crate::Session::open_region)) from the rows of its tables
/// ([`ArenaRegion`]). Each place is the size of a type of the engine or a constant of the ABI, so
/// a build that states its region as a constant has every row laid out when it is compiled; an
/// open by it compares the config with the region ([`Self::admit`]) and takes the plan whole.
#[derive(Debug, PartialEq, Eq)]
pub struct OpenRegion {
    region: ShapeRegion,
    limits: SessionLimits,
}

impl OpenRegion {
    /// `rows` with the places `holds` names laid out after its tables, as an open over a config
    /// lays them out (`crate::engine::lay_out_open`), and refused as that refuses them.
    pub(crate) const fn laid(
        rows: ArenaRegion,
        holds: &crate::engine::OpenHolds,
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
                    #[cfg(not(wz_on_use))]
                    runtime: holds.runtime,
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
    pub fn admit(&self, config: &CoopConfig) -> Result<(), ArenaRefused> {
        self.admitted(0, config).map(|_| ())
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
/// ([`Session::open_regions`](crate::Session::open_regions)); an open by them takes the region at
/// the place the build names for its kind of session, if it admits its config
/// ([`RegionSet::admitted`]).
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
/// names the region of its kind of session by its place and asks that one alone, once, the
/// numbers of its config read once.
pub trait RegionSet {
    /// The region at `at`, if a session of `shape` under `limits` opens in it: its shape admits
    /// the session (`admit_shape`), and `limits` are those the region was laid out under
    /// (`admit_limits`). A session the region does not admit is refused under what it refused it
    /// for, and one whose region the build could not lay out under that region's own refusal; a
    /// place past the set, and any place of a set of no region, refuses the session as of another
    /// shape.
    fn region_at(
        &self,
        at: usize,
        shape: PlanShape,
        limits: &SessionLimits,
    ) -> Result<&ShapeRegion, ArenaRefused>;

    /// [`Self::region_at`] a session of `config`, its numbers read once ([`PlanShape::of`]).
    fn admitted(&self, at: usize, config: &CoopConfig) -> Result<&ShapeRegion, ArenaRefused> {
        self.region_at(at, PlanShape::of(config), &config.limits)
    }
}

/// The refusal of a session at a place that holds no region: one of a shape the build laid out
/// none for.
const NO_REGION_AT: ArenaRefused = ArenaRefused::Limit {
    limit: ArenaLimit::ShapeDiffersFromBuild,
    why: UnlentRows::NoCeiling,
};

/// Asked over as many regions as `R` holds, an array or a slice: the region at the place, by
/// the one admission every set asks (`admit_region`).
impl<R: AsRef<[Result<ShapeRegion, ArenaRefused>]> + ?Sized> RegionSet for OpenRegions<R> {
    #[inline]
    fn region_at(
        &self,
        at: usize,
        shape: PlanShape,
        limits: &SessionLimits,
    ) -> Result<&ShapeRegion, ArenaRefused> {
        match self.regions.as_ref().get(at) {
            Some(Ok(region)) => admit_region(region, &self.limits, shape, limits),
            Some(Err(refused)) => Err(*refused),
            None => Err(NO_REGION_AT),
        }
    }
}

/// `region`, laid out under `laid`, if its shape admits a session of `shape` and `limits` are
/// `laid` ([`RegionSet::region_at`]).
fn admit_region<'r>(
    region: &'r ShapeRegion,
    laid: &SessionLimits,
    shape: PlanShape,
    limits: &SessionLimits,
) -> Result<&'r ShapeRegion, ArenaRefused> {
    admit_shape(&region.shape, shape)?;
    admit_limits(laid, limits)?;
    Ok(region)
}

/// A set of its one region, at the first place.
impl RegionSet for OpenRegion {
    fn region_at(
        &self,
        at: usize,
        shape: PlanShape,
        limits: &SessionLimits,
    ) -> Result<&ShapeRegion, ArenaRefused> {
        if at != 0 {
            return Err(NO_REGION_AT);
        }
        admit_region(&self.region, &self.limits, shape, limits)
    }
}

/// The regions of a build that lays the rows of every open out from its config
/// (`PlanFrom::config`): none. No value of it is made, so no open is handed
/// [`PlanFrom::Regions`] of it and an open over it holds no admission of a region in its image.
#[derive(Debug)]
pub enum NoRegions {}

impl RegionSet for NoRegions {
    fn region_at(
        &self,
        _at: usize,
        _shape: PlanShape,
        _limits: &SessionLimits,
    ) -> Result<&ShapeRegion, ArenaRefused> {
        match *self {}
    }

    // Its own, so the numbers of the config are not read on the way to a region there is none of.
    fn admitted(&self, _at: usize, _config: &CoopConfig) -> Result<&ShapeRegion, ArenaRefused> {
        match *self {}
    }
}

impl HeldPlaces {
    /// No place at all.
    pub const NONE: Self = Self {
        #[cfg(feature = "lookup-walk")]
        lookup: None,
    };

    /// These places, with a place of `layout` for what the dial walk of a session that looks its
    /// node up takes ([`crate::look_up::lookup_place`]): the sockets it asks by, opened in it
    /// as each look begins and let go of as it ends, and the bytes each look reads into. A region
    /// holds it in its links' transmit slots, or in a place of its own where they are too short,
    /// so a look takes no memory after the open. A `const fn`, so a build whose walk is known when it is
    /// built states it as a constant.
    #[cfg(feature = "lookup-walk")]
    pub const fn with_lookup(mut self, layout: Layout) -> Self {
        self.lookup = Some(layout);
        self
    }

    /// The place of the lookup's sockets a session of `shape` holds of these: the one
    /// [`Self::with_lookup`] names where its dial role's walk looks its node up, and none where it
    /// dials the endpoints its config lists, whose walk never opens those sockets.
    #[cfg(feature = "lookup-walk")]
    pub(crate) const fn lookup_of(&self, shape: &PlanShape) -> Option<Layout> {
        if shape.looks_up {
            self.lookup
        } else {
            None
        }
    }
}

/// What sizes the links' receive rows: the pool's limit where the links share one, and what sizes
/// the transmit rows where every link has a buffer of its own. Each buffer is of the batch, or of
/// the handshake's room where that is wider ([`LINK_HANDSHAKE_BYTES`]).
const RX_BASIS: &CStr = if LINKS_SHARE_POOLS {
    c"RX_POOL_BUFFERS"
} else {
    TX_BASIS
};
/// What sizes the links' transmit rows: a ring for each link the session may hold, whose bytes
/// the batch sizes, or the handshake's room where that is wider.
#[cfg(feature = "listen")]
const TX_BASIS: &CStr = LINK_BASIS;
#[cfg(not(feature = "listen"))]
const TX_BASIS: &CStr = c"PICO_UNICAST_BATCH_BYTES";

/// The buffers of the batch each link's transmit ring holds: the build's `LINK_TX_BATCHES`, one
/// by default, as zenoh-pico keeps one write buffer for a transport
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `static z_result_t _z_transport_tx_send_t_msg_inner(_z_transport_common_t *ztc, const _z_transport_message_t *t_msg,`).
/// The frames a session holds lent at once share it, each written from where it was sealed in the
/// order it was lent, and what a stream took in part stays where it lies until the stream takes
/// the rest (`wz_session_core::tx_ring::TxRing`), so a link owes its peer nothing outside its
/// ring and no frame is kept elsewhere. Past one, the batches a window filled wait there to leave
/// together in one write of the stream.
pub const LINK_TX_SLOTS: usize = wz_session_core::caps::LINK_TX_BATCHES;

// The arena lends each link at least one buffer of the batch (`TransportRows::links_from`).
const _: () = assert!(LINK_TX_SLOTS >= 1);

/// The batches each receive buffer of a link holds, each link's own or each of the pool its links
/// share: the build's `LINK_RX_BATCHES`, one by default, as zenoh-pico reads a peer's batches into
/// one buffer of its batch size (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `read_size = _z_link_socket_recv_zbuf(ztu->_common._link, &peer->flow_buff, peer->_socket);`).
/// Past one, a read into a buffer that holds nothing takes as many of the peer's batches as have
/// arrived, and a read for the rest of a batch still ends at that batch's end, so a buffer of a
/// shared pool goes back once its batches are handed over.
pub const LINK_RX_BATCHES: usize = wz_session_core::caps::LINK_RX_BATCHES;

// A receive buffer holds at least the batch it reads.
const _: () = assert!(LINK_RX_BATCHES >= 1);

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
    MaxHistoryQueryables,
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
    RxPoolBuffers,
    ReassemblyChains,
    /// The config's limits are not those of the region the build laid out when it was compiled
    /// ([`ArenaRegion`]): the build lays out no arena for any other.
    LimitsDifferFromBuild,
    /// A number of the config besides the endpoints it dials ([`PlanShape`]) is not that of the
    /// region the build laid out when it was compiled ([`ArenaRegion`]): the build lays out no
    /// arena for any other.
    ShapeDiffersFromBuild,
}

/// The names of [`ArenaLimit`], each limit's id as the build and a session's limits name it, read
/// as text and as C text from one list.
macro_rules! limit_names {
    ($($limit:ident => $name:literal,)*) => {
        impl ArenaLimit {
            /// The limit's id, as the build and a session's limits name it.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$limit => $name,)*
                }
            }

            /// [`Self::name`] as C text, which a C ABI's report hands over as it is.
            const fn c_name(self) -> &'static CStr {
                match self {
                    $(Self::$limit => const {
                        match CStr::from_bytes_with_nul(concat!($name, "\0").as_bytes()) {
                            Ok(name) => name,
                            Err(_) => c"",
                        }
                    },)*
                }
            }
        }
    };
}

limit_names! {
    MaxFaces => "MAX_FACES",
    MaxStaticConnect => "MAX_STATIC_CONNECT",
    MaxAdminLocators => "MAX_ADMIN_LOCATORS",
    MaxAcceptPending => "MAX_ACCEPT_PENDING",
    PicoFragMaxBytes => "PICO_FRAG_MAX_BYTES",
    DeliveryLaneEvents => "DELIVERY_LANE_EVENTS",
    DeliveryLaneCallbacks => "DELIVERY_LANE_CALLBACKS",
    MaxKeyexprBytes => "MAX_KEYEXPR_BYTES",
    KeyArenaBytes => "KEY_ARENA_BYTES",
    UdpPortSlots => "UDP_PORT_SLOTS",
    HandedLegBytes => "HANDED_LEG_BYTES",
    MaxDeclObservers => "MAX_DECL_OBSERVERS",
    MaxPendingQueries => "MAX_PENDING_QUERIES",
    MaxPendingLivelinessGets => "MAX_PENDING_LIVELINESS_GETS",
    MaxPendingReplies => "MAX_PENDING_REPLIES",
    MaxPendingFinals => "MAX_PENDING_FINALS",
    AdvancedCacheBytes => "ADVANCED_CACHE_BYTES",
    PicoUnicastBatchBytes => "PICO_UNICAST_BATCH_BYTES",
    MaxSubscriptions => "MAX_SUBSCRIPTIONS",
    MaxQueryables => "MAX_QUERYABLES",
    MaxHistoryQueryables => "MAX_HISTORY_QUERYABLES",
    MaxLocalTokens => "MAX_LOCAL_TOKENS",
    MaxLivelinessSubscriptions => "MAX_LIVELINESS_SUBSCRIPTIONS",
    MaxDeclaredKeyexprs => "MAX_DECLARED_KEYEXPRS",
    MaxPublishers => "MAX_PUBLISHERS",
    MaxQueriers => "MAX_QUERIERS",
    MaxMatchingListeners => "MAX_MATCHING_LISTENERS",
    MaxDeclWatches => "MAX_DECL_WATCHES",
    MaxTransportEventsListeners => "MAX_TRANSPORT_EVENTS_LISTENERS",
    MaxAdvancedPublishers => "MAX_ADVANCED_PUBLISHERS",
    MaxAdvancedSubscribers => "MAX_ADVANCED_SUBSCRIBERS",
    MaxLinkEventsListeners => "MAX_LINK_EVENTS_LISTENERS",
    MaxPeerKeyexprAliases => "MAX_PEER_KEYEXPR_ALIASES",
    SessionMaxPeerKeyexprAliases => "SESSION_MAX_PEER_KEYEXPR_ALIASES",
    MaxRemoteDecls => "MAX_REMOTE_DECLS",
    SessionMaxRemoteDecls => "SESSION_MAX_REMOTE_DECLS",
    MaxInboundSubInterests => "MAX_INBOUND_SUB_INTERESTS",
    SessionMaxInboundSubInterests => "SESSION_MAX_INBOUND_SUB_INTERESTS",
    MaxReplyPayloadBytes => "MAX_REPLY_PAYLOAD_BYTES",
    RxPoolBuffers => "RX_POOL_BUFFERS",
    ReassemblyChains => "REASSEMBLY_CHAINS",
    LimitsDifferFromBuild => "LIMITS_DIFFER_FROM_BUILD",
    ShapeDiffersFromBuild => "SHAPE_DIFFERS_FROM_BUILD",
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
    /// The queryables' rows kept for history caches beside the queryables'
    /// (`MAX_HISTORY_QUERYABLES`): rows of the engine's table alone, as a cache's queryable takes
    /// no ABI place of its own.
    pub history_queryables: usize,
}

/// The pending gets a session holds, and the holders of their legs: how many gets of each kind it
/// holds pending, and how many holders a get's column names, one for each face the session may
/// hold at once and, with `local-queryable` or `liveliness-to-self` with `liveliness-get`, the session itself. A get's legs
/// are a column of its row in the session's tables, so the arena lends them nothing of their own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GetTables {
    /// The rows of one holder's share: the gets of each kind the session holds pending.
    pub rows: RequesterRows,
    /// How many holders.
    pub tables: usize,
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
    /// the faces as every session's dial face does (`engine::registry::make_place`, at the open).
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
}

impl EntityRows {
    /// No row of any kind: a vacant plan's, or one whose limits were refused.
    const NONE: Self = Self {
        kinds: [0; ENTITY_KINDS],
        keyexprs: 0,
        history_queryables: 0,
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

/// The limits a table of a row for each link is sized by.
const LINK_BASIS: &CStr = c"MAX_FACES + MAX_ACCEPT_PENDING";

/// The rows of a session's transport ([`ArenaPlan::transport`]): its links' buffers and the
/// cells of their drivers, the reassembly buffers its links share, and the
/// texts of its endpoints. The transport lends its tables from them (`TransportRows::laid`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TransportRows {
    /// The links whose buffers the arena holds.
    links: usize,
    /// The receive buffers of the pool those links share (`RX_POOL_BUFFERS`, at most one for each
    /// link). None where the links take their buffers of the heap (the tables' memory on use, or
    /// their pipeline's), whose links hold their own.
    #[cfg(wz_links_lent)]
    rx_buffers: usize,
    /// The room of one batch of a link: the batch the session advertises, or the handshake's room
    /// where that is wider ([`link_capacity`]). A receive buffer holds [`LINK_RX_BATCHES`] of it
    /// ([`Self::rx_bytes`]).
    link_bytes: usize,
    /// The length of each of a link's transmit slots: `link_bytes` where a link may be a stream,
    /// within UDP's link MTU where all are datagrams ([`slot_capacity`]).
    slot_bytes: usize,
    /// The length of each buffer a link stages a fragmented message's chain in.
    reassembly_bytes: usize,
    /// How many such buffers, in the one pool the session's faces share (`REASSEMBLY_CHAINS`).
    reassembly_chains: usize,
    /// The most chains one face's Router holds open at once (`face_chains`).
    face_chains: usize,
    /// The rows of the texts of the endpoints the session dials, and of those it listens on.
    endpoint_rows: (usize, usize),
    /// The bytes of the cell each link's driver is placed in, `0` where the plan holds no table
    /// of them ([`ArenaPlan::holding_cells`]).
    cell_bytes: usize,
    /// Whether each link is written whole in its holder's place and takes no cell of the table,
    /// which then holds the ports' cells alone (`SessionLinks::LINKS_TAKE_CELLS`,
    /// [`ArenaPlan::lay_cells`]).
    links_in_place: bool,
    /// How many publishes the session keeps for its other faces at once, each in a place of a
    /// link's batch (`HANDED_LEG_BYTES`).
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    handed_legs: usize,
    /// The bytes of each such place: the batch the session advertises, the most a publish sent
    /// after the handshake takes.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    handed_bytes: usize,
    /// The receive buffers of the groups the session may join: how many, and the bytes of each.
    #[cfg(feature = "group")]
    group_rx: (usize, usize),
    /// The slots of the datagrams the session's udp ports hold: how many, and the bytes of each.
    #[cfg(feature = "udp-listen")]
    port_rx: (usize, usize),
    /// The rows of the peers the session's udp ports take, one for each link it may hold.
    #[cfg(feature = "udp-listen")]
    port_peers: usize,
    /// The `udp/` ports the session listens on, each of which takes a cell of the links' table
    /// as a link does (`Self::cell_count`).
    #[cfg(feature = "udp-listen")]
    udp_ports: usize,
    /// The rows of the links over a program's transport: one holding queues for each link and
    /// group the session may hold, one holding none for each endpoint it listens on, and the bound
    /// each queue holds (`APP_LINK_QUEUE_BYTES`): `None` where the plan lays out no such table, as
    /// for a session whose links keep none ([`ArenaPlan::lay_program_queues`]).
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    program_queues: (usize, usize, Option<Quota>),
    /// Where the plan laid each table out in the arena: the endpoints' texts, the dial table's
    /// then the listen table's.
    #[cfg(not(wz_on_use))]
    texts_at: At,
    /// The receive pool's cells, its buffers' row and its heads' row one span.
    #[cfg(wz_links_lent)]
    rx_at: At,
    /// The transmit rings.
    #[cfg(wz_links_lent)]
    tx_at: At,
    /// The drivers' cells ([`ArenaPlan::holding_cells`]).
    #[cfg(not(wz_on_use))]
    cells_at: At,
    /// The groups' receive buffers.
    #[cfg(all(feature = "group", not(wz_on_use)))]
    group_rx_at: At,
    /// The ports' datagram slots, then their peers' rows, then their queue's.
    #[cfg(all(feature = "udp-listen", not(wz_on_use)))]
    ports_at: At,
    /// The reassembly buffers.
    #[cfg(all(not(wz_on_use), not(feature = "grow-with-peers")))]
    reassembly_at: At,
    /// The kept publishes' places, then their table.
    #[cfg(all(
        wz_one_lock,
        any(feature = "listen", feature = "group"),
        not(wz_on_use)
    ))]
    handed_at: At,
    /// The groups' rows ([`ArenaPlan::lay_group_rows`]).
    #[cfg(all(feature = "group", not(wz_on_use)))]
    group_rows_at: At,
    /// The ports' rows ([`ArenaPlan::lay_port_rows`]).
    #[cfg(all(feature = "listen", not(wz_on_use)))]
    port_rows_at: At,
    /// The queues of the links over a program's transport ([`ArenaPlan::lay_program_queues`]).
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    program_queues_at: At,
}

/// The flag of a cell of the links' tables: their count's ([`crate::LinkCount`]), which is the
/// session's lock kind's (`wz_runtime_coop::sync::LockKind::Flag`), and which the handles placed
/// in a cell are counted by. The one form every table a session's open lends is claimed by, so a
/// build claims a cell by one body; a table of another form is not one a session's tables take.
pub type LinkCellFlag = <crate::LinkCount as wz_runtime_coop::link_cells::CountKind>::Flag;

// The links' count names the flag the session's lock kind does, in every build.
const _: fn(
    core::marker::PhantomData<<SessionLock as wz_runtime_coop::sync::LockKind>::Flag>,
) -> core::marker::PhantomData<LinkCellFlag> = core::convert::identity;

/// What the session's links take their parts through: the records the arena lends the transport;
/// their pipelines' buffers and the cells it lends their drivers; or the heap where the tables
/// take their memory on use.
#[cfg(wz_links_lent)]
pub(crate) type LinkSource = LinkRecords<LinkCellFlag>;
#[cfg(all(wz_link_pipeline, not(wz_on_use)))]
pub(crate) struct LinkSource {
    /// Where each link's buffers come from, the heap in its pipeline's shape.
    pub(crate) buffers: PipelineBuffers<LinkCellFlag>,
    /// Where the links' drivers are placed, as the links' kind names it: the cells the plan laid
    /// out, none for a plan with no such table.
    pub(crate) cells: <crate::LinkCount as CountKind>::Cells,
}
#[cfg(wz_on_use)]
pub(crate) type LinkSource = <crate::LinkCount as CountKind>::Buffers;

/// The tables a session's transport is lent (`TransportRows::laid`), or, where the tables take
/// their memory on use, counted from its rows (`TransportRows::counted`).
pub(crate) struct TransportTables {
    /// Where the links take their parts: the tables of their buffers and the cells of their
    /// drivers; where the tables take their memory on use, the heap, each link a buffer and slots
    /// of the session's batch of its own.
    pub(crate) links: LinkSource,
    /// Where the receive buffers of the groups the session may join come from, as the links' kind
    /// names it (`wz_runtime_coop::link_cells::CountKind::Groups`): a buffer of the arena for each
    /// group the plan counts, none for a plan that counts no group; where the tables take their
    /// memory on use, each group's own of the plan's group batch, taken as it is joined.
    #[cfg(feature = "group")]
    pub(crate) groups: <crate::LinkCount as CountKind>::Groups,
    /// What each of the session's reassembly Routers stages its chains as, with the most chains
    /// one holds open at once: the table of buffers the links share, lent; where the tables take
    /// their memory on use, the length of a chain's own buffer, taken at its first fragment.
    pub(crate) reassembly: ChainSource,
    /// The rows of the endpoints' texts, none written: lent, or, where the tables take their
    /// memory on use, counted to the endpoints the config names and taken at the first written.
    pub(crate) endpoints: EndpointTexts<crate::StatePolicy>,
    /// The places of the publishes the session keeps for its other faces: lent, or, where the
    /// tables take their memory on use, its own, counted to the plan's.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    pub(crate) handed: HandedTable,
}

impl TransportRows {
    /// The rows of no transport: a vacant plan's.
    const NONE: Self = Self {
        links: 0,
        #[cfg(wz_links_lent)]
        rx_buffers: 0,
        link_bytes: 0,
        slot_bytes: 0,
        reassembly_bytes: 0,
        reassembly_chains: 0,
        face_chains: 0,
        endpoint_rows: (0, 0),
        cell_bytes: 0,
        links_in_place: false,
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        handed_legs: 0,
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        handed_bytes: 0,
        #[cfg(feature = "group")]
        group_rx: (0, 0),
        #[cfg(feature = "udp-listen")]
        port_rx: (0, 0),
        #[cfg(feature = "udp-listen")]
        port_peers: 0,
        #[cfg(feature = "udp-listen")]
        udp_ports: 0,
        #[cfg(all(feature = "app-transport", not(wz_on_use)))]
        program_queues: (0, 0, None),
        #[cfg(not(wz_on_use))]
        texts_at: At::START,
        #[cfg(wz_links_lent)]
        rx_at: At::START,
        #[cfg(wz_links_lent)]
        tx_at: At::START,
        #[cfg(not(wz_on_use))]
        cells_at: At::START,
        #[cfg(all(feature = "group", not(wz_on_use)))]
        group_rx_at: At::START,
        #[cfg(all(feature = "udp-listen", not(wz_on_use)))]
        ports_at: At::START,
        #[cfg(all(not(wz_on_use), not(feature = "grow-with-peers")))]
        reassembly_at: At::START,
        #[cfg(all(
            wz_one_lock,
            any(feature = "listen", feature = "group"),
            not(wz_on_use)
        ))]
        handed_at: At::START,
        #[cfg(all(feature = "group", not(wz_on_use)))]
        group_rows_at: At::START,
        #[cfg(all(feature = "listen", not(wz_on_use)))]
        port_rows_at: At::START,
        #[cfg(all(feature = "app-transport", not(wz_on_use)))]
        program_queues_at: At::START,
    };

    /// The storage of the queues of the links over a program's transport, lent of `arena` zeroed
    /// as the plan laid it out ([`ArenaPlan::lay_program_queues`]): `None` where it laid out none.
    /// Each byte is zero where the arena's memory is, so a row no link writes stays unwritten.
    /// Where the arena's memory gives each link its queues (`per_link`,
    /// [`ArenaMemory::link_queues`]) the rows alone are lent, each link taking its queues of that
    /// memory as it takes its row ([`ArenaPlan::reserved_over`] reserved no more).
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    pub(crate) fn program_queues_from(
        &self,
        laid: &Laid,
        per_link: Option<&'static dyn LinkQueueMemory>,
    ) -> Option<LentQueues> {
        let (rows, bare, Some(queue)) = self.program_queues else {
            return None;
        };
        let at = self.program_queues_at;
        if let Some(memory) = per_link {
            let span = laid.zeroed_span(at, LentQueues::table_bytes(rows, bare, queue)?);
            // SAFETY: as below, the span holding the head and the rows alone.
            return Some(unsafe { LentQueues::over_rows(span, rows, bare, queue, memory) });
        }
        let span = laid.zeroed_span(at, LentQueues::bytes(rows, bare, queue)?);
        // SAFETY: the plan laid the span out for the table alone, now zero, on an arena's
        // alignment, of the bytes the rows and their queues take, and it is the arena's, a count of
        // whose block the rows are lent with (`SessionArena::keeps_rows`).
        Some(unsafe { LentQueues::over(span, rows, bare, queue) })
    }

    /// The queues of the links over a program's transport as a memory that gives each link its own
    /// gives them (`ArenaMemory::link_queues`): the bytes the table of their rows takes in the
    /// arena, how many rows hold queues, and the bytes of one row's. `None` where the plan laid out
    /// no such table.
    #[cfg(all(feature = "app-transport", wz_rows_held))]
    pub(crate) fn queues_apart(&self) -> Option<(usize, usize, usize)> {
        let (rows, bare, queue) = self.program_queues;
        let queue = queue?;
        Some((
            LentQueues::table_bytes(rows, bare, queue)?,
            rows,
            LentQueues::row_bytes(queue),
        ))
    }

    /// Hand `each` the buffers the transport takes on use, each row the most the session's links
    /// and groups take of it together, as [`Self::counted`] counts them.
    #[cfg(all(wz_on_use, feature = "memory-rows"))]
    pub(crate) fn taken_on_use(&self, each: &mut dyn FnMut(ArenaRow)) {
        let mut row = |name, count, entry_bytes| {
            each(ArenaRow {
                name,
                count,
                entry_bytes,
            });
        };
        row(ArenaPart::LinkReceiveBuffers, self.links, self.rx_bytes());
        row(ArenaPart::LinkTransmitSlots, self.links, self.ring_bytes());
        row(
            ArenaPart::ReassemblyBuffers,
            self.reassembly_chains,
            self.reassembly_bytes,
        );
        #[cfg(feature = "group")]
        row(
            ArenaPart::LinkGroupReceiveBuffers,
            self.group_rx.0,
            self.group_rx.1,
        );
        #[cfg(feature = "udp-listen")]
        row(
            ArenaPart::LinkPortDatagramSlots,
            self.port_rx.0,
            self.port_rx.1,
        );
    }

    /// The transport's tables, each made in `laid` where the plan laid it out. Where chains grow
    /// (`grow-with-peers`) their table is `reassembly`, of the allocator
    /// ([`Self::growing_chains`]), and none is laid out.
    #[cfg(not(wz_on_use))]
    pub(crate) fn laid(
        &self,
        laid: &Laid,
        #[cfg(feature = "grow-with-peers")] reassembly: HeapChains<LinkCellFlag>,
    ) -> TransportTables {
        let (dials, listens) = self.endpoint_rows;
        TransportTables {
            links: self.links_from(laid),
            #[cfg(feature = "group")]
            groups: self.group_rx_from(laid),
            // A chain's buffer is claimed when its first fragment arrives and given back when it
            // ends; the session holds the table for its life.
            #[cfg(not(feature = "grow-with-peers"))]
            reassembly: LentChainTable::over(
                laid.byte_cells_of::<LinkCellFlag>(
                    self.reassembly_at,
                    self.reassembly_bytes,
                    self.reassembly_chains,
                ),
                self.face_chains,
            ),
            #[cfg(feature = "grow-with-peers")]
            reassembly,
            endpoints: EndpointTexts::over(
                laid.table(self.texts_at, dials),
                laid.table(
                    self.texts_at
                        .past_rows(dials, core::mem::size_of::<EndpointRow>()),
                    listens,
                ),
            ),
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            handed: HandedTable::over(
                laid.byte_cells_of::<LinkCellFlag>(
                    self.handed_at,
                    self.handed_bytes,
                    self.handed_legs,
                ),
                laid.table(
                    self.handed_at
                        .past_cells(self.handed_bytes, self.handed_legs),
                    self.handed_legs,
                ),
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
        #[cfg(not(feature = "grow-with-peers"))]
        let reassembly = HeapChains::try_sized(
            self.reassembly_bytes,
            self.reassembly_chains,
            self.face_chains,
        )
        .ok_or(ArenaRefused::NoMemory {
            bytes: HeapByteCells::<LinkCellFlag>::COUNT_BYTES,
        })?;
        #[cfg(feature = "grow-with-peers")]
        let reassembly = self.growing_chains()?;
        Ok(TransportTables {
            #[cfg(not(wz_link_pipeline))]
            links: HeapBuffers::slotted(self.rx_bytes(), LINK_TX_SLOTS, self.slot_bytes),
            #[cfg(wz_link_pipeline)]
            links: PipelineBuffers::sized(self.link_bytes),
            #[cfg(feature = "group")]
            groups: self.groups_sized(),
            reassembly,
            endpoints: EndpointTexts::counted(dials, listens),
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            handed: HandedTable::counted(self.handed_bytes, self.handed_legs),
        })
    }

    /// The session's chain table where chains grow (`grow-with-peers`): buffers each taken empty of
    /// the allocator as its chain starts and grown as the chain is written, up to the session's
    /// `transport/link/rx/max_message_size`, which its Routers hold a chain to; and the most chains
    /// one Router or one face's own buffers hold open at once, which alone bound them. No count of
    /// the session's bounds the table: zenoh keeps a defragmentation buffer for each channel of
    /// each link (`io/zenoh-transport/src/common/defragmentation.rs` @
    /// `pub(crate) struct DefragBuffer {`), and zenoh-pico two for each peer, neither counted
    /// across the peers, so a session whose peers all fragment at once rejoins a message of each.
    /// `REASSEMBLY_CHAINS` bounds the buffers an open lends. Refused where the allocator has no
    /// room for the table's count, the one thing taken now.
    #[cfg(feature = "grow-with-peers")]
    pub(crate) fn growing_chains(&self) -> Result<HeapChains<LinkCellFlag>, ArenaRefused> {
        HeapChains::try_growing(usize::MAX, self.face_chains).ok_or(ArenaRefused::NoMemory {
            bytes: HeapByteCells::<LinkCellFlag>::COUNT_BYTES,
        })
    }

    /// The length of each receive buffer of the links: [`LINK_RX_BATCHES`] batches' room.
    #[cfg(any(
        wz_links_lent,
        all(wz_on_use, any(not(wz_link_pipeline), feature = "memory-rows"))
    ))]
    const fn rx_bytes(&self) -> usize {
        self.link_bytes.saturating_mul(LINK_RX_BATCHES)
    }

    /// The length of each link's transmit ring: [`LINK_TX_SLOTS`] slots.
    #[cfg(any(wz_links_lent, all(wz_on_use, feature = "memory-rows")))]
    const fn ring_bytes(&self) -> usize {
        self.slot_bytes.saturating_mul(LINK_TX_SLOTS)
    }

    /// The cells of the links' table: one for each link the session may hold, where its links
    /// take one beside their holder's place (`Self::links_in_place`), and one for each `udp/`
    /// port it listens on, whose port is placed in a cell of the table, so a port listened on
    /// again after the open takes nothing of the heap.
    const fn cell_count(&self) -> usize {
        let links = if self.links_in_place { 0 } else { self.links };
        #[cfg(feature = "udp-listen")]
        {
            links.saturating_add(self.udp_ports)
        }
        #[cfg(not(feature = "udp-listen"))]
        {
            links
        }
    }

    /// The rows the links' records are lent from: the pool of receive buffers the links share,
    /// each held by a link only while it holds something of its own in it, a transmit ring for
    /// each link the session may hold ([`LINK_TX_SLOTS`] slots of `slot_bytes`), which the links
    /// claim as they open and give back as they go, and the cells of their drivers.
    #[cfg(wz_links_lent)]
    pub(crate) const fn link_rows(&self) -> LinkRows {
        LinkRows {
            links: self.links,
            rx_buffers: self.rx_buffers,
            rx_len: self.rx_bytes(),
            slot_len: self.slot_bytes,
            ring_len: self.ring_bytes(),
            cells: self.cell_count(),
            cell_bytes: self.cell_bytes,
            rx_at: self.rx_at,
            tx_at: self.tx_at,
            cells_at: self.cells_at,
        }
    }

    /// The links' records, made in `laid` ([`LinkRows::laid`]).
    #[cfg(wz_links_lent)]
    pub(crate) fn links_from(&self, laid: &Laid) -> LinkSource {
        self.link_rows().laid(laid)
    }

    /// The links' buffers, each link's its pipeline's, and the cells of their drivers made in
    /// `laid`.
    #[cfg(all(wz_link_pipeline, not(wz_on_use)))]
    pub(crate) fn links_from(&self, laid: &Laid) -> LinkSource {
        LinkSource {
            buffers: PipelineBuffers::sized(self.link_bytes),
            cells: (self.cell_bytes != 0)
                .then(|| {
                    laid.byte_cells_of::<LinkCellFlag>(
                        self.cells_at,
                        self.cell_bytes,
                        self.cell_count(),
                    )
                })
                .into(),
        }
    }

    /// The receive buffers of the groups the session may join, made in `laid`: a buffer of the
    /// groups' batch for each group the plan counts, which a group claims when it is joined, so a
    /// joined group's datagram is read where the session's memory holds it. `None` for a plan that
    /// counts no group, which laid no table of them out.
    #[cfg(all(feature = "group", not(wz_on_use)))]
    pub(crate) fn group_rx_from(&self, laid: &Laid) -> Option<LentByteCells<LinkCellFlag>> {
        let (buffers, bytes) = self.group_rx;
        (buffers > 0).then(|| laid.byte_cells_of(self.group_rx_at, bytes, buffers))
    }

    /// Where the plan laid the groups' rows out ([`ArenaPlan::lay_group_rows`]).
    #[cfg(all(feature = "group", not(wz_on_use)))]
    pub(crate) const fn group_rows_at(&self) -> At {
        self.group_rows_at
    }

    /// The rows of the table of groups the plan lays out, one for each group it counts
    /// (`ArenaPlan::lay_group_rows`), which the open lends the table.
    #[cfg(all(feature = "group", not(wz_on_use)))]
    pub(crate) const fn group_rows(&self) -> usize {
        self.group_rx.0
    }

    /// The rows the plan counts for the texts of the endpoints the session dials, and of those it
    /// listens on: what the open admits the texts against before it takes anything.
    pub(crate) const fn endpoint_rows(&self) -> (usize, usize) {
        self.endpoint_rows
    }

    /// The rows of the ports the plan counts, one for each endpoint the session listens on
    /// (`ArenaPlan::lay_port_rows`): what the open's lend takes them by, before any endpoint's
    /// text is written in its row.
    #[cfg(feature = "listen")]
    pub(crate) const fn port_rows(&self) -> usize {
        self.endpoint_rows.1
    }

    /// Where the plan laid the ports' rows out ([`ArenaPlan::lay_port_rows`]).
    #[cfg(all(feature = "listen", not(wz_on_use)))]
    pub(crate) const fn port_rows_at(&self) -> At {
        self.port_rows_at
    }

    /// The groups' buffers where the tables take their memory on use: each group's own, as long
    /// as the buffer the arena would lend it (`Self::group_rx_from`), a burst of the plan's group
    /// batch;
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
    /// links of their peers take them, and the rows of their peers and of those datagrams, made in
    /// `laid`: the ports share them, a slot of the links' batch for each datagram, a peer's row for
    /// each link the session may hold. `None` for a plan that listens on no `udp/` endpoint, which
    /// laid none of them out.
    #[cfg(all(feature = "udp-listen", not(wz_on_use)))]
    pub(crate) fn ports_from(&self, laid: &Laid) -> Option<LentPorts<LinkCellFlag>> {
        let (slots, bytes) = self.port_rx;
        (slots > 0).then(|| {
            let read = laid.byte_cells_of::<LinkCellFlag>(self.ports_at, bytes, slots);
            let peers_at = self.ports_at.past_cells(bytes, slots);
            let queue_at = peers_at.past_rows(self.port_peers, core::mem::size_of::<PortPeerRow>());
            let rows = PortRows::over(
                laid.table(peers_at, self.port_peers),
                laid.table(queue_at, slots),
            );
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

/// The rows of a session's state ([`ArenaPlan::session`]): the engine's record of its own
/// declarations, the application's tables, its pending gets and what its faces' peers write and
/// are owed, and the key arena every keyed row keeps its key in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionRows {
    /// The rows of the engine's record of the session's declarations.
    entities: EntityRows,
    /// The tables of pending gets, and the rows of each.
    gets: GetTables,
    /// The tables of what each face's peer writes and is owed, and the rows of each.
    peers: FacePeers,
    /// [`FacePeers::sets`] of `peers`, read once as they are laid out: the open and the lays
    /// read the count at each of their sites, and reckon it again at none.
    face_sets: usize,
    /// The queries held for the queryables' callbacks at once (`MAX_PENDING_FINALS`).
    held_queries: usize,
    /// The bytes of blocks of the key arena (`KEY_ARENA_BYTES`).
    key_bytes: usize,
    /// The bytes of the Requests the session's reader keeps while links owe answers, none for a
    /// session of datagram links alone, which keeps none.
    #[cfg(wz_owes_answers)]
    kept_bytes: usize,
    /// The bytes of the chunks the session's advanced publishers' caches keep their samples in
    /// (`ADVANCED_CACHE_BYTES` held to whole chunks) and its advanced subscribers hold samples
    /// back in, a share for each, none for no cache.
    #[cfg(feature = "advanced")]
    cache_bytes: usize,
    /// The rows of the session's gossip (`wz_gossip_rows`), none for a session that does not
    /// gossip.
    #[cfg(wz_gossip_rows)]
    gossip: GossipRowCounts,
    /// The replies the gets that consolidate hold to their Finals, a row each, shared by every get
    /// of the session (`MAX_PENDING_REPLIES`).
    #[cfg(feature = "query")]
    held_replies: usize,
    /// Where the plan laid the kept Requests' place out.
    #[cfg(all(wz_owes_answers, not(wz_on_use)))]
    kept_at: At,
    /// Where it laid the gossip's rows out: its nodes', its faces', then the span it owes in.
    #[cfg(all(wz_gossip_rows, not(wz_on_use)))]
    gossip_at: At,
    /// Where it laid the peers' pools out and the bytes of their rows, which their lend lends
    /// several spans of (`lend_peer_pools`).
    #[cfg(wz_face_spans)]
    pools_at: (At, usize),
    /// Where it laid the face table's places out and their bytes ([`ArenaPlan::lay_face_rows`]).
    #[cfg(wz_face_spans)]
    face_rows_at: (At, usize),
}

impl SessionRows {
    /// The rows of no session: a vacant plan's.
    const NONE: Self = Self {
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
        face_sets: FacePeers::sets_of(0, false),
        held_queries: 0,
        key_bytes: 0,
        #[cfg(wz_owes_answers)]
        kept_bytes: 0,
        #[cfg(feature = "advanced")]
        cache_bytes: 0,
        #[cfg(wz_gossip_rows)]
        gossip: GossipRowCounts::NONE,
        #[cfg(feature = "query")]
        held_replies: 0,
        #[cfg(all(wz_owes_answers, not(wz_on_use)))]
        kept_at: At::START,
        #[cfg(all(wz_gossip_rows, not(wz_on_use)))]
        gossip_at: At::START,
        #[cfg(wz_face_spans)]
        pools_at: (At::START, 0),
        #[cfg(wz_face_spans)]
        face_rows_at: (At::START, 0),
    };

    /// Where the plan laid the kept Requests' place out.
    #[cfg(all(wz_owes_answers, not(wz_on_use)))]
    pub(crate) const fn kept_at(&self) -> At {
        self.kept_at
    }

    /// Where the plan laid the gossip's rows out.
    #[cfg(all(wz_gossip_rows, not(wz_on_use)))]
    pub(crate) const fn gossip_at(&self) -> At {
        self.gossip_at
    }

    /// Where the plan laid the peers' pools out, and the bytes of their rows.
    #[cfg(wz_face_spans)]
    pub(crate) const fn pools_at(&self) -> (At, usize) {
        self.pools_at
    }

    /// Where the plan laid the face table's places out, and their bytes.
    #[cfg(wz_face_spans)]
    pub(crate) const fn face_rows_at(&self) -> (At, usize) {
        self.face_rows_at
    }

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

    /// The bytes of the place the Requests read while their links owe answers are kept in
    /// (`KEPT_REQUEST_BYTES`), none for a session of datagram links alone, whose read stops at the
    /// first answer it owes instead (docs/design/reader-stops-for-room.md, section 5).
    #[cfg(wz_owes_answers)]
    pub fn kept_bytes(&self) -> usize {
        self.kept_bytes
    }

    /// How many queries the session holds for its queryables' callbacks at once
    /// (`MAX_PENDING_FINALS`): the rows of the Finals held and of the requests refused.
    pub fn held_queries(&self) -> usize {
        self.held_queries
    }

    /// What counts the ABI's places ([`PlaceRow::count`]): the rows of each kind of the session's
    /// entities, and, in a build with the advanced plane, the bytes of the chunks its advanced
    /// publishers' caches keep their samples in (`ADVANCED_CACHE_BYTES` held to whole chunks) and
    /// its advanced subscribers hold samples back in, a share for each it holds at once
    /// (`HOLD_BACK_BYTES`), reserved whole at its declaration so no cache and no other subscriber
    /// takes it.
    pub const fn kind_rows(&self) -> KindRows {
        let rows = KindRows::new(self.entities.kinds);
        #[cfg(feature = "advanced")]
        let rows = rows.holding_cache(self.cache_bytes);
        rows
    }

    /// The rows of the session's gossip, lent in the order the plan lays them out, or, where the tables take their memory on use, taken of the allocator
    /// at the open: none for a session that does not gossip.
    #[cfg(wz_gossip_rows)]
    pub fn gossip(&self) -> GossipRowCounts {
        self.gossip
    }

    /// How many replies the gets that consolidate hold to their Finals at once, of every get of the
    /// session (`MAX_PENDING_REPLIES`).
    #[cfg(feature = "query")]
    pub fn held_replies(&self) -> usize {
        self.held_replies
    }
}

/// The rows of the places the engine lays out beside the session's tables
/// ([`ArenaPlan::places`], `ArenaPlan::holding`): the lookup's sockets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlaceRows {
    /// The bytes of the place of the looks ([`HeldPlaces::with_lookup`]), `0` for none: one the plan
    /// lays out, or, where the tables take their memory on use, one the open takes of the allocator.
    #[cfg(feature = "lookup-walk")]
    lookup_bytes: usize,
    /// Where the plan laid the ABI's places out, each row's table after the one before it
    /// ([`ArenaPlan::holding_places`]).
    #[cfg(not(wz_on_use))]
    places_at: At,
    /// Where it laid the looks' place out.
    #[cfg(all(feature = "lookup-walk", not(wz_on_use)))]
    lookup_at: At,
    /// Where it laid the faces' rooms' place out ([`ArenaPlan::holding_rooms`]).
    #[cfg(not(wz_on_use))]
    rooms_at: At,
    /// The waits a read makes at once ([`PlanShape::read_waits`]), each a row of the arena where
    /// it holds the tables, and where they take their memory on use the count of the room the open
    /// takes of the heap.
    waits: usize,
    /// Where it laid the read's waits out.
    #[cfg(not(wz_on_use))]
    waits_at: At,
    /// Where it laid the runtime's span out ([`ArenaPlan::holding_runtime`]).
    #[cfg(not(wz_on_use))]
    runtime_at: At,
    /// Where it laid the link admission's place out.
    #[cfg(all(feature = "link-admission", not(wz_on_use)))]
    admission_at: At,
    /// Where it laid the link admission's rows out, one for each link of the plan.
    #[cfg(all(feature = "link-admission", not(wz_on_use)))]
    admission_rows_at: At,
    /// Where it laid the places of the faces' claims out, [`claim_rows`] of them.
    #[cfg(all(wz_leaders, not(wz_on_use)))]
    claims_at: At,
    /// Where it laid the entropy source's cell out, and its bytes.
    #[cfg(not(wz_on_use))]
    entropy: (At, usize),
    /// Where it laid the links' wake out, and its bytes: none for links that make no wake.
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    links_wake: (At, usize),
}

impl PlaceRows {
    /// The places of none: a vacant plan's.
    const NONE: Self = Self {
        #[cfg(feature = "lookup-walk")]
        lookup_bytes: 0,
        #[cfg(not(wz_on_use))]
        places_at: At::START,
        #[cfg(all(feature = "lookup-walk", not(wz_on_use)))]
        lookup_at: At::START,
        #[cfg(not(wz_on_use))]
        rooms_at: At::START,
        waits: 0,
        #[cfg(not(wz_on_use))]
        waits_at: At::START,
        #[cfg(not(wz_on_use))]
        runtime_at: At::START,
        #[cfg(all(feature = "link-admission", not(wz_on_use)))]
        admission_at: At::START,
        #[cfg(all(feature = "link-admission", not(wz_on_use)))]
        admission_rows_at: At::START,
        #[cfg(all(wz_leaders, not(wz_on_use)))]
        claims_at: At::START,
        #[cfg(not(wz_on_use))]
        entropy: (At::START, 0),
        #[cfg(all(feature = "app-transport", not(wz_on_use)))]
        links_wake: (At::START, 0),
    };

    /// Where the plan laid the ABI's places out.
    #[cfg(not(wz_on_use))]
    pub(crate) const fn places_at(&self) -> At {
        self.places_at
    }

    /// Where the plan laid the faces' rooms' place out.
    #[cfg(not(wz_on_use))]
    pub(crate) const fn rooms_at(&self) -> At {
        self.rooms_at
    }

    /// The waits a read of the session makes at once, which its room holds: read where the open
    /// takes the room of the heap, and over the arena's rows by [`Self::wait_room_from`].
    #[cfg(any(wz_on_use, test))]
    pub(crate) const fn waits(&self) -> usize {
        self.waits
    }

    /// The room of the read's waits, over the rows the plan laid out for them in `laid`: the
    /// open takes nothing of the heap for it, and the session's image holds it for the session's
    /// life.
    #[cfg(not(wz_on_use))]
    pub(crate) fn wait_room_from(&self, laid: &Laid) -> wz_runtime_coop::faces::WaitRows {
        let bytes = self
            .waits
            .saturating_mul(core::mem::size_of::<wz_runtime_coop::session_drive::LinkWait>());
        let rows = laid.span(self.waits_at, bytes).cast();
        // SAFETY: the plan laid the span out for the waits alone, `waits` rows of their size on an
        // arena's alignment, which is a wait's; it is the arena's, which the session's image holds
        // past its reader and every wait made in the rows, and nothing else is lent of it.
        unsafe { wz_runtime_coop::faces::WaitRows::over(rows, self.waits) }
    }

    /// Where the plan laid the runtime's span out.
    #[cfg(not(wz_on_use))]
    pub(crate) const fn runtime_at(&self) -> At {
        self.runtime_at
    }

    /// Where the plan laid the link admission's place out.
    #[cfg(all(feature = "link-admission", not(wz_on_use)))]
    pub(crate) const fn admission_at(&self) -> At {
        self.admission_at
    }

    /// Where the plan laid the link admission's rows out, one for each link of the plan
    /// ([`ArenaPlan::links`]).
    #[cfg(all(feature = "link-admission", not(wz_on_use)))]
    pub(crate) const fn admission_rows_at(&self) -> At {
        self.admission_rows_at
    }

    /// Where the plan laid the places of the faces' claims out, [`claim_rows`] of the plan's sets.
    #[cfg(all(wz_leaders, not(wz_on_use)))]
    pub(crate) const fn claims_at(&self) -> At {
        self.claims_at
    }

    /// The cell of the session's entropy source, in `laid` where the plan laid it out: a place of
    /// the bytes the plan laid out for it, on an arena's alignment, which the session's image
    /// holds for the session's life.
    #[cfg(not(wz_on_use))]
    pub(crate) fn entropy_from(&self, laid: &Laid) -> core::ptr::NonNull<u8> {
        laid.span(self.entropy.0, self.entropy.1)
    }

    /// The place of the links' wake, in `laid` where the plan laid it out: the bytes the plan laid
    /// out for it, on an arena's alignment, which the session's image holds for the session's
    /// life; `None` for a plan that laid none, whose links make no wake.
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    pub(crate) fn links_wake_from(&self, laid: &Laid) -> Option<core::ptr::NonNull<u8>> {
        let (at, bytes) = self.links_wake;
        (bytes != 0).then(|| laid.span(at, bytes))
    }

    /// The table each look takes its place from, made in `laid` where the plan laid it out: a
    /// table of one buffer, `None` for a plan that laid none, whose looks take a transmit slot
    /// of the links' ([`ArenaPlan::lay_lookup`]).
    #[cfg(all(feature = "lookup-walk", not(wz_on_use)))]
    pub(crate) fn lookup_from(&self, laid: &Laid) -> Option<LentByteCells<LinkCellFlag>> {
        (self.lookup_bytes != 0)
            .then(|| laid.byte_cells_of::<LinkCellFlag>(self.lookup_at, self.lookup_bytes, 1))
    }
}

/// What a session's arena holds, row by row, and the rows each layer lends its tables from
/// ([`Self::transport`], [`Self::session`], [`Self::places`]). The arena is the sum of the rows'
/// spans, each row laid out at the bytes of the rows before it, which the layer that lays it out
/// keeps as the offset its table is made at ([`At`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArenaPlan<const ROWS: usize = ARENA_ROWS> {
    /// The rows laid out, in order, the first `len` of them: a row is written when it is laid
    /// out, and the rows past `len` are [`ListedRows::UNLAID`]'s in every plan, so two plans of the same rows
    /// are equal. Kept where a plan is read row by row, a build that lays its plans out at the
    /// open, one that reports its sessions' arenas (`memory-rows`) and the tests: an open by a
    /// region reads `reserved` and the rows of each layer alone, so a region carries no table of
    /// rows.
    #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
    rows: ListedRows<ROWS>,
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
            #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
            rows: ListedRows::UNLAID,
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
    pub fn of(config: &CoopConfig, limits: &SessionLimits) -> Result<Self, ArenaRefused> {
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
/// it has no second kind of plan to make. A build whose sessions report their memory
/// (`memory-rows`) over an arena lists them all: its report is of the plan the open reserved by.
#[cfg(feature = "runtime-plan")]
pub(crate) type OpenPlan = ArenaPlan<
    {
        if cfg!(wz_rows_held) {
            ARENA_ROWS
        } else {
            0
        }
    },
>;

impl<const ROWS: usize> ArenaPlan<ROWS> {
    /// A plan of no rows, the place an open lays its plan out in ([`Self::count`]), listing the
    /// first `ROWS` rows it lays out: out of line, so the plan is made where its caller keeps it.
    #[cfg(feature = "runtime-plan")]
    #[inline(never)]
    pub(crate) const fn blank() -> Self {
        Self {
            rows: ListedRows::UNLAID,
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
    pub fn count(
        &mut self,
        config: &CoopConfig,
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
            let mut listed = ListedRows::UNLAID;
            for (at, row) in rows.iter().take(*len).enumerate() {
                assert!(listed.list(at, &row), "a listed row is listed again");
            }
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
        // A buffer holds a whole batch of either link, a stream link's length counted inside the
        // batch it negotiates (`STREAM_BATCH_LENGTH_BYTES`), and the handshake that comes before
        // any batch is negotiated; a slot holds what the session's links frame.
        let link_bytes = tried!(link_capacity(shape.batch, shape.handshake_bytes(), limits));
        self.transport = TransportRows {
            links,
            #[cfg(wz_links_lent)]
            rx_buffers: links,
            link_bytes,
            slot_bytes: slot_capacity(link_bytes, &shape),
            reassembly_bytes: 0,
            reassembly_chains: 0,
            face_chains: 0,
            endpoint_rows: (shape.dials, shape.listens),
            cell_bytes: 0,
            links_in_place: false,
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            handed_legs: 0,
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            handed_bytes: 0,
            #[cfg(feature = "group")]
            group_rx: (0, 0),
            #[cfg(feature = "udp-listen")]
            port_rx: (0, 0),
            #[cfg(feature = "udp-listen")]
            port_peers: 0,
            #[cfg(feature = "udp-listen")]
            udp_ports: 0,
            // Laid out by the open, which knows whether the session's links keep queues.
            #[cfg(all(feature = "app-transport", not(wz_on_use)))]
            program_queues: (
                links.saturating_add(shape.groups),
                shape.listens,
                Some(limits.app_link_queue_bytes()),
            ),
            #[cfg(not(wz_on_use))]
            texts_at: At::START,
            #[cfg(wz_links_lent)]
            rx_at: At::START,
            #[cfg(wz_links_lent)]
            tx_at: At::START,
            #[cfg(not(wz_on_use))]
            cells_at: At::START,
            #[cfg(all(feature = "group", not(wz_on_use)))]
            group_rx_at: At::START,
            #[cfg(all(feature = "udp-listen", not(wz_on_use)))]
            ports_at: At::START,
            #[cfg(all(not(wz_on_use), not(feature = "grow-with-peers")))]
            reassembly_at: At::START,
            #[cfg(all(
                wz_one_lock,
                any(feature = "listen", feature = "group"),
                not(wz_on_use)
            ))]
            handed_at: At::START,
            #[cfg(all(feature = "group", not(wz_on_use)))]
            group_rows_at: At::START,
            #[cfg(all(feature = "listen", not(wz_on_use)))]
            port_rows_at: At::START,
            #[cfg(all(feature = "app-transport", not(wz_on_use)))]
            program_queues_at: At::START,
        };
        // The largest message a link rejoins is decided before the lane that hands it on, so a
        // value over the build's is refused under its own name.
        self.transport.reassembly_bytes = self.lent_to::<{ caps::PICO_FRAG_MAX_BYTES }>(
            ArenaLimit::PicoFragMaxBytes,
            limits.pico_frag_max_bytes(),
        );
        // The session's one pool of chains, which every link's stage and every group's member rows
        // claim from and which bounds the chains a Router holds open: what they claim at once, up
        // to what the session states.
        let pool = match reassembly_pool(chains_claimed(links, shape.groups), limits) {
            Ok(pool) => pool,
            Err(refused) => {
                self.refuse(refused);
                0
            }
        };
        self.transport.reassembly_chains = pool;
        self.transport.face_chains = face_chains(pool);
        // The links' receive buffers, as `link_buffers` reads them.
        #[cfg(wz_links_lent)]
        match receive_buffers(links, limits) {
            Ok(rx_buffers) => self.transport.rx_buffers = rx_buffers,
            Err(refused) => self.refuse(refused),
        }
        self.session.key_bytes = self.lent_to::<{ caps::KEY_ARENA_BYTES }>(
            ArenaLimit::KeyArenaBytes,
            Quota::at_most(limits.key_arena_bytes()),
        );
        let faces = self.sized(shape.faces());
        // The texts of the endpoints the session dials and listens on, a text a row of one table
        // each, written once when it opens and named by place after
        // (`TransportRows::laid`): one row of the plan, the two tables' spans. Where the
        // tables take their memory on use the texts take their own rows, and none is laid out.
        #[cfg(not(wz_on_use))]
        {
            let (dial_rows, listen_rows) = self.transport.endpoint_rows;
            let texts = self.sized(
                match (
                    Arena::table_bytes::<EndpointRow>(dial_rows),
                    Arena::table_bytes::<EndpointRow>(listen_rows),
                ) {
                    (Some(dial), Some(listen)) => dial.checked_add(listen),
                    _ => None,
                },
            );
            self.transport.texts_at = self.put(ArenaPart::EndpointTexts, 1, texts);
        }
        // The links' rows are lent when the session opens, in this order
        // (`TransportRows::links_from`). Where the links take their buffers of the heap (the
        // tables' memory on use, or their pipeline's) each link takes its own as it opens, and
        // none is laid out.
        #[cfg(wz_links_lent)]
        {
            // Each receive buffer lies behind the head that counts its holders, the two one cell
            // of the table as it is lent (`Arena::counted_cells_bytes`). The plan reads the cell
            // as its two parts: the buffer, the batch up to the next head (the batch itself where
            // it is a whole number of heads), and the head, so the buffers' row is the batch the
            // session advertises and the two rows' spans are the cells' span whatever the batch.
            let rx_bytes = link_bytes.saturating_mul(LINK_RX_BATCHES);
            let buffer = match CountedByteCells::<core::cell::Cell<bool>>::stride_for(rx_bytes) {
                Some(cell) => cell.saturating_sub(CELL_HEAD),
                None => usize::MAX,
            };
            self.transport.rx_at = self.put(
                ArenaPart::LinkReceiveBuffers,
                self.transport.rx_buffers,
                buffer,
            );
            self.put(
                ArenaPart::LinkReceiveHeads,
                self.transport.rx_buffers,
                CELL_HEAD,
            );
            // A ring for each link, which bounds the links that open: a link the table has none
            // left for is not opened. Each holds the batches its ring is built for.
            self.transport.tx_at = self.put_table(
                ArenaPart::LinkTransmitSlots,
                links,
                self.transport.slot_bytes.saturating_mul(LINK_TX_SLOTS),
            );
        }
        // A receive buffer for each group the session may join, lent after the links' tables
        // (`TransportRows::group_rx_from`): as many as the plan counts groups, each of
        // `GROUP_RX_SLOTS` slots of the largest batch a group the config names states in its Join.
        // Every member states the same one, so each may send that much, and a datagram longer than a
        // slot is dropped: a batch past what an ABI admits is that ABI's to refuse (zenoh-pico's
        // `PICO_MULTICAST_BATCH_BYTES`), and is not shortened here. A config that names no group has
        // no table of them.
        #[cfg(feature = "group")]
        if shape.groups > 0 {
            let buffers = group_rows(shape.groups);
            let bytes = shape.group_batch.saturating_mul(GROUP_RX_SLOTS);
            self.transport.group_rx = (buffers, bytes);
            // Where the tables take their memory on use none is laid out: each group takes its
            // own buffer of the batch as it is joined (`TransportRows::groups_sized`).
            #[cfg(not(wz_on_use))]
            {
                self.transport.group_rx_at =
                    self.put_table(ArenaPart::LinkGroupReceiveBuffers, buffers, bytes);
            }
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
                self.transport.udp_ports = shape.udp_listens;
                // Where the tables take their memory on use none of them is laid out: the ports
                // take their rows and buffers of the heap, counted to these, as they use them
                // (`TransportRows::ports_sized`).
                #[cfg(not(wz_on_use))]
                {
                    self.transport.ports_at =
                        self.put_table(ArenaPart::LinkPortDatagramSlots, slots, link_bytes);
                    let peer_rows = self.sized(Arena::table_bytes::<PortPeerRow>(links));
                    self.put(ArenaPart::UdpPortPeers, 1, peer_rows);
                    let queue_rows = self.sized(Arena::table_bytes::<QueuedDatagram>(slots));
                    self.put(ArenaPart::UdpPortQueue, 1, queue_rows);
                }
            }
        }
        // The session's reassembly buffers, which its links share (`TransportRows::laid`).
        // Where the tables take their memory on use, or chains grow, each chain takes its own,
        // and none is laid out.
        #[cfg(all(not(wz_on_use), not(feature = "grow-with-peers")))]
        {
            self.transport.reassembly_at = self.put_table(
                ArenaPart::ReassemblyBuffers,
                self.transport.reassembly_chains,
                self.transport.reassembly_bytes,
            );
        }
        // The publishes the session keeps for its other faces while a send holds it, each in a
        // place of a link's batch: a publish longer than one is dropped on every face, as one
        // that finds every place held is. Under `every-face` a publish that finds the session
        // held is dropped on every face, and the session reserves no place for one.
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        {
            let bytes = self.lent_to::<{ caps::HANDED_LEG_BYTES }>(
                ArenaLimit::HandedLegBytes,
                Quota::at_most(limits.handed_leg_bytes()),
            );
            // A publish is sent after the handshake, within the batch the two sides negotiate,
            // which is at most the advertised one: the handshake's room is no place's.
            let batch = shape.batch as usize;
            let legs = match (shape.keeps_handed, bytes.checked_div(batch)) {
                (true, Some(legs)) => legs,
                _ => 0,
            };
            self.transport.handed_legs = legs;
            self.transport.handed_bytes = batch;
            // Counted in both forms; laid out only where the arena lends them.
            #[cfg(not(wz_on_use))]
            {
                self.transport.handed_at = self.put_table(ArenaPart::HandedLegPlaces, legs, batch);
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
        // The region lays the lists out at the build's bound; the limit is still held, so a config
        // over the build's is refused under its name.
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
        let tables = self.sized(
            faces.checked_add(cfg!(any(feature = "local-queryable", wz_own_snapshot)) as usize),
        );
        self.session.gets = GetTables {
            rows: RequesterRows {
                queries,
                liveliness_gets,
            },
            tables,
        };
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
        let pools = match pool_rows(limits, faces, shape.member_keyexpr_groups()) {
            Ok(pools) => pools,
            Err(refused) => {
                self.refuse(refused);
                NO_POOL_ROWS
            }
        };
        let peers = FacePeers {
            rows,
            tables: faces,
            pools,
            dial: shape.dial_role(),
        };
        self.session.face_sets = peers.sets();
        self.session.peers = peers;
        // Each kind one area: a pool every face shares (`pool_rows`); none in a build whose faces
        // keep those rows inline, as a region of the dial role's face alone does.
        #[cfg(wz_face_spans)]
        if SHARES_ROWS {
            let pools = self.session.peers.pools;
            let aliases = self.sized(pools.alias_bytes());
            let at = self.put(ArenaPart::PeerAliasPool, 1, aliases);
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
            self.session.pools_at = (at, self.laid_since(at));
        }
        self.session.held_queries = if cfg!(feature = "queryable") {
            self.lent_to::<{ caps::MAX_PENDING_FINALS }>(
                ArenaLimit::MaxPendingFinals,
                limits.max_pending_finals(),
            )
        } else {
            0
        };
        // The Requests the session keeps while a link owes answers: a stream's alone, whose peer
        // makes room only by reading what this session reads on for.
        #[cfg(wz_owes_answers)]
        if shape.streams {
            self.session.kept_bytes = crate::engine::KEPT_REQUEST_BYTES;
            // Where the tables take their memory on use the place is taken at the open apart from
            // the arena (`OwnHandle`), and none is laid out.
            #[cfg(not(wz_on_use))]
            {
                self.session.kept_at = self.put(
                    ArenaPart::KeptRequests,
                    1,
                    crate::engine::KEPT_REQUEST_BYTES,
                );
            }
        }
        #[cfg(feature = "advanced")]
        {
            // The caches' memory is as many chunks as the limit's bytes hold, and nothing beside
            // them: the class is derived here, in the one place the session's memory is planned.
            let caches = wz_session_core::cache_chunk::table_bytes(self.lent(
                ArenaLimit::AdvancedCacheBytes,
                Quota::at_most(caps::ADVANCED_CACHE_BYTES),
                caps::ADVANCED_CACHE_BYTES,
            ));
            // Each advanced subscriber the session holds at once reserves its share of the same
            // memory at its declaration, whole chunks of the same class.
            let hold_backs = self
                .session
                .entities
                .of_kind(EntityKind::AdvancedSubscriber)
                .saturating_mul(wz_session_core::cache_chunk::HOLD_BACK_BYTES);
            // Laid out where the ABI keeps a place for its caches (`PlacesPer::SessionCache`).
            self.session.cache_bytes = caches.saturating_add(hold_backs);
        }
        // The rows of the gossip of a session that may gossip, where it is held in rows: its
        // nodes, a row for each face that is a link's (the dial role's and each one beside it),
        // and the span it owes in.
        #[cfg(wz_gossip_rows)]
        if shape.gossips {
            let faces = self.sized(
                (shape.dial_role() as usize)
                    .checked_add(faces_beside(shape.max_faces, shape.groups)),
            );
            self.session.gossip = GossipRowCounts {
                nodes: gossip_rows::NODE_ROWS,
                faces,
                owed_bytes: gossip_rows::OWED_BYTES,
            };
            #[cfg(not(wz_on_use))]
            {
                self.session.gossip_at = self.put(
                    ArenaPart::GossipNodes,
                    gossip_rows::NODE_ROWS,
                    core::mem::size_of::<gossip_rows::NodeRowOf>(),
                );
                self.put(
                    ArenaPart::GossipFaces,
                    faces,
                    core::mem::size_of::<gossip_rows::FaceRowOf>(),
                );
                self.put(ArenaPart::GossipOwed, gossip_rows::OWED_BYTES, 1);
            }
        }
        // The waits the session's read makes at once, held in the image where it holds the
        // tables, so the read gathers each wait into rows the open took nothing of the heap for.
        self.places.waits = shape.read_waits();
        #[cfg(not(wz_on_use))]
        {
            self.places.waits_at = self.put(
                ArenaPart::ReadWaits,
                self.places.waits,
                core::mem::size_of::<wz_runtime_coop::session_drive::LinkWait>(),
            );
        }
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

    /// The links the session may hold at once ([`links_of`]), whose buffers the plan holds: the
    /// rows of the session's link admission too.
    pub fn links(&self) -> usize {
        self.transport.links
    }

    /// The room of one batch of a link, the bytes of each of its slots and of each of the
    /// [`LINK_RX_BATCHES`] batches its receive buffer holds: the batch the session advertises, or the
    /// handshake's room where that is wider ([`LINK_HANDSHAKE_BYTES`]), whether the arena lends the
    /// links their buffers or each link takes its own of the heap as it opens.
    pub const fn link_bytes(&self) -> usize {
        self.transport.link_bytes
    }

    /// The bytes of each of a link's transmit slots (`slot_capacity`).
    pub const fn slot_bytes(&self) -> usize {
        self.transport.slot_bytes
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
            history_queryables: rows.history_queryables,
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
    pub fn peers(&self) -> &FacePeers {
        &self.session.peers
    }

    /// The sets of face tables the arena lends ([`FacePeers::sets`] of [`Self::peers`]), read
    /// once as the plan laid the peers out.
    pub fn face_sets(&self) -> usize {
        self.session.face_sets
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

    /// Add a row, and answer where it lies in the arena: the bytes the rows before it take
    /// ([`Self::next_at`]). A plan has room for every row of the build with every feature
    /// (`ARENA_ROWS`); a row past them is refused as an arena past what the plan can lay out,
    /// which the plan keeps as its refusal unless it holds an earlier one ([`Self::settled`]).
    #[inline(never)]
    const fn put(&mut self, name: ArenaPart, count: usize, entry_bytes: usize) -> At {
        let at = self.next_at();
        let row = ArenaRow {
            name,
            count,
            entry_bytes,
        };
        if self.len >= ARENA_ROWS {
            self.refuse(ArenaRefused::TooLarge);
            return at;
        }
        let span = row.span();
        // A row the list cannot state is past what the plan can lay out, as one past the address
        // space is.
        #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
        let span = if self.rows.list(self.len, &row) {
            span
        } else {
            None
        };
        // Below `ARENA_ROWS`, checked above.
        self.len = self.len.saturating_add(1);
        self.reserve(span);
        at
    }

    /// Where the next row lies in the arena: the bytes the rows before it take, on
    /// [`ARENA_ALIGN`] as every row's span is and within 32 bits as the sum is ([`Self::reserve`]),
    /// so each row lies after every row before it and inside the bytes reserved once it is added.
    /// A sum past those, or off the alignment, is kept as the plan's refusal, the arena one the
    /// plan cannot lay out, and the row answered at the arena's start, which no open of a refused
    /// plan reads.
    const fn next_at(&mut self) -> At {
        match self.reserved {
            Some(sum) => match At::laid(sum) {
                Some(at) => at,
                None => {
                    self.refuse(ArenaRefused::TooLarge);
                    At::START
                }
            },
            None => At::START,
        }
    }

    /// The bytes the plan laid out from `at` on: the rows laid out since that row, itself among
    /// them, which a lender that lends several spans of them is given whole.
    #[cfg(wz_face_spans)]
    const fn laid_since(&self, at: At) -> usize {
        match self.reserved {
            Some(sum) => sum.saturating_sub(at.offset()),
            None => 0,
        }
    }

    /// Add `span` to the bytes the plan reserves, `None` for one past the address space or past
    /// the 32 bits an offset of the arena is counted in ([`At`]).
    const fn reserve(&mut self, span: Option<usize>) {
        self.reserved = match (self.reserved, span) {
            (Some(sum), Some(span)) => match sum.checked_add(span) {
                Some(sum) if sum <= u32::MAX as usize => Some(sum),
                _ => None,
            },
            _ => None,
        };
    }

    /// Add a table of `count` entries of `entry_bytes`, its entries the part `entries`: its record
    /// and its entries' flags, then its entries, as an arena lends a table of cells in one span
    /// (`Arena::byte_cells_bytes`). One row of the plan, whose record a reader of the rows reads
    /// off it ([`ArenaPart::record`]). A table of no entry takes neither. Answers where its
    /// record lies, its entries after it ([`At::past_cells`]).
    #[inline(never)]
    const fn put_table(&mut self, entries: ArenaPart, count: usize, entry_bytes: usize) -> At {
        let at = self.next_at();
        // What a table of cells is made without (`Laid`): a count its record's links hold and a
        // size its record's word holds, refused here, once, as the plan is laid out.
        if count > wz_session_core::byte_cells::MOST_CELLS || entry_bytes > u32::MAX as usize {
            self.refuse(ArenaRefused::TooLarge);
        }
        self.reserve(Arena::span(LentByteCells::head_bytes(count)));
        self.put(entries, count, entry_bytes);
        at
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

    /// Lay out the ABI's places, `rows` ([`wz_capi_port::AbiPlaces::ROWS`]), lent after every
    /// other row: for each row a table of a place of its layout for the session, of one for each
    /// row the session keeps of its kind, or of one for the bytes the session gives its advanced
    /// caches. A row of no bytes, of a kind the session keeps no row of, or for the caches of a
    /// session that gives them no byte takes none, and where the tables take their memory on use none is laid out, the
    /// ABI taking each place of its own. Refused as past the address space for more rows than an
    /// ABI states at most ([`MOST_PLACE_ROWS`]), or for a row that asks for more alignment than a
    /// span of the arena starts on ([`ARENA_ALIGN`]), or as the plan keeps it otherwise. The plan
    /// is laid out where it lies; a refused one is no plan to open by.
    pub fn holding_places(&mut self, rows: &[PlaceRow]) -> Result<(), ArenaRefused> {
        self.lay_places(rows)?;
        self.settled()
    }

    /// The places of `Self::holding_places`, the plan not settled: refused here only for more
    /// rows than an ABI states or a row past the arena's alignment, and otherwise as the plan
    /// keeps it.
    pub(crate) const fn lay_places(&mut self, rows: &[PlaceRow]) -> Result<(), ArenaRefused> {
        if rows.len() > MOST_PLACE_ROWS {
            return Err(ArenaRefused::TooLarge);
        }
        #[cfg(not(wz_on_use))]
        let kinds = self.session.kind_rows();
        #[cfg(not(wz_on_use))]
        {
            self.places.places_at = self.next_at();
        }
        let mut rest = rows;
        while let Some((row, after)) = rest.split_first() {
            rest = after;
            if row.layout.align() > ARENA_ALIGN {
                return Err(ArenaRefused::TooLarge);
            }
            // Where the tables take their memory on use the ABI takes each place as it fills its
            // tables (`wz_capi_port::AbiPlaces::counted`), and none is laid out.
            #[cfg(not(wz_on_use))]
            match row.count(&kinds) {
                0 => {}
                count => {
                    self.put_table(ArenaPart::AbiPlaces(row.per), count, row.bytes(&kinds));
                }
            }
        }
        Ok(())
    }

    /// Have room for the place of the sockets of a dial walk that looks its node up, of `sockets`
    /// (the place [`HeldPlaces::with_lookup`] names for a region whose shape looks up, or the
    /// config's own where the open lays its plan out from it): the plan lays none out where a
    /// transmit slot of its links' holds it, which each look then takes before the walk's link
    /// does, and a table of one otherwise, once. A session that dials the endpoints its config
    /// lists asks for none. Refused as past the address space when the place asks for more
    /// alignment than a span of the arena starts on ([`ARENA_ALIGN`]).
    #[cfg(feature = "lookup-walk")]
    pub(crate) const fn lay_lookup(&mut self, sockets: Layout) -> Result<(), ArenaRefused> {
        if sockets.align() > ARENA_ALIGN {
            return Err(ArenaRefused::TooLarge);
        }
        if sockets.size() == 0 || self.places.lookup_bytes != 0 {
            return Ok(());
        }
        #[cfg(not(wz_on_use))]
        {
            let cell = crate::look_up::cell_holding(sockets);
            // Only links whose buffers the arena lends have transmit slots in it.
            if !cfg!(wz_links_lent) || self.transport.links == 0 || self.transport.slot_bytes < cell
            {
                self.places.lookup_bytes = cell;
                self.places.lookup_at = self.put_table(ArenaPart::Lookup, 1, cell);
            }
        }
        // Taken at the open apart from the arena.
        #[cfg(wz_on_use)]
        {
            self.places.lookup_bytes = sockets.size();
        }
        Ok(())
    }

    /// Lay out a table of a cell of `bytes` for each link's driver, which the stack places it in
    /// (`wz_runtime_coop::link_cells`, its `SessionLinks::link_cell_bytes`): a link the session
    /// opens then takes a cell and no memory of the heap. Laid out before the ABI's handle
    /// ([`Self::holding_places`]), once: a plan that holds the table already keeps it. A size of `0` adds
    /// no table, as a stack that places its links on the heap asks. The plan is laid out where it
    /// lies; a refused one is no plan to open by.
    pub fn holding_cells(&mut self, bytes: usize) -> Result<(), ArenaRefused> {
        self.lay_cells(bytes, false);
        self.settled()
    }

    /// The table of `Self::holding_cells`, the plan not settled: where `links_in_place` says
    /// each link is written whole in its holder's place, the ports' cells alone, and no table
    /// where the session listens on none.
    pub(crate) const fn lay_cells(&mut self, bytes: usize, links_in_place: bool) {
        if self.transport.cell_bytes != 0 || bytes == 0 {
            return;
        }
        self.transport.links_in_place = links_in_place;
        let count = self.transport.cell_count();
        if count == 0 {
            return;
        }
        let at = self.put_table(ArenaPart::LinkCells, count, bytes);
        #[cfg(not(wz_on_use))]
        {
            self.transport.cells_at = at;
        }
        #[cfg(wz_on_use)]
        let _ = at;
        self.transport.cell_bytes = bytes;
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
        let at = self.put(ArenaPart::LinkRooms, 1, bytes);
        #[cfg(not(wz_on_use))]
        {
            self.places.rooms_at = at;
        }
        #[cfg(wz_on_use)]
        let _ = at;
    }

    /// Lay out, where the session's links `keep` a table of their rows (a transport the program
    /// supplies, `SessionLinks::PROGRAM_QUEUES`), the storage of the rows and their queues, one
    /// span: a row for each link and group the session may hold, with the queues a link of any
    /// kind held to the session's `APP_LINK_QUEUE_BYTES` takes, and one of no queue for each
    /// endpoint it listens on (`LentQueues::bytes`), so no link or listener the session opens
    /// takes anything of the heap. Links that keep none, or a bound of none, lay out nothing.
    /// Laid out once, at the open, the plan not settled.
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    pub(crate) const fn lay_program_queues(&mut self, keep: bool) {
        let (rows, bare, queue) = self.transport.program_queues;
        let bytes = match queue {
            Some(queue) if keep => LentQueues::bytes(rows, bare, queue),
            _ => Some(0),
        };
        match bytes {
            Some(0) => self.transport.program_queues = (0, 0, None),
            Some(bytes) => {
                self.transport.program_queues_at = self.put(ArenaPart::ProgramLinkQueues, 1, bytes)
            }
            None => self.refuse(ArenaRefused::TooLarge),
        }
    }

    /// Lay out the span of `bytes` the session's runtime is placed in
    /// (`SessionArena::runtime_place`): its state, its task table and its timer table lie in the
    /// arena, and the block the arena lies in is given back once the session and the runtime's last
    /// holder (a waker or a join handle kept past the session among them) have let
    /// go. Laid out after every other row, once; a size of `0` adds none. The plan is laid out
    /// where it lies; a refused one is no plan to open by. None where the tables take their memory
    /// on use: no arena is reserved, and the runtime is made of the allocator.
    #[cfg(not(wz_on_use))]
    pub fn holding_runtime(&mut self, bytes: usize) -> Result<(), ArenaRefused> {
        self.lay_runtime(bytes);
        self.settled()
    }

    /// The span of `Self::holding_runtime`, the plan not settled.
    #[cfg(not(wz_on_use))]
    pub(crate) const fn lay_runtime(&mut self, bytes: usize) {
        if bytes != 0 && self.runtime_bytes == 0 {
            self.runtime_bytes = bytes;
            self.places.runtime_at = self.put(ArenaPart::RuntimeState, 1, bytes);
        }
    }

    /// Lay out the table of the groups' rows where the arena lends it, a row of `bytes` for each
    /// group the plan counts (`group`): each row holds its group's joins, the transport, transmit
    /// state and cells each join places there, and the group's member table, for the session's life
    /// (`crate::engine::group::GroupRows`). A plan that counts no group lays none out. Laid out
    /// once, at the open, the plan not settled.
    #[cfg(all(feature = "group", not(wz_on_use)))]
    pub(crate) const fn lay_group_rows(&mut self, bytes: usize) {
        let (groups, _) = self.transport.group_rx;
        if groups > 0 {
            self.transport.group_rows_at = self.put(ArenaPart::GroupRows, groups, bytes);
        }
    }

    /// Lay out the rows of the ports the session listens on where the arena lends them, a row of
    /// `row_bytes` for each port the plan counts (`wz_runtime_coop::faces::ListenRows`): each
    /// holds its port for the session's life. A plan that counts no port lays none out. Laid out once, at the open, the plan not settled.
    #[cfg(all(feature = "listen", not(wz_on_use)))]
    pub(crate) const fn lay_port_rows(&mut self, row_bytes: usize) {
        let (_, listens) = self.transport.endpoint_rows;
        if listens > 0 {
            let bytes = self.sized(wz_runtime_coop::faces::lent_port_bytes(listens, row_bytes));
            self.transport.port_rows_at = self.put(ArenaPart::PortRows, 1, bytes);
        }
    }

    /// Lay out the session's table of its faces, a span of one place of `bytes` for each place, the
    /// dial role's first (`engine::registry::FaceTable`): a place holds the face's row, its told
    /// column and the engine's record of the face, whose bytes the engine names, so the open lays
    /// the places out with its holds. Where faces come and go the open lends the places as one
    /// run, a set holding no row of its own beside its place. Laid out once, at the open, the plan
    /// not settled.
    #[cfg(wz_face_spans)]
    pub(crate) const fn lay_face_rows(&mut self, bytes: usize) {
        let place_bytes = self.sized(Arena::span(bytes));
        let at = self.put(ArenaPart::FaceRows, self.session.face_sets, place_bytes);
        self.session.face_rows_at = (at, self.laid_since(at));
    }

    /// Lay out the place of `bytes` the admission of a session that listens lies in, which the
    /// session's state owns and its links' leases reach by handles that count nothing, and its
    /// rows, one for each link the plan holds buffers for: the admission takes nothing of the heap.
    /// Laid out once, at the open, the plan not settled: a refusal is kept for `Self::settled`.
    #[cfg(all(feature = "link-admission", not(wz_on_use)))]
    pub(crate) const fn lay_admission(&mut self, bytes: usize) {
        self.places.admission_at = self.put(ArenaPart::LinkAdmissionState, 1, bytes);
        self.places.admission_rows_at = self.put(
            ArenaPart::LinkAdmissionRows,
            self.transport.links,
            wz_session_core::link_admission::LinkBook::row_bytes(),
        );
    }

    /// Lay out a place of `bytes`, a face's claim, for each of the plan's sets of face tables
    /// ([`claim_rows`]), where a read that leads a pass holds what it claims: the claims take
    /// nothing of the heap. Laid out once, at the open, the plan not settled: a refusal is kept for
    /// `Self::settled`.
    #[cfg(all(wz_leaders, not(wz_on_use)))]
    pub(crate) const fn lay_claims(&mut self, bytes: usize) {
        self.places.claims_at = self.put(
            ArenaPart::FaceClaims,
            claim_rows(self.session.face_sets),
            bytes,
        );
    }

    /// Lay out the cell of `bytes` the session's entropy source lies in, which every link of the
    /// session draws from by a handle that counts it: the image holds it, so the open takes
    /// nothing of the heap for it. A source of no cell (`bytes` 0: one of no bytes whose drop does
    /// nothing, as zenoh-pico's) has no row. Laid out once, at the open, the plan not settled: a
    /// refusal is kept for `Self::settled`.
    #[cfg(not(wz_on_use))]
    pub(crate) const fn lay_entropy(&mut self, bytes: usize) {
        if bytes > 0 {
            self.places.entropy = (self.put(ArenaPart::EntropyCell, 1, bytes), bytes);
        }
    }

    /// Lay out the place of the one wake the session's links park on, of the layout `wake`
    /// (`SessionLinks::WAKE_LAYOUT`), which the links and every waker the program keeps of it hold
    /// a count of: the image holds it, so the open takes nothing of the heap for it. Links that
    /// make no wake (a layout of no bytes) have no row; a wake the arena's alignment does not hold
    /// is refused as a plan past what it can lay out. Laid out once, at the open, the plan not
    /// settled: a refusal is kept for `Self::settled`.
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    pub(crate) const fn lay_links_wake(&mut self, wake: core::alloc::Layout) {
        if wake.align() > ARENA_ALIGN {
            self.refuse(ArenaRefused::TooLarge);
        } else if wake.size() > 0 {
            self.places.links_wake = (self.put(ArenaPart::LinksWake, 1, wake.size()), wake.size());
        }
    }

    /// The bytes of each cell the lend gives the looks: the table of one the plan laid out for
    /// them, or else, where the links' buffers lie in the arena, a transmit slot of the links'
    /// (`PlaceRows::lookup_from`, the lend's `transport.links.tables.tx()`); `0` where neither.
    #[cfg(all(feature = "lookup-walk", not(wz_on_use)))]
    pub(crate) const fn lookup_room_bytes(&self) -> usize {
        if self.places.lookup_bytes != 0 {
            self.places.lookup_bytes
        } else if cfg!(wz_links_lent) {
            self.transport.slot_bytes
        } else {
            0
        }
    }

    /// The bytes of the looks' place, which the open takes of the allocator, `0` for none.
    #[cfg(all(feature = "lookup-walk", wz_on_use))]
    pub(crate) fn lookup_bytes(&self) -> usize {
        self.places.lookup_bytes
    }

    /// The rows, in the order the plan laid them out, a table's record ahead of its entries.
    #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
    pub fn rows(&self) -> impl Iterator<Item = ArenaRow> + '_ {
        self.rows
            .iter()
            .take(self.len)
            .flat_map(|row| [row.record(), Some(row)])
            .flatten()
    }

    /// The list the plan keeps of its rows, and how many of them it laid out.
    #[cfg(wz_rows_held)]
    pub(crate) const fn listed(&self) -> (&ListedRows<ROWS>, usize) {
        (&self.rows, self.len)
    }

    /// The bytes the arena reserves: the sum of the rows' spans, added as each was laid out.
    /// `None` past the address space.
    pub const fn reserved_bytes(&self) -> Option<usize> {
        self.reserved
    }

    /// The bytes an open reserves of its memory: [`Self::reserved_bytes`], less the queues of the
    /// links over a program's transport where the memory gives each link its own as it takes its
    /// row (`per_link`, [`ArenaMemory::link_queues`]). The rows of the links' table stay where
    /// the plan laid them; their span is the last the plan lays out
    /// ([`Self::lay_program_queues`]), so what the open does not take of it is the arena's end.
    /// `None` past the address space.
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    pub fn reserved_over(&self, per_link: bool) -> Option<usize> {
        let reserved = self.reserved?;
        let (rows, bare, Some(queue)) = self.transport.program_queues else {
            return Some(reserved);
        };
        if !per_link {
            return Some(reserved);
        }
        let whole = Arena::span(LentQueues::bytes(rows, bare, queue)?)?;
        let table = Arena::span(LentQueues::table_bytes(rows, bare, queue)?)?;
        reserved.checked_sub(whole)?.checked_add(table)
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

/// Whether a session's links share a pool of receive buffers, as a build that listens lends them
/// (`RX_POOL_BUFFERS`), rather than each link holding a buffer of its own, as a link does where
/// the tables take their memory on use. Each link's transmit ring is its own in every form.
pub const LINKS_SHARE_POOLS: bool = cfg!(all(feature = "listen", wz_links_lent));

/// The buffers a session's links read their batches into and encode their frames into, and the
/// buffers they stage the chains of fragmented messages in, as the session's plan lays them out
/// ([`link_buffers`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkBuffers {
    /// The receive buffers the plan lends the links.
    pub receive: usize,
    /// The transmit rings the plan lends the links: one for each link, of `ring` bytes.
    pub transmit: usize,
    /// The bytes of each receive buffer: [`LINK_RX_BATCHES`] batches of the size the session
    /// advertises, or of the handshake's room where that is wider ([`LINK_HANDSHAKE_BYTES`]).
    pub bytes: usize,
    /// The bytes of each transmit slot: `bytes` where the links may open a stream, whose frames
    /// are the whole batch, and within UDP's link MTU where they are datagrams alone
    /// ([`PlanShape::streams`]).
    pub slot: usize,
    /// The bytes of each link's transmit ring: [`LINK_TX_SLOTS`] slots.
    pub ring: usize,
    /// The reassembly buffers of the session's one pool, which its faces share: its stated
    /// `REASSEMBLY_CHAINS`, up to what its links claim at once.
    pub chains: usize,
}

/// The buffers of the links of a session that holds `links` links at most, joins no group,
/// advertises `batch`, opens a stream where `streams` ([`links_open_streams`] of the links it
/// opens over) and authenticates nothing, under `limits`: what its plan lays out for them, from
/// the same reckoning ([`ArenaPlan::lay_out`]), for a reader with no plan. A
/// session whose links authenticate holds buffers as long as its handshake with the credentials
/// where that is wider, which its open counts from them ([`PlanShape::of`]). Refused as the plan
/// refuses the batch or a pool's limit.
pub const fn link_buffers(
    links: usize,
    batch: u16,
    streams: bool,
    limits: &SessionLimits,
) -> Result<LinkBuffers, ArenaRefused> {
    let room = tried!(link_capacity(batch, HANDSHAKE_MESSAGE_MAX_BYTES, limits));
    let slot = slot_bytes(room, streams, batch, HANDSHAKE_MESSAGE_MAX_BYTES);
    let receive = tried!(receive_buffers(links, limits));
    let chains = tried!(reassembly_pool(chains_claimed(links, 0), limits));
    Ok(LinkBuffers {
        receive,
        transmit: links,
        bytes: room.saturating_mul(LINK_RX_BATCHES),
        slot,
        ring: slot.saturating_mul(LINK_TX_SLOTS),
        chains,
    })
}

/// The buffers of the session's one pool of chains under `limits`: its `REASSEMBLY_CHAINS`, held
/// under the build's value, which a session lowers and never raises, so a value over it is refused
/// under its own name, and no more than its claimants hold at once (`claimed`, [`chains_claimed`]),
/// as a buffer no claimant can take is memory nothing uses. A chain is claimed from the pool for as
/// long as its message is being rejoined, so the pool bounds the messages rejoined at once.
const fn reassembly_pool(
    claimed: Option<usize>,
    limits: &SessionLimits,
) -> Result<usize, ArenaRefused> {
    let stated = tried!(lent::<{ caps::REASSEMBLY_CHAINS }>(
        ArenaLimit::ReassemblyChains,
        limits.reassembly_chains()
    ));
    Ok(match claimed {
        Some(claimed) => least(stated, claimed),
        None => stated,
    })
}

/// The most chain buffers `links` links and a config's `groups` groups claim of the session's pool
/// at once: each link's stage's (`engine::LINK_CHAINS`) and each group's the plan makes a place
/// for (`engine::GROUP_CHAINS`, [`group_rows`]), as each claimant declares it
/// (`wz_session_core::chain_staging::ChainClaims`). `None` where a claimant's grows, or past the
/// address space: the pool is then the one the session states.
pub(crate) const fn chains_claimed(links: usize, groups: usize) -> Option<usize> {
    let by_links = match crate::engine::LINK_CHAINS {
        Some(each) => links.checked_mul(each),
        None => None,
    };
    #[cfg(feature = "group")]
    let by_groups = match crate::engine::GROUP_CHAINS {
        Some(each) => group_rows(groups).checked_mul(each),
        None => None,
    };
    // A build without groups refuses a config that joins one.
    #[cfg(not(feature = "group"))]
    let by_groups = if groups == 0 { Some(0) } else { None };
    match (by_links, by_groups) {
        (Some(links), Some(groups)) => links.checked_add(groups),
        _ => None,
    }
}

/// The receive buffers of `links` links under `limits`. A build that listens lends a pool the
/// links share, each holding a buffer only while it holds part of a batch or something it was
/// asked to keep (`wz_session_core::link::records::RxRegion::pooled`): the pool's limit, and no more
/// than the links, as a buffer no link can take is memory nothing uses. A build that only dials
/// holds its dial and the faces it attaches, and lends each link a buffer of its own.
const fn receive_buffers(links: usize, limits: &SessionLimits) -> Result<usize, ArenaRefused> {
    if LINKS_SHARE_POOLS {
        Ok(least(
            tried!(lent::<{ caps::RX_POOL_BUFFERS }>(
                ArenaLimit::RxPoolBuffers,
                Quota::at_most(limits.rx_pool_buffers()),
            )),
            links,
        ))
    } else {
        Ok(links)
    }
}

/// The least bytes each link's receive buffer and each of its slots hold whatever batch the session
/// advertises: the room of the widest handshake message on every framing the build carries
/// (`wz_runtime_coop::link_storage::room_for_message`). The handshake is sent before any batch is
/// negotiated, each message a batch of its own, as zenoh frames it in a batch of the link's MTU
/// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @ `let mtu = link.get_mtu();`), so
/// buffers that held a small advertised batch alone could neither send an InitAck with its cookie
/// nor read the peer's. The build's own handshake extensions are within it; a session whose links
/// authenticate adds the extension its credentials make when it opens ([`PlanShape::of`]).
pub const LINK_HANDSHAKE_BYTES: usize =
    wz_runtime_coop::link_storage::room_for_message(HANDSHAKE_MESSAGE_MAX_BYTES);

/// The length of each link's receive buffer and of each of its slots: the batch `batch` a session
/// advertises, which is the most a peer sends once the two have negotiated, held to the batch the
/// session's `limits` state (`PICO_UNICAST_BATCH_BYTES`) under the build's, or the room of its
/// widest handshake message of `handshake` bytes where that is wider ([`LINK_HANDSHAKE_BYTES`]
/// for a session that authenticates nothing). A batch over the limit is refused, as a stage after
/// the build only lowers the memory the build fixes: the buffers of a session are then never
/// longer than the larger of the build's batch and its handshake's room. The batch alone is what
/// the session advertises and frames its sends by.
const fn link_capacity(
    batch: u16,
    handshake: usize,
    limits: &SessionLimits,
) -> Result<usize, ArenaRefused> {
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
    Ok(capacity(batch, handshake))
}

/// The bytes of a link's buffers that hold a batch of `batch` bytes and a handshake message of
/// `handshake`, on every framing the build carries.
const fn capacity(batch: u16, handshake: usize) -> usize {
    most(
        batch as usize,
        wz_runtime_coop::link_storage::room_for_message(handshake),
    )
}

/// The length of each transmit slot of a link of a session of `shape` whose receive buffers are
/// `link_bytes` long. A slot holds what its link frames: a stream frames the whole batch, so a
/// session that may open one keeps slots of the buffers' length; a datagram frames no batch past
/// UDP's link MTU (`wz_runtime_coop::udp_link`'s `link_mtu`), as zenoh-pico's write buffer is
/// the smaller of the link's MTU and the batch, so a session of datagrams alone holds slots of that,
/// and never less than its handshake's room. A link never frames past its slot, so a slot shorter
/// than the batch bounds only what one batch of this side carries.
const fn slot_capacity(link_bytes: usize, shape: &PlanShape) -> usize {
    slot_bytes(
        link_bytes,
        shape.streams,
        shape.batch,
        shape.handshake_bytes(),
    )
}

/// [`slot_capacity`] of a session that advertises `batch`, whose handshake messages take
/// `handshake` bytes, and whose links may be streams where `streams`.
const fn slot_bytes(link_bytes: usize, streams: bool, batch: u16, handshake: usize) -> usize {
    if streams {
        return link_bytes;
    }
    least(
        link_bytes,
        most(
            least(batch as usize, UDP_LINK_MTU),
            wz_runtime_coop::link_storage::room_for_message(handshake),
        ),
    )
}

/// Whether the links `L` open a stream (`SessionLinks::STREAMS`): `false` for a stack of
/// datagram sockets alone, whose sessions hold their links' transmit slots within UDP's link MTU
/// whatever their config names ([`PlanShape::over`]). What a build's regions read, from the type the engine opens its links over.
pub const fn links_open_streams<L: crate::CoopLinks + ?Sized>() -> bool {
    <L as wz_runtime_coop::session_drive::SessionLinks<crate::LinkCount>>::STREAMS
}

/// Whether a session of `config` may open a stream link ([`PlanShape::streams`]): it dials or
/// listens on an endpoint that is not `udp/`, or learns its locators as it runs, by a lookup of
/// its node or by gossip, which may name any scheme.
fn opens_streams(config: &CoopConfig) -> bool {
    let listed =
        config.endpoints.udp < config.endpoints.count || config.listen.udp < config.listen.count;
    #[cfg(feature = "lookup-walk")]
    let listed = listed || config.looks_up();
    #[cfg(wz_gossip_rows)]
    let listed = listed || config.gossips();
    listed
}

/// The most bytes one handshake message of a session of `config` takes: the build's own with the
/// authentication extension of the methods its config states, counted from its credentials.
#[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
fn handshake_of(config: &CoopConfig) -> usize {
    let chains = wz_session_core::handshake_bound::AuthChains::NONE;
    #[cfg(feature = "auth-usrpwd")]
    let chains = config
        .usrpwd
        .as_ref()
        .map_or(chains, |usrpwd| chains.and(usrpwd.handshake_chains()));
    #[cfg(feature = "auth-pubkey")]
    let chains = config
        .pubkey
        .as_ref()
        .map_or(chains, |pubkey| chains.and(pubkey.handshake_chains()));
    chains.widest_message()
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
    let history_queryables = if build_keeps(EntityKind::Queryable) {
        tried!(lent::<{ caps::MAX_HISTORY_QUERYABLES }>(
            ArenaLimit::MaxHistoryQueryables,
            limits.max_history_queryables()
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
        history_queryables,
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
/// (`multicast-declarations`, on a group whose session keeps them:
/// `GroupDeclarations::keeps_members_keyexprs`): `MAX_MEMBER_KEYEXPRS` for each of the
/// `MAX_GROUP_MEMBERS` members, so the session's pool reserves at its open what every member may
/// declare and none runs out after. The face of any other group holds one peer's.
#[cfg(feature = "multicast-declarations")]
pub(crate) const GROUP_FACE_ALIASES: usize =
    caps::MAX_GROUP_MEMBERS.saturating_mul(caps::MAX_MEMBER_KEYEXPRS);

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
/// A face's tables keep no reply: this engine's queryable answers outside the session's lock and
/// writes each reply onward as it is made, held to the session's payload bound (the engine's
/// `answer`). That bound is still held to the build's here, so a value over it refuses the open
/// by its name as before.
const fn peer_rows(limits: &SessionLimits) -> Result<PeerRows, ArenaRefused> {
    if cfg!(feature = "queryable") {
        tried!(lent::<{ caps::MAX_REPLY_PAYLOAD_BYTES }>(
            ArenaLimit::MaxReplyPayloadBytes,
            limits.max_reply_payload_bytes(),
        ));
    }
    Ok(PeerRows {
        // A peer's queries owe their Finals in the rows of the queryables' plane, one table for the
        // session (`query::FinalHolds`): its tables stage none.
        finals: 0,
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

/// The most chains one face's Router holds open at once in a session whose pool of chains is
/// `pool` buffers: the pool, up to the chains a Router stages at once (`LENT_CHAINS`), so one
/// face never holds the whole of a pool larger than that. The build's pool is one more than those,
/// for the rejoined message a face's read keeps out of the pool while it reads it where it lies
/// (`SESSION_CHAIN_BUFFERS` of `wz_runtime_coop::reassembly_rx`); a pool a session lowers bounds
/// the chains themselves, so a session that states one rejoins one chain at a time.
const fn face_chains(pool: usize) -> usize {
    least(pool, LENT_CHAINS)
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
/// join, whose open then fails for want of an endpoint (`Session::open_links`, which asks
/// this). A session that only listens or only joins groups never dials from that face: a face it
/// attaches later is one of `max_faces`.
pub(crate) fn dials(config: &CoopConfig) -> bool {
    dials_of(
        crate::engine::dial_rows(config),
        config.listen.count,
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
/// its arena lends: the dial role's, each face the build admits besides it (`MAX_FACES`, none in a
/// build that takes no face beside its dial role's, [`TAKES_FACES`], as [`admitted_faces`]
/// admits none there), and in a build that joins groups one for each group it counts
/// (`GROUP_FACES`). A session that dials nothing counts no dial face but is lent a set of no rows
/// for it ([`FacePeers::sets`]), so the bound is the same. Every set of faces a session keeps is
/// as wide as this bound ([`FACE_SLOT_WORDS`]), so a build that holds its dial role's face alone
/// keeps one word a set whatever its `MAX_FACES`.
pub(crate) const MAX_FACE_SETS: usize =
    1 + if TAKES_FACES { caps::MAX_FACES } else { 0 } + GROUP_FACES;

/// The places of the faces' claims for a plan of `face_sets` sets: one at least, for a session
/// that dials nothing, and at most the build's [`MAX_FACE_SETS`].
#[cfg(wz_leaders)]
pub(crate) const fn claim_rows(face_sets: usize) -> usize {
    let rows = if face_sets == 0 { 1 } else { face_sets };
    if rows > MAX_FACE_SETS {
        MAX_FACE_SETS
    } else {
        rows
    }
}

/// The words of a set of the places of a session's rooms, a bit for each face a session holds at
/// most ([`MAX_FACE_SETS`]).
#[cfg(any(
    all(test, feature = "std"),
    wz_face_sets,
    wz_leaders,
    not(wz_told_at_once),
    all(wz_send_lock, wz_in_place, feature = "push"),
    feature = "group",
    all(wz_one_lock, feature = "listen"),
    all(feature = "threads", feature = "listen"),
    feature = "query"
))]
pub(crate) const FACE_SLOT_WORDS: usize = MAX_FACE_SETS.div_ceil(u64::BITS as usize);

/// The faces a droppable publish that found the session held was dropped on.
#[cfg(wz_face_sets)]
pub(crate) type DroppedOn = wz_session_core::handed::FaceSlots<FACE_SLOT_WORDS>;

/// The publishes a session keeps for the faces they were not dropped on, of the storage of the
/// session's state (`crate::StatePolicy`): lent from its arena, or taken on use.
#[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
pub(crate) type HandedTable =
    wz_session_core::handed::HandedLegs<FACE_SLOT_WORDS, crate::StatePolicy, LinkCellFlag>;

/// One publish a session keeps for its other faces, in a row its arena lends.
#[cfg(all(
    wz_one_lock,
    any(feature = "listen", feature = "group"),
    not(wz_on_use)
))]
pub(crate) type Handed = wz_session_core::handed::HandedLeg<
    FACE_SLOT_WORDS,
    wz_session_core::bounded::Lent,
    LinkCellFlag,
>;

/// The groups a session's plan counts at most: none in a build that joins no group; one, the
/// session's transport, in a build whose session holds one group or its links, as zenoh-pico's
/// holds one transport (docs/design/d2-multicast-one-transport.md); and as many as its task cells
/// hold with `multicast-beside-unicast`. A group past them is refused at its join
/// (`OpenError::NoTask`), so none is counted.
pub(crate) const GROUP_FACES: usize = if !cfg!(feature = "group") {
    0
} else if cfg!(feature = "multicast-beside-unicast") {
    caps::MAX_TASKS
} else {
    least(1, caps::MAX_TASKS)
};

/// The datagrams of a group's batch each group's receive buffer holds: a burst where the build
/// joins its groups on the host's sockets and reads them in bursts (`group-rx-burst`), whose
/// receive half takes as many in one call on a host that can
/// (`wz_runtime_posix::group::GROUP_RX_SLOTS`), and one otherwise.
#[cfg(feature = "group-host")]
pub(crate) const GROUP_RX_SLOTS: usize = wz_runtime_posix::group::GROUP_RX_SLOTS;
/// See the `group-host` form of this constant.
#[cfg(all(feature = "group", not(feature = "group-host")))]
pub(crate) const GROUP_RX_SLOTS: usize = 1;

/// The groups of a session that names `groups` its plan counts and its open makes a place for
/// (`GROUP_FACES`).
pub(crate) const fn group_rows(groups: usize) -> usize {
    least(groups, GROUP_FACES)
}

/// The faces a session admits beside its dial role's and its groups': the `max_faces` it states,
/// or none in a session whose transport is a group, which a build without
/// `multicast-beside-unicast` holds no link beside (`engine::admit_carrier`), so no face is
/// accepted or attached there and no link's place, buffer or task cell is laid out for one.
pub(crate) const fn faces_beside(max_faces: usize, groups: usize) -> usize {
    if cfg!(all(
        feature = "group",
        not(feature = "multicast-beside-unicast")
    )) && groups > 0
    {
        0
    } else {
        max_faces
    }
}

/// The links a session `config` opens may hold at once, whose buffers its open reserves: the dial
/// role's when it dials (the endpoints it lists, or none with neither a port nor a group), as many
/// besides as `max_faces` admits (each a link it attaches or accepts), and for a listener as many
/// in their handshake as `accept_pending` admits. `None` past the address space. The one count
/// of them: the plan's link rows are sized by it, and an ABI that reports the session's memory
/// reads it here. A link in its handshake past the faces holds buffers only, to be taken off its
/// port and closed; the runtime's task cells are reserved for the faces (`engine::RuntimeTables`).
pub fn links_of(config: &CoopConfig) -> Option<usize> {
    links_for(
        dials(config),
        faces_beside(config.max_faces, config.groups.len()),
        config.listen.count,
        config.accept_pending,
    )
}

/// The handles a session `config` opens may hold at once in its links' waits
/// (`LinkWaits::hold_links`): each link [`links_of`] counts, each endpoint it listens on, and the
/// two sockets of each group it joins, the joined receiver and its sender. `None` past the address
/// space.
pub fn handles_of(config: &CoopConfig) -> Option<usize> {
    links_of(config)?
        .checked_add(config.listen.count)?
        .checked_add(config.groups.len().checked_mul(2)?)
}

/// The ports a session `config` opens over its links: each endpoint it listens on and each group
/// it joins, each a row of a stack that keeps one for each (`SessionLinks::count_rows`).
#[cfg(feature = "app-transport")]
pub fn ports_of(config: &CoopConfig) -> usize {
    config.listen.count.saturating_add(config.groups.len())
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

/// The rows a session's gossip is lent where it is held in rows (`wz_gossip_rows`): its node rows,
/// its face rows and the bytes of the span it owes in. All zero for a session that does not
/// gossip.
#[cfg(wz_gossip_rows)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GossipRowCounts {
    /// The node rows, the session's own among them.
    pub nodes: usize,
    /// The face rows.
    pub faces: usize,
    /// The bytes of the span it owes in.
    pub owed_bytes: usize,
}

#[cfg(wz_gossip_rows)]
impl GossipRowCounts {
    /// The rows of a session that does not gossip.
    pub const NONE: Self = Self {
        nodes: 0,
        faces: 0,
        owed_bytes: 0,
    };

    /// Whether the session gossips.
    pub const fn gossips(&self) -> bool {
        self.nodes != 0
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
    /// How many of those keep the keyexprs their members declare
    /// (`GroupDeclarations::keeps_members_keyexprs`), whose faces each take `GROUP_FACE_ALIASES`
    /// rows of the session's alias pool; the face of any other takes one peer's.
    #[cfg(feature = "multicast-declarations")]
    pub member_keyexprs: usize,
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
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    pub keeps_handed: bool,
    /// Whether the session may gossip (a peer's or a router's whose config states a policy), whose
    /// gossip then takes rows of the arena (`wz_gossip_rows`). A region laid out for a session
    /// that may admits one that does not ([`Self::gossiping`]).
    #[cfg(wz_gossip_rows)]
    pub gossips: bool,
    /// Whether the dial role's walk looks its node up (`DialFrom::LookedUp`), whose sockets then
    /// take a place of the arena ([`HeldPlaces::with_lookup`]); one that dials the endpoints its
    /// config lists takes none. A region laid out for a session that looks up admits one that does
    /// not ([`Self::looking_up`]).
    #[cfg(feature = "lookup-walk")]
    pub looks_up: bool,
    /// Whether a link it may open is a stream, whose frames are the whole batch: one that dials or
    /// listens on a scheme other than `udp/`, or whose locators are learnt as it runs (it looks
    /// its node up or gossips). A session of datagrams alone holds its links' transmit slots
    /// within UDP's link MTU (`slot_capacity`). A region laid out for a session that may
    /// admits one that does not ([`Self::datagrams_only`]).
    pub streams: bool,
    /// The most bytes one handshake message of its links takes: the build's own
    /// ([`HANDSHAKE_MESSAGE_MAX_BYTES`]) with the authentication extension its credentials make
    /// (`AuthChains::widest_message`), which its links' buffers hold before any batch is
    /// negotiated. A build without an authentication method counts the build's alone.
    #[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
    pub handshake: usize,
}

impl PlanShape {
    /// The numbers of `config`, under the policy its open resolves.
    pub fn of(config: &CoopConfig) -> Self {
        Self {
            dials: crate::engine::dial_rows(config),
            listens: config.listen.count,
            #[cfg(feature = "udp-listen")]
            udp_listens: config.listen.udp,
            groups: config.groups.len(),
            #[cfg(feature = "multicast-declarations")]
            member_keyexprs: config
                .groups
                .iter()
                .filter(|join| join.declarations.keeps_members_keyexprs())
                .count(),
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
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            keeps_handed: keeps_handed(crate::engine::resolve_policy(config).held_publish_drop()),
            #[cfg(wz_gossip_rows)]
            gossips: config.gossips(),
            #[cfg(feature = "lookup-walk")]
            looks_up: config.looks_up(),
            streams: opens_streams(config),
            #[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
            handshake: handshake_of(config),
        }
    }

    /// The groups whose faces hold `GROUP_FACE_ALIASES`: as many of [`Self::member_keyexprs`] as
    /// a task cell holds, as [`Self::faces`] counts them, and none in a build that tells no
    /// member's keyexprs from another's.
    const fn member_keyexpr_groups(&self) -> usize {
        #[cfg(feature = "multicast-declarations")]
        return group_rows(self.member_keyexprs);
        #[cfg(not(feature = "multicast-declarations"))]
        0
    }

    /// The waits a read of this session makes at once, a row each for the session's life so that
    /// none grows after its open: the link of each face the session may hold (the dial role's and
    /// each one `max_faces` admits beside its groups, accepted or attached after the open), each
    /// port, each group it joins, the session's wake waited on beside them (`EngineHalf::wake`),
    /// and the socket a build that answers Scouts binds for them, counted whether or not a config
    /// asks it, so a region laid out by a shape admits a config that does.
    pub(crate) const fn read_waits(&self) -> usize {
        faces_beside(self.max_faces, self.groups)
            .saturating_add(2)
            .saturating_add(self.listens)
            .saturating_add(group_rows(self.groups))
            .saturating_add(cfg!(feature = "scout-answer") as usize)
    }

    /// The most bytes one handshake message of its links takes: the build's own with its
    /// credentials' extension.
    const fn handshake_bytes(&self) -> usize {
        #[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
        return self.handshake;
        #[cfg(not(any(feature = "auth-usrpwd", feature = "auth-pubkey")))]
        HANDSHAKE_MESSAGE_MAX_BYTES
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
        #[cfg(not(all(wz_one_lock, any(feature = "listen", feature = "group"))))]
        let _ = policy;
        Self {
            dials,
            listens: 0,
            #[cfg(feature = "udp-listen")]
            udp_listens: 0,
            groups: 0,
            #[cfg(feature = "multicast-declarations")]
            member_keyexprs: 0,
            max_faces: 0,
            accept_pending: 0,
            batch,
            #[cfg(feature = "group")]
            group_batch: 0,
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            keeps_handed: keeps_handed(policy.held_publish_drop()),
            #[cfg(wz_gossip_rows)]
            gossips: false,
            #[cfg(feature = "lookup-walk")]
            looks_up: false,
            streams: true,
            #[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
            handshake: HANDSHAKE_MESSAGE_MAX_BYTES,
        }
    }

    /// This session, one whose links are datagrams alone: what a build that carries no stream
    /// link lays a region out by, whose links' transmit slots are within UDP's link MTU
    /// (`slot_capacity`). The constructors of a build's shapes name a session that may open a
    /// stream.
    pub const fn datagrams_only(self) -> Self {
        Self {
            streams: false,
            ..self
        }
    }

    /// This session over the links `L`: [`Self::datagrams_only`] where they open no stream
    /// ([`links_open_streams`]), whatever its config names, since a stream it names or learns is
    /// refused by those links before any buffer is claimed; otherwise this one. What an open reads
    /// its config's shape by, and a build lays its regions out by, so the two agree.
    pub const fn over<L: crate::CoopLinks + ?Sized>(self) -> Self {
        self.over_streams(links_open_streams::<L>())
    }

    /// This session over links that open a stream where `streams` says so, as [`Self::over`]
    /// reads it of the links' type.
    pub const fn over_streams(self, streams: bool) -> Self {
        if streams {
            self
        } else {
            self.datagrams_only()
        }
    }

    /// This session, one that may gossip: what a build lays out a region by for a peer's session,
    /// whose config may state a policy, where the gossip is held in rows of the arena
    /// (`wz_gossip_rows`); elsewhere the gossip takes no row, and the shape is this one. A region of
    /// it admits a session that does not gossip, whose rows stand unused.
    pub const fn gossiping(self) -> Self {
        #[cfg(wz_gossip_rows)]
        return Self {
            gossips: true,
            ..self
        };
        #[cfg(not(wz_gossip_rows))]
        self
    }

    /// This session, one whose dial role's walk looks its node up: what a build lays out a region
    /// by for a session whose config names no link, which holds the place of the lookup's sockets
    /// (`HeldPlaces::lookup_of`) that the region of one dialling the endpoints its config lists
    /// does not.
    #[cfg(feature = "lookup-walk")]
    pub const fn looking_up(self) -> Self {
        Self {
            looks_up: true,
            ..self
        }
    }

    /// This shape under a policy whose `held-publish-drop` is `value`, the one policy a session's
    /// shape reads ([`Self::of`]); a build whose sessions keep no publish for the faces it was not
    /// dropped on reads none, and the shape is this one.
    pub const fn under_held_publish_drop(self, value: HeldPublishDrop) -> Self {
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        return Self {
            keeps_handed: keeps_handed(value),
            ..self
        };
        #[cfg(not(all(wz_one_lock, any(feature = "listen", feature = "group"))))]
        {
            let _ = value;
            self
        }
    }

    /// A session that dials `dials` endpoints, each a peer of its own (`DialSet::Every`), admitting
    /// `max_faces` faces besides its dial role's for those it dials besides the first, advertising
    /// A session that dials `dials` endpoints, each a peer of its own (`DialSet::Every`), admitting
    /// `max_faces` faces besides its dial role's for those it dials besides the first, advertising
    /// `batch`, listening on nothing and joining no group, under `policy`: what a peer of an ABI
    /// that dials several endpoints and listens on none holds.
    #[cfg(feature = "listen")]
    pub const fn dialling(
        dials: usize,
        max_faces: usize,
        batch: u16,
        policy: &wz_session_core::policy::SessionPolicy,
    ) -> Self {
        Self {
            max_faces,
            ..Self::dial_only(dials, batch, policy)
        }
    }

    /// A session that listens on one stream endpoint, admitting `max_faces` faces besides its dial
    /// role's and `accept_pending` handshakes at once, and dials `dials` endpoints, advertising
    /// `batch`, joining no group, under `policy`: what a peer of an ABI that listens holds.
    /// `Self::over_udp` makes the endpoint a `udp/` one.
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
    /// `policy` and telling the group `declarations`: what a member of a group of an ABI holds.
    #[cfg(feature = "group")]
    pub const fn joining(
        batch: u16,
        group_batch: usize,
        declarations: wz_capi_port::group::GroupDeclarations,
        policy: &wz_session_core::policy::SessionPolicy,
    ) -> Self {
        #[cfg(not(feature = "multicast-declarations"))]
        let _ = declarations;
        Self {
            groups: 1,
            #[cfg(feature = "multicast-declarations")]
            member_keyexprs: declarations.keeps_members_keyexprs() as usize,
            group_batch,
            ..Self::dial_only(0, batch, policy)
        }
    }

    /// Whether the session gives its dial role's face a link ([`dials`]).
    const fn dial_role(&self) -> bool {
        dials_of(self.dials, self.listens, self.groups)
    }

    /// The faces the session may hold at once: the dial role's when it dials, as many besides as
    /// `max_faces` admits where a link may lie beside its groups ([`faces_beside`]), a link still
    /// in its handshake among them, and one for each group it joins up to [`GROUP_FACES`]. A
    /// group past them is refused at its join (`OpenError::NoTask`), as a build without `group`
    /// refuses any by name, so neither is counted. `None` past the address space.
    const fn faces(&self) -> Option<usize> {
        let groups = group_rows(self.groups);
        match (self.dial_role() as usize).checked_add(faces_beside(self.max_faces, self.groups)) {
            Some(faces) => faces.checked_add(groups),
            None => None,
        }
    }

    /// The links the session may hold at once ([`links_of`]).
    const fn links(&self) -> Option<usize> {
        links_for(
            self.dial_role(),
            faces_beside(self.max_faces, self.groups),
            self.listens,
            self.accept_pending,
        )
    }
}

/// Whether `held-publish-drop` at `value` keeps a publish that found the session held for the
/// faces it was not dropped on.
#[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
const fn keeps_handed(value: HeldPublishDrop) -> bool {
    matches!(
        wz_session_core::policy_binding::in_build(value),
        HeldPublishDrop::HeldFaces
    )
}

/// How many layouts of each shape a build lays its regions out in when its config may select
/// `held-publish-drop` and its opens walk no plan of their own: one for each value the build
/// allows where a shape reads the policy ([`PlanShape::under_held_publish_drop`]), else one
/// ([`under_each_held_publish_drop`]).
pub const HELD_PUBLISH_DROP_LAYOUTS: usize =
    if cfg!(all(wz_one_lock, any(feature = "listen", feature = "group"))) {
        <HeldPublishDrop as PolicyValue>::DOMAIN.len()
    } else {
        1
    };

/// The layout a session whose policy selects `value` of `held-publish-drop` opens in, among those
/// a build lays its shapes out in under each value ([`under_each_held_publish_drop`]), the shapes
/// made under `laid_under`: the first for `laid_under`, then one for each other value the build
/// allows, in the policy's order. Every value opens in the first where no shape reads the policy
/// ([`HELD_PUBLISH_DROP_LAYOUTS`] of one). `None` for a value the build does not allow.
pub const fn held_publish_drop_layout(
    value: HeldPublishDrop,
    laid_under: HeldPublishDrop,
) -> Option<usize> {
    if value as usize == laid_under as usize || HELD_PUBLISH_DROP_LAYOUTS == 1 {
        return Some(0);
    }
    let mut layout = 1;
    let mut next = 0;
    while let Some((_, [other, ..])) = <HeldPublishDrop as PolicyValue>::ALL.split_at_checked(next)
    {
        if <HeldPublishDrop as PolicyValue>::DOMAIN.contains_index(next)
            && *other as usize != laid_under as usize
        {
            if *other as usize == value as usize {
                return Some(layout);
            }
            layout = layout.saturating_add(1);
        }
        next = next.saturating_add(1);
    }
    None
}

/// `shapes`, made under a policy whose `held-publish-drop` is `laid_under`, each under each value
/// of it the build allows at that value's layout ([`held_publish_drop_layout`]): the shapes of the
/// regions of a build whose config may select the policy and whose opens walk no plan, so a session
/// of any value it may select opens by a region. A shape refused is handed on refused. `M` is the
/// shapes times [`HELD_PUBLISH_DROP_LAYOUTS`]; a place past the values left is refused as past the
/// address space, and a value past the places is laid out in none.
pub const fn under_each_held_publish_drop<const N: usize, const M: usize>(
    shapes: [Result<PlanShape, ArenaRefused>; N],
    laid_under: HeldPublishDrop,
) -> [Result<PlanShape, ArenaRefused>; M] {
    let mut laid = [const { Err(ArenaRefused::TooLarge) }; M];
    let mut next = 0;
    while let Some((_, [value, ..])) = <HeldPublishDrop as PolicyValue>::ALL.split_at_checked(next)
    {
        next = next.saturating_add(1);
        let first = match held_publish_drop_layout(*value, laid_under) {
            // The first layout is the shapes as made, which a value that shares it does not move.
            Some(0) if *value as usize != laid_under as usize => continue,
            Some(layout) => layout.saturating_mul(N),
            None => continue,
        };
        let mut shape_at = 0;
        while let (Some((_, [stated, ..])), Some((_, [place, ..]))) = (
            shapes.split_at_checked(shape_at),
            laid.split_at_mut_checked(first.saturating_add(shape_at)),
        ) {
            *place = match *stated {
                Ok(shape) => Ok(shape.under_held_publish_drop(*value)),
                Err(refused) => Err(refused),
            };
            shape_at = shape_at.saturating_add(1);
        }
    }
    laid
}

/// What a face's peer is owed, no row of it: a plan's before it is laid out, or after a refusal.
const NO_PEER_ROWS: PeerRows = PeerRows { finals: 0 };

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

    /// [`Self::reserve`] for an owner that commits a part of the block only as it uses it
    /// (`commit-rows`): the block and the door its pages are committed by, none of them committed
    /// yet, or no door where the memory gives its blocks whole, as every memory does that says
    /// nothing here. A memory that hands a door out says its blocks zero
    /// ([`Self::reserves_zeroed`]), as its pages are once they are committed. Given back by
    /// [`Self::release`], whatever was committed.
    #[cfg(feature = "commit-rows")]
    fn reserve_late(&self, layout: Layout) -> Option<(NonNull<u8>, Option<CommitDoor>)> {
        self.reserve(layout).map(|block| (block, None))
    }

    /// The memory each link over a program's transport takes its queues of as it takes its row,
    /// where this memory gives each link its own: the open then reserves the rows of the links'
    /// table and no queue (`ArenaPlan::reserved_over`), and a link refused a block is refused
    /// as one that finds every row held. `None`, the default, lays the queues out in the arena
    /// with the rows, where a memory laid out when the build is compiled holds them.
    #[cfg(feature = "app-transport")]
    fn link_queues(&self) -> Option<&'static dyn LinkQueueMemory> {
        None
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
        wz_heap::take_block(layout, false)
    }

    unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
        // SAFETY: the caller's contract: `reserve` took `base` for `layout`, given back once.
        unsafe { wz_heap::give_block(base, layout) }
    }
}

/// The system's fresh pages (`wz_host_sync::pages`), one block for each arena, said zero
/// (`ArenaMemory::reserves_zeroed`): the memory a host ABI reserves its sessions' arenas from. The
/// open lays its rows over the block as it lies (`Arena::over_zeroed`), so it writes no row it does
/// not use and a page no row uses is never resident; the close gives the pages back to the system
/// at once. The whole arena is still reserved at the open, its address space and, on Windows, its
/// commit charge, so a session takes no memory after it: only the pages it writes become
/// resident, as it writes them.
#[cfg(any(unix, windows))]
pub struct HostPages;

#[cfg(any(unix, windows))]
impl ArenaMemory for HostPages {
    /// A block of fresh pages; refused for an alignment past a page's, which no arena asks (its
    /// spans are aligned far below a page).
    fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
        if layout.align() > wz_host_sync::pages::ALIGN {
            return None;
        }
        wz_host_sync::pages::reserve(layout.size())
    }

    /// Addresses alone, their pages committed through the host's own call.
    #[cfg(feature = "commit-rows")]
    fn reserve_late(&self, layout: Layout) -> Option<(NonNull<u8>, Option<CommitDoor>)> {
        if layout.align() > wz_host_sync::pages::ALIGN {
            return None;
        }
        let block = wz_host_sync::pages::reserve_addresses(layout.size())?;
        Some((block, Some(wz_host_sync::pages::commit)))
    }

    fn reserves_zeroed(&self) -> bool {
        true
    }

    /// Each link's queues are a block of fresh pages of its own, mapped as it takes its row and
    /// unmapped when the row is free again: the reservation, the commit charge and the resident
    /// pages of a session grow with the links it holds, not with those its limits admit.
    #[cfg(feature = "app-transport")]
    fn link_queues(&self) -> Option<&'static dyn LinkQueueMemory> {
        Some(&HostLinkPages)
    }

    unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
        // SAFETY: the caller's contract: `reserve` mapped `base` for `layout.size()` bytes, and
        // it is given back once.
        unsafe { wz_host_sync::pages::release(base, layout.size()) }
    }
}

/// The memory of [`HostPages`] each link over a program's transport takes its queues of: a block of
/// fresh pages for each link ([`ArenaMemory::link_queues`]).
#[cfg(all(any(unix, windows), feature = "app-transport"))]
pub struct HostLinkPages;

#[cfg(all(any(unix, windows), feature = "app-transport"))]
impl LinkQueueMemory for HostLinkPages {
    fn reserve(&self, bytes: usize) -> Option<NonNull<u8>> {
        wz_host_sync::pages::reserve(bytes)
    }

    unsafe fn release(&self, base: NonNull<u8>, bytes: usize) {
        // SAFETY: the caller's contract: `reserve` mapped `base` for `bytes`, given back once.
        unsafe { wz_host_sync::pages::release(base, bytes) }
    }
}

/// The alignment every block of a [`StaticBlocks`] lies on, and the most a reservation of one may
/// ask: an image's head and a process's pools ask no more.
pub const STATIC_BLOCK_ALIGN: usize = 16;

/// One block of a [`StaticBlocks`], on [`STATIC_BLOCK_ALIGN`].
#[repr(C, align(16))]
struct StaticBlock<const BYTES: usize>([u8; BYTES]);

const _: () = assert!(core::mem::align_of::<StaticBlock<1>>() == STATIC_BLOCK_ALIGN);

/// `N` blocks of `BYTES` bytes in the library's static storage, laid out when the build is
/// compiled: the memory of a build that reserves nothing at run time, each block's size derived
/// from the build's limits by its owner (a session's image, a process's pools), so what such a
/// build holds is in its image's own RAM and never on a heap. Zero in every byte as given
/// ([`ArenaMemory::reserves_zeroed`]): a block lies in `.bss`, zero before its first use, and is
/// zeroed where it was used when it is given back. A reservation larger than a block, aligned past
/// [`STATIC_BLOCK_ALIGN`], or made while every block is held is refused, as a heap with no room is.
pub struct StaticBlocks<const N: usize, const BYTES: usize> {
    held: [portable_atomic::AtomicBool; N],
    blocks: core::cell::UnsafeCell<[StaticBlock<BYTES>; N]>,
}

// SAFETY: a block is reached only by the one reservation that claimed its flag, until it is
// given back and its flag cleared.
unsafe impl<const N: usize, const BYTES: usize> Sync for StaticBlocks<N, BYTES> {}

impl<const N: usize, const BYTES: usize> StaticBlocks<N, BYTES> {
    /// Every block free and zero.
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self {
            held: [const { portable_atomic::AtomicBool::new(false) }; N],
            blocks: core::cell::UnsafeCell::new([const { StaticBlock([0; BYTES]) }; N]),
        }
    }

    /// The first block's address.
    fn first(&self) -> *mut StaticBlock<BYTES> {
        self.blocks.get().cast::<StaticBlock<BYTES>>()
    }
}

impl<const N: usize, const BYTES: usize> ArenaMemory for StaticBlocks<N, BYTES> {
    fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
        if layout.size() > BYTES || layout.align() > STATIC_BLOCK_ALIGN {
            return None;
        }
        let index = self.held.iter().position(|held| {
            held.compare_exchange(
                false,
                true,
                core::sync::atomic::Ordering::Acquire,
                core::sync::atomic::Ordering::Relaxed,
            )
            .is_ok()
        })?;
        // SAFETY: `index` is below `N`, so the block lies inside the array.
        NonNull::new(unsafe { self.first().add(index) }.cast::<u8>())
    }

    fn reserves_zeroed(&self) -> bool {
        true
    }

    unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
        // A block of no bytes is given for no reservation, so its index is never asked.
        let index = (base.as_ptr() as usize)
            .saturating_sub(self.first() as usize)
            .checked_div(core::mem::size_of::<StaticBlock<BYTES>>())
            .unwrap_or(N);
        // SAFETY: the caller's: `base` is the block `reserve` gave for `layout`, which nothing
        // uses after, so its used bytes are written back to zero before another takes it.
        unsafe { base.as_ptr().write_bytes(0, layout.size()) };
        if let Some(held) = self.held.get(index) {
            held.store(false, core::sync::atomic::Ordering::Release);
        }
    }
}

#[cfg(test)]
mod static_blocks_tests {
    use super::{ArenaMemory, StaticBlocks, STATIC_BLOCK_ALIGN};
    use core::alloc::Layout;

    fn layout(size: usize, align: usize) -> Layout {
        Layout::from_size_align(size, align).expect("a layout")
    }

    /// Each block is its own, on the static alignment, zero as given, and one more than the
    /// blocks is refused until one goes back. Turned red by two reservations given one block, a
    /// block off its alignment, or a reservation past the last block answered.
    #[test]
    fn static_blocks_give_each_block_once_and_refuse_past_the_last() {
        static BLOCKS: StaticBlocks<2, 100> = StaticBlocks::new();
        let first = BLOCKS.reserve(layout(100, 16)).expect("the first block");
        let second = BLOCKS.reserve(layout(8, 8)).expect("the second block");
        assert_ne!(first, second);
        assert_eq!(first.as_ptr() as usize % STATIC_BLOCK_ALIGN, 0);
        assert_eq!(second.as_ptr() as usize % STATIC_BLOCK_ALIGN, 0);
        assert!(BLOCKS.reserves_zeroed());
        // SAFETY: the block is the first reservation's, read while it is held.
        assert!(unsafe { core::slice::from_raw_parts(first.as_ptr(), 100) }
            .iter()
            .all(|byte| *byte == 0));
        assert_eq!(BLOCKS.reserve(layout(1, 1)), None, "every block is held");
        // SAFETY: `second` is the block given for that layout, given back once.
        unsafe { BLOCKS.release(second, layout(8, 8)) };
        assert_eq!(
            BLOCKS.reserve(layout(1, 1)),
            Some(second),
            "the block given back"
        );
    }

    /// A block given back is zero where it was used, so the next reservation of it is as said.
    /// Turned red by a release that leaves the bytes it was given back with.
    #[test]
    fn a_static_block_given_back_is_zero_again() {
        static BLOCKS: StaticBlocks<1, 64> = StaticBlocks::new();
        let block = BLOCKS.reserve(layout(64, 16)).expect("the block");
        // SAFETY: the block is this reservation's, 64 bytes.
        unsafe { block.as_ptr().write_bytes(0xA5, 64) };
        // SAFETY: `block` is the block given for that layout, given back once.
        unsafe { BLOCKS.release(block, layout(64, 16)) };
        let again = BLOCKS.reserve(layout(64, 16)).expect("the block again");
        // SAFETY: as above.
        assert!(unsafe { core::slice::from_raw_parts(again.as_ptr(), 64) }
            .iter()
            .all(|byte| *byte == 0));
    }

    /// A reservation larger than a block or aligned past the blocks is refused, taking none.
    /// Turned red by a block handed out for bytes it does not hold or an alignment it is not on.
    #[test]
    fn a_static_block_refuses_what_it_cannot_hold() {
        static BLOCKS: StaticBlocks<1, 64> = StaticBlocks::new();
        assert_eq!(BLOCKS.reserve(layout(65, 1)), None, "past a block");
        assert_eq!(BLOCKS.reserve(layout(16, 32)), None, "past the alignment");
        assert!(
            BLOCKS.reserve(layout(64, 16)).is_some(),
            "the refusals took none"
        );
    }
}

/// An arena of `bytes` over memory of the allocator the test leaks, so it outlives every table and
/// value lent from it: the key arena a test of the declaration watch keeps a watch's key in.
#[cfg(all(
    test,
    not(wz_on_use),
    not(feature = "c-library-form"),
    any(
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

/// A place a session's arena lends for a use of the engine's own (the kept Requests), or an
/// allocation's where the tables take their memory on use (the lookup's place too): `bytes` bytes
/// aligned to [`ARENA_ALIGN`], written by nothing at the open, which the engine reads and writes
/// only through what it is handed to. It stands while the engine does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandlePlace {
    base: NonNull<u8>,
    bytes: usize,
}

// SAFETY: a place is an address in the session's arena and its length; the engine never touches
// the bytes but through the one owner they were handed to, under that owner's lock, so handing the
// address to another thread shares nothing.
unsafe impl Send for HandlePlace {}
// SAFETY: as for `Send`: the place itself is read only as an address.
unsafe impl Sync for HandlePlace {}

impl HandlePlace {
    /// A place of `bytes` at `at` of `laid`, where the plan laid it out for the session's life:
    /// `None` for none.
    #[cfg(all(wz_owes_answers, not(wz_on_use)))]
    pub(crate) fn laid(laid: &Laid, at: At, bytes: usize) -> Option<Self> {
        (bytes != 0).then(|| Self {
            base: laid.span(at, bytes),
            bytes,
        })
    }

    /// Where the place starts, aligned to [`ARENA_ALIGN`].
    pub fn as_ptr(&self) -> NonNull<u8> {
        self.base
    }

    /// How many bytes it holds: at least the size of the layout the plan was given.
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

/// A place the engine keeps where the tables take their memory on use (the looks' sockets and
/// record, the kept Requests): an allocation of its own of the plan's bytes, zeroed and aligned to
/// [`ARENA_ALIGN`] as the arena's place is, taken at the open and given back when the session's
/// state is let go.
#[cfg(all(wz_on_use, any(feature = "lookup-walk", wz_owes_answers)))]
#[derive(Debug)]
pub(crate) struct OwnHandle {
    place: HandlePlace,
}

#[cfg(all(wz_on_use, any(feature = "lookup-walk", wz_owes_answers)))]
impl OwnHandle {
    /// A place of `bytes`, `None` for no bytes; refused when the allocator has no room for it.
    pub(crate) fn taken(bytes: usize) -> Result<Option<Self>, ArenaRefused> {
        if bytes == 0 {
            return Ok(None);
        }
        let layout =
            Layout::from_size_align(bytes, ARENA_ALIGN).map_err(|_| ArenaRefused::TooLarge)?;
        // The layout's size is not zero, so the on-use policy's entry takes a block of it.
        let base = wz_heap::take_block(layout, true).ok_or(ArenaRefused::NoMemory { bytes })?;
        Ok(Some(Self {
            place: HandlePlace { base, bytes },
        }))
    }

    /// The place, which stands while this does.
    #[cfg(feature = "lookup-walk")]
    pub(crate) fn place(&self) -> HandlePlace {
        self.place
    }

    /// Where the place starts, as [`HandlePlace::as_ptr`].
    #[cfg(wz_owes_answers)]
    pub(crate) fn as_ptr(&self) -> NonNull<u8> {
        self.place.base
    }
}

#[cfg(all(wz_on_use, any(feature = "lookup-walk", wz_owes_answers)))]
impl Drop for OwnHandle {
    fn drop(&mut self) {
        let HandlePlace { base, bytes } = self.place;
        if let Ok(layout) = Layout::from_size_align(bytes, ARENA_ALIGN) {
            // SAFETY: `taken` took the block for this layout, given back once, here.
            unsafe { wz_heap::give_block(base, layout) };
        }
    }
}

/// A place the engine keeps for its own use for the session's life: one of the arena's, claimed
/// and never given back.
#[cfg(all(wz_owes_answers, not(wz_on_use)))]
pub(crate) type KeptPlace = HandlePlace;
/// A place the engine keeps for its own use for the session's life: an allocation of its own,
/// given back as it is let go of.
#[cfg(all(wz_owes_answers, wz_on_use))]
pub(crate) type KeptPlace = OwnHandle;

/// A place of `bytes` a test keeps Requests in, standing to the process's end where it is no
/// allocation of the place's own.
#[cfg(all(test, wz_owes_answers))]
pub(crate) fn kept_place(bytes: usize) -> KeptPlace {
    #[cfg(wz_on_use)]
    return OwnHandle::taken(bytes)
        .expect("room for the place")
        .expect("a place of some bytes");
    #[cfg(not(wz_on_use))]
    HandlePlace {
        base: NonNull::from(alloc::boxed::Box::leak(
            alloc::vec![0u8; bytes].into_boxed_slice(),
        ))
        .cast(),
        bytes,
    }
}

/// A session's arena: the tail of the session's image, the memory its open reserved by its plan
/// after the session's state (`crate::image`), and a count of the image's block, given back when
/// the session lets the arena go. None where the tables take their memory on use: each takes its
/// own at its first row, and the open's image holds the session's state alone.
#[cfg(not(wz_on_use))]
pub(crate) struct SessionArena {
    arena: Arena,
    /// The count of the block the arena lies in, which every value placed in it that may outlive
    /// the session takes one of its own of (`Self::runtime_place`).
    hold: KeptHold,
    /// Where the arena starts, which the tests read its bytes and its tables' offsets from.
    #[cfg(test)]
    start: NonNull<u8>,
}

#[cfg(not(wz_on_use))]
impl SessionArena {
    /// The arena over the tail of a session's image.
    pub(crate) fn over(tail: ImageTail) -> Self {
        #[cfg(test)]
        let start = tail.at();
        let (arena, hold) = tail.into_arena();
        Self {
            arena,
            hold,
            #[cfg(test)]
            start,
        }
    }

    /// Reserve the arena `plan` lays out from `memory`, after an image of no state. Refused,
    /// having taken nothing, when the arena is past the address space or the memory has none to
    /// give.
    #[cfg(test)]
    pub(crate) fn reserve<const ROWS: usize>(
        plan: &ArenaPlan<ROWS>,
        memory: &'static dyn ArenaMemory,
    ) -> Result<Self, ArenaRefused> {
        #[cfg(all(feature = "app-transport", not(wz_on_use)))]
        let bytes = plan.reserved_over(memory.link_queues().is_some());
        #[cfg(not(all(feature = "app-transport", not(wz_on_use))))]
        let bytes = plan.reserved_bytes();
        Self::of_bytes(bytes.ok_or(ArenaRefused::TooLarge)?, memory)
    }

    /// Reserve an arena of `bytes` from `memory`, after an image of no state, which is let go at
    /// once: the arena keeps the block. Refused, having taken nothing, when the memory has none to
    /// give.
    #[cfg(test)]
    pub(crate) fn of_bytes(
        bytes: usize,
        memory: &'static dyn ArenaMemory,
    ) -> Result<Self, ArenaRefused> {
        let (_, _, tail) = crate::image::take_with_arena::<[u8; 0], crate::image::NoChildren>(
            0,
            bytes,
            #[cfg(wz_rows_late)]
            false,
            memory,
        )?;
        Ok(Self::over(tail))
    }

    /// The place a session's runtime is made in ([`ArenaPlan::holding_runtime`]), the `bytes` at
    /// `at`, and the count of the block that the runtime takes one of its own of: the block goes
    /// back once the session lets the arena go and the runtime's last holder lets go, whichever is
    /// last.
    ///
    /// # Safety
    /// The `bytes` at `at`, on the arena's alignment, are a span of this arena its plan laid out
    /// ([`Laid::span`]), for the runtime alone.
    pub(crate) unsafe fn runtime_place(&self, at: NonNull<u8>, bytes: usize) -> RuntimePlace {
        // SAFETY: the span is the runtime's alone, by the caller, and the block it lies in stands
        // while a count of it is held, which the arena holds until the session lets it go, after
        // the runtime is made.
        unsafe { RuntimePlace::new(at, bytes, self.hold.clone()) }
    }

    /// `queues`, rows this arena lent the session's links (`TransportRows::program_queues_from`), with
    /// a count of the block they lie in: the block stands until they are withdrawn, the session's
    /// links let go before its arena or after it.
    ///
    /// # Safety
    /// The storage of `queues` is a span this arena lent.
    #[cfg(feature = "app-transport")]
    pub(crate) unsafe fn keeps_rows(&self, queues: LentQueues) -> LentRows {
        // SAFETY: the span lies in the block the count is of, by the caller.
        unsafe { queues.kept_by(self.hold.clone()) }
    }

    /// The place of the session's links' wake at `at` (`PlaceRows::links_wake_from`), with a count
    /// of the block it lies in: the block stands until the wake's last holder lets go, a waker the
    /// program keeps past the session among them.
    ///
    /// # Safety
    /// `at` is the span this arena's plan laid out for the wake, for the wake alone.
    #[cfg(feature = "app-transport")]
    pub(crate) unsafe fn wake_place(
        &self,
        at: NonNull<u8>,
    ) -> wz_runtime_coop::session_drive::WakePlace {
        wz_runtime_coop::session_drive::WakePlace::At {
            at,
            memory: self.hold.clone(),
        }
    }

    /// The bytes reserved: the plan's.
    pub(crate) fn bytes(&self) -> usize {
        self.arena.bytes()
    }

    /// The arena's tables, each made where the plan it was reserved by laid it out ([`Laid`]).
    ///
    /// # Safety
    /// The arena was reserved by the plan whose offsets the tables are made at, each made once,
    /// and nothing is lent of it but through what this answers.
    pub(crate) unsafe fn laid(&self) -> Laid {
        // SAFETY: the caller's contract, which is `Laid::over`'s.
        unsafe { Laid::over(&self.arena) }
    }

    /// The arena, which the tests lend spans of as an arena lends them: the host's tests and the
    /// faces' places' tests.
    #[cfg(all(test, any(feature = "std", wz_face_spans)))]
    pub(crate) fn arena_mut(&mut self) -> &mut Arena {
        &mut self.arena
    }

    /// Whether `at` is a byte of the arena's memory.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn holds(&self, at: *const u8) -> bool {
        let start = self.start.as_ptr() as usize;
        (start..start + self.bytes()).contains(&(at as usize))
    }

    /// The arena's bytes as they lie, read while it lends nothing that is written.
    #[cfg(all(test, feature = "std"))]
    fn lying(&self) -> &[u8] {
        // SAFETY: the arena's `bytes` bytes from its start, read while it stands.
        unsafe { core::slice::from_raw_parts(self.start.as_ptr(), self.bytes()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_plan() -> ArenaPlan {
        ArenaPlan::vacant()
    }

    /// A build's shapes laid out under each value of `held-publish-drop` its domain allows: the
    /// shapes as made first, then each under every other value, a refused shape handed on
    /// refused, every place filled; a value moves a shape only where the shape reads the policy.
    /// Turned red by a value laid out twice, the made value not first, a value the domain refuses
    /// laid out, or a place left unfilled.
    #[test]
    fn each_shape_is_laid_out_under_each_held_publish_drop_the_build_allows() {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let made = PlanShape::dial_only(1, 2048, &policy);
        let refused = ArenaRefused::NoMemory { bytes: 7 };
        let shapes = [Ok(made), Err(refused)];
        let laid: [_; 2 * HELD_PUBLISH_DROP_LAYOUTS] =
            under_each_held_publish_drop(shapes, policy.held_publish_drop());
        let domain = <HeldPublishDrop as PolicyValue>::DOMAIN;
        let reads = cfg!(all(wz_one_lock, any(feature = "listen", feature = "group")));
        assert_eq!(
            HELD_PUBLISH_DROP_LAYOUTS,
            if reads { domain.len() } else { 1 }
        );
        let values = core::iter::once(policy.held_publish_drop())
            .chain(
                <HeldPublishDrop as PolicyValue>::ALL
                    .iter()
                    .copied()
                    .filter(move |value| domain.contains(*value))
                    .filter(move |value| *value != policy.held_publish_drop()),
            )
            .take(HELD_PUBLISH_DROP_LAYOUTS);
        assert_eq!(values.clone().count(), HELD_PUBLISH_DROP_LAYOUTS);
        assert_eq!(laid[..2], shapes, "the shapes as made come first");
        for (pair, value) in laid.chunks(2).zip(values) {
            assert_eq!(
                pair,
                [Ok(made.under_held_publish_drop(value)), Err(refused)]
            );
        }
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        for value in <HeldPublishDrop as PolicyValue>::ALL {
            assert_eq!(
                made.under_held_publish_drop(*value).keeps_handed,
                *value == HeldPublishDrop::HeldFaces
            );
        }
        #[cfg(not(all(wz_one_lock, any(feature = "listen", feature = "group"))))]
        for value in <HeldPublishDrop as PolicyValue>::ALL {
            assert_eq!(made.under_held_publish_drop(*value), made);
        }
    }

    /// The layout a session of each value of `held-publish-drop` opens in is the one the build's
    /// shapes were laid out under that value in: the first for the value they were made under, and
    /// for every value where no shape reads the policy; a value the domain refuses has none where
    /// the shapes are laid out under each. Turned red by a layout read in another order than the
    /// shapes are laid out in, or by a refused value given a layout.
    #[test]
    fn a_held_publish_drop_opens_in_the_layout_its_shapes_were_laid_out_under() {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let made = PlanShape::dial_only(1, 2048, &policy);
        let laid_under = policy.held_publish_drop();
        let laid: [_; HELD_PUBLISH_DROP_LAYOUTS] =
            under_each_held_publish_drop([Ok(made)], laid_under);
        assert_eq!(
            held_publish_drop_layout(laid_under, laid_under),
            Some(0),
            "CONTROL: the value the shapes were made under"
        );
        let domain = <HeldPublishDrop as PolicyValue>::DOMAIN;
        for value in <HeldPublishDrop as PolicyValue>::ALL {
            match held_publish_drop_layout(*value, laid_under) {
                Some(layout) => {
                    assert!(
                        layout < HELD_PUBLISH_DROP_LAYOUTS,
                        "{value:?} past the layouts"
                    );
                    assert_eq!(
                        laid[layout],
                        Ok(made.under_held_publish_drop(*value)),
                        "{value:?}"
                    );
                }
                None => assert!(
                    HELD_PUBLISH_DROP_LAYOUTS > 1 && !domain.contains(*value),
                    "{value:?} has no layout"
                ),
            }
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

    /// The allocator is not said to give zeroed blocks: a block it hands from memory given back
    /// before is not zero, and its `calloc` would write all of it where the open writes only the
    /// rows that need it. Turned red by `AllocatorMemory` said zeroed.
    #[test]
    fn the_allocator_is_not_said_to_give_zeroed_blocks() {
        assert!(!AllocatorMemory.reserves_zeroed());
        assert!(Marked.reserves_zeroed(), "CONTROL: a memory can say so");
    }

    /// The host's pages are said zero and are: a block reserved for a layout of an odd size reads
    /// zero in every byte, starts on its alignment and is given back. Turned red by pages not said
    /// zero, whose open writes the arena's rows, or by a block of fewer bytes than the layout.
    #[cfg(any(unix, windows))]
    #[test]
    fn host_pages_are_said_zero_and_read_zero() {
        assert!(HostPages.reserves_zeroed());
        let layout = Layout::from_size_align(5 * 4096 + 7, 64).expect("a layout");
        let base = HostPages.reserve(layout).expect("the system has the pages");
        assert_eq!(
            base.as_ptr() as usize % layout.align(),
            0,
            "on its alignment"
        );
        // SAFETY: the block is `layout.size()` bytes at `base`, this test's alone.
        let block = unsafe { core::slice::from_raw_parts(base.as_ptr(), layout.size()) };
        assert!(block.iter().all(|byte| *byte == 0), "the block is zero");
        // SAFETY: `reserve` gave `base` for `layout`, given back once and not read after.
        unsafe { HostPages.release(base, layout) };
    }

    /// A layout aligned past a page is refused, taking nothing. The CONTROL is the same size on a
    /// page's alignment, which is given. Turned red by a block handed off the alignment asked.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_layout_aligned_past_a_page_is_refused_by_the_hosts_pages() {
        let past = Layout::from_size_align(4096, 2 * wz_host_sync::pages::ALIGN).expect("a layout");
        assert_eq!(HostPages.reserve(past), None);
        let page = Layout::from_size_align(4096, wz_host_sync::pages::ALIGN).expect("a layout");
        let base = HostPages
            .reserve(page)
            .expect("CONTROL: a page's alignment is given");
        // SAFETY: `reserve` gave `base` for `page`, given back once.
        unsafe { HostPages.release(base, page) };
    }

    /// A session's arena over zeroed memory lends its tables of buffers as the block lies: the
    /// lend writes a table's record and none of its cells, so a buffer no link claims is never
    /// written. Turned red by the arena made over its block as memory not said to be zero
    /// (`Arena::over`), whose lend writes them.
    #[cfg(all(not(wz_on_use), feature = "std"))]
    #[test]
    fn a_session_arena_lends_its_buffers_without_writing_them() {
        let arena = SessionArena::of_bytes(4096, &Marked).expect("the memory answers");
        assert!(
            Arena::byte_cells_bytes(1024, 3).is_some_and(|bytes| bytes <= 4096),
            "CONTROL: the arena holds the table"
        );
        // SAFETY: the one table made lies at the arena's start, inside its bytes.
        let laid = unsafe { arena.laid() };
        let cells = laid.byte_cells(At::START, 1024, 3);
        assert_eq!(cells.capacity(), 3, "the table was made");
        assert!(
            arena.lying()[..LentByteCells::RECORD_BYTES]
                .iter()
                .any(|byte| *byte != MARK),
            "CONTROL: the lend wrote the table's record"
        );
        assert!(
            arena.lying()[LentByteCells::RECORD_BYTES..]
                .iter()
                .all(|byte| *byte == MARK),
            "the lend wrote the table's cells"
        );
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
        plan.put(ArenaPart::FaceRows, 1, 8);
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
        plan.put(ArenaPart::FaceRows, 1, 1);
        assert_eq!(plan.reserved_bytes(), summed(&plan));
        assert!(plan.reserved_bytes() > Some(24), "both rows are counted");
        // The rows the plan does not hold yet, none where the build's plan holds just these two.
        for _ in plan.rows().count()..ARENA_ROWS {
            plan.put(ArenaPart::EndpointTexts, 1, 8);
        }
        assert_eq!(plan.rows().count(), ARENA_ROWS, "the plan is full");
        let full = plan.reserved_bytes();
        assert_eq!(full, summed(&plan));
        plan.put(ArenaPart::FaceRows, 1, 4096);
        assert_eq!(plan.reserved_bytes(), full, "a refused row adds nothing");
        let mut past = empty_plan();
        past.put(ArenaPart::FaceRows, 2, usize::MAX);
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

    /// An ABI that keeps no place of its own lays out no row: the plan with its places is the plan
    /// without them, row for row and byte for byte, and the port's set is such an ABI. Turned red
    /// by a record laid out for an ABI of no row, or a row stated for the port's set.
    #[test]
    fn an_abi_of_no_places_lays_no_row() {
        use wz_capi_port::{AbiPlaces, EngineCallbacks, NoPlaces, PortCallbacks};

        let mut plan = empty_plan();
        for rows in plan.session.entities.kinds.iter_mut() {
            *rows = 3;
        }
        let without = plan.clone();
        plan.holding_places(NoPlaces::ROWS)
            .expect("no place to lay out");
        assert_eq!(plan, without);
        assert_eq!(
            <<PortCallbacks as EngineCallbacks>::Places as AbiPlaces>::ROWS,
            NoPlaces::ROWS
        );
    }

    /// The ABI's rows are laid out in the order it states them, each a table of a record and its
    /// places under the part of what counts them: one place for the session's row, one for each
    /// row the session keeps of a kind for a kind's, read at the kind's own place; a row of a kind
    /// the session keeps none of, or of no bytes, takes none. The arena the plan reserves lends
    /// each row's table as the ABI lends it, every byte of the arena and no more. Turned red by a
    /// count read off another kind or limit, a row laid out for no place, or a lend that differs
    /// from the plan.
    #[cfg(not(wz_on_use))]
    #[test]
    fn the_abis_rows_are_laid_out_and_lent_counted_by_what_each_is_per() {
        let rows = [
            PlaceRow::session(Layout::new::<[u64; 5]>()),
            PlaceRow::row_of(EntityKind::Publisher, Layout::new::<[u64; 3]>()),
        ];
        let of_none = [
            PlaceRow::row_of(EntityKind::Subscriber, Layout::new::<[u64; 2]>()),
            PlaceRow::session(Layout::new::<()>()),
        ];
        let mut plan = empty_plan();
        plan.session.entities.kinds[EntityKind::Publisher as usize] = 4;
        plan.session.entities.kinds[EntityKind::Querier as usize] = 7;
        plan.holding_places(&of_none).expect("no place to lay out");
        assert_eq!(plan.rows().count(), 0);
        plan.holding_places(&rows).expect("the places fit");
        let laid: alloc::vec::Vec<_> = plan
            .rows()
            .map(|row| (row.name, row.count, row.entry_bytes))
            .collect();
        let publishers = PlacesPer::RowOf(EntityKind::Publisher);
        assert_eq!(
            laid,
            [
                (
                    ArenaPart::AbiPlaceRecord(PlacesPer::Session),
                    1,
                    LentByteCells::head_bytes(1)
                ),
                (ArenaPart::AbiPlaces(PlacesPer::Session), 1, 40),
                (
                    ArenaPart::AbiPlaceRecord(publishers),
                    1,
                    LentByteCells::head_bytes(4)
                ),
                (ArenaPart::AbiPlaces(publishers), 4, 24),
            ]
        );
        assert_eq!(ArenaPart::AbiPlaces(publishers).basis(), "MAX_PUBLISHERS");
        assert_eq!(ArenaPart::AbiPlaces(PlacesPer::Session).basis(), "");
        assert_eq!(
            lent_from_plan(&plan, &[rows, of_none].concat()),
            [1, 4, 0, 0]
        );
    }

    /// How many places each of `rows` is lent of the arena `plan` reserves, whose every byte the
    /// rows' tables take.
    #[cfg(not(wz_on_use))]
    fn lent_from_plan(plan: &ArenaPlan, rows: &[PlaceRow]) -> alloc::vec::Vec<usize> {
        let arena = SessionArena::reserve(plan, &AllocatorMemory).expect("an arena");
        let kinds = plan.session().kind_rows();
        // SAFETY: the arena was reserved by `plan`, which laid each table out from its places'
        // offset, and is lent through these tables alone.
        let laid = unsafe { arena.laid() };
        let mut at = plan.places().places_at();
        let tables: alloc::vec::Vec<LentByteCells> = rows
            .iter()
            .map(|row| row.lend(&laid, &mut at, &kinds))
            .collect();
        assert_eq!(
            Some(at.offset()),
            plan.reserved_bytes(),
            "the tables take every byte the plan reserved"
        );
        tables.iter().map(LentByteCells::capacity).collect()
    }

    /// The ABI's row for the session's advanced caches is laid out as one place, its head and
    /// after it the bytes the plan gives the caches, under the names of the limits that count
    /// them; a plan that gives them none lays out none. Turned red by a place of the row's layout
    /// alone, or one laid out for no bytes.
    #[cfg(all(feature = "advanced", not(wz_on_use)))]
    #[test]
    fn the_abis_place_for_the_caches_holds_the_bytes_the_session_gives_them() {
        let rows = [PlaceRow::session_cache(Layout::new::<[u64; 3]>())];
        let mut none = empty_plan();
        none.holding_places(&rows).expect("no place to lay out");
        assert_eq!(none.rows().count(), 0);

        let mut plan = empty_plan();
        plan.session.cache_bytes = 96;
        plan.holding_places(&rows).expect("the place fits");
        let laid: alloc::vec::Vec<_> = plan
            .rows()
            .map(|row| (row.name, row.count, row.entry_bytes))
            .collect();
        assert_eq!(
            laid.last(),
            Some(&(ArenaPart::AbiPlaces(PlacesPer::SessionCache), 1, 24 + 96))
        );
        assert_eq!(
            plan.rows().last().map(|row| row.basis()),
            Some("ADVANCED_CACHE_BYTES, MAX_ADVANCED_SUBSCRIBERS")
        );
        assert_eq!(lent_from_plan(&plan, &rows), [1]);
    }

    /// The ABI's rows are refused as past the address space when one asks for more alignment than
    /// a span of the arena starts on, or when they are more than a plan has room for; the same
    /// rows at the arena's alignment, and as many as it has room for, are laid out. Turned red by
    /// a place laid out on a span it may not be aligned on, or rows laid past the plan's room.
    #[test]
    fn the_abis_rows_past_the_arenas_alignment_or_room_are_refused() {
        let place = Layout::from_size_align(ARENA_ALIGN, ARENA_ALIGN).expect("a layout");
        let wide = Layout::from_size_align(ARENA_ALIGN * 2, ARENA_ALIGN * 2).expect("a layout");
        let mut plan = empty_plan();
        assert_eq!(
            plan.holding_places(&[PlaceRow::session(place), PlaceRow::session(wide)]),
            Err(ArenaRefused::TooLarge)
        );
        let most = [PlaceRow::session(place); MOST_PLACE_ROWS];
        let past = [PlaceRow::session(place); MOST_PLACE_ROWS + 1];
        assert_eq!(
            empty_plan().holding_places(&past),
            Err(ArenaRefused::TooLarge)
        );
        let mut plan = empty_plan();
        assert_eq!(
            plan.holding_places(&most),
            Ok(()),
            "CONTROL: as many as it has room for"
        );
        assert_eq!(
            plan.rows().count(),
            2 * MOST_PLACE_ROWS * usize::from(!cfg!(wz_on_use))
        );
    }

    /// A plan lays out the table of the links' drivers' cells once, its record before its cells,
    /// a cell of the asked size for each link, and none for a size of `0`. Turned red by a table
    /// laid out twice, one laid out for a size of `0`, or a later size that replaces the first.
    #[test]
    fn a_plan_lays_out_the_table_of_cells_once() {
        let mut none = empty_plan();
        none.transport.links = 3;
        none.holding_cells(0).expect("nothing to fit");
        assert_eq!(none.rows().count(), 0, "a size of 0 adds no table");

        let mut plan = empty_plan();
        plan.transport.links = 3;
        plan.holding_cells(40).expect("the cells fit");
        plan.holding_cells(56).expect("held already");
        let parts: alloc::vec::Vec<_> = plan.rows().map(|row| row.part()).collect();
        assert_eq!(parts, ["link cell record", "link cells"]);
        assert_eq!(plan.rows().nth(1).map(|row| row.entry_bytes), Some(40));
        assert_eq!(plan.rows().nth(1).map(|row| row.count), Some(3));
    }

    /// A plan whose session's links keep a table of their rows lays out one span of the rows and
    /// their queues: a row of what a link of any kind queues for each link and group, and one of
    /// no queue for each endpoint the session listens on. The span lent of it is the plan's whole
    /// reservation, each byte zero; links that keep none, or a bound of none, lay out and lend
    /// nothing, and rows past the address space are refused. Turned red by a table laid for links
    /// that keep none, one that leaves the listeners' rows out, or one lent apart from what the
    /// plan laid.
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    #[test]
    fn a_plan_lays_out_the_program_queues_of_links_that_keep_them() {
        let queue = Quota::at_most(64);
        let mut none = empty_plan();
        none.transport.program_queues = (3, 1, Some(queue));
        none.lay_program_queues(false);
        assert_eq!(none.rows().count(), 0, "links that keep no queues");
        assert_eq!(none.transport().program_queues, (0, 0, None));
        let mut unbounded = empty_plan();
        unbounded.transport.program_queues = (3, 1, Some(Quota::UNBOUNDED));
        unbounded.lay_program_queues(true);
        assert_eq!(unbounded.rows().count(), 0, "a bound of none");
        let mut past = empty_plan();
        past.transport.program_queues = (usize::MAX, 1, Some(queue));
        past.lay_program_queues(true);
        assert_eq!(past.rows().count(), 0, "rows past the address space");
        assert!(past.refused.is_some(), "refused by the plan");

        let mut plan = empty_plan();
        plan.transport.program_queues = (3, 1, Some(queue));
        plan.lay_program_queues(true);
        let laid: alloc::vec::Vec<_> = plan
            .rows()
            .map(|row| (row.name, row.count, row.entry_bytes))
            .collect();
        assert_eq!(
            laid,
            [(
                ArenaPart::ProgramLinkQueues,
                1,
                LentQueues::bytes(3, 1, queue).expect("a span")
            )]
        );
        assert!(
            LentQueues::bytes(3, 1, queue) > LentQueues::bytes(3, 0, queue),
            "the listener's row is laid out"
        );
        let arena = SessionArena::reserve(&plan, &AllocatorMemory).expect("an arena");
        // SAFETY: the arena was reserved by `plan`, whose one table is made of it once.
        let laid = unsafe { arena.laid() };
        let lent = plan
            .transport()
            .program_queues_from(&laid, None)
            .expect("a table laid out");
        assert_eq!((lent.rows(), lent.bare(), lent.queue()), (3, 1, queue));
        assert_eq!(
            LentQueues::bytes(3, 1, queue)
                .and_then(Arena::span)
                .map(|span| plan.transport().program_queues_at.offset() + span),
            plan.reserved_bytes(),
            "the table takes every byte the plan reserved"
        );
        assert!(none.transport().program_queues_from(&laid, None).is_none());
    }

    /// The plan of a session that listens at the build's limits, the links of whose stack keep
    /// their queues in a table (`keep`, a program's transport) or keep none.
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    fn listener_plan(keep: bool) -> ArenaPlan {
        let limits = SessionLimits::defaults();
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let faces = admitted_faces(&limits).expect("the build admits its own faces");
        let pending = admitted_handshakes(&limits).expect("the build admits its own handshakes");
        let shape = PlanShape::listening(0, faces, pending, 1024, &policy);
        let mut plan = ArenaPlan::planned(shape, &limits).expect("the build's limits are laid out");
        plan.lay_program_queues(keep);
        plan
    }

    /// A session that listens at the build's limits over the program's transport reserves at its
    /// open, of a host's pages, the rows of its links' table and no queue for a link it has not
    /// opened or accepted: a link's queues are the link's once it takes its row, so what the open
    /// reserves does not grow with the faces and handshakes the limits admit. Turned red by a
    /// host's pages that lend no link its queues (`HostPages::link_queues`), or an open that
    /// reserves the queues the plan lays out for each link the limits admit
    /// (`ArenaPlan::reserved_over`).
    #[cfg(all(feature = "app-transport", not(wz_on_use), any(unix, windows)))]
    #[test]
    fn a_listener_reserves_no_queue_for_a_link_it_has_not_accepted() {
        let (kept, none) = (listener_plan(true), listener_plan(false));
        let per_link = HostPages.link_queues().is_some();
        assert!(per_link, "a host's pages give each link its queues");
        let (rows, bare, queue) = kept.transport().program_queues;
        let queue = queue.expect("the build bounds a link's queue");
        let table = LentQueues::table_bytes(rows, bare, queue)
            .and_then(Arena::span)
            .expect("the rows");
        let laid = kept.reserved_over(per_link).expect("a reservation")
            - none.reserved_over(per_link).expect("a reservation");
        assert!(
            laid <= table,
            "the open reserved {laid} bytes for the table of {rows} links and {bare} ports, \
             {} bytes a link's queues, where the table's rows take {table}",
            LentQueues::row_bytes(queue)
        );
    }

    /// CONTROL: a memory laid out when the build is compiled gives no link a block of its own, so
    /// the open of the same listener reserves every link's queues with the rows, as the plan lays
    /// them out, and the plan's whole reservation. Turned red by a static memory whose links take
    /// their queues apart (`ArenaMemory::link_queues`), which a build that reserves nothing at
    /// run time cannot give.
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    #[test]
    fn a_static_memory_reserves_every_links_queues_with_the_rows() {
        static BLOCKS: StaticBlocks<1, 64> = StaticBlocks::new();
        let per_link = BLOCKS.link_queues().is_some();
        assert!(
            !per_link,
            "a static memory gives no link a block of its own"
        );
        let (kept, none) = (listener_plan(true), listener_plan(false));
        let (rows, bare, queue) = kept.transport().program_queues;
        let queue = queue.expect("the build bounds a link's queue");
        assert_eq!(kept.reserved_over(per_link), kept.reserved_bytes());
        assert_eq!(
            kept.reserved_over(per_link)
                .zip(none.reserved_over(per_link))
                .map(|(kept, none)| kept - none),
            LentQueues::bytes(rows, bare, queue).and_then(Arena::span),
            "the rows and every link's queues, as the plan laid them"
        );
    }

    /// Where the memory gives each link its queues, the plan's span of the links' table is lent
    /// as its rows alone, and the arena the open reserves holds every other table whole: what the
    /// lend takes is every byte reserved. Turned red by a lend of the rows and the queues over an
    /// arena reserved without the queues, or a lend that leaves the memory of links out.
    #[cfg(all(feature = "app-transport", not(wz_on_use), any(unix, windows)))]
    #[test]
    fn a_plan_lends_the_rows_alone_where_the_memory_gives_each_link_its_queues() {
        let queue = Quota::at_most(64);
        let mut plan = empty_plan();
        plan.transport.program_queues = (3, 1, Some(queue));
        plan.lay_program_queues(true);
        let per_link = HostPages.link_queues();
        let arena = SessionArena::reserve(&plan, &HostPages).expect("an arena");
        // SAFETY: the arena was reserved by `plan`, whose one table is made of it once.
        let laid = unsafe { arena.laid() };
        let lent = plan
            .transport()
            .program_queues_from(&laid, per_link)
            .expect("a table laid out");
        assert!(lent.per_link(), "each link takes its queues of the memory");
        assert_eq!((lent.rows(), lent.bare(), lent.queue()), (3, 1, queue));
        assert_eq!(
            plan.transport().program_queues_at,
            At::START,
            "CONTROL: the plan's one table"
        );
        assert_eq!(
            plan.reserved_over(true),
            LentQueues::table_bytes(3, 1, queue).and_then(Arena::span),
            "the rows alone"
        );
    }

    /// A plan whose session listens on `udp/` ports lays a cell out for each port beside one for
    /// each link, laid and lent alike, so a port listened on again after the open takes its cell
    /// of the table. CONTROL: a plan with no port lays one for each link alone. Turned red by a
    /// table that counts the links alone (`TransportRows::cell_count`).
    #[cfg(all(feature = "udp-listen", wz_links_lent))]
    #[test]
    fn a_plan_lays_out_a_cell_for_each_udp_port_beside_the_links() {
        let mut alone = empty_plan();
        alone.transport.links = 3;
        alone.holding_cells(48).expect("the cells fit");
        assert_eq!(
            alone.rows().nth(1).map(|row| row.count),
            Some(3),
            "CONTROL: a cell for each link"
        );

        let mut plan = empty_plan();
        plan.transport.links = 3;
        plan.transport.udp_ports = 2;
        plan.holding_cells(48).expect("the cells fit");
        assert_eq!(plan.rows().nth(1).map(|row| row.count), Some(5));
        let rows = plan.transport().link_rows();
        assert_eq!((rows.cell_bytes, rows.cells), (48, 5));
    }

    /// A plan whose links are written whole in their faces' rows lays no cell out for them: with no
    /// port that takes one, no table at all. CONTROL: the same plan with links that take a cell
    /// lays one out for each link. Turned red by a table that counts the links whatever they take
    /// (`TransportRows::cell_count`), or one laid out with no cell in it.
    #[test]
    fn a_plan_lays_out_no_cell_for_links_written_in_their_rows() {
        let mut cells = empty_plan();
        cells.transport.links = 3;
        cells.lay_cells(48, false);
        assert_eq!(
            cells.rows().nth(1).map(|row| row.count),
            Some(3),
            "CONTROL: a cell for each link"
        );

        let mut in_place = empty_plan();
        in_place.transport.links = 3;
        in_place.lay_cells(48, true);
        assert_eq!(in_place.rows().count(), 0, "no table");
        assert_eq!(in_place.transport.cell_bytes, 0, "no cell's bytes");
    }

    /// A plan whose links are written in their faces' rows and whose session listens on `udp/`
    /// ports lays a cell out for each port alone, lent as the plan counts it. Turned red by a table
    /// that counts the links beside the ports.
    #[cfg(all(feature = "udp-listen", wz_links_lent))]
    #[test]
    fn a_plan_whose_links_lie_in_their_rows_lays_out_the_ports_cells_alone() {
        let mut plan = empty_plan();
        plan.transport.links = 3;
        plan.transport.udp_ports = 2;
        plan.lay_cells(48, true);
        assert_eq!(plan.rows().nth(1).map(|row| row.count), Some(2));
        let rows = plan.transport().link_rows();
        assert_eq!((rows.cell_bytes, rows.cells), (48, 2));
    }

    /// The table of the links' drivers' cells is lent where the plan holds it, a cell of its size
    /// for each link, and not where it holds none. Turned red by a lend that skips the table, or
    /// lends one the plan does not hold.
    #[cfg(wz_links_lent)]
    #[test]
    fn the_cells_held_are_lent_and_none_where_none_are_held() {
        let links = || {
            let mut plan = empty_plan();
            plan.transport.links = 3;
            plan.transport.rx_buffers = 1;
            plan.transport.link_bytes = 16;
            plan.transport.slot_bytes = 8;
            plan.transport.rx_at = plan.put(ArenaPart::LinkReceiveBuffers, 1, 16);
            plan.put(ArenaPart::LinkReceiveHeads, 1, CELL_HEAD);
            plan.transport.tx_at = plan.put_table(ArenaPart::LinkTransmitSlots, 3, 8);
            plan
        };
        let mut plan = links();
        plan.holding_cells(48).expect("the cells fit");
        let arena = SessionArena::reserve(&plan, &AllocatorMemory).expect("an arena");
        // SAFETY: the arena was reserved by `plan`, whose tables are made of it once.
        let records = plan.transport().links_from(&unsafe { arena.laid() });
        assert_eq!(
            records.cells.map(|cells| (cells.size(), cells.capacity())),
            Some((48, 3))
        );

        let none = links();
        let arena = SessionArena::reserve(&none, &AllocatorMemory).expect("an arena");
        // SAFETY: as above, of `none`.
        let laid = unsafe { arena.laid() };
        assert!(none.transport().links_from(&laid).cells.is_none());
    }

    /// Each kind's build bound is what the session's rows of it are at the build's limits, the
    /// reference the tests of the places read the plan's counts against. Turned red by a bound
    /// named for another kind or limit than `entity_rows` holds the kind's rows under.
    #[test]
    fn each_kinds_bound_is_its_rows_at_the_builds_limits() {
        let rows = entity_rows(&SessionLimits::BUILD).expect("the build's limits");
        for kind in EntityKind::ALL {
            assert_eq!(kind_bound(kind), rows.of_kind(kind), "{kind:?}");
        }
    }

    /// A plan reads the rows it laid out and none past them, in order, and two plans that laid
    /// out the same rows are equal. Turned red by a row read before it is put, or rows past the
    /// ones put read as rows.
    #[test]
    fn a_plan_reads_the_rows_it_put_and_none_past_them() {
        let mut plan = empty_plan();
        assert_eq!(plan.rows().count(), 0);
        plan.put(ArenaPart::EndpointTexts, 1, 8);
        plan.put(ArenaPart::LinkReceiveBuffers, 2, 16);
        let parts: alloc::vec::Vec<_> = plan.rows().map(|row| (row.part(), row.count)).collect();
        assert_eq!(parts, [("endpoint texts", 1), ("link receive buffers", 2)]);
        assert_eq!(
            plan.reserved_bytes(),
            plan.rows()
                .try_fold(0usize, |sum, row| sum.checked_add(row.span()?))
        );
        let mut same = empty_plan();
        same.put(ArenaPart::EndpointTexts, 1, 8);
        same.put(ArenaPart::LinkReceiveBuffers, 2, 16);
        assert_eq!(plan, same);
        same.put(ArenaPart::LinkTransmitSlots, 1, 8);
        assert_ne!(plan, same);
    }

    /// A table is one row of the plan and two of its rows: its record, the span ahead of its
    /// entries that holds their flags, and its entries. Together they reserve what the arena
    /// takes for the table, and a table of no entry reserves nothing. Turned red by a record left
    /// out of the rows or of the reservation, by one counted as a row the plan has room for, or by
    /// a part whose record is another's.
    #[test]
    fn a_tables_record_is_read_ahead_of_its_entries() {
        let mut plan = empty_plan();
        plan.put_table(ArenaPart::LinkTransmitSlots, 3, 40);
        plan.put_table(ArenaPart::ReassemblyBuffers, 0, 40);
        let head = LentByteCells::head_bytes(3);
        assert!(head > 0, "CONTROL: a table of entries has a record");
        let rows: alloc::vec::Vec<_> = plan
            .rows()
            .map(|row| (row.part(), row.count, row.entry_bytes))
            .collect();
        assert_eq!(
            rows,
            [
                ("link transmit record", 1, head),
                ("link transmit slots", 3, 40),
                ("reassembly record", 0, 0),
                ("reassembly buffers", 0, 40),
            ]
        );
        assert_eq!(plan.len, 2, "a table is one row of the plan");
        assert_eq!(plan.reserved_bytes(), Arena::byte_cells_bytes(40, 3));
    }

    /// Random plans lay each row out where the rows before it end, on an arena's alignment, and
    /// a lender's step past a row (`At::past_rows`, `At::past_cells`) is the span the plan
    /// reserved for it, so no two tables overlap and the last ends at the bytes reserved; each
    /// table made at its offset in the arena the plan reserves lies there, inside it, and a table
    /// of cells, made of its shape alone over the arena's zeros, lends each of its cells once, every
    /// one inside its row's span. Turned red by an offset that is not the bytes before it, a step
    /// that is not the row's span, a reservation no offset accounts for, or an arena whose zeros
    /// are not every cell free.
    #[cfg(not(wz_on_use))]
    #[test]
    fn random_plans_lay_each_table_apart_inside_what_they_reserve() {
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % bound as u64) as usize
        };
        for _ in 0..512 {
            let mut plan = empty_plan();
            let mut tables = alloc::vec::Vec::new();
            let mut end = At::START;
            for _ in 0..next(ARENA_ROWS) {
                let (count, bytes, cells) = (next(6), 1 + next(300), next(2) == 1);
                let (at, past) = if cells {
                    let at = plan.put_table(ArenaPart::LinkTransmitSlots, count, bytes);
                    (at, at.past_cells(bytes, count))
                } else {
                    let at = plan.put(ArenaPart::EndpointTexts, count, bytes);
                    (at, at.past_rows(count, bytes))
                };
                assert_eq!(at, end, "a row lies where the rows before it end");
                assert_eq!(at.offset() % ARENA_ALIGN, 0, "on an arena's alignment");
                tables.push((at, count, bytes, cells));
                end = past;
            }
            assert_eq!(plan.settled(), Ok(()), "CONTROL: the rows fit the plan");
            assert_eq!(
                plan.reserved_bytes(),
                Some(end.offset()),
                "the last row ends at the bytes reserved"
            );
            if end == At::START {
                continue;
            }
            let arena = SessionArena::reserve(&plan, &AllocatorMemory).expect("an arena");
            // SAFETY: the arena was reserved by `plan`, each of whose tables is made once.
            let laid = unsafe { arena.laid() };
            for (at, count, bytes, cells) in tables {
                if cells {
                    let table = laid.byte_cells(at, bytes, count);
                    assert_eq!(table.capacity(), count, "a table of its row's cells");
                    if count > 0 {
                        assert_eq!(table.size(), bytes, "each of its row's bytes");
                    }
                    let held: alloc::vec::Vec<_> =
                        (0..count).map_while(|_| table.claim()).collect();
                    assert_eq!(held.len(), count, "every cell is free");
                    assert!(table.claim().is_none(), "none past the count");
                    let past = at.past_cells(bytes, count).offset();
                    for cell in &held {
                        let from =
                            (cell.raw().0 as usize).wrapping_sub(arena.start.as_ptr() as usize);
                        assert!(
                            from >= at.offset() && from + bytes <= past,
                            "a cell inside its row's span"
                        );
                    }
                    continue;
                }
                let span = laid.span(at, count * bytes);
                let from = (span.as_ptr() as usize).wrapping_sub(arena.start.as_ptr() as usize);
                assert_eq!(from, at.offset(), "a table lies at its offset");
                assert!(from + count * bytes <= arena.bytes(), "inside the arena");
            }
        }
    }

    /// A plan refuses, as it is laid out, a table of cells a record cannot hold: more cells than
    /// its links name, or cells larger than its word, so no open makes one without the tests a
    /// record's laying held (`Laid`). CONTROL: the most cells a record names, each of a word's
    /// bytes, settle. Turned red by a plan that lays such a table out.
    #[test]
    fn a_plan_refuses_a_table_of_cells_no_record_holds() {
        use wz_session_core::byte_cells::MOST_CELLS;
        let mut most = empty_plan();
        most.put_table(ArenaPart::LinkTransmitSlots, MOST_CELLS, 1);
        assert_eq!(most.settled(), Ok(()), "CONTROL: the most cells");
        let mut many = empty_plan();
        many.put_table(ArenaPart::LinkTransmitSlots, MOST_CELLS + 1, 1);
        assert_eq!(
            many.settled(),
            Err(ArenaRefused::TooLarge),
            "past the links"
        );
        let mut large = empty_plan();
        large.put_table(
            ArenaPart::LinkTransmitSlots,
            1,
            (u32::MAX as usize).saturating_add(1),
        );
        assert_eq!(
            large.settled(),
            Err(ArenaRefused::TooLarge),
            "past the word"
        );
    }

    /// Where a plan laid the row of `part` out: the spans of the rows before it.
    #[cfg(not(wz_on_use))]
    fn offset_of(plan: &ArenaPlan, part: ArenaPart) -> Option<At> {
        let mut at = 0_usize;
        for row in plan.rows() {
            if row.name == part {
                return At::laid(at);
            }
            at = at.checked_add(row.span()?)?;
        }
        None
    }

    /// Each layer of a plan of a session's shape keeps, for each table it lays out, the offset of
    /// that table's first row, which the open makes the table at: the endpoints' texts, the links'
    /// receive cells and transmit rings, their drivers' cells, the reassembly buffers, the faces'
    /// rooms and the runtime's span. Turned red by an offset kept for another row than the
    /// table's, or one kept before the row is laid out.
    #[cfg(not(wz_on_use))]
    #[test]
    fn each_layer_keeps_the_offset_of_its_tables_rows() {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let limits = SessionLimits::defaults();
        for (dials, batch) in [(1, 512_u16), (2, 2048), (1, 1000)] {
            let shape = PlanShape::dial_only(dials, batch, &policy);
            let mut plan = ArenaPlan::planned(shape, &limits).expect("the build's limits");
            plan.holding_cells(48).expect("the cells fit");
            plan.holding_rooms(64).expect("the rooms fit");
            plan.holding_runtime(256).expect("the runtime fits");
            let transport = plan.transport();
            assert_eq!(
                offset_of(&plan, ArenaPart::EndpointTexts),
                Some(transport.texts_at)
            );
            #[cfg(wz_links_lent)]
            {
                assert_eq!(
                    offset_of(&plan, ArenaPart::LinkReceiveBuffers),
                    Some(transport.rx_at)
                );
                assert_eq!(
                    offset_of(&plan, ArenaPart::LinkTransmitRecord),
                    Some(transport.tx_at)
                );
            }
            assert_eq!(
                offset_of(&plan, ArenaPart::LinkCellRecord),
                Some(transport.cells_at)
            );
            #[cfg(not(feature = "grow-with-peers"))]
            assert_eq!(
                offset_of(&plan, ArenaPart::ReassemblyRecord),
                Some(transport.reassembly_at)
            );
            assert_eq!(
                offset_of(&plan, ArenaPart::LinkRooms),
                Some(plan.places().rooms_at())
            );
            assert_eq!(
                offset_of(&plan, ArenaPart::RuntimeState),
                Some(plan.places().runtime_at())
            );
            assert_ne!(
                plan.places().runtime_at(),
                At::START,
                "CONTROL: the runtime's span lies after the rows before it"
            );
        }
    }

    /// A row of a size the list cannot state is laid out by no plan: the arena is refused as too
    /// large and the rows before it stay, so no report reads a size cut short. The row is of no
    /// entry, so it takes no byte and the list alone refuses it. Turned red by a size kept in the
    /// bits the list has for it.
    #[cfg(all(not(feature = "runtime-plan"), target_pointer_width = "64"))]
    #[test]
    fn a_row_past_what_the_list_states_is_refused() {
        let largest = u32::MAX as usize & !(ARENA_ALIGN - 1);
        let mut plan = empty_plan();
        plan.put(ArenaPart::EndpointTexts, 1, largest);
        assert_eq!(
            plan.settled(),
            Ok(()),
            "CONTROL: the largest row an arena's 32 bits reserve"
        );
        plan.put(ArenaPart::FaceRows, 0, u32::MAX as usize + 1);
        assert_eq!(plan.settled(), Err(ArenaRefused::TooLarge));
        assert_eq!(plan.rows().next().map(|row| row.entry_bytes), Some(largest));
    }

    /// A read's waits are a row of the plan for each wait its shape makes at once: the dial role's
    /// face and the session's wake, each face `max_faces` admits, each port, and the socket a
    /// build that answers Scouts binds; laid out once, of a wait's bytes each, the count the room
    /// is made by. Turned red by a wait of the shape the plan holds no row for, a row laid out
    /// where the tables take their memory on use, or a room's count that is not the row's.
    #[test]
    fn a_plans_read_waits_are_a_row_for_each_wait_its_shape_makes() {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let limits = SessionLimits::defaults();
        let scout = usize::from(cfg!(feature = "scout-answer"));
        let dial = PlanShape::dial_only(1, 2048, &policy);
        assert_eq!(
            dial.read_waits(),
            2 + scout,
            "the dial role's face and the wake"
        );
        let wide = PlanShape {
            max_faces: 3,
            listens: 2,
            ..dial
        };
        assert_eq!(
            wide.read_waits(),
            2 + 3 + 2 + scout,
            "each face and each port"
        );
        let plan = ArenaPlan::planned(dial, &limits).expect("the build's limits");
        assert_eq!(plan.places().waits(), dial.read_waits());
        let rows = plan
            .rows()
            .filter(|row| row.part() == "read waits")
            .collect::<alloc::vec::Vec<_>>();
        #[cfg(not(wz_on_use))]
        {
            assert_eq!(
                rows,
                [ArenaRow {
                    name: ArenaPart::ReadWaits,
                    count: dial.read_waits(),
                    entry_bytes: core::mem::size_of::<wz_runtime_coop::session_drive::LinkWait>(),
                }]
            );
            assert_eq!(
                offset_of(&plan, ArenaPart::ReadWaits),
                Some(plan.places().waits_at)
            );
        }
        #[cfg(wz_on_use)]
        assert!(rows.is_empty(), "the room is taken of the heap");
    }

    /// The link admission's rows are a row of the plan beside its place, one for each link the plan
    /// holds buffers for, of a book's row each: the admission takes nothing of the heap. Turned red
    /// by rows of another count or size, rows laid out where the place is not, or rows the plan
    /// does not say where it laid.
    #[cfg(all(feature = "link-admission", not(wz_on_use)))]
    #[test]
    fn a_plans_link_admission_rows_are_a_row_for_each_of_its_links() {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let shape = PlanShape {
            max_faces: 3,
            ..PlanShape::dial_only(1, 2048, &policy)
        };
        let mut plan =
            ArenaPlan::planned(shape, &SessionLimits::defaults()).expect("the build's limits");
        assert!(plan.links() > 1, "CONTROL: a plan of more than one link");
        plan.lay_admission(64);
        assert_eq!(plan.settled(), Ok(()));
        let rows = plan
            .rows()
            .filter(|row| row.name == ArenaPart::LinkAdmissionRows)
            .collect::<alloc::vec::Vec<_>>();
        assert_eq!(
            rows,
            [ArenaRow {
                name: ArenaPart::LinkAdmissionRows,
                count: plan.links(),
                entry_bytes: wz_session_core::link_admission::LinkBook::row_bytes(),
            }]
        );
        assert_eq!(
            offset_of(&plan, ArenaPart::LinkAdmissionRows),
            Some(plan.places().admission_rows_at())
        );
        assert_eq!(
            offset_of(&plan, ArenaPart::LinkAdmissionState),
            Some(plan.places().admission_at())
        );
    }

    /// The places of the faces' claims are a row of the plan, one for each set of face tables and
    /// one at least, at most the build's sets, of a claim's bytes each: the claims take nothing of
    /// the heap. Turned red by places of another count or size, a plan of no sets that lays none,
    /// or places the plan does not say where it laid.
    #[cfg(all(wz_leaders, not(wz_on_use)))]
    #[test]
    fn a_plans_face_claims_are_a_place_for_each_of_its_sets() {
        assert_eq!(
            claim_rows(0),
            1,
            "a session that dials nothing has one place"
        );
        assert_eq!(
            claim_rows(MAX_FACE_SETS + 3),
            MAX_FACE_SETS,
            "at most the build's sets"
        );
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let mut plan = ArenaPlan::planned(
            PlanShape::dial_only(1, 2048, &policy),
            &SessionLimits::defaults(),
        )
        .expect("the build's limits");
        plan.lay_claims(48);
        assert_eq!(plan.settled(), Ok(()));
        let rows = plan
            .rows()
            .filter(|row| row.name == ArenaPart::FaceClaims)
            .collect::<alloc::vec::Vec<_>>();
        assert_eq!(
            rows,
            [ArenaRow {
                name: ArenaPart::FaceClaims,
                count: claim_rows(plan.face_sets()),
                entry_bytes: 48,
            }]
        );
        assert_eq!(
            offset_of(&plan, ArenaPart::FaceClaims),
            Some(plan.places().claims_at())
        );
    }

    /// The links' wake is a row of the plan of its layout's bytes, one place, which the plan says
    /// where it laid; links that make no wake lay none, and a wake the arena's alignment does not
    /// hold is refused. Turned red by a wake of another size, a row for links that make none, or a
    /// wake laid out past the arena's alignment.
    #[cfg(all(feature = "app-transport", not(wz_on_use)))]
    #[test]
    fn a_plans_links_wake_is_one_place_of_its_layout() {
        use core::alloc::Layout;
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let plan_of = || {
            ArenaPlan::planned(
                PlanShape::dial_only(1, 2048, &policy),
                &SessionLimits::defaults(),
            )
            .expect("the build's limits")
        };
        let mut plan = plan_of();
        plan.lay_links_wake(Layout::new::<[u64; 9]>());
        assert_eq!(plan.settled(), Ok(()));
        let rows = plan
            .rows()
            .filter(|row| row.name == ArenaPart::LinksWake)
            .collect::<alloc::vec::Vec<_>>();
        assert_eq!(
            rows,
            [ArenaRow {
                name: ArenaPart::LinksWake,
                count: 1,
                entry_bytes: 72,
            }]
        );
        assert_eq!(
            offset_of(&plan, ArenaPart::LinksWake),
            Some(plan.places().links_wake.0)
        );
        assert_eq!(plan.places().links_wake.1, 72);
        let mut none = plan_of();
        none.lay_links_wake(Layout::new::<()>());
        assert_eq!(none.settled(), Ok(()));
        assert!(none.rows().all(|row| row.name != ArenaPart::LinksWake));
        assert_eq!(none.places().links_wake.1, 0, "no place of no bytes");
        let mut over = plan_of();
        over.lay_links_wake(Layout::from_size_align(64, 2 * ARENA_ALIGN).expect("a layout"));
        assert_eq!(over.settled(), Err(ArenaRefused::TooLarge));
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
            MaxHistoryQueryables,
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
            RxPoolBuffers,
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

    /// A plan holds the runtime's span once, and an arena a runtime is placed
    /// in is given back once, after both the session and the runtime's last holder let go: the
    /// session letting go first gives nothing back. Turned red by a session that gives the arena
    /// back while the runtime still lies in it, by a runtime that never gives its count back, or by
    /// a plan that lays the rows out twice. A session whose tables take their memory on use makes
    /// its runtime of the allocator, and its arena lends no span for it.
    #[cfg(not(wz_on_use))]
    #[test]
    fn an_arena_a_runtime_is_placed_in_goes_back_after_its_last_holder() {
        use wz_runtime_coop::{CoopRuntime, RuntimeRows};
        let rows = RuntimeRows {
            tasks: 2,
            task_bytes: 64,
            timers: 0,
        };
        let bytes = CoopRuntime::<Still>::placed_layout(rows)
            .expect("a span of these rows")
            .size();
        let mut plan = ArenaPlan::vacant();
        plan.holding_runtime(bytes).expect("the span fits");
        plan.holding_runtime(bytes).expect("held already");
        assert_eq!(plan.rows().count(), 1, "the span, once");
        let arena = SessionArena::reserve(&plan, &CountedReleases).expect("the host has it");
        // SAFETY: the arena was reserved by `plan`, whose one span is made of it once.
        let at = unsafe { arena.laid() }.span(plan.places().runtime_at(), bytes);
        // SAFETY: the plan laid the span out for this runtime alone.
        let place = unsafe { arena.runtime_place(at, bytes) };
        let (runtime, local) = CoopRuntime::placed(Still, rows, place).expect("the span fits");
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
