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
//!   (`MAX_PENDING_QUERIES`) for each face the session may hold at once, and with `local-queryable`
//!   or `liveliness-to-self` with `liveliness-get` one for those pending on the session itself,
//!   which no face holds, and with `query` a row for the end of each get those tables hold, waiting for its delivery;
//! - one table of what a face's peer is owed for each face the session may hold at once, taken
//!   when the face comes and given back when it goes ([`FacePeers`]): the `Final`s owed to its
//!   queries (`MAX_PENDING_FINALS`, none in a build without `queryable`). Its reply stage is
//!   lent no row: the engine's queryable answers into a stage of its own (`peer_rows`);
//! - one pool of each kind of row a peer writes by its own choice, which every face's tables share
//!   ([`PeerPoolRows`]): its aliases (`SESSION_MAX_PEER_KEYEXPR_ALIASES`), its subscribers,
//!   queryables and tokens and the repeats of them (`SESSION_MAX_REMOTE_DECLS`) and, with
//!   `interest-answer`, its subscriber interests (`SESSION_MAX_INBOUND_SUB_INTERESTS`), each the
//!   fewer of the session's value of its limit and what the faces could hold at the bound of each
//!   peer (`MAX_PEER_KEYEXPR_ALIASES`, `MAX_REMOTE_DECLS`, `MAX_INBOUND_SUB_INTERESTS`), the
//!   declarations with [`OWN_ROWS`] kept of a kind for each face and the rest shared
//!   (`decl_rows`), each row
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
//!   the rows lent when the session opens, first;
//! - with `group`, a receive buffer for each group the session may join, of the largest batch a
//!   group it names sends, and a transmit ring for the link it sends through, of as much of that
//!   batch as one datagram holds, which a group claims when it is joined, lent after the links'
//!   tables (`TransportRows::groups_from`);
//! - with `udp-listen`, for a session that listens on a `udp/` endpoint, the slots its udp ports
//!   read their datagrams into and hold them in until the links of their peers take them
//!   (`UDP_PORT_SLOTS`, under the build's), each a link's batch long, which the ports share, lent
//!   with the ports' rows (`TransportRows::ports_from`); one that listens on `tcp/` alone
//!   binds no port and holds none;
//! - the buffers the links of the session stage the chains of their fragmented messages in, one
//!   table for the session of every chain its links and groups claim at once, as each claimant
//!   declares (`chains_claimed`): a link's own buffers one for each of its channels, a Router its slots
//!   and the rejoined message the read hands out where its chain lay (`SESSION_CHAIN_BUFFERS` of
//!   `wz_runtime_coop::reassembly_rx`). A link that rejoins in its own buffers so finds one at
//!   each message's first fragment, however many of the session's faces rejoin at once, as
//!   zenoh-pico allocates each peer's. Only the table's 16-byte record is written when it is laid;
//!   a buffer's pages are first touched by the fragment written into it. A session whose faces
//!   rejoin in Routers is lent its `REASSEMBLY_CHAINS` (under the build's) of them, which its
//!   Routers share, each holding at most `face_chains` open at once, so one face never takes the
//!   whole of it. A Router's reliable first
//!   fragment that finds none free is left unread where its link keeps it until a buffer is
//!   given back (`wz_session_core::drive`, `DatagramPath::FragmentHeld`); a best-effort one is
//!   refused and counted (`LentStaging::refused` of `wz_session_core::chain_staging`) and its
//!   message dropped, the link kept either way. Each buffer is claimed when a chain's first
//!   fragment arrives and given back when the chain ends, times out or the read lets its message
//!   go, and when its face's link is lost; each as long as the
//!   largest message the session rejoins (`PICO_FRAG_MAX_BYTES`, under the build's, which a
//!   chain past it is ended at, as pico ends one), with the record of which are free
//!   (`TransportRows::chains_from`), lent with the links' tables. Where chains grow
//!   (`grow-with-peers`) none is laid out: each chain takes a buffer of its own of that length at
//!   its first fragment, and a buffer the allocator refuses is refused and counted as one the table
//!   had none free for (`OwnStaging` of `wz_session_core::chain_staging`);
//! - with `listen` or `group`, the places of the droppable publishes the session keeps for the
//!   faces they were not dropped on while a send holds it (`HANDED_LEG_BYTES`, under the build's),
//!   each a link's batch long, with their record and a row beside each for the rest of the
//!   publish (`wz_session_core::handed`), lent with the links' tables;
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
//! arena is the sum of its rows' spans ([`LaidPlan::reserved_bytes`]), and lending every row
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

use wz_runtime_coop::faces::EndpointRow;
use wz_runtime_coop::faces::EndpointTexts;
#[cfg(any(feature = "group", wz_link_pipeline))]
use wz_runtime_coop::link_cells::CountKind;
#[cfg(wz_link_pipeline)]
use wz_runtime_coop::link_storage::PipelineBuffers;
#[cfg(feature = "grow-with-peers")]
use wz_runtime_coop::reassembly_rx::HeapChains;
#[cfg(not(feature = "grow-with-peers"))]
use wz_runtime_coop::reassembly_rx::LentChainTable;
#[cfg(feature = "udp-listen")]
use wz_runtime_coop::udp_link::{LentPorts, PortPeerRow, PortRows, QueuedDatagram};
use wz_runtime_coop::RuntimePlace;
use wz_session_core::bounded::{Arena, At, LendRefused, ARENA_ALIGN};
use wz_session_core::bounded::{CellsAt, Laid};
#[cfg(feature = "grow-with-peers")]
use wz_session_core::byte_cells::HeapByteCells;
use wz_session_core::byte_cells::LentByteCells;
use wz_session_core::sn::PEER_CHANNELS;

use wz_heap::late_commit::CommitDoor;
use wz_runtime_coop::kept::KeptHold;
#[cfg(feature = "app-transport")]
use wz_runtime_coop::session_drive::LentRows;
#[cfg(wz_queues_parted)]
use wz_session_core::app_link_table::FurtherQueues;
#[cfg(feature = "app-transport")]
use wz_session_core::app_link_table::{AnyQueueMemory, LinkQueueMemory};
#[cfg(feature = "app-transport")]
use wz_session_core::app_link_table::{LentQueues, QueueRows};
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
use wz_session_core::row_pool::{MAX_POOL_ROWS, OWN_ROWS};
use wz_session_core::session_tables::TableRows;

#[cfg(wz_gossip_rows)]
use crate::engine::gossip::held as gossip_rows;
use crate::form::SessionLock;
use crate::image::ImageTail;
use crate::{CoopConfig, OpenAsks};

/// `?` where a const fn reads a result: the value of an `Ok`, or the `Err` handed back as it is.
macro_rules! tried {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(refused) => {
                // Behind the body: an open that is admitted takes no branch past a refusal.
                core::hint::cold_path();
                return Err(refused);
            }
        }
    };
}

/// The limits a session's rows are laid out by, as every count of a plan reads them. It hands out
/// the value of no limit but the ones listed where it is made, and [`Self::are_the_builds`] asks
/// each of those, so a limit a count comes to read is one a region laid out under the build's
/// limits is held to: the two are one list.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LaidLimits<'a>(&'a SessionLimits);

impl<'a> LaidLimits<'a> {
    /// The limits of a session that opens under `limits`.
    pub(crate) const fn of(limits: &'a SessionLimits) -> Self {
        Self(limits)
    }
}

impl LaidLimits<'static> {
    /// The build's limits, which a session whose config states none opens under.
    const BUILD: Self = Self(&SessionLimits::BUILD);
}

macro_rules! laid_limits {
    (@same Quota, $one:expr, $other:expr) => {
        $one.is($other)
    };
    (@same usize, $one:expr, $other:expr) => {
        $one == $other
    };
    ($($limit:ident: $value:ident,)*) => {
        impl LaidLimits<'_> {
            $(
                #[allow(
                    dead_code,
                    reason = "a build reads the limits of the tables its features lay out"
                )]
                pub(crate) const fn $limit(self) -> $value {
                    self.0.$limit()
                }
            )*

            /// Whether each limit a plan is laid out by holds the build's value, so the plan of a
            /// session of these limits is the one of the build's: a limit no count reads is none
            /// of them, and a session that states one is laid out as one that states nothing.
            #[cfg(any(feature = "runtime-plan", test))]
            pub(crate) const fn are_the_builds(self) -> bool {
                let mut same = true;
                $(
                    same &= laid_limits!(@same $value, self.0.$limit(), SessionLimits::BUILD.$limit());
                )*
                same
            }
        }
    };
}

laid_limits! {
    app_link_queue_bytes: Quota,
    handed_leg_bytes: usize,
    key_arena_bytes: usize,
    max_accept_pending: Quota,
    max_advanced_publishers: Quota,
    max_advanced_subscribers: Quota,
    max_decl_observers: Quota,
    max_decl_watches: Quota,
    max_declared_keyexprs: Quota,
    max_faces: Quota,
    max_history_queryables: Quota,
    max_inbound_sub_interests: Quota,
    max_link_events_listeners: Quota,
    max_liveliness_subscriptions: Quota,
    max_local_tokens: Quota,
    max_matching_listeners: Quota,
    max_peer_keyexpr_aliases: Quota,
    max_pending_finals: Quota,
    max_pending_queries: Quota,
    max_pending_replies: Quota,
    max_publishers: Quota,
    max_queriers: Quota,
    max_queryables: Quota,
    max_remote_decls: Quota,
    max_reply_payload_bytes: Quota,
    max_subscriptions: Quota,
    max_transport_events_listeners: Quota,
    pico_frag_max_bytes: Quota,
    pico_unicast_batch_bytes: usize,
    reassembly_chains: Quota,
    rx_pool_buffers: usize,
    session_max_inbound_sub_interests: Quota,
    session_max_peer_keyexpr_aliases: Quota,
    session_max_remote_decls: Quota,
    udp_port_slots: usize,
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

    /// The bytes the row takes in an arena, as one span: its bytes, and for a table's entries
    /// (`ArenaPart::is_table`) their links ahead of them ([`Arena::cells_body_bytes`]), whose
    /// record lies in a row of records of the head. `None` past the address space, or for a
    /// table a record does not hold.
    pub const fn span(&self) -> Option<usize> {
        let bytes = if self.name.is_table() {
            Arena::cells_body_bytes(self.entry_bytes, self.count)
        } else {
            self.bytes()
        };
        match bytes {
            Some(bytes) => Arena::span(bytes),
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
/// reports its sessions' memory carries a list for each region it lays out.
#[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ListedRows<const ROWS: usize> {
    /// `None` for a row not laid out.
    names: [Option<ArenaPart>; ROWS],
    counts: [ListedWord; ROWS],
    entry_bytes: [ListedWord; ROWS],
}

#[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
impl<const ROWS: usize> ListedRows<ROWS> {
    /// A list of rows not laid out, each of no item.
    const UNLAID: Self = Self {
        names: [None; ROWS],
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
                *name = Some(row.name);
                *count = items;
                *entry_bytes = bytes;
                true
            }
            _ => false,
        }
    }

    /// The rows laid out in the order they lie in the arena: each row of the head, in the order the
    /// plan laid them out, then each row of the body.
    pub(crate) fn in_place(&self) -> impl Iterator<Item = ArenaRow> + '_ {
        let head = self.iter().filter(|row| !row.name.in_body());
        let body = self.iter().filter(|row| row.name.in_body());
        head.chain(body)
    }

    /// The rows laid out, in order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = ArenaRow> + '_ {
        self.names
            .iter()
            .zip(&self.counts)
            .zip(&self.entry_bytes)
            .map_while(|((name, count), entry_bytes)| {
                Some(ArenaRow {
                    name: (*name)?,
                    count: stated(*count),
                    entry_bytes: stated(*entry_bytes),
                })
            })
    }
}

/// Where a row of an arena lies, by who writes it first ([`ArenaPart::run`]): what an open writes
/// whole lies in one piece at the arena's front, and what waits for its first user past it, so the
/// pages of the second are none of a session's as its open returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArenaRun {
    /// The arena's head, which the open writes: the records, the small rows and the peers' directory.
    Head,
    /// The body's front, which the open writes too: rows as many as a limit counts, or at a place
    /// the build fixes (`Session::ABI_PLACES_AT`), and so past the head. Of the rows of a program's
    /// links it writes those it takes, the rest left to their first link.
    Opened,
    /// Rows for each face or link, of which an open writes the first one's front and leaves the rest
    /// of that row and the rows after it to the face or the link that takes them
    /// (`wz_session_core::peer_row::PeerRow::MADE_BYTES`).
    Front,
    /// Rows no open writes: their first user does.
    Kept,
}

/// What a row of an arena holds: a byte for each row a plan lays out, so laying a plan out passes
/// no text, and only what reports a row reads the names [`Self::part`] and [`Self::basis`] give,
/// from the one table of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArenaPart {
    /// The records of the transport's tables of cells, a slot each at the head's front, the
    /// head's first row.
    TableRecords,
    EndpointTexts,
    LinkReceiveBuffers,
    LinkReceiveHeads,
    LinkTransmitSlots,
    LinkGroupReceiveBuffers,
    LinkGroupTransmitSlots,
    LinkPortDatagramSlots,
    UdpPortPeers,
    UdpPortQueue,
    GroupRows,
    PortRows,
    LinkRooms,
    /// The waits a session's read makes at once (`PlanShape::read_waits`).
    ReadWaits,
    ReassemblyBuffers,
    HandedLegPlaces,
    HandedLegs,
    FaceRows,
    /// What each face names for a wait for its room, a place for each of [`Self::FaceRows`]
    /// (`ArenaPlan::lay_face_rows`).
    #[cfg(wz_face_spans)]
    RoomPlaces,
    PeerAliasPool,
    PeerDeclarationPools,
    PeerInterestPool,
    PeerRowDirectory,
    KeptRecords,
    /// The store of the replies each place a link may take has for it while the link takes none.
    #[cfg(wz_replies_by_link)]
    UnsentReplies,
    /// What a plan leaves ahead of the links' buffers, and of the peers' pools where those meet them,
    /// to say where in a page they lie (`ArenaPlan::place_on_pages`).
    #[cfg(wz_links_lent)]
    LinkBufferRoom,
    GossipNodes,
    GossipFaces,
    GossipHeard,
    GossipOwed,
    GossipDials,
    /// The seats of the changes of the faces' held untold ([`LaidPlan::face_seats`]).
    FaceSeats,
    LinkCells,
    /// The records of the ABI's tables of places ([`ArenaPlan::holding_places`]), one for each
    /// table of a place or more, past the runtime's span.
    AbiPlaceRecords,
    /// The places of a table of the ABI's, and what counts them.
    AbiPlaces(PlacesPer),
    #[cfg(feature = "lookup-walk")]
    Lookup,
    RuntimeState,
    LinkAdmissionState,
    /// The rows of the link admission, one for each link the session may hold at once
    /// (`ArenaPlan::lay_admission`).
    LinkAdmissionRows,
    /// The place of the claim of each face a read that leads a pass claims
    /// (`ArenaPlan::lay_claims`).
    FaceClaims,
    /// The rows of the engine's own tables, which no open writes (`ArenaPlan::lay_engine_rows`).
    #[cfg(wz_rows_apart)]
    EngineRows,
    /// What a plan leaves ahead of [`Self::EngineRows`], to say where in a page they meet the first
    /// program link's queue (`ArenaPlan::place_on_pages`).
    #[cfg(wz_rows_apart)]
    EngineRowRoom,
    /// The rows of the queries the session holds unanswered and of the replies refused of them
    /// (`ArenaPlan::lay_held_rows`).
    #[cfg(all(feature = "queryable", wz_rows_apart))]
    HeldQueries,
    /// What a plan leaves ahead of the ABI's places no open writes, to say where in a page its first
    /// advanced publisher's place meets its caches' memory (`ArenaPlan::place_on_pages`).
    #[cfg(all(feature = "host-pages", feature = "advanced"))]
    AbiPlaceRoom,
    /// The cell of the session's entropy source (`ArenaPlan::lay_entropy`).
    EntropyCell,
    /// The rows of the links over a program's transport (`ArenaPlan::lay_program_rows`), and
    /// past them the queues in a build none of whose memories gives a link its own
    /// (`wz_queues_parted` off).
    #[cfg(feature = "app-transport")]
    ProgramLinkRows,
    /// The queue of the first of those links (`ArenaPlan::lay_first_queue`).
    #[cfg(wz_queues_parted)]
    FirstLinkQueue,
    /// The queues of the links past the first, which an open of a memory that gives each its own
    /// does not reserve ([`LaidPlan::reserved_over`]).
    #[cfg(wz_queues_parted)]
    FurtherLinkQueues,
    /// The one wake the session's links park on (`ArenaPlan::lay_links_wake`).
    #[cfg(feature = "app-transport")]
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

    /// Where the part lies, by who writes it first: the one place that says it, for the plan that
    /// lays a row out, the report and the tests. A new part answers it here, so no row lies among
    /// those an open writes, or past them, for the order it happened to be laid out in.
    pub(crate) const fn run(self) -> ArenaRun {
        match self {
            Self::TableRecords | Self::AbiPlaceRecords | Self::EntropyCell | Self::ReadWaits => {
                ArenaRun::Head
            }
            Self::EndpointTexts
            | Self::GroupRows
            | Self::PortRows
            | Self::LinkRooms
            | Self::PeerRowDirectory
            | Self::RuntimeState
            | Self::LinkAdmissionState => ArenaRun::Head,
            #[cfg(feature = "app-transport")]
            Self::LinksWake => ArenaRun::Head,
            Self::LinkAdmissionRows | Self::FaceClaims => ArenaRun::Opened,
            #[cfg(wz_face_spans)]
            Self::RoomPlaces => ArenaRun::Opened,
            Self::AbiPlaces(per) => {
                if per.with_the_open() {
                    ArenaRun::Opened
                } else {
                    ArenaRun::Kept
                }
            }
            Self::FaceRows
            | Self::LinkReceiveBuffers
            | Self::LinkReceiveHeads
            | Self::LinkTransmitSlots
            | Self::LinkCells => ArenaRun::Front,
            Self::LinkGroupReceiveBuffers
            | Self::LinkGroupTransmitSlots
            | Self::LinkPortDatagramSlots
            | Self::UdpPortPeers
            | Self::UdpPortQueue
            | Self::ReassemblyBuffers
            | Self::HandedLegPlaces
            | Self::HandedLegs
            | Self::KeptRecords
            | Self::GossipNodes
            | Self::GossipFaces
            | Self::GossipHeard
            | Self::GossipOwed
            | Self::GossipDials
            | Self::FaceSeats
            | Self::PeerAliasPool
            | Self::PeerDeclarationPools
            | Self::PeerInterestPool => ArenaRun::Kept,
            #[cfg(wz_links_lent)]
            Self::LinkBufferRoom => ArenaRun::Kept,
            #[cfg(wz_rows_apart)]
            Self::EngineRowRoom | Self::EngineRows => ArenaRun::Kept,
            #[cfg(all(feature = "queryable", wz_rows_apart))]
            Self::HeldQueries => ArenaRun::Kept,
            #[cfg(all(feature = "host-pages", feature = "advanced"))]
            Self::AbiPlaceRoom => ArenaRun::Kept,
            #[cfg(wz_replies_by_link)]
            Self::UnsentReplies => ArenaRun::Kept,
            #[cfg(feature = "lookup-walk")]
            Self::Lookup => ArenaRun::Kept,
            #[cfg(feature = "app-transport")]
            Self::ProgramLinkRows => {
                if cfg!(wz_queues_parted) {
                    ArenaRun::Opened
                } else {
                    ArenaRun::Kept
                }
            }
            #[cfg(wz_queues_parted)]
            Self::FirstLinkQueue => ArenaRun::Front,
            #[cfg(wz_queues_parted)]
            Self::FurtherLinkQueues => ArenaRun::Kept,
        }
    }

    /// Whether the part lies in the arena's body, past its head ([`Self::run`]).
    pub(crate) const fn in_body(self) -> bool {
        !matches!(self.run(), ArenaRun::Head)
    }

    /// Whether the part is a table of cells' entries, which lie behind their links in the body
    /// ([`ArenaRow::span`]), the table's record in a row of records of the head.
    pub(crate) const fn is_table(self) -> bool {
        match self {
            Self::LinkTransmitSlots
            | Self::LinkGroupReceiveBuffers
            | Self::LinkGroupTransmitSlots
            | Self::LinkPortDatagramSlots
            | Self::ReassemblyBuffers
            | Self::HandedLegPlaces
            | Self::LinkCells => true,
            Self::AbiPlaces(per) => per.in_a_table(),
            #[cfg(feature = "lookup-walk")]
            Self::Lookup => true,
            _ => false,
        }
    }

    /// Each part's name and the limit whose number sizes it, a row each: as C text, which a
    /// C ABI's report hands over as it is.
    pub(crate) const fn names(self) -> (&'static CStr, &'static CStr) {
        match self {
            Self::TableRecords => (c"table records", c""),
            Self::EndpointTexts => (
                c"endpoint texts",
                c"MAX_STATIC_CONNECT + MAX_ADMIN_LOCATORS",
            ),
            Self::LinkReceiveBuffers => (c"link receive buffers", RX_BASIS),
            Self::LinkReceiveHeads => (c"link receive heads", RX_BASIS),
            Self::LinkTransmitSlots => (c"link transmit slots", TX_BASIS),
            Self::LinkGroupReceiveBuffers => {
                (c"link group receive buffers", c"PICO_MULTICAST_BATCH_BYTES")
            }
            Self::LinkGroupTransmitSlots => {
                (c"link group transmit slots", c"PICO_MULTICAST_BATCH_BYTES")
            }
            Self::LinkPortDatagramSlots => (c"link port datagram slots", c"UDP_PORT_SLOTS"),
            Self::UdpPortPeers => (c"udp port peers", LINK_BASIS),
            Self::UdpPortQueue => (c"udp port queue", c"UDP_PORT_SLOTS"),
            Self::GroupRows => (c"group rows", c"MAX_TASKS"),
            Self::PortRows => (c"port rows", c"MAX_ADMIN_LOCATORS"),
            Self::LinkRooms => (c"link rooms", c""),
            Self::ReadWaits => (c"read waits", c"MAX_FACES + MAX_ADMIN_LOCATORS + groups"),
            Self::ReassemblyBuffers => (c"reassembly buffers", REASSEMBLY_BASIS),
            Self::HandedLegPlaces => (c"handed leg places", c"HANDED_LEG_BYTES"),
            Self::HandedLegs => (c"handed legs", c"HANDED_LEG_BYTES"),
            Self::FaceRows => (c"link rows", c"MAX_FACES + 1"),
            #[cfg(wz_face_spans)]
            Self::RoomPlaces => (c"link room places", c"MAX_FACES + 1"),
            Self::PeerAliasPool => (c"peer alias pool", ALIAS_LIMITS.session.c_name()),
            Self::PeerDeclarationPools => (c"peer declaration pools", DECL_LIMITS.session.c_name()),
            Self::PeerInterestPool => (c"peer interest pool", INTEREST_LIMITS.session.c_name()),
            Self::PeerRowDirectory => (c"peer row directory", c""),
            Self::KeptRecords => (c"kept records", c""),
            #[cfg(wz_replies_by_link)]
            Self::UnsentReplies => (
                c"unsent replies",
                c"MAX_FACES + 1 + groups, MAX_REPLY_PAYLOAD_BYTES",
            ),
            #[cfg(wz_links_lent)]
            Self::LinkBufferRoom => (c"places beside link buffers", c""),
            Self::GossipNodes => (c"gossip nodes", c"MAX_GOSSIP_NODES + 1"),
            Self::GossipFaces => (c"gossip links", c"MAX_FACES + 1"),
            Self::GossipHeard => (c"gossip heard", c"HEARD"),
            Self::GossipOwed => (c"gossip owed", c"MAX_GOSSIP_NODES + 1, MAX_GOSSIP_LOCATORS"),
            Self::GossipDials => (c"gossip dials", c"MAX_FACES + 1"),
            Self::FaceSeats => (c"link change seats", c"MAX_FACES + 1, MAX_GROUP_MEMBERS"),
            Self::LinkCells => (c"link cells", LINK_BASIS),
            Self::AbiPlaceRecords => (c"ABI place records", c""),
            Self::AbiPlaces(per) => (c"ABI places", places_basis(per)),
            #[cfg(feature = "lookup-walk")]
            Self::Lookup => (c"lookup sockets", c""),
            Self::RuntimeState => (c"runtime state", c"MAX_TASKS + MAX_TIMERS"),
            Self::LinkAdmissionState => (c"link admission", c""),
            Self::LinkAdmissionRows => (c"link admission rows", LINK_BASIS),
            Self::FaceClaims => (c"link claims", c"MAX_FACES + 1"),
            #[cfg(wz_rows_apart)]
            Self::EngineRowRoom => (c"places before session rows", c""),
            #[cfg(all(feature = "host-pages", feature = "advanced"))]
            Self::AbiPlaceRoom => (c"places before ABI places", c""),
            #[cfg(wz_rows_apart)]
            Self::EngineRows => (c"session rows", c""),
            #[cfg(all(feature = "queryable", wz_rows_apart))]
            Self::HeldQueries => (c"queries held", c"MAX_PENDING_FINALS"),
            Self::EntropyCell => (c"entropy cell", c""),
            #[cfg(feature = "app-transport")]
            Self::ProgramLinkRows => (
                c"program link rows",
                if cfg!(wz_queues_parted) {
                    c"MAX_FACES + MAX_ACCEPT_PENDING + groups + listens"
                } else {
                    c"MAX_FACES + MAX_ACCEPT_PENDING + groups + listens, APP_LINK_QUEUE_BYTES"
                },
            ),
            #[cfg(wz_queues_parted)]
            Self::FirstLinkQueue => (c"first program link queue", c"APP_LINK_QUEUE_BYTES"),
            #[cfg(wz_queues_parted)]
            Self::FurtherLinkQueues => (
                c"program link queues",
                c"MAX_FACES + MAX_ACCEPT_PENDING + groups, APP_LINK_QUEUE_BYTES",
            ),
            #[cfg(feature = "app-transport")]
            Self::LinksWake => (c"links wake", c""),
        }
    }
}

// The rows of a plan, group by group, each counted where the group's rows are put and under the
// same features: a group that gains or loses a row changes its own count, and the plan's length
// follows ([`ARENA_ROWS`]).

/// The texts of the endpoints the session dials and listens on: one row of both tables.
const ENDPOINT_ROWS: usize = 1;
/// The links' receive buffers, the heads that count each buffer's holders and their transmit rings,
/// a table's links and its entries one row here as everywhere below, and where the block is the
/// system's pages the room ahead of them ([`ArenaPart::LinkBufferRoom`]): none where the links take
/// their buffers of the heap (the links' pipeline), each link taking its own as it opens.
const LINK_ROWS: usize = (3 + cfg!(feature = "host-pages") as usize) * cfg!(wz_links_lent) as usize;
/// The reassembly buffers: none where chains grow (`grow-with-peers`), whose chains each take a
/// buffer of their own at their first fragment.
const REASSEMBLY_ROWS: usize = !cfg!(feature = "grow-with-peers") as usize;
/// The receive buffers of the groups the session may join and the transmit rings of their links
/// (`group`): no rings where a link's records are its pipeline's, of the heap.
const GROUP_BUFFER_ROWS: usize =
    cfg!(feature = "group") as usize + cfg!(all(feature = "group", wz_links_lent)) as usize;
/// The rows of the groups the session may join (`group`), laid out at the open
/// ([`ArenaPlan::lay_group_rows`]).
const GROUP_ROW_ROWS: usize = cfg!(feature = "group") as usize;
/// The rows of the ports the session listens on, laid out at the open
/// ([`ArenaPlan::lay_port_rows`]).
const PORT_TABLE_ROWS: usize = cfg!(feature = "listen") as usize;
/// The slots of the datagrams the udp ports of a session that listens hold, and the rows of the
/// peers the ports took and of the datagrams sorted for them (`udp-listen`).
const PORT_RX_ROWS: usize = 3 * cfg!(feature = "udp-listen") as usize;
/// The places of the publishes the session keeps for its other faces and the rows beside them (`listen` or `group`, in the one-lock form, `wz_one_lock`): a build of the dial
/// face alone owes no other face, nor does one that sends each face under its own lock.
const HANDED_ROWS: usize =
    2 * cfg!(all(wz_one_lock, any(feature = "listen", feature = "group"))) as usize;
/// The faces' rooms, laid out at the open ([`ArenaPlan::holding_rooms`]): each face's place of them
/// is a row ahead of the faces' ([`FACE_TABLE_ROWS`]).
const ROOM_ROWS: usize = 1;
/// The waits a session's read makes at once, a row for each (`ArenaPlan::lay_out`).
const WAIT_ROWS: usize = 1;
/// The pools the peers' rows lie in where the faces share them, with the one span naming where those
/// rows lie, where the build keeps them there (`wz_peer_pools`): the aliases' and the declarations'
/// pools, and the interests' where the build keeps a peer's (`KEEPS_INTEREST_ROWS`).
const PEER_ROWS: usize =
    cfg!(wz_peer_pools) as usize * (3 + KEEPS_INTEREST_ROWS as usize) * SHARES_ROWS as usize;
/// The session's table of its faces, a place's row, told column and the engine's record of its face
/// for each set of face tables, where the arena lends them (`ArenaPlan::lay_face_rows`): where
/// faces come and go the places lie in one run, and the places of their rooms ahead of them.
const FACE_TABLE_ROWS: usize = 2 * cfg!(wz_face_spans) as usize;
/// The bytes the places of the faces' rooms of `sets` sets take in the arena, `None` past the address
/// space ([`ArenaPart::RoomPlaces`]).
#[cfg(wz_face_spans)]
const fn room_places_bytes(sets: usize) -> Option<usize> {
    Arena::table_bytes::<Option<crate::engine::RoomPlace>>(sets)
}
/// The links' drivers' cells ([`ArenaPlan::holding_cells`]).
const CELL_ROWS: usize = 1;
/// The records of the transport's tables of cells, one row of a slot for each, and the records of
/// the ABI's tables of places, one row.
const RECORD_ROWS: usize = 2 * !false as usize;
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
/// the sum of the groups' counts. A table is one row, its links and its entries; its record lies
/// in a row of records (`ArenaPart::TableRecords`, `ArenaPart::AbiPlaceRecords`).
pub const ARENA_ROWS: usize = ENDPOINT_ROWS
    + LINK_ROWS
    + REASSEMBLY_ROWS
    + GROUP_BUFFER_ROWS
    + GROUP_ROW_ROWS
    + PORT_TABLE_ROWS
    + PORT_RX_ROWS
    + HANDED_ROWS
    + ROOM_ROWS
    + WAIT_ROWS
    + PEER_ROWS
    + FACE_TABLE_ROWS
    + CELL_ROWS
    + RECORD_ROWS
    + ABI_PLACE_ROWS
    + LOOKUP_ROWS
    + KEPT_REQUEST_ROWS
    + GOSSIP_ROWS
    + SEAT_ROWS
    + RUNTIME_ROWS
    + ADMISSION_ROWS
    + CLAIM_ROWS
    + ENGINE_TABLE_ROWS
    + REPLY_STORE_ROWS
    + ENTROPY_ROWS
    + PROGRAM_QUEUE_ROWS
    + LINKS_WAKE_ROWS;

/// The span of a table's record in the head: the record's bytes on an arena's alignment, so every
/// record lies on it.
pub(crate) const RECORD_SLOT: usize = match Arena::span(LentByteCells::RECORD_BYTES) {
    Some(bytes) => bytes,
    None => 0,
};
const _: () = assert!(
    RECORD_SLOT >= LentByteCells::RECORD_BYTES && RECORD_SLOT.is_multiple_of(ARENA_ALIGN),
    "a slot holds a record on an arena's alignment"
);

/// The transport's tables of cells, each of whose record lies in a slot of its own at the head's
/// front ([`ArenaPart::TableRecords`], [`ArenaPlan::lay_table_records`]): a constant of the build,
/// so the plan keeps of each table the one place its links and its cells lie in the body, and the
/// open writes every record in the head's first bytes. A slot for each table the build has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TableRecord {
    /// The links' transmit rings.
    #[cfg(wz_links_lent)]
    Transmit,
    /// The links' drivers' cells.
    Cells,
    /// The groups' receive buffers.
    #[cfg(feature = "group")]
    GroupReceive,
    /// The transmit rings of the groups' links.
    #[cfg(all(feature = "group", wz_links_lent))]
    GroupTransmit,
    /// The udp ports' datagram slots.
    #[cfg(feature = "udp-listen")]
    PortDatagrams,
    /// The reassembly buffers.
    #[cfg(not(feature = "grow-with-peers"))]
    Reassembly,
    /// The kept publishes' places.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    Handed,
    /// The looks' place.
    #[cfg(feature = "lookup-walk")]
    Lookup,
    /// Past the last slot: how many the build has.
    Past,
}

impl TableRecord {
    /// Where the table's record lies, in its slot.
    pub(crate) const fn at(self) -> At {
        At::START.past_rows(self as usize, RECORD_SLOT)
    }

    /// Where the table lies whose links and cells the plan laid out at `cells` in the body.
    pub(crate) const fn of(self, cells: At) -> CellsAt {
        CellsAt {
            record: self.at(),
            cells,
        }
    }
}

/// The records of the transport's tables of cells, one slot each.
const TABLE_RECORDS: usize = TableRecord::Past as usize;

/// Where the faces' rooms lie, the first row past the transport's records
/// ([`ArenaPlan::holding_rooms`]).
pub(crate) const ROOMS_AT: At = At::START.past_rows(TABLE_RECORDS, RECORD_SLOT);

/// The places of each row of the ABI's places ([`ArenaPlan::holding_places`]), as many as an ABI
/// states at most, and the room ahead of those that meet on a page ([`PlacesMeet`]).
const ABI_PLACE_ROWS: usize =
    MOST_PLACE_ROWS + cfg!(all(feature = "host-pages", feature = "advanced")) as usize;
/// The place of the sockets a dial walk that looks its node up asks by, which a
/// plan lays out where no transmit slot of its links' holds them ([`ArenaPlan::lay_lookup`]).
const LOOKUP_ROWS: usize = cfg!(feature = "lookup-walk") as usize;
/// The place of what a session that may open a stream keeps while its links owe answers
/// (`SessionRows::kept_bytes`): none where each send waits in place and owes none
/// (`wz_owes_answers`).
const KEPT_REQUEST_ROWS: usize = cfg!(wz_owes_answers) as usize;
/// The stores of the replies the links have no room for, one for each place a link may take: none where
/// the links share the engine's one (`wz_replies_by_link`).
const REPLY_STORE_ROWS: usize = cfg!(wz_replies_by_link) as usize;
/// The rows of a session's gossip where it is held in rows (`wz_gossip_rows`): its nodes, its
/// faces, the ring of what it heard, the span it owes in and its dials. The plan lays them out from
/// an array of this many rows ([`ArenaPlan::lay_out`]), so a build whose count is not its rows does
/// not compile.
const GOSSIP_ROWS: usize = 5 * cfg!(wz_gossip_rows) as usize;
/// The seats of the changes of the faces' held untold, in a build whose program may watch them.
const SEAT_ROWS: usize = cfg!(feature = "connectivity") as usize;
/// The span the session's runtime is placed in (`ArenaPlan::holding_runtime`). The count the arena
/// is kept by lies in the session's image, and so does the engine (`crate::image`).
const RUNTIME_ROWS: usize = 1;
/// The admission the links of a session that listens ask while their handshakes run, and its rows
/// (`ArenaPlan::lay_admission`, `link-admission`): a build without it lays none out.
const ADMISSION_ROWS: usize = 2 * cfg!(feature = "link-admission") as usize;
/// The places of the faces' claims, where reads lead passes (`ArenaPlan::lay_claims`,
/// `wz_leaders`): none where no read leads one.
const CLAIM_ROWS: usize = cfg!(wz_leaders) as usize;
/// The rows of the engine's own tables, all of them one row of the plan
/// (`ArenaPlan::lay_engine_rows`), the room ahead of it and the queries held
/// (`ArenaPlan::lay_held_rows`): none where each table holds its rows itself.
const ENGINE_TABLE_ROWS: usize =
    2 * cfg!(wz_rows_apart) as usize + cfg!(all(feature = "queryable", wz_rows_apart)) as usize;
/// The cell of the session's entropy source (`ArenaPlan::lay_entropy`).
const ENTROPY_ROWS: usize = 1;
/// The rows of the links over a program's transport and their queues
/// (`ArenaPlan::lay_program_rows`), one span or, where a memory may give a link its queue, the rows,
/// the first queue and the others': a build without such a transport lays none out.
const PROGRAM_QUEUE_ROWS: usize =
    cfg!(feature = "app-transport") as usize + 2 * cfg!(wz_queues_parted) as usize;
/// The one wake the session's links park on (`ArenaPlan::lay_links_wake`): a build without a
/// program's transport, whose links make no wake of their own, lays none out.
const LINKS_WAKE_ROWS: usize = cfg!(feature = "app-transport") as usize;
/// Whether the tables a declaration takes a row of lie with their slots beside one another, a slot of
/// each and then the next of each, down from where what grows up after them starts: the
/// application's tables from the session's keys, the peers' pools from the links' receive
/// buffers. So what a session's first declarations write lies on the pages those start on, and not
/// on one a table. Only where the block's untouched pages are the system's to keep: a table shorter
/// than the longest beside it leaves its places past its own bound unused.
pub(crate) const ROWS_BESIDE: bool = cfg!(feature = "host-pages");

/// Whether the application's tables lie so too ([`ROWS_BESIDE`]). Not on Windows, which charges a
/// page to the system's commit limit as it is committed and not as it is written: an open commits
/// every place of theirs there, those past a shorter table's bound among them.
pub(crate) const TABLES_BESIDE: bool = ROWS_BESIDE && !cfg!(windows);

/// Whether the build's peers' pools have slots that lie down from the rows past them
/// ([`ROWS_BESIDE`]), so what a first peer declares and what its link reads and sends first may share
/// a page there. Whether a session's do, [`LaidPlan::pools_meet_links`] says.
#[cfg(wz_links_lent)]
pub(crate) const POOLS_MEET_LINKS: bool = ROWS_BESIDE && cfg!(wz_peer_pools) && SHARES_ROWS;

/// The page a session's block is made of, the system's.
#[cfg(feature = "host-pages")]
pub(crate) const BLOCK_PAGE: usize = wz_host_sync::pages::ALIGN;

/// The bytes a plan leaves ahead of the rows it moves into a page: the most that takes them to any
/// place of one.
#[cfg(feature = "host-pages")]
const PAGE_ROOM: usize = BLOCK_PAGE.saturating_sub(ARENA_ALIGN);

/// The least bytes of the page the peers' pools and the links' buffers meet in that are the pools',
/// down from the buffers, whatever the batch: the rows of a peer's first few declarations.
#[cfg(all(feature = "host-pages", wz_links_lent))]
const POOL_FRONT_LEAST: usize = 256;

/// The bytes the first link's first transmit slot keeps on that page where the page does not hold a
/// whole slot beside the receive buffer: a Put of the 1500 payload bytes an Ethernet frame carries,
/// and the frame, the head and the options it is written behind.
#[cfg(all(feature = "host-pages", wz_links_lent))]
const SLOT_FRONT_BYTES: usize = 1500 + 64;

/// The receive buffers an open commits where the memory commits its pages in parts: one read into and
/// one a link keeps a part of a batch in.
#[cfg(wz_links_lent)]
const RX_KEPT: usize = 2;

#[cfg(all(feature = "host-pages", wz_links_lent))]
const _: () = assert!(
    CELL_HEAD + LINK_HANDSHAKE_BYTES + POOL_FRONT_LEAST <= BLOCK_PAGE,
    "a page holds the handshake a link reads beside the pools"
);

/// The pages of a block counted up to the page `end`, and that page, with those the bytes from `from`
/// to `to` bytes into it lie on: a page counted before is not counted again. Counted in the order the
/// bytes lie in.
#[cfg(all(
    feature = "host-pages",
    wz_face_spans,
    any(wz_links_lent, all(wz_rows_apart, wz_queues_parted))
))]
const fn pages_with((pages, end): (usize, usize), from: usize, to: usize) -> (usize, usize) {
    let first = from.wrapping_div(BLOCK_PAGE);
    let first = if first < end { end } else { first };
    let last = to.div_ceil(BLOCK_PAGE);
    if last <= first {
        return (pages, end);
    }
    (pages.saturating_add(last.saturating_sub(first)), last)
}

/// The bytes back from `at` bytes into a block to where `before` bytes of a page lie ahead of it: less
/// than a page, what a room laid ahead of the rows there leaves them to move by.
#[cfg(feature = "host-pages")]
const fn back_to(at: usize, before: usize) -> usize {
    at.wrapping_sub(before) & BLOCK_PAGE.wrapping_sub(1)
}
use wz_capi_port::{KindRows, PlaceRow, PlacesPer, MOST_PLACE_ROWS};

/// The limits a row of the ABI's places is counted by, as a report names them: none for the
/// session's one place.
const fn places_basis(per: PlacesPer) -> &'static CStr {
    match per {
        PlacesPer::Session => c"",
        PlacesPer::RowOf(kind) => kind_limit(kind).c_name(),
        PlacesPer::SessionCache => c"ADVANCED_CACHE_BYTES",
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
    pub(crate) lookup: Option<Layout>,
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
    /// build fixes the session's shape.
    pub memory: AnyMemory,
    /// Where the rows of the session's tables, and those of the places held after them, come
    /// from.
    pub plan: PlanFrom<S>,
}

/// Where the rows of an open's arena come from ([`OpenStorage::plan`]): the rows of the session's
/// tables and after them the links' cells, the faces' rooms, the ABI's places, the runtime's span
/// ([`ArenaPlan::holding_cells`], [`ArenaPlan::holding_places`]).
///
/// `S` is the type of the regions the build laid out ([`RegionSet`]): a set of them
/// ([`OpenRegions`]), or none ([`NoRegions`]), where every open lays its rows out from its config
/// and the open's image reads no region.
#[derive(Debug)]
pub enum PlanFrom<S: ?Sized + 'static = OpenRegions> {
    /// The regions the build laid out when it was compiled, one for each shape of session it
    /// opens, their places with them, and the place among them of the region of the open's kind of
    /// session, which the build names ([`Self::at`]): the open takes that region whole and lays out
    /// no row. The one that makes the config names the region, so the two are one statement and the
    /// open counts neither again. What the program alone knows is still asked: the endpoints it
    /// lists against the region's rows of texts (`OpenEndpoints::admit`), and the credentials it
    /// presents against the region's slots (`ShapeRegion::admit_credentials`).
    ///
    /// In a build whose config may state what a region is laid out by (`runtime-plan`) the name
    /// says which region to try: the open takes it where the session is laid out from all the
    /// region was (`LaidFrom`), and otherwise walks its config as [`Self::Config`] does, whose
    /// one body laid the region out, so either way the session has the plan of its config.
    Regions {
        /// The build's regions.
        regions: &'static S,
        /// The place of the open's region among them.
        at: usize,
    },
    /// The config the open is handed, its rows laid out at the open ([`ArenaPlan::lay_out`]) and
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

#[cfg(feature = "runtime-plan")]
impl<S: RegionSet + ?Sized + 'static> PlanFrom<S> {
    /// The region an open of a session laid out from `asked` takes: the one it names, where that
    /// was laid out from the same; none where the open walks its config.
    #[inline(always)]
    pub(crate) fn region_from(self, asked: &LaidFrom) -> Option<&'static ShapeRegion> {
        match self {
            Self::Regions { regions, at } => regions
                .region_at(at)
                .ok()
                .filter(|region| asked.takes(region, regions.laid_over())),
            Self::Config => None,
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

/// How many of its rows the plan an open lays out lists (`lend_session`). Where the build lays plans
/// out at the open (`runtime-plan`) an open and a region read every sum and every layer's rows and no
/// list of the rows, which only a report reads, so the open's frame holds no table of them and its
/// walk writes none. A build without `runtime-plan` has no second kind of plan to make, and one whose
/// sessions report their memory (`memory-rows`) lists them all: its report is of the plan the open
/// reserved by.
const OPEN_ROWS: usize = if cfg!(all(feature = "runtime-plan", not(wz_rows_held))) {
    0
} else {
    ARENA_ROWS
};

/// The plan an open lays out and a region is laid out in.
pub(crate) type OpenPlan = ArenaPlan<OPEN_ROWS>;

/// The rows an open reserves and lends by, a region's or those of an [`OpenPlan`].
pub(crate) type OpenRows = LaidPlan<OPEN_ROWS>;

/// An [`OpenPlan`] of no rows.
#[cfg(feature = "runtime-plan")]
const fn region_plan() -> OpenPlan {
    OpenPlan::blank()
}
#[cfg(not(feature = "runtime-plan"))]
const fn region_plan() -> OpenPlan {
    ArenaPlan::vacant()
}

/// The region of one shape of session an open by it lays out nothing for: the rows of the
/// session's tables and after them every place the session's engine keeps beside those tables
/// (its links' cells, its faces' rooms, the ABI's places, its runtime's span and its planes'; its
/// own place lies in the session's image), laid out as an open over a config lays them out
/// ([`ArenaPlan::holding_cells`], `ArenaPlan::holding`), and the handles its links hold at once.
/// Made by the engine that opens by it ([`Session::open_regions`](crate::Session::open_regions)):
/// each place is the size of a type of the engine or a constant of the ABI, so a build that states
/// its region as a constant has every row laid out when it is compiled, and an open by it takes the
/// plan whole. What every region of a set was laid out under lies with the set ([`LaidOver`]).
#[derive(Debug, PartialEq, Eq)]
pub struct ShapeRegion {
    plan: OpenRows,
    handles: Count,
    /// The shape it was laid out for, which an open that may be of another is held to.
    #[cfg(any(feature = "runtime-plan", test))]
    pub(crate) shape: PlanShape<Count>,
}

/// What a plan is laid out under beside its session's shape and the constants of its engine, one for
/// every region of a set: what it reads of the links, the place of the sockets a dial walk that looks
/// its node up asks by, and whether every limit it reads holds the build's value
/// (`LaidLimits::are_the_builds`). Nothing in a build whose every open is by a region, which holds
/// no open to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaidOver {
    #[cfg(any(feature = "runtime-plan", test))]
    pub(crate) links: wz_runtime_coop::session_drive::LinksShape,
    #[cfg(all(any(feature = "runtime-plan", test), feature = "lookup-walk"))]
    pub(crate) lookup: Option<Layout>,
    #[cfg(any(feature = "runtime-plan", test))]
    of_build: bool,
}

impl LaidOver {
    /// Links of the shape `links`, the place `lookup` where a dial walk that looks its node up has one,
    /// and `limits`.
    pub(crate) const fn of(
        links: wz_runtime_coop::session_drive::LinksShape,
        #[cfg(feature = "lookup-walk")] lookup: Option<Layout>,
        limits: &SessionLimits,
    ) -> Self {
        #[cfg(not(any(feature = "runtime-plan", test)))]
        {
            let _ = (links, limits);
            #[cfg(feature = "lookup-walk")]
            let _ = lookup;
            Self {}
        }
        #[cfg(any(feature = "runtime-plan", test))]
        {
            Self {
                links,
                #[cfg(feature = "lookup-walk")]
                lookup,
                of_build: LaidLimits::of(limits).are_the_builds(),
            }
        }
    }
}

/// All a session's plan is laid out from that is no constant of its engine's: two sessions of one
/// engine laid out from the same have one plan.
#[cfg(any(feature = "runtime-plan", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LaidFrom {
    /// The numbers of the session's config.
    pub(crate) shape: PlanShape,
    /// What it is laid out under.
    pub(crate) over: LaidOver,
}

#[cfg(any(feature = "runtime-plan", test))]
impl LaidFrom {
    /// Whether a session laid out from this has the plan of `region`, one of a set laid out under
    /// `over`: they are of one shape, over links of one, with one place to look up in where they look
    /// up, both under the build's limits, so a value of a session that states a limit of its own is no
    /// region's. Asked where an open names its region, and by the tests, which are a host's.
    #[cfg(any(feature = "runtime-plan", all(test, feature = "std")))]
    #[inline(always)]
    pub(crate) fn takes(&self, region: &ShapeRegion, over: &LaidOver) -> bool {
        #[cfg(feature = "lookup-walk")]
        if self.over.lookup != over.lookup.filter(|_| self.shape.looks_up) {
            return false;
        }
        self.over.of_build
            && over.of_build
            && self.over.links == over.links
            && self.shape == region.shape.whole()
    }
}

/// What an open reserves its arena and lends its tables by, laid out or named before the open's
/// frame is entered.
#[derive(Clone, Copy)]
pub(crate) struct LaidOpen<'p> {
    /// The rows of the arena.
    pub(crate) plan: &'p OpenRows,
    /// The handles the session's links hold at once ([`PlanShape::handles`]).
    pub(crate) handles: usize,
    /// What the session's limits count of its own declarations.
    pub(crate) counts: LentCounts<'p>,
    /// What the plan is read again from.
    #[cfg(wz_rows_held)]
    pub(crate) from: PlanAgain<&'p LaidConfig>,
}

/// What the plan of an open session is read again from: the report of its memory asks the rows its
/// open reserved by (`Session::memory_rows`), which the session keeps no copy of.
#[cfg(wz_rows_held)]
#[derive(Clone, Copy)]
pub(crate) enum PlanAgain<F> {
    /// The plan of a region of the build's, where the region keeps it.
    Region(&'static OpenRows),
    /// What the open laid its rows out from, which lays out the same ones again.
    Config(F),
}

#[cfg(wz_rows_held)]
impl<F: Copy> PlanAgain<&F> {
    /// This, as the session keeps it past the open.
    pub(crate) fn kept(self) -> PlanAgain<F> {
        match self {
            Self::Region(plan) => PlanAgain::Region(plan),
            Self::Config(from) => PlanAgain::Config(*from),
        }
    }
}

/// What an open that walks its config lays its rows out from; nothing in a build whose every open is
/// by a region.
#[cfg(all(wz_rows_held, any(feature = "runtime-plan", test)))]
pub(crate) type LaidConfig = LaidFrom;
#[cfg(all(wz_rows_held, not(any(feature = "runtime-plan", test))))]
pub(crate) type LaidConfig = core::convert::Infallible;

impl ShapeRegion {
    /// The region of a session of `shape` under `limits`, the places `holds` names laid out before and
    /// after its tables, as an open over a config lays them out (`crate::engine::lay_out_open`), and
    /// refused as that refuses them.
    pub(crate) const fn laid(
        shape: PlanShape,
        limits: &SessionLimits,
        holds: &crate::engine::OpenHolds,
    ) -> Result<Self, ArenaRefused> {
        let mut plan = region_plan();
        let asked = LaidLimits::of(limits);
        tried!(crate::engine::lay_out_open(
            &mut plan,
            holds,
            shape,
            asked,
            &CountedRows::of(asked)
        ));
        let Some(handles) = shape.handles() else {
            return Err(ArenaRefused::TooLarge);
        };
        Ok(Self {
            plan: plan.laid,
            handles: tried!(Count::of(handles)),
            #[cfg(any(feature = "runtime-plan", test))]
            shape: tried!(shape.counted()),
        })
    }

    /// The bytes the arena of an open by the region reserves: its tables' rows and its places'.
    /// `None` past the address space.
    pub const fn reserved_bytes(&self) -> Option<usize> {
        self.plan.reserved_bytes()
    }

    /// What an open that takes the region reserves and lends by: the session's limits are the
    /// build's ([`LaidFrom::takes`]), and so is what they count.
    #[cfg(feature = "runtime-plan")]
    pub(crate) fn rows(&'static self) -> LaidOpen<'static> {
        LaidOpen {
            plan: self.plan(),
            handles: self.handles(),
            counts: LentCounts::BUILD,
            #[cfg(wz_rows_held)]
            from: PlanAgain::Region(self.plan()),
        }
    }

    /// The region's plan, its places among its rows, which an open by the region reads where the
    /// region keeps it and copies nothing of.
    pub(crate) const fn plan(&self) -> &OpenRows {
        &self.plan
    }

    /// The handles the links of a session of the region hold at once ([`PlanShape::handles`]).
    pub(crate) const fn handles(&self) -> usize {
        self.handles.get()
    }

    /// Whether a transmit slot of the region's links holds the widest handshake message the
    /// credentials of `asks` make: their length is the program's and no build knows it, so the
    /// open asks it, and refuses a config whose message the slot would cut short. A build that may
    /// lay the session out itself reads that length with the config's shape and asks nothing here.
    #[cfg(all(
        any(feature = "auth-usrpwd", feature = "auth-pubkey"),
        any(not(feature = "runtime-plan"), test)
    ))]
    pub(crate) fn admit_credentials(&self, asks: &OpenAsks) -> Result<(), ArenaRefused> {
        let room = wz_runtime_coop::link_storage::room_for_message(handshake_of(asks));
        if room > self.plan.slot_bytes() {
            return Err(ArenaRefused::Limit {
                limit: ArenaLimit::ShapeDiffersFromBuild,
                why: UnlentRows::NoCeiling,
            });
        }
        Ok(())
    }

    /// The bytes of each link's driver's cell the region laid out, `0` where it holds none.
    #[cfg(not(feature = "runtime-plan"))]
    pub(crate) const fn cell_bytes(&self) -> usize {
        self.plan.transport.cell_bytes.get()
    }

    /// The bytes of each cell the region would lay out for links of `bytes` a cell, each written
    /// in its holder's place where `links_in_place` says so ([`ArenaPlan::lay_cells`]): `bytes`,
    /// or `0` where it would lay out no table.
    #[cfg(not(feature = "runtime-plan"))]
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

/// The regions of every shape of session a build opens, laid out when it is compiled under the one
/// set of limits each of its sessions opens under: a region of each shape ([`ShapeRegion`]). A
/// shape whose region its limits or the engine's places refuse keeps that refusal in its place,
/// which an open by it is refused under. Made by the engine that opens by them
/// ([`Session::open_regions`](crate::Session::open_regions)); an open by them takes the region at
/// the place the build names for its kind of session ([`RegionSet::region_at`]).
#[derive(Debug)]
pub struct OpenRegions<R: ?Sized = [Result<ShapeRegion, ArenaRefused>]> {
    over: LaidOver,
    regions: R,
}

impl<const N: usize> OpenRegions<[Result<ShapeRegion, ArenaRefused>; N]> {
    /// `regions`, each laid out under `over`.
    pub(crate) const fn laid(
        over: LaidOver,
        regions: [Result<ShapeRegion, ArenaRefused>; N],
    ) -> Self {
        Self { over, regions }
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
    /// The region of each shape, or what it was refused under, in the order the build named them.
    pub const fn regions(&self) -> &[Result<ShapeRegion, ArenaRefused>] {
        &self.regions
    }
}

/// The regions an open by them takes its region from ([`PlanFrom::Regions`]).
pub trait RegionSet {
    /// The region at `at`, or the refusal the build kept in its place; a place past the set, and
    /// any place of a set of no region, refuses the session as of a shape the build laid out none
    /// for.
    fn region_at(&self, at: usize) -> Result<&ShapeRegion, ArenaRefused>;

    /// What each of the regions was laid out under.
    fn laid_over(&self) -> &LaidOver;
}

/// The refusal of a session at a place that holds no region: one of a shape the build laid out
/// none for.
const NO_REGION_AT: ArenaRefused = ArenaRefused::Limit {
    limit: ArenaLimit::ShapeDiffersFromBuild,
    why: UnlentRows::NoCeiling,
};

/// Asked over as many regions as `R` holds, an array or a slice.
impl<R: AsRef<[Result<ShapeRegion, ArenaRefused>]> + ?Sized> RegionSet for OpenRegions<R> {
    #[inline]
    fn region_at(&self, at: usize) -> Result<&ShapeRegion, ArenaRefused> {
        match self.regions.as_ref().get(at) {
            Some(Ok(region)) => Ok(region),
            Some(Err(refused)) => Err(*refused),
            None => Err(NO_REGION_AT),
        }
    }

    #[inline]
    fn laid_over(&self) -> &LaidOver {
        &self.over
    }
}

/// The regions of a build that lays the rows of every open out from its config
/// (`PlanFrom::config`): none. No value of it is made, so no open is handed
/// [`PlanFrom::Regions`] of it.
#[derive(Debug)]
pub enum NoRegions {}

impl RegionSet for NoRegions {
    fn region_at(&self, _at: usize) -> Result<&ShapeRegion, ArenaRefused> {
        match *self {}
    }

    fn laid_over(&self) -> &LaidOver {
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
    /// The session is of a kind the build laid out no region for when it was compiled
    /// ([`RegionSet::region_at`]), or presents credentials whose handshake the slots of its region
    /// do not hold.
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

/// The tables of what a face's peer writes and is owed that a session's arena lends: how many rows
/// each table of one is lent, and how many there are, one for each face the session may hold at
/// once; and how many rows each pool the faces' tables share holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FacePeers {
    /// The rows of each table of one face's.
    pub rows: PeerRows,
    /// How many faces' tables: one for each place of the session's table of faces.
    pub tables: usize,
    /// Whether the first of the tables is the dial role's face's: `false` for a session that
    /// dials nothing (`dials`), which has no such face, so every table is for the faces to come.
    pub dial: bool,
    /// The rows of each pool of what the faces' peers write, which the faces share.
    pub pools: PeerPoolRows,
}

impl EntityRows {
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

/// The limits the session's table of chain buffers is sized by: what its links claim at once, and
/// where it joins groups what their member rows claim.
#[cfg(feature = "group")]
const REASSEMBLY_BASIS: &CStr = c"MAX_FACES + MAX_ACCEPT_PENDING, MAX_GROUP_MEMBERS";
#[cfg(not(feature = "group"))]
const REASSEMBLY_BASIS: &CStr = LINK_BASIS;

/// A count or a length a plan keeps, in the 32 bits every offset of the arena is counted in
/// ([`At`]): a build carries a plan for each shape of session it opens, so a plan holds no wider word
/// than its arena has a use for. A count past those bits is refused as the plan is laid out
/// ([`ArenaPlan::held`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Count(u32);

impl Count {
    /// None.
    const NONE: Self = Self(0);

    /// `count`, refused as past the address space past the bits a plan holds.
    const fn of(count: usize) -> Result<Self, ArenaRefused> {
        if count > u32::MAX as usize {
            return Err(ArenaRefused::TooLarge);
        }
        Ok(Self(count as u32))
    }

    const fn get(self) -> usize {
        self.0 as usize
    }

    const fn is_none(self) -> bool {
        self.0 == 0
    }

    /// Two counts a plan holds together.
    const fn both(counts: (Self, Self)) -> (usize, usize) {
        (counts.0.get(), counts.1.get())
    }
}

/// The pools' rows, counted as a session's limits count them.
const fn pools_of(pools: &PeerPoolRows<Count>) -> PeerPoolRows {
    PeerPoolRows {
        aliases: pools.aliases.get(),
        shared_aliases: pools.shared_aliases.get(),
        remote_decls: pools.remote_decls.get(),
        shared_decls: pools.shared_decls.get(),
        interests: pools.interests.get(),
        shared_interests: pools.shared_interests.get(),
    }
}

/// What of the links' buffers lies on the page they start in ([`TransportRows::front_in`]).
#[cfg(all(feature = "host-pages", wz_links_lent))]
#[derive(Clone, Copy)]
struct LinksFront {
    /// The bytes from the first receive buffer's cell on.
    bytes: usize,
    /// Whether the first transmit slot's front is among them.
    sends: bool,
}

/// The rows of a session's transport ([`LaidPlan::transport`]): its links' buffers and the
/// cells of their drivers, the reassembly buffers its links share, and the
/// texts of its endpoints. The transport lends its tables from them, each by its own maker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TransportRows {
    /// The links whose buffers the arena holds.
    links: Count,
    /// The receive buffers of the pool those links share (`RX_POOL_BUFFERS`, at most one for each
    /// link). None where the links take their buffers of the heap (their pipeline's), whose links
    /// hold their own.
    #[cfg(wz_links_lent)]
    rx_buffers: Count,
    /// The room of one batch of a link: the batch the session advertises, or the handshake's room
    /// where that is wider ([`link_capacity`]). A receive buffer holds [`LINK_RX_BATCHES`] of it
    /// ([`Self::rx_bytes`]).
    link_bytes: Count,
    /// The length of each of a link's transmit slots: `link_bytes` where a link may be a stream,
    /// within UDP's link MTU where all are datagrams ([`slot_capacity`]).
    slot_bytes: Count,
    /// The length of each buffer a link stages a fragmented message's chain in.
    reassembly_bytes: Count,
    /// How many such buffers, the table the session's open lays out: every chain its links and
    /// groups claim at once ([`chains_claimed`]), so a link that rejoins in its own buffers finds
    /// one for each channel its peer sends on at every message's first fragment.
    reassembly_chains: Count,
    /// How many of them a session whose faces rejoin in Routers lends: its `REASSEMBLY_CHAINS`,
    /// up to the table ([`Self::lent_chains`]).
    #[cfg(feature = "reassembly-router")]
    routed_chains: Count,
    /// The rows of the texts of the endpoints the session dials, and of those it listens on.
    endpoint_rows: (Count, Count),
    /// The bytes of the cell each link's driver is placed in, `0` where the plan holds no table
    /// of them ([`ArenaPlan::holding_cells`]).
    cell_bytes: Count,
    /// Whether each link is written whole in its holder's place and takes no cell of the table,
    /// which then holds the ports' cells alone (`SessionLinks::LINKS_TAKE_CELLS`,
    /// [`ArenaPlan::lay_cells`]).
    links_in_place: bool,
    /// How many publishes the session keeps for its other faces at once, each in a place of a
    /// link's batch (`HANDED_LEG_BYTES`).
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    handed_legs: Count,
    /// The bytes of each such place: the batch the session advertises, the most a publish sent
    /// after the handshake takes.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    handed_bytes: Count,
    /// The receive buffers of the groups the session may join: how many, and the bytes of each.
    #[cfg(feature = "group")]
    group_rx: (Count, Count),
    /// The length of each transmit slot of the link a group sends through ([`group_slot`]),
    /// [`LINK_TX_SLOTS`] of them for each receive buffer.
    #[cfg(feature = "group")]
    group_slot_bytes: Count,
    /// The slots of the datagrams the session's udp ports hold: how many, and the bytes of each.
    #[cfg(feature = "udp-listen")]
    port_rx: (Count, Count),
    /// The rows of the peers the session's udp ports take, one for each link it may hold.
    #[cfg(feature = "udp-listen")]
    port_peers: Count,
    /// The `udp/` ports the session listens on, each of which takes a cell of the links' table
    /// as a link does (`Self::cell_count`).
    #[cfg(feature = "udp-listen")]
    udp_ports: Count,
    /// Where the plan laid each table out in the arena: the endpoints' texts, the dial table's
    /// then the listen table's.
    texts_at: At,
    /// The receive pool's cells, its buffers' row and its heads' row one span.
    #[cfg(wz_links_lent)]
    rx_at: At,
    /// The drivers' cells ([`ArenaPlan::holding_cells`]).
    cells_at: At,
    /// The groups' receive buffers.
    #[cfg(feature = "group")]
    group_rx_at: At,
    /// The transmit rings of the groups' links.
    #[cfg(all(feature = "group", wz_links_lent))]
    group_tx_at: At,
    /// The ports' datagram slots, then their peers' rows, then their queue's.
    #[cfg(feature = "udp-listen")]
    ports_at: At,
    /// The reassembly buffers.
    #[cfg(not(feature = "grow-with-peers"))]
    reassembly_at: At,
    /// The kept publishes' places.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    handed_at: At,
    /// The kept publishes' table.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    handed_rows_at: At,
    /// The groups' rows ([`ArenaPlan::lay_group_rows`]).
    #[cfg(feature = "group")]
    group_rows_at: At,
    /// The ports' rows ([`ArenaPlan::lay_port_rows`]).
    #[cfg(feature = "listen")]
    port_rows_at: At,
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
/// or their pipelines' buffers and the cells it lends their drivers.
#[cfg(wz_links_lent)]
pub(crate) type LinkSource = LinkRecords<LinkCellFlag>;
#[cfg(wz_link_pipeline)]
pub(crate) struct LinkSource {
    /// Where each link's buffers come from, the heap in its pipeline's shape.
    pub(crate) buffers: PipelineBuffers<LinkCellFlag>,
    /// Where the links' drivers are placed, as the links' kind names it: the cells the plan laid
    /// out, none for a plan with no such table.
    pub(crate) cells: <crate::LinkCount as CountKind>::Cells,
}

impl TransportRows {
    /// The rows of no transport: a vacant plan's.
    const NONE: Self = Self {
        links: Count::NONE,
        #[cfg(wz_links_lent)]
        rx_buffers: Count::NONE,
        link_bytes: Count::NONE,
        slot_bytes: Count::NONE,
        reassembly_bytes: Count::NONE,
        reassembly_chains: Count::NONE,
        #[cfg(feature = "reassembly-router")]
        routed_chains: Count::NONE,
        endpoint_rows: (Count::NONE, Count::NONE),
        cell_bytes: Count::NONE,
        links_in_place: false,
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        handed_legs: Count::NONE,
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        handed_bytes: Count::NONE,
        #[cfg(feature = "group")]
        group_rx: (Count::NONE, Count::NONE),
        #[cfg(feature = "group")]
        group_slot_bytes: Count::NONE,
        #[cfg(feature = "udp-listen")]
        port_rx: (Count::NONE, Count::NONE),
        #[cfg(feature = "udp-listen")]
        port_peers: Count::NONE,
        #[cfg(feature = "udp-listen")]
        udp_ports: Count::NONE,
        texts_at: At::START,
        #[cfg(wz_links_lent)]
        rx_at: At::START,
        cells_at: At::START,
        #[cfg(feature = "group")]
        group_rx_at: At::START,
        #[cfg(all(feature = "group", wz_links_lent))]
        group_tx_at: At::START,
        #[cfg(feature = "udp-listen")]
        ports_at: At::START,
        #[cfg(not(feature = "grow-with-peers"))]
        reassembly_at: At::START,
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        handed_at: At::START,
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        handed_rows_at: At::START,
        #[cfg(feature = "group")]
        group_rows_at: At::START,
        #[cfg(feature = "listen")]
        port_rows_at: At::START,
    };

    /// The chain buffers the session's faces stage their chains in, made in `laid`: a buffer is
    /// claimed when its chain's first fragment arrives and given back when the chain ends, and the
    /// session holds the table for its life. Where chains grow (`grow-with-peers`) their table is of
    /// the allocator ([`Self::growing_chains`]) and none is laid out.
    #[cfg(not(feature = "grow-with-peers"))]
    pub(crate) fn chains_from(
        &self,
        laid: &Laid,
        #[cfg(feature = "reassembly-router")] routers: bool,
    ) -> crate::engine::ChainSource {
        // A table of fewer cells than the plan laid out lies inside the span it reserved: its
        // links and cells start no later than those of the whole table.
        let chains = self.lent_chains(
            #[cfg(feature = "reassembly-router")]
            routers,
        );
        LentChainTable::over(
            laid.byte_cells_of::<LinkCellFlag>(
                TableRecord::Reassembly.of(self.reassembly_at),
                self.reassembly_bytes.get(),
                chains,
            ),
            face_chains(chains),
        )
    }

    /// The rows of the endpoints' texts, none written, made in `laid`.
    pub(crate) fn endpoints_from(&self, laid: &Laid) -> EndpointTexts<crate::StatePolicy> {
        let (dials, listens) = Count::both(self.endpoint_rows);
        EndpointTexts::over(
            laid.table(self.texts_at, dials),
            laid.table(
                self.texts_at
                    .past_rows(dials, core::mem::size_of::<EndpointRow>()),
                listens,
            ),
        )
    }

    /// The places of the publishes the session keeps for its other faces, made in `laid`.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    pub(crate) fn handed_from(&self, laid: &Laid) -> HandedTable {
        HandedTable::over(
            laid.byte_cells_of::<LinkCellFlag>(
                TableRecord::Handed.of(self.handed_at),
                self.handed_bytes.get(),
                self.handed_legs.get(),
            ),
            laid.table(self.handed_rows_at, self.handed_legs.get()),
        )
    }

    /// The chain buffers the session's table lends: every one the plan laid out, which every link
    /// and group claims at once, or, for a session whose faces rejoin in Routers (`routers`), its
    /// `REASSEMBLY_CHAINS` of them, which the Routers share and wait for.
    #[cfg(not(feature = "grow-with-peers"))]
    const fn lent_chains(&self, #[cfg(feature = "reassembly-router")] routers: bool) -> usize {
        #[cfg(feature = "reassembly-router")]
        if routers {
            return self.routed_chains.get();
        }
        self.reassembly_chains.get()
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
    /// A link that rejoins in its own buffers holds one for each channel whatever the count, so
    /// only a session whose faces rejoin in Routers (`routers`) holds each to it.
    #[cfg(feature = "grow-with-peers")]
    pub(crate) fn growing_chains(
        &self,
        #[cfg(feature = "reassembly-router")] routers: bool,
    ) -> Result<HeapChains<LinkCellFlag>, ArenaRefused> {
        #[cfg(feature = "reassembly-router")]
        let each = if routers {
            face_chains(self.reassembly_chains.get())
        } else {
            PEER_CHANNELS
        };
        #[cfg(not(feature = "reassembly-router"))]
        let each = PEER_CHANNELS;
        HeapChains::try_growing(usize::MAX, each).ok_or(ArenaRefused::NoMemory {
            bytes: HeapByteCells::<LinkCellFlag>::COUNT_BYTES,
        })
    }

    /// The length of each receive buffer of the links: [`LINK_RX_BATCHES`] batches' room.
    #[cfg(wz_links_lent)]
    const fn rx_bytes(&self) -> usize {
        self.link_bytes.get().saturating_mul(LINK_RX_BATCHES)
    }

    /// The length of each link's transmit ring: [`LINK_TX_SLOTS`] slots.
    #[cfg(wz_links_lent)]
    const fn ring_bytes(&self) -> usize {
        self.slot_bytes.get().saturating_mul(LINK_TX_SLOTS)
    }

    /// Where the transmit rings lie: past the pool's cells, or in a plan that places what a first
    /// link writes in a page ([`ROWS_BESIDE`]) past the first of them alone, so nothing but it lies
    /// between the peers' pools and the first ring, however many buffers the session's links share.
    #[cfg(wz_links_lent)]
    const fn tx_at(&self) -> At {
        let pool = self.rx_buffers.get();
        let ahead = if ROWS_BESIDE { least(pool, 1) } else { pool };
        let cell = match CountedByteCells::<core::cell::Cell<bool>>::stride_for(self.rx_bytes()) {
            Some(cell) => cell,
            None => usize::MAX,
        };
        self.rx_at.past(ahead.saturating_mul(cell))
    }

    /// Where the pool's cells past the first lie, in a plan that lays them past the rings
    /// ([`Self::tx_at`]).
    #[cfg(wz_buffers_apart)]
    const fn rx_rest_at(&self) -> At {
        let links = self.links.get();
        let rings = links
            .saturating_mul(self.ring_bytes())
            .saturating_add(LentByteCells::links_bytes(links));
        self.tx_at().past(rings)
    }

    /// The bytes from the first receive buffer's cell to the first link's first transmit slot, past
    /// the heads of the rings.
    #[cfg(all(feature = "host-pages", wz_links_lent))]
    const fn first_slot(&self) -> usize {
        self.tx_at()
            .offset()
            .saturating_sub(self.rx_at.offset())
            .saturating_add(LentByteCells::links_bytes(self.links.get()))
    }

    /// What of the links' buffers lies in `room` bytes of a page they start in.
    ///
    /// The first receive buffer lies there with as much of the first transmit slot as the room holds
    /// beside it: a slot holds a batch, and so the longest record a link sends at once, so the whole
    /// of it if that fits, else its first [`SLOT_FRONT_BYTES`], as two batches of half a page do not,
    /// else a handshake's ([`LINK_HANDSHAKE_BYTES`]). Where not even that fits, as past the heads of
    /// some hundred rings, the slot lies on a page of its own, and this one keeps the receive buffer,
    /// or of one longer than the room a handshake's bytes.
    #[cfg(all(feature = "host-pages", wz_links_lent))]
    const fn front_in(&self, room: usize) -> LinksFront {
        if self.rx_buffers.is_none() {
            return LinksFront {
                bytes: 0,
                sends: false,
            };
        }
        let (first, slot) = (self.first_slot(), self.slot_bytes.get());
        let mut left: &[usize] = &[slot, SLOT_FRONT_BYTES, LINK_HANDSHAKE_BYTES];
        while let Some((bytes, shorter)) = left.split_first() {
            let bytes = first.saturating_add(least(slot, *bytes));
            if bytes <= room {
                return LinksFront { bytes, sends: true };
            }
            left = shorter;
        }
        let cell = CELL_HEAD.saturating_add(self.rx_bytes());
        LinksFront {
            bytes: if cell <= room {
                cell
            } else {
                CELL_HEAD.saturating_add(LINK_HANDSHAKE_BYTES)
            },
            sends: false,
        }
    }

    /// What of the links' buffers lies on the page they start in, `at` bytes into the block: beside the
    /// peers' pools, which keep [`POOL_FRONT_LEAST`] of it at the least, where the two `meet`
    /// ([`LaidPlan::pools_meet_links`]), and else what the rows ahead of them leave.
    #[cfg(all(feature = "host-pages", wz_links_lent))]
    const fn front_at(&self, at: usize, meet: bool) -> LinksFront {
        self.front_in(BLOCK_PAGE.saturating_sub(if meet {
            POOL_FRONT_LEAST
        } else {
            at & BLOCK_PAGE.wrapping_sub(1)
        }))
    }

    /// The bytes the links' buffers, and the pools ahead of them where the two `meet`, move back by,
    /// of buffers that start `at` bytes into the block, a room of [`PAGE_ROOM`] ahead of them. The
    /// pools have what the buffers' front leaves of the page. Where they do not meet, the buffers lie
    /// right past the rows ahead of the room if the page those end on holds as much of what a
    /// first link writes as a page of its own would, and else from a page's start.
    #[cfg(all(feature = "host-pages", wz_links_lent))]
    const fn back(&self, at: usize, meet: bool) -> usize {
        if meet {
            let left = BLOCK_PAGE.saturating_sub(self.front_at(at, meet).bytes);
            return back_to(at, left & !ARENA_ALIGN.saturating_sub(1));
        }
        let first = at.saturating_sub(PAGE_ROOM);
        let beside = self.front_at(first, meet);
        let end = (first & BLOCK_PAGE.wrapping_sub(1)).saturating_add(beside.bytes);
        if beside.sends || (end <= BLOCK_PAGE && !self.front_in(BLOCK_PAGE).sends) {
            return PAGE_ROOM;
        }
        back_to(at, 0)
    }

    /// The length of the transmit ring of the link a group sends through: [`LINK_TX_SLOTS`]
    /// slots.
    #[cfg(all(feature = "group", wz_links_lent))]
    const fn group_ring_bytes(&self) -> usize {
        self.group_slot_bytes.get().saturating_mul(LINK_TX_SLOTS)
    }

    /// The cells of the links' table: one for each link the session may hold, where its links
    /// take one beside their holder's place (`Self::links_in_place`), and one for each `udp/`
    /// port it listens on, whose port is placed in a cell of the table, so a port listened on
    /// again after the open takes nothing of the heap.
    const fn cell_count(&self) -> usize {
        let links = if self.links_in_place {
            0
        } else {
            self.links.get()
        };
        #[cfg(feature = "udp-listen")]
        {
            links.saturating_add(self.udp_ports.get())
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
            links: self.links.get(),
            rx_buffers: self.rx_buffers.get(),
            rx_len: self.rx_bytes(),
            slot_len: self.slot_bytes.get(),
            ring_len: self.ring_bytes(),
            cells: self.cell_count(),
            cell_bytes: self.cell_bytes.get(),
            rx_at: self.rx_at,
            tx_at: TableRecord::Transmit.of(self.tx_at()),
            cells_at: TableRecord::Cells.of(self.cells_at),
        }
    }

    /// The links' records, made in `laid` ([`LinkRows::laid`]).
    #[cfg(wz_links_lent)]
    pub(crate) fn links_from(&self, laid: &Laid) -> LinkSource {
        #[cfg(wz_buffers_apart)]
        {
            self.link_rows().laid_apart(laid, self.rx_rest_at())
        }
        #[cfg(not(wz_buffers_apart))]
        {
            self.link_rows().laid(laid)
        }
    }

    /// The links' buffers, each link's its pipeline's, and the cells of their drivers made in
    /// `laid`.
    #[cfg(wz_link_pipeline)]
    pub(crate) fn links_from(&self, laid: &Laid) -> LinkSource {
        LinkSource {
            buffers: PipelineBuffers::sized(self.link_bytes.get()),
            cells: (self.cell_bytes.get() != 0)
                .then(|| {
                    laid.byte_cells_of::<LinkCellFlag>(
                        TableRecord::Cells.of(self.cells_at),
                        self.cell_bytes.get(),
                        self.cell_count(),
                    )
                })
                .into(),
        }
    }

    /// The receive buffers of the groups the session may join, made in `laid`, and the transmit
    /// rings of their links: a buffer of the
    /// groups' batch and a ring for each group the plan counts, which a group claims when it is
    /// joined, so a joined group's datagrams are read and framed where the session's memory holds
    /// them; where a link's records are its pipeline's, of the heap, no table of rings but the
    /// length of their frames (`BufferSource::group_ring`). `None` for a plan that counts no
    /// group, which laid no table of them out.
    #[cfg(feature = "group")]
    pub(crate) fn groups_from(&self, laid: &Laid) -> <crate::LinkCount as CountKind>::Groups {
        let (buffers, bytes) = Count::both(self.group_rx);
        (buffers > 0).then(|| {
            (
                laid.byte_cells_of(
                    TableRecord::GroupReceive.of(self.group_rx_at),
                    bytes,
                    buffers,
                ),
                #[cfg(wz_links_lent)]
                laid.byte_cells_of(
                    TableRecord::GroupTransmit.of(self.group_tx_at),
                    self.group_ring_bytes(),
                    buffers,
                ),
                #[cfg(wz_link_pipeline)]
                self.group_slot_bytes.get(),
            )
        })
    }

    /// Where the plan laid the groups' rows out ([`ArenaPlan::lay_group_rows`]).
    #[cfg(feature = "group")]
    pub(crate) const fn group_rows_at(&self) -> At {
        self.group_rows_at
    }

    /// The rows of the table of groups the plan lays out, one for each group it counts
    /// (`ArenaPlan::lay_group_rows`), which the open lends the table.
    #[cfg(feature = "group")]
    pub(crate) const fn group_rows(&self) -> usize {
        self.group_rx.0.get()
    }

    /// The groups the plan counts, whose faces lie right past the dial role's place
    /// ([`places_of`]): none in a build that joins none.
    #[cfg(feature = "connectivity")]
    pub(crate) const fn groups_counted(&self) -> usize {
        #[cfg(feature = "group")]
        return self.group_rows();
        #[cfg(not(feature = "group"))]
        0
    }

    /// The rows the plan counts for the texts of the endpoints the session dials, and of those it
    /// listens on: what the open admits the texts against before it takes anything.
    pub(crate) const fn endpoint_rows(&self) -> (usize, usize) {
        Count::both(self.endpoint_rows)
    }

    /// The rows of the ports the plan counts, one for each endpoint the session listens on
    /// (`ArenaPlan::lay_port_rows`): what the open's lend takes them by, before any endpoint's
    /// text is written in its row.
    #[cfg(feature = "listen")]
    pub(crate) const fn port_rows(&self) -> usize {
        self.endpoint_rows.1.get()
    }

    /// Where the plan laid the ports' rows out ([`ArenaPlan::lay_port_rows`]).
    #[cfg(feature = "listen")]
    pub(crate) const fn port_rows_at(&self) -> At {
        self.port_rows_at
    }

    /// The slots the session's udp ports read their datagrams into and hold them in until the
    /// links of their peers take them, and the rows of their peers and of those datagrams, made in
    /// `laid`: the ports share them, a slot of the links' batch for each datagram, a peer's row for
    /// each link the session may hold. `None` for a plan that listens on no `udp/` endpoint, which
    /// laid none of them out.
    #[cfg(feature = "udp-listen")]
    pub(crate) fn ports_from(&self, laid: &Laid) -> Option<LentPorts<LinkCellFlag>> {
        let (slots, bytes) = Count::both(self.port_rx);
        (slots > 0).then(|| {
            let read = laid.byte_cells_of::<LinkCellFlag>(
                TableRecord::PortDatagrams.of(self.ports_at),
                bytes,
                slots,
            );
            let peers_at = self.ports_at.past_cells(bytes, slots);
            let queue_at =
                peers_at.past_rows(self.port_peers.get(), core::mem::size_of::<PortPeerRow>());
            let rows = PortRows::over(
                laid.table(peers_at, self.port_peers.get()),
                laid.table(queue_at, slots),
            );
            LentPorts::new(rows, read)
        })
    }
}

/// The rows of a session's state ([`LaidPlan::session`]): the engine's record of its own
/// declarations, the application's tables, its pending gets and what its faces' peers write and
/// are owed, and the key arena every keyed row keeps its key in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionRows {
    /// How many faces' tables of what a peer writes ([`FacePeers::tables`]).
    face_sets: Count,
    /// Whether the first of them is the dial role's face's ([`FacePeers::dial`]).
    dial_set: bool,
    /// Whether the session's reader keeps what it reads from the first Request on while links owe answers
    /// ([`Self::kept_bytes`]): not in a session of datagram links alone.
    #[cfg(wz_owes_answers)]
    keeps_requests: bool,
    /// The rows of the pools those tables share ([`FacePeers::pools`]).
    peer_pools: PeerPoolRows<Count>,
    /// The rows of the session's gossip (`wz_gossip_rows`), none for a session that does not
    /// gossip.
    #[cfg(wz_gossip_rows)]
    gossip: GossipRowCounts<Count>,
    /// Where the plan laid out what the session keeps past its peers' pools, each row right past the
    /// one before it, so one place says all of theirs: the kept Requests' ([`Self::kept_at`]), the
    /// stores of the unsent replies ([`Self::reply_stores_at`]), the seats of the faces' changes
    /// ([`LaidPlan::face_seats`]) and the gossip's rows ([`LaidPlan::gossip_at`]).
    #[cfg(any(wz_owes_answers, wz_gossip_rows, feature = "connectivity"))]
    rest_at: At,
    /// Where it laid the directory of the peers' pools out, their heads after it.
    #[cfg(wz_peer_pools)]
    directory_at: At,
    /// Where it laid the peers' pools out and the bytes of their rows, which their lend lends
    /// several spans of (`lay_peer_pools`).
    #[cfg(wz_peer_pools)]
    pools_at: (At, Count),
    /// Where it laid the face table's places out and their bytes ([`ArenaPlan::lay_face_rows`]).
    #[cfg(wz_face_spans)]
    face_rows_at: (At, Count),
}

impl SessionRows {
    /// The rows of no session, whose tables are those of one face: a vacant plan's.
    const NONE: Self = Self {
        face_sets: Count(1),
        dial_set: false,
        #[cfg(wz_owes_answers)]
        keeps_requests: false,
        peer_pools: PeerPoolRows {
            aliases: Count::NONE,
            shared_aliases: Count::NONE,
            remote_decls: Count::NONE,
            shared_decls: Count::NONE,
            interests: Count::NONE,
            shared_interests: Count::NONE,
        },
        #[cfg(wz_gossip_rows)]
        gossip: GossipRowCounts {
            nodes: Count::NONE,
            faces: Count::NONE,
            owed_bytes: Count::NONE,
        },
        #[cfg(any(wz_owes_answers, wz_gossip_rows, feature = "connectivity"))]
        rest_at: At::START,
        #[cfg(wz_peer_pools)]
        directory_at: At::START,
        #[cfg(wz_peer_pools)]
        pools_at: (At::START, Count::NONE),
        #[cfg(wz_face_spans)]
        face_rows_at: (At::START, Count::NONE),
    };

    /// Where the plan laid the kept Requests' place out.
    #[cfg(wz_owes_answers)]
    pub(crate) const fn kept_at(&self) -> At {
        self.rest_at
    }

    /// Where the plan laid the stores of the unsent replies out, [`LaidPlan::reply_stores`] of them:
    /// right past the kept Requests' place.
    #[cfg(wz_replies_by_link)]
    pub(crate) const fn reply_stores_at(&self) -> At {
        self.kept_at().past(self.kept_bytes())
    }

    /// Where the plan laid the directory of the peers' pools out.
    #[cfg(wz_peer_pools)]
    pub(crate) const fn directory_at(&self) -> At {
        self.directory_at
    }

    /// Where the plan laid the peers' pools out, and the bytes of their rows.
    #[cfg(wz_peer_pools)]
    pub(crate) const fn pools_at(&self) -> (At, usize) {
        let (at, bytes) = self.pools_at;
        (at, bytes.get())
    }

    /// Where the plan laid the face table's places out, and their bytes.
    #[cfg(wz_face_spans)]
    pub(crate) const fn face_rows_at(&self) -> (At, usize) {
        let (at, bytes) = self.face_rows_at;
        (at, bytes.get())
    }

    /// Where the plan laid the places of the faces' rooms out, one for each set: right ahead of the
    /// faces'.
    #[cfg(wz_face_spans)]
    pub(crate) const fn room_places_at(&self) -> At {
        let (faces, _) = self.face_rows_at;
        match room_places_bytes(self.face_sets.get()) {
            Some(bytes) => faces.ahead(bytes),
            // No plan lays out a row past the address space.
            None => faces,
        }
    }

    /// The bytes of the place what is read behind a Request that waits is kept in, and the Request
    /// (`KEPT_RECORD_BYTES`), none for a session of datagram links alone, whose read stops at the
    /// first answer it owes instead (docs/design/reader-stops-for-room.md, section 5).
    #[cfg(wz_owes_answers)]
    pub const fn kept_bytes(&self) -> usize {
        if self.keeps_requests {
            crate::engine::KEPT_RECORD_BYTES
        } else {
            0
        }
    }

    /// The rows of the session's gossip, lent in the order the plan lays them out: none for a
    /// session that does not gossip.
    #[cfg(wz_gossip_rows)]
    pub fn gossip(&self) -> GossipRowCounts {
        GossipRowCounts {
            nodes: self.gossip.nodes.get(),
            faces: self.gossip.faces.get(),
            owed_bytes: self.gossip.owed_bytes.get(),
        }
    }
}

/// What of the ABI's places an open leaves waiting ([`LaidPlan::waits`]), each named from where the plan
/// lays the first place the open does not write ([`PlaceRows::kept_places_at`]): all of it read of the
/// ABI's rows and the session's counts, as the open lends the tables themselves
/// ([`wz_capi_port::AbiPlaces::laid`]), so no region keeps any of it.
#[cfg(wz_rows_late)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PlacesWait {
    /// The places of the ABI's advanced subscribers: none for a table of no place.
    pub(crate) subscribers: Option<crate::image::WaitingSlots>,
    /// Those of its advanced publishers past the subscribers', lent from their end down
    /// ([`PlacesPer::lent_down`]).
    pub(crate) publishers: Option<crate::image::WaitingSlots>,
    /// The memory of the session's advanced caches past what the first of them writes: none for a
    /// session that keeps none, or where those pages hold it whole.
    pub(crate) cache: Option<crate::image::CacheSpan>,
}

#[cfg(wz_rows_late)]
impl PlacesWait {
    /// Those of the ABI's `rows` ([`wz_capi_port::AbiPlaces::ROWS`]), counted by `kinds`, each past
    /// the one before it as [`ArenaPlan::lay_kept_places`] lays them out.
    pub(crate) const fn of(rows: &[PlaceRow], kinds: &KindRows) -> Self {
        let mut waits = Self {
            subscribers: None,
            publishers: None,
            cache: None,
        };
        let mut at = At::BODY;
        let mut rest = rows;
        while let Some((row, after)) = rest.split_first() {
            rest = after;
            let count = row.count(kinds);
            if count == 0 || row.per.with_the_open() {
                continue;
            }
            let bytes = row.bytes(kinds);
            if row.per.in_a_table() {
                // Every place of a table waits for the entity it is lent to.
                let slots = Some(crate::image::WaitingSlots {
                    at: if row.per.lent_down() {
                        // The links lie past the places.
                        at.offset()
                    } else {
                        at.past(LentByteCells::links_bytes(count)).offset()
                    },
                    stride: bytes,
                    room: count,
                    kept: 0,
                });
                match row.per {
                    PlacesPer::RowOf(EntityKind::AdvancedPublisher) => waits.publishers = slots,
                    PlacesPer::RowOf(EntityKind::AdvancedSubscriber) => waits.subscribers = slots,
                    // Committed at the open.
                    _ => {}
                }
                at = at.past_cells(bytes, count);
            } else {
                if matches!(row.per, PlacesPer::SessionCache) {
                    let first = wz_session_core::cache_arena::first_bytes_borrowing();
                    let kept = row.layout.size().saturating_add(first);
                    // A page past those is one that can wait.
                    if kept.saturating_add(wz_heap::late_commit::PAGE) < bytes {
                        waits.cache = Some(crate::image::CacheSpan {
                            at: at.offset(),
                            bytes,
                            kept,
                        });
                    }
                }
                at = at.past(bytes);
            }
        }
        waits
    }

    /// These, named from `by` bytes before where they were.
    fn past(self, by: usize) -> Self {
        let slots = |slots: crate::image::WaitingSlots| crate::image::WaitingSlots {
            at: slots.at.saturating_add(by),
            ..slots
        };
        Self {
            publishers: self.publishers.map(slots),
            subscribers: self.subscribers.map(slots),
            cache: self.cache.map(|cache| crate::image::CacheSpan {
                at: cache.at.saturating_add(by),
                ..cache
            }),
        }
    }
}

/// Where the first place of the ABI's table lent from its last place down meets the memory of the
/// session's caches laid right past that table ([`PlacesPer::lent_down`]): read of the ABI's rows and
/// the session's counts, as `PlacesWait` is.
#[cfg(all(feature = "host-pages", feature = "advanced"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlacesMeet {
    /// The bytes from the first place the open does not write ([`PlaceRows::kept_places_at`]) to the
    /// end of the table's places.
    end: usize,
    /// The bytes of the page they end on that are the table's.
    before: usize,
}

#[cfg(all(feature = "host-pages", feature = "advanced"))]
impl PlacesMeet {
    /// Of the ABI's `rows`, counted by `kinds`: `None` for a session that keeps no such table or gives
    /// its caches no byte. The page is parted in halves, one for the table's links and as many whole
    /// places as it holds, one place at the least, and the other for the caches' memory from its head
    /// on, their control and first samples.
    pub(crate) const fn of(rows: &[PlaceRow], kinds: &KindRows) -> Option<Self> {
        let mut at = At::BODY;
        let mut met = None;
        let mut rest = rows;
        while let Some((row, after)) = rest.split_first() {
            rest = after;
            let count = row.count(kinds);
            if count == 0 || row.per.with_the_open() {
                continue;
            }
            let bytes = row.bytes(kinds);
            if !row.per.in_a_table() {
                if matches!(row.per, PlacesPer::SessionCache) {
                    return met;
                }
                at = at.past(bytes);
                met = None;
                continue;
            }
            met = if row.per.lent_down() {
                let half = (BLOCK_PAGE / 2).saturating_sub(LentByteCells::links_bytes(count));
                // Bytes of a row that counts a place are some.
                let whole = match half.checked_rem(bytes) {
                    Some(left) => half.saturating_sub(left),
                    None => 0,
                };
                let places = most(whole, bytes);
                let places = places.saturating_add(ARENA_ALIGN - 1) & !(ARENA_ALIGN - 1);
                Some(Self {
                    end: at.offset().saturating_add(bytes.saturating_mul(count)),
                    before: least(places, PAGE_ROOM),
                })
            } else {
                None
            };
            at = at.past_cells(bytes, count);
        }
        None
    }
}

/// The rows of the places the engine lays out beside the session's tables
/// ([`LaidPlan::places`], `ArenaPlan::holding`): the lookup's sockets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlaceRows {
    /// The bytes of the place of the looks ([`HeldPlaces::with_lookup`]), `0` for none.
    #[cfg(feature = "lookup-walk")]
    lookup_bytes: Count,
    /// Where it laid the looks' place out.
    #[cfg(feature = "lookup-walk")]
    lookup_at: At,
    /// The waits a read makes at once ([`PlanShape::read_waits`]), each a row of the arena.
    waits: Count,
    /// Where it laid the read's waits out.
    waits_at: At,
    /// Where it laid out the ABI's places the open does not write, past every row it does
    /// ([`PlacesPer::with_the_open`]).
    kept_places_at: At,
    /// Where it laid the link admission's place out.
    #[cfg(feature = "link-admission")]
    admission_at: At,
    /// Where it laid the link admission's rows out, one for each link of the plan.
    #[cfg(feature = "link-admission")]
    admission_rows_at: At,
    /// Where it laid the places of the faces' claims out, [`claim_rows`] of them.
    #[cfg(wz_leaders)]
    claims_at: At,
    /// Where it laid the rows of the engine's own tables out.
    #[cfg(wz_rows_apart)]
    engine_rows_at: At,
    /// Where it laid the entropy source's cell out.
    entropy_at: At,
    /// Where it laid the links' wake out, and its bytes: none for links that make no wake.
    #[cfg(feature = "app-transport")]
    links_wake: (At, Count),
    /// The rows of the links over a program's transport and their queues.
    #[cfg(feature = "app-transport")]
    program_links: ProgramLinks,
}

/// The rows of a session's links over a program's transport, and where a plan laid them and their
/// queues out ([`ArenaPlan::lay_program_rows`]).
#[cfg(feature = "app-transport")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProgramLinks {
    /// The rows that hold a queue, one for each link and group the session may hold.
    rows: Count,
    /// The rows that hold none, one for each endpoint it listens on.
    bare: Count,
    /// The bound each queue holds (`APP_LINK_QUEUE_BYTES`), of rows the plan laid out
    /// ([`Self::links`]).
    held_to: Count,
    rows_at: At,
    #[cfg(wz_queues_parted)]
    first_at: At,
    #[cfg(wz_queues_parted)]
    further_at: At,
}

#[cfg(feature = "app-transport")]
impl ProgramLinks {
    /// None of them: a vacant plan's.
    const NONE: Self = Self {
        rows: Count::NONE,
        bare: Count::NONE,
        held_to: Count::NONE,
        rows_at: At::START,
        #[cfg(wz_queues_parted)]
        first_at: At::START,
        #[cfg(wz_queues_parted)]
        further_at: At::START,
    };

    /// The rows the plan laid out: `None` where it laid out none, as for a session whose links keep
    /// none.
    const fn links(&self) -> Option<QueueRows> {
        if self.rows.is_none() && self.bare.is_none() {
            return None;
        }
        Some(QueueRows::of(
            self.rows.get(),
            self.bare.get(),
            Quota::at_most(self.held_to.get()),
        ))
    }

    /// The links past the first and the bytes of each one's queue: none where the plan laid out no
    /// queue for one.
    #[cfg(wz_queues_parted)]
    pub(crate) const fn further(&self) -> (usize, usize) {
        match self.links() {
            Some(links) if links.rows > 1 => (
                links.rows.saturating_sub(1),
                LentQueues::row_bytes(links.queue),
            ),
            _ => (0, 0),
        }
    }

    /// The rows and their queues, lent of `laid` where the plan laid them out: `None` where it laid
    /// out none. Each byte is zero where the arena's memory is, so a row or a queue no link takes
    /// stays unwritten. Each link past the first takes its queue of `apart` where it is a memory
    /// ([`ArenaMemory::link_queues`]), the arena then reserving none ([`ArenaPlan::reserved_over`]).
    pub(crate) fn lent(
        &self,
        laid: &Laid,
        #[cfg(wz_queues_parted)] apart: Option<AnyQueueMemory>,
    ) -> Option<LentQueues> {
        let links = self.links()?;
        #[cfg(wz_queues_parted)]
        {
            let base = laid.span(self.rows_at, LentQueues::parted_bytes(links)?);
            let first = if links.rows > 0 {
                laid.zeroed_span(self.first_at, LentQueues::row_bytes(links.queue))
            } else {
                base
            };
            let further = match apart {
                Some(memory) => FurtherQueues::Taken(memory),
                None => {
                    let (further, bytes) = self.further();
                    let bytes = further.checked_mul(bytes)?;
                    FurtherQueues::Here(laid.zeroed_span(self.further_at, bytes))
                }
            };
            // SAFETY: the plan laid each span out for the table alone, on an arena's alignment, the
            // first for the head and the rows and the others for the queues, now zero; they are the
            // arena's, a count of whose block the rows are lent with (`SessionArena::keeps_rows`).
            Some(unsafe { LentQueues::parted(base, links, first, further) })
        }
        #[cfg(not(wz_queues_parted))]
        {
            let span = laid.zeroed_span(self.rows_at, LentQueues::bytes(links)?);
            // SAFETY: the plan laid the span out for the table alone, now zero, on an arena's
            // alignment, of the bytes the rows and their queues take, and it is the arena's, a
            // count of whose block the rows are lent with (`SessionArena::keeps_rows`).
            Some(unsafe { LentQueues::over(span, links) })
        }
    }
}

impl PlaceRows {
    /// The places of none: a vacant plan's.
    const NONE: Self = Self {
        #[cfg(feature = "lookup-walk")]
        lookup_bytes: Count::NONE,
        #[cfg(feature = "lookup-walk")]
        lookup_at: At::START,
        waits: Count::NONE,
        waits_at: At::START,
        kept_places_at: At::BODY,
        #[cfg(feature = "link-admission")]
        admission_at: At::START,
        #[cfg(feature = "link-admission")]
        admission_rows_at: At::START,
        #[cfg(wz_leaders)]
        claims_at: At::START,
        #[cfg(wz_rows_apart)]
        engine_rows_at: At::BODY,
        entropy_at: At::START,
        #[cfg(feature = "app-transport")]
        links_wake: (At::START, Count::NONE),
        #[cfg(feature = "app-transport")]
        program_links: ProgramLinks::NONE,
    };

    /// The waits a read of the session makes at once, which its room holds: read where the open
    /// takes the room of the heap, and over the arena's rows by [`Self::wait_room_from`].
    #[cfg(test)]
    pub(crate) const fn waits(&self) -> usize {
        self.waits.get()
    }

    /// The room of the read's waits, over the rows the plan laid out for them in `laid`: the
    /// open takes nothing of the heap for it, and the session's image holds it for the session's
    /// life.
    pub(crate) fn wait_room_from(&self, laid: &Laid) -> wz_runtime_coop::faces::WaitRows {
        let bytes = self
            .waits
            .get()
            .saturating_mul(core::mem::size_of::<wz_runtime_coop::session_drive::LinkWait>());
        let rows = laid.span(self.waits_at, bytes).cast();
        // SAFETY: the plan laid the span out for the waits alone, `waits` rows of their size on an
        // arena's alignment, which is a wait's; it is the arena's, which the session's image holds
        // past its reader and every wait made in the rows, and nothing else is lent of it.
        unsafe { wz_runtime_coop::faces::WaitRows::over(rows, self.waits.get()) }
    }

    /// Where the plan laid out the ABI's places the open does not write
    /// ([`ArenaPlan::lay_kept_places`]).
    pub(crate) const fn kept_places_at(&self) -> At {
        self.kept_places_at
    }

    /// Where the plan laid the link admission's place out.
    #[cfg(feature = "link-admission")]
    pub(crate) const fn admission_at(&self) -> At {
        self.admission_at
    }

    /// Where the plan laid the link admission's rows out, one for each link of the plan
    /// ([`ArenaPlan::links`]).
    #[cfg(feature = "link-admission")]
    pub(crate) const fn admission_rows_at(&self) -> At {
        self.admission_rows_at
    }

    /// Where the plan laid the places of the faces' claims out, [`claim_rows`] of the plan's sets.
    #[cfg(wz_leaders)]
    pub(crate) const fn claims_at(&self) -> At {
        self.claims_at
    }

    /// Where the plan laid the rows of the engine's own tables out.
    #[cfg(wz_rows_apart)]
    pub(crate) const fn engine_rows_at(&self) -> At {
        self.engine_rows_at
    }

    /// Where the plan laid the rows of the queries held out (`ArenaPlan::lay_held_rows`): past the
    /// first program link's queue, or, where it laid none, past the `engine` bytes of the engine's rows.
    /// Read of those, so a region keeps no word for it.
    #[cfg(all(feature = "queryable", wz_rows_apart))]
    pub(crate) const fn held_rows_at(&self, engine: usize) -> At {
        #[cfg(wz_queues_parted)]
        if let Some(QueueRows {
            rows: 1.., queue, ..
        }) = self.program_links.links()
        {
            return self
                .program_links
                .first_at
                .past(LentQueues::row_bytes(queue));
        }
        self.engine_rows_at.past(engine)
    }

    /// Where the plan laid the cell of the session's entropy source out, of the bytes the engine
    /// states of it.
    pub(crate) const fn entropy_at(&self) -> At {
        self.entropy_at
    }

    /// The rows of the links over a program's transport, as the plan laid them out.
    #[cfg(feature = "app-transport")]
    pub(crate) const fn program_links(&self) -> &ProgramLinks {
        &self.program_links
    }

    /// The place of the links' wake, in `laid` where the plan laid it out: the bytes the plan laid
    /// out for it, on an arena's alignment, which the session's image holds for the session's
    /// life; `None` for a plan that laid none, whose links make no wake.
    #[cfg(feature = "app-transport")]
    pub(crate) fn links_wake_from(&self, laid: &Laid) -> Option<core::ptr::NonNull<u8>> {
        let (at, bytes) = self.links_wake;
        let bytes = bytes.get();
        (bytes != 0).then(|| laid.span(at, bytes))
    }

    /// The table each look takes its place from, made in `laid` where the plan laid it out: a
    /// table of one buffer, `None` for a plan that laid none, whose looks take a transmit slot
    /// of the links' ([`ArenaPlan::lay_lookup`]).
    #[cfg(feature = "lookup-walk")]
    pub(crate) fn lookup_from(&self, laid: &Laid) -> Option<LentByteCells<LinkCellFlag>> {
        (self.lookup_bytes != Count::NONE).then(|| {
            laid.byte_cells_of::<LinkCellFlag>(
                TableRecord::Lookup.of(self.lookup_at),
                self.lookup_bytes.get(),
                1,
            )
        })
    }
}

/// A sum of a plan's spans past the 32 bits an offset of the arena is counted in: off
/// [`ARENA_ALIGN`], so no sum of spans is it.
const PAST: u32 = u32::MAX;
/// What a sum is rounded up to [`ARENA_ALIGN`] by.
const ROUND_UP: u32 = ARENA_ALIGN as u32 - 1;
/// The most bytes a section of the arena takes: the last sum of spans below [`PAST`].
const LAST_SUM: usize = (PAST & !ROUND_UP) as usize;

/// What a session's arena holds, row by row, and the rows each layer lends its tables from
/// ([`Self::transport`], [`Self::session`], [`Self::places`]). The arena is two sections, the
/// head the open writes and the body after it the open leaves zero, each the sum of its rows'
/// spans, each row laid out at the bytes of the rows before it in its section, which the layer
/// that lays it out keeps as the offset its table is made at ([`At`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaidPlan<const ROWS: usize = ARENA_ROWS> {
    /// The rows laid out, in order: a row is written when it is laid out, and the rows past those are
    /// [`ListedRows::UNLAID`]'s in every plan, so two plans of the same rows are equal. Kept where a plan is read row by row, a build that lays its plans out at the
    /// open, one that reports its sessions' arenas (`memory-rows`) and the tests: an open by a
    /// region reads `reserved` and the rows of each layer alone, so a region carries no table of
    /// rows.
    #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
    rows: ListedRows<ROWS>,
    /// The bytes the rows laid out in the arena's head take together, each row's span added as it
    /// is laid out ([`ArenaPart::in_body`]); [`PAST`] past the 32 bits an offset of the arena is
    /// counted in ([`At`]), which no sum of spans on [`ARENA_ALIGN`] is.
    head: u32,
    /// The bytes the rows laid out in the arena's body take together, after the head's.
    body: u32,
    /// The rows the session's transport lends its tables from.
    transport: TransportRows,
    /// The rows the session's state lends its tables from.
    session: SessionRows,
    /// The rows of the ABI's places.
    places: PlaceRows,
}

/// A plan while its rows are laid out ([`Self::lay_out`]): the rows, and the refusal that says they
/// are not to be opened by. What an open and a region keep of a plan that settled is its rows alone
/// ([`LaidPlan`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArenaPlan<const ROWS: usize = ARENA_ROWS> {
    laid: LaidPlan<ROWS>,
    /// How many rows were laid out, where the plan lists them ([`Self::keep_row`]).
    #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
    listed: u32,
    /// The first refusal met while the plan was laid out, kept as it came (the limit it names, or
    /// the address space), and the one its maker is told once the plan is settled
    /// ([`Self::settled`]): every row and every limit is put and read in one pass with no exit of
    /// its own, and nothing after the first refusal replaces it.
    refused: Option<ArenaRefused>,
}

/// A plan is read as the rows it laid out.
impl<const ROWS: usize> core::ops::Deref for ArenaPlan<ROWS> {
    type Target = LaidPlan<ROWS>;

    fn deref(&self) -> &LaidPlan<ROWS> {
        &self.laid
    }
}

#[cfg(test)]
impl<const ROWS: usize> core::ops::DerefMut for ArenaPlan<ROWS> {
    fn deref_mut(&mut self) -> &mut LaidPlan<ROWS> {
        &mut self.laid
    }
}

impl<const ROWS: usize> LaidPlan<ROWS> {
    /// No row.
    const NONE: Self = Self {
        #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
        rows: ListedRows::UNLAID,
        head: 0,
        body: 0,
        transport: TransportRows::NONE,
        session: SessionRows::NONE,
        places: PlaceRows::NONE,
    };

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

    /// The links the session may hold at once (`PlanShape::links`), whose buffers the plan holds: the
    /// rows of the session's link admission too.
    pub fn links(&self) -> usize {
        self.transport.links.get()
    }

    /// The room of one batch of a link, the bytes of each of its slots and of each of the
    /// [`LINK_RX_BATCHES`] batches its receive buffer holds: the batch the session advertises, or the
    /// handshake's room where that is wider ([`LINK_HANDSHAKE_BYTES`]), whether the arena lends the
    /// links their buffers or each link takes its own of the heap as it opens.
    pub const fn link_bytes(&self) -> usize {
        self.transport.link_bytes.get()
    }

    /// The bytes of each of a link's transmit slots (`slot_capacity`).
    pub const fn slot_bytes(&self) -> usize {
        self.transport.slot_bytes.get()
    }

    /// The bytes of each transmit slot of the link a group sends through ([`group_slot`]).
    #[cfg(all(test, feature = "std", feature = "group"))]
    pub(crate) const fn group_slot_bytes(&self) -> usize {
        self.transport.group_slot_bytes.get()
    }

    /// The tables of what each face's peer writes and is owed the arena lends, and the rows of
    /// each.
    pub fn peers(&self) -> FacePeers {
        FacePeers {
            rows: NO_PEER_ROWS,
            tables: self.face_sets(),
            dial: self.session.dial_set,
            pools: pools_of(&self.session.peer_pools),
        }
    }

    /// What an open of this plan leaves waiting of the block it takes, where the memory commits its
    /// pages in parts: the rows after the arena, which their owner walks, where `rows` says some
    /// wait, the slots the peers share past those kept for each, the links' stores of unsent
    /// replies, and what `places` says of the ABI's.
    /// `None` where nothing does.
    #[cfg(wz_rows_late)]
    pub(crate) fn waits(&self, rows: bool, places: PlacesWait) -> Option<crate::image::TailWaits> {
        #[cfg(wz_peer_pools)]
        let (apart, pools) = {
            let rows = pools_of(&self.session.peer_pools);
            let (at, bytes) = self.session.pools_at();
            debug_assert!(at.is_body(), "no pool lies among the rows the open writes");
            let start = (self.head as usize).saturating_add(at.offset());
            let waits = |at, (stride, room, kept)| {
                (ROWS_BESIDE && SHARES_ROWS && kept < room).then_some(crate::image::WaitingSlots {
                    at,
                    stride,
                    room,
                    kept,
                })
            };
            // The slots beside one another end where the pools' bytes do.
            let beside = rows.beside_slots();
            let below = beside.0.saturating_mul(beside.1);
            let end = start.saturating_add(bytes);
            (
                waits(start, rows.apart_slots()),
                waits(end.saturating_sub(below), beside),
            )
        };
        #[cfg(not(wz_peer_pools))]
        let (apart, pools) = (None, None);
        #[cfg(wz_buffers_apart)]
        let receive = self.receive_waits();
        #[cfg(not(wz_buffers_apart))]
        let receive = None;
        #[cfg(wz_replies_by_link)]
        let replies = self.replies_wait();
        #[cfg(not(wz_replies_by_link))]
        let replies = None::<crate::image::WaitingSlots>;
        let kept_at = self.places.kept_places_at;
        debug_assert!(
            places == PlacesWait::default() || kept_at.is_body(),
            "what waits of the ABI's places lies past the rows the open writes"
        );
        let places = places.past((self.head as usize).saturating_add(kept_at.offset()));
        debug_assert!(
            places
                .subscribers
                .zip(places.publishers)
                .is_none_or(|(first, next)| first.end() <= next.at),
            "the subscribers' table before the publishers' (`AbiPlaces::ROWS`)"
        );
        let placed = places != PlacesWait::default();
        let waits =
            apart.is_some() || pools.is_some() || receive.is_some() || replies.is_some() || placed;
        (rows || waits).then_some(crate::image::TailWaits {
            apart,
            pools,
            receive,
            #[cfg(wz_replies_by_link)]
            replies,
            places,
        })
    }

    /// The links' stores of unsent replies, each of which holds one only once its link has no room: all of
    /// them, where they take a page between them that nothing beside them lies on.
    #[cfg(all(wz_rows_late, wz_replies_by_link))]
    fn replies_wait(&self) -> Option<crate::image::WaitingSlots> {
        /// The least bytes a whole page lies in, wherever they start.
        const LEAST: usize = 2 * wz_heap::late_commit::PAGE;
        let stride = crate::engine::REPLY_STORE_BYTES;
        let room = self.reply_stores();
        let at = self.session.reply_stores_at();
        (stride.saturating_mul(room) >= LEAST).then(|| {
            debug_assert!(at.is_body(), "no store lies among the rows the open writes");
            crate::image::WaitingSlots {
                at: (self.head as usize).saturating_add(at.offset()),
                stride,
                room,
                kept: 0,
            }
        })
    }

    /// The receive buffers the links share past the first two, in a plan that lays them past the rows the
    /// open writes: the next one is committed as a link first claims it. They are the table's cells past
    /// the first, which the open commits with the rings beside it.
    #[cfg(all(wz_rows_late, wz_buffers_apart))]
    fn receive_waits(&self) -> Option<crate::image::WaitingSlots> {
        let rows = self.transport.link_rows();
        let late = LINKS_SHARE_POOLS && POOLS_MEET_LINKS && rows.rx_buffers > RX_KEPT;
        let stride = CountedByteCells::<core::cell::Cell<bool>>::stride_for(rows.rx_len)?;
        late.then(|| {
            let rest = self.transport.rx_rest_at();
            debug_assert!(
                rest.is_body(),
                "no receive buffer lies among the rows the open writes"
            );
            crate::image::WaitingSlots {
                at: (self.head as usize).saturating_add(rest.offset()),
                stride,
                room: rows.rx_buffers.saturating_sub(1),
                kept: RX_KEPT.saturating_sub(1),
            }
        })
    }

    /// Whether the links' buffers lie right past the peers' pools, whose slots lie down from them
    /// ([`POOLS_MEET_LINKS`]): in a session of more than one set of face tables, whose rows lie
    /// between the first face's and whatever is laid past them. The buffers of a session of one face lie
    /// beside its row, whose last page its open writes anyway, and the pools' rows wait for a
    /// declaration. Not of one whose links share buffers that wait to be committed
    /// ([`RX_KEPT`]), which are committed after the pools' rows (`image::TailWaits`). The one answer
    /// the walk that lays the buffers out, the placing and the count of the pages ask.
    #[cfg(wz_links_lent)]
    pub(crate) const fn pools_meet_links(&self) -> bool {
        POOLS_MEET_LINKS
            && (self.session.face_sets.get() > 1 || self.transport.rx_buffers.get() > RX_KEPT)
    }

    /// The sets of face tables the arena lends ([`FacePeers::tables`] of [`Self::peers`]).
    pub fn face_sets(&self) -> usize {
        self.session.face_sets.get()
    }

    /// Whether the session holds one face, a link's, so no other peer comes beside its peer: not where
    /// it joins a group, whose members come and go and whose face lies past a first place of its own
    /// ([`places_of`]).
    #[cfg(wz_peer_pools)]
    pub(crate) fn lone_peer(&self) -> bool {
        self.face_sets() == 1
    }

    /// The stores of unsent replies the arena lends, one for each set of face tables
    /// (`engine::owed::LinkStores`).
    #[cfg(wz_replies_by_link)]
    pub(crate) const fn reply_stores(&self) -> usize {
        self.session.face_sets.get()
    }

    /// Where the plan laid the seats of the faces' changes out: right past the stores of the unsent
    /// replies, or what of the run a build without them lays out before them
    /// (`SessionRows::rest_at`).
    #[cfg(any(wz_gossip_rows, feature = "connectivity"))]
    const fn seats_at(&self) -> At {
        let at = self.session.rest_at;
        #[cfg(wz_owes_answers)]
        let at = at.past(self.session.kept_bytes());
        #[cfg(wz_replies_by_link)]
        let at = at.past_rows(self.reply_stores(), crate::engine::REPLY_STORE_BYTES);
        at
    }

    /// How many seats the faces' changes take: as many as the session's places of faces and groups
    /// fill (`told::face_seats`), so their queue is never full.
    #[cfg(feature = "connectivity")]
    const fn seats(&self) -> usize {
        crate::engine::told::face_seats(
            self.session.face_sets.get(),
            self.transport.groups_counted(),
        )
    }

    /// The seats of the queue the faces' plane holds the changes untold in ([`Self::seats`]), made in
    /// `laid` where the plan laid them out. Nothing is written there before a change is held, which one
    /// is only while the program watches the faces.
    #[cfg(feature = "connectivity")]
    pub(crate) fn face_seats(&self, laid: &Laid) -> wz_session_core::face_plane::SeatCells {
        use wz_session_core::face_plane::{Seat, SeatCells};
        let seats = self.seats();
        let bytes = seats.saturating_mul(core::mem::size_of::<Seat>());
        let cells = NonNull::slice_from_raw_parts(laid.span(self.seats_at(), bytes).cast(), seats);
        // SAFETY: the plan laid the span out for the seats alone, on an arena's alignment, which is
        // a seat's; it is the arena's, which the session's image holds past the plane they are lent
        // to, and nothing else is lent of it.
        unsafe { SeatCells::lent(cells) }
    }

    /// Where the plan laid the gossip's rows out, right past the seats: its nodes', its faces', then
    /// the span it owes in.
    #[cfg(wz_gossip_rows)]
    pub(crate) const fn gossip_at(&self) -> At {
        let at = self.seats_at();
        #[cfg(feature = "connectivity")]
        let at = at.past_rows(
            self.seats(),
            core::mem::size_of::<wz_session_core::face_plane::Seat>(),
        );
        at
    }

    /// Where the body's next row lies: the arena's first byte once the body is past the bits an
    /// offset has, which no open of such a plan reads.
    const fn body_end(&self) -> At {
        match self.body {
            PAST => At::START,
            sum => At::after(sum, true),
        }
    }

    /// The length of each buffer a link stages a fragmented message's chain in, and how many
    /// buffers the session's table holds: every chain its links and groups claim at once.
    pub fn reassembly(&self) -> (usize, usize) {
        (
            self.transport.reassembly_bytes.get(),
            self.transport.reassembly_chains.get(),
        )
    }

    /// The bytes the plan laid out from `at` on in its section: the rows laid out there since that
    /// row, itself among them, which a lender that lends several spans of them is given whole.
    #[cfg(wz_peer_pools)]
    const fn laid_since(&self, at: At) -> usize {
        let sum = if at.is_body() { self.body } else { self.head };
        match sum {
            PAST => 0,
            sum => (sum as usize).saturating_sub(at.offset()),
        }
    }

    /// The bytes ahead of the first face's row: the head's rows and the body's that the open writes
    /// with it.
    #[cfg(all(feature = "host-pages", wz_face_spans))]
    pub(crate) const fn bytes_before_faces(&self) -> usize {
        let (faces, _) = self.session.face_rows_at;
        (self.head as usize).saturating_add(faces.offset())
    }

    /// The pages of a block the open of a session and of its first link writes, of an arena
    /// `arena_at` bytes into the block and a face's row of `front` bytes its making writes: the block
    /// up to there, and each page past it a run of rows lies on. The runs are the peers' pools and
    /// the links' buffers where the two meet ([`Self::pools_meet_links`]), else the buffers, with the
    /// first transmit slot apart where the page does not hold it, and the engine's rows and the program's
    /// queues where those do ([`ArenaPlan::place_on_pages`]).
    #[cfg(all(feature = "host-pages", wz_face_spans))]
    pub(crate) const fn opened_pages(&self, arena_at: usize, front: usize) -> usize {
        let up_to = arena_at
            .saturating_add(self.bytes_before_faces())
            .saturating_add(front)
            .div_ceil(BLOCK_PAGE);
        #[cfg_attr(
            not(any(wz_links_lent, all(wz_rows_apart, wz_queues_parted))),
            allow(unused_mut)
        )]
        let mut pages = (up_to, up_to);
        let body_at = arena_at.saturating_add(self.head as usize);
        #[cfg(wz_links_lent)]
        if !self.transport.rx_buffers.is_none() {
            let rows = &self.transport;
            let start = body_at.saturating_add(rows.rx_at.offset());
            let meet = self.pools_meet_links();
            let front = rows.front_at(start, meet);
            let before = if meet {
                start.saturating_sub(POOL_FRONT_LEAST)
            } else {
                start
            };
            pages = pages_with(pages, before, start.saturating_add(front.bytes));
            if !front.sends {
                let slot = start.saturating_add(rows.first_slot());
                let record = least(rows.slot_bytes.get(), SLOT_FRONT_BYTES);
                pages = pages_with(pages, slot, slot.saturating_add(record));
            }
        }
        #[cfg(all(wz_rows_apart, wz_queues_parted))]
        if self.places.program_links.links().is_some() {
            use crate::engine::{FIRST_PREPARED, QUEUE_FRONT_BYTES};
            let meet = body_at.saturating_add(self.places.program_links.first_at.offset());
            pages = pages_with(
                pages,
                meet.saturating_sub(FIRST_PREPARED),
                meet.saturating_add(QUEUE_FRONT_BYTES),
            );
        }
        let _ = body_at;
        pages.0
    }

    /// How far into the arena the bytes of the session's first buffer lie, where it is of `bytes` at
    /// least: the one its first link reads its handshake into, past the head that counts its
    /// holders, or, where it holds no link, the ring its first group writes its Join in, past the
    /// table's links. Nothing touches them before the session opens a link or joins a group.
    #[cfg(all(wz_open_ahead, wz_links_lent))]
    pub(crate) const fn first_buffer(&self, bytes: usize) -> Option<usize> {
        let transport = &self.transport;
        let (at, past, room) = if !transport.rx_buffers.is_none() {
            (transport.rx_at, CELL_HEAD, transport.rx_bytes())
        } else {
            #[cfg(feature = "group")]
            {
                let groups = transport.group_rx.0;
                if groups.is_none() {
                    return None;
                }
                (
                    transport.group_tx_at,
                    LentByteCells::links_bytes(groups.get()),
                    transport.group_ring_bytes(),
                )
            }
            #[cfg(not(feature = "group"))]
            return None;
        };
        debug_assert!(
            at.is_body(),
            "no buffer lies among the rows the open writes"
        );
        if room < bytes {
            return None;
        }
        Some(
            (self.head as usize)
                .saturating_add(at.offset())
                .saturating_add(past),
        )
    }

    /// The bytes of each cell the lend gives the looks: the table of one the plan laid out for
    /// them, or else, where the links' buffers lie in the arena, a transmit slot of the links'
    /// (`PlaceRows::lookup_from`, the lend's `transport.links.tables.tx()`); `0` where neither.
    #[cfg(feature = "lookup-walk")]
    pub(crate) const fn lookup_room_bytes(&self) -> usize {
        if !self.places.lookup_bytes.is_none() {
            self.places.lookup_bytes.get()
        } else if cfg!(wz_links_lent) {
            self.transport.slot_bytes.get()
        } else {
            0
        }
    }

    /// The rows, in the order they lie in the arena: the head's in the order the plan laid them
    /// out, the tables' records among them, then the body's (`ListedRows::in_place`).
    #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
    pub fn rows(&self) -> impl Iterator<Item = ArenaRow> + '_ {
        self.rows.in_place()
    }

    /// The bytes the arena reserves: the head's and the body's, each the sum of its rows' spans,
    /// added as each was laid out. `None` past the address space or past the 32 bits an offset of
    /// the arena is counted in.
    pub const fn reserved_bytes(&self) -> Option<usize> {
        match (self.head, self.body) {
            (PAST, _) | (_, PAST) => None,
            (head, body) => match head.checked_add(body) {
                Some(sum) if sum < PAST => Some(sum as usize),
                _ => None,
            },
        }
    }

    /// The bytes of the arena's head, where its body starts (`Laid::over`): `0` for a plan
    /// past the address space, which no open reserves by.
    pub const fn head_bytes(&self) -> usize {
        match self.head {
            PAST => 0,
            head => head as usize,
        }
    }

    /// The bytes an open reserves of its memory: [`Self::reserved_bytes`], less the queues of the
    /// links past the first where the memory gives each link its own as it takes its row
    /// (`apart`, [`ArenaMemory::link_queues`]). They are the last row the plan lays out, so what
    /// the open does not take is the arena's end. `None` past the address space.
    #[cfg(wz_queues_parted)]
    pub fn reserved_over(&self, apart: bool) -> Option<usize> {
        let reserved = self.reserved_bytes()?;
        let (links, bytes) = self.places.program_links.further();
        if !apart || links == 0 {
            return Some(reserved);
        }
        reserved.checked_sub(Arena::span(links.checked_mul(bytes)?)?)
    }
}

impl ArenaPlan {
    /// A plan of no rows that lists every row it lays out (`rows`, where a build keeps a list): the
    /// plan a report and a test read row by row, and the place an open of a build without
    /// `runtime-plan` lays its plan out in ([`Self::lay_out`]). Out of line, so the plan is made
    /// where its caller keeps it.
    #[inline(never)]
    pub const fn vacant() -> Self {
        Self {
            laid: LaidPlan::NONE,
            #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
            listed: 0,
            refused: None,
        }
    }

    /// The rows of a session `config` and `asks` open under `limits` (see the module), as a value:
    /// those [`Self::planned`] lays out for the numbers of the config ([`PlanShape::of`]).
    pub fn of(
        config: &CoopConfig,
        asks: &OpenAsks,
        groups: &[wz_capi_port::group::GroupJoin<&str>],
        limits: &SessionLimits,
    ) -> Result<Self, ArenaRefused> {
        Self::planned(PlanShape::of(config, asks, groups), limits)
    }

    /// The plan of a session of `shape` under `limits`, laid out as [`Self::lay_out`] lays it out
    /// past the records of the transport's tables (`Self::lay_table_records`): a constant where
    /// both are, so a build that states them has its plan when it is compiled and runs none of
    /// the walk.
    pub const fn planned(shape: PlanShape, limits: &SessionLimits) -> Result<Self, ArenaRefused> {
        let mut plan = Self::vacant();
        plan.lay_table_records();
        match plan.lay_out(shape, limits) {
            Ok(()) => Ok(plan),
            Err(refused) => Err(refused),
        }
    }
}

impl<const ROWS: usize> ArenaPlan<ROWS> {
    /// A plan of no rows, the place an open lays its plan out in ([`Self::lay_out`]), listing the
    /// first `ROWS` rows it lays out. An open makes it where it keeps it ([`Self::blank_in`]).
    #[cfg(feature = "runtime-plan")]
    pub(crate) const fn blank() -> Self {
        Self {
            laid: LaidPlan::NONE,
            #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
            listed: 0,
            refused: None,
        }
    }

    /// [`Self::blank`] made in `place`, where an open keeps its plan: written there by this frame,
    /// which ends before the plan is laid out, so no frame the laying out runs under holds a plan
    /// of its own to move into `place`.
    #[cfg(feature = "runtime-plan")]
    #[inline(never)]
    pub(crate) fn blank_in(place: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        place.write(Self::blank())
    }

    /// Take on the rows `laid` laid out and every sum of them, as this plan would have laid them
    /// out itself, listing as many of its listed rows as this plan lists, and counting none where it
    /// lists none ([`Self::keep_row`]): a plan of one form read in another, as a test compares a
    /// region's plan with one an open laid out. Built where its readers are, the host's tests
    /// (`crate::tests`, `std`).
    #[cfg(all(test, feature = "std", feature = "runtime-plan"))]
    pub(crate) fn take_on<const LAID: usize>(&mut self, laid: &ArenaPlan<LAID>) {
        let LaidPlan {
            rows,
            head,
            body,
            transport,
            session,
            places,
        } = &laid.laid;
        let rows = {
            let mut listed = ListedRows::UNLAID;
            for (at, row) in rows.iter().enumerate() {
                assert!(listed.list(at, &row), "a listed row is listed again");
            }
            listed
        };
        let taken = Self {
            laid: LaidPlan {
                rows,
                head: *head,
                body: *body,
                transport: *transport,
                session: *session,
                places: *places,
            },
            #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
            listed: if ROWS == 0 { 0 } else { laid.listed },
            refused: laid.refused,
        };
        // Made apart and stored whole, as `clone_from` stores a plan, so that no byte of the plan
        // it replaces outlives this store.
        *self = taken;
    }

    /// Lay out on this plan, [`Self::vacant`] as made, the rows of a session of `shape` under
    /// `limits` (see the module). The one walk of the rows: evaluated when a build is compiled
    /// where the shape and the limits are its constants ([`Self::planned`]), and at the open
    /// otherwise, where the plan lies, so no plan is moved out of a returned value. Refused when a
    /// limit is over the build's value or the arena is past the address space; a refused plan is no
    /// plan to open by. The rows of the session's entities are judged here ([`entity_rows`]) and
    /// their refusal kept where the walk keeps it (`lay_out_judged`).
    #[inline(never)]
    pub const fn lay_out(
        &mut self,
        shape: PlanShape,
        limits: &SessionLimits,
    ) -> Result<(), ArenaRefused> {
        let limits = LaidLimits::of(limits);
        let entities = match EntityRows::counted(limits) {
            Ok(_) => None,
            Err(refused) => Some(refused),
        };
        self.lay_out_judged(shape, limits, entities)
    }

    /// [`Self::lay_out`] with the rows of the session's entities judged by its caller: `entities`
    /// is the refusal that judgement found ([`entity_rows`]), kept at the walk's point for it,
    /// after the refusals of the links' rows and before those of the held replies and the peers'
    /// rows, so no refusal moves; `None` where it found none, or where the caller refuses the open
    /// on it first (`lay_out_open`, by [`CountedRows`]), which then judges the rows once. Out of line,
    /// so no frame of that judgement is on the stack under the walk's.
    #[inline(never)]
    pub(crate) const fn lay_out_judged(
        &mut self,
        shape: PlanShape,
        limits: LaidLimits<'_>,
        entities: Option<ArenaRefused>,
    ) -> Result<(), ArenaRefused> {
        tried!(hold(
            ArenaLimit::MaxFaces,
            shape.max_faces,
            tried!(faces_admitted(limits)),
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
                tried!(handshakes_admitted(limits)),
            ));
        }
        let Some(links) = shape.links() else {
            return Err(ArenaRefused::TooLarge);
        };
        // A buffer holds a whole batch of either link, a stream link's length counted inside the
        // batch it negotiates (`STREAM_BATCH_LENGTH_BYTES`), and the handshake that comes before
        // any batch is negotiated; a slot holds what the session's links frame.
        let link_bytes = tried!(link_capacity(shape.batch, shape.handshake_bytes(), limits));
        self.laid.transport.links = self.held(links);
        #[cfg(wz_links_lent)]
        {
            self.laid.transport.rx_buffers = self.laid.transport.links;
        }
        self.laid.transport.link_bytes = self.held(link_bytes);
        self.laid.transport.slot_bytes = self.held(slot_capacity(link_bytes, &shape));
        self.laid.transport.endpoint_rows = (self.held(shape.dials), self.held(shape.listens));
        #[cfg(feature = "group")]
        {
            let group_bytes = shape.group_batch.saturating_mul(GROUP_RX_SLOTS);
            self.laid.transport.group_rx =
                (self.held(group_rows(shape.groups)), self.held(group_bytes));
            self.laid.transport.group_slot_bytes = self.held(group_slot(shape.group_batch));
        }
        // The largest message a link rejoins is decided before the lane that hands it on, so a
        // value over the build's is refused under its own name.
        let chain_bytes = self.lent_to::<{ caps::PICO_FRAG_MAX_BYTES }>(
            ArenaLimit::PicoFragMaxBytes,
            limits.pico_frag_max_bytes(),
        );
        self.laid.transport.reassembly_bytes = self.held(chain_bytes);
        // The session's table of chains, which every link's stage and every group's member rows
        // claim from: every chain they claim at once, so no claim of a link's own buffers finds it
        // empty, and the part of it a session whose faces rejoin in Routers lends them.
        let stated = self.lent_asked(reassembly_chains_limit(limits));
        let table = self.sized(chain_table(stated, chains_claimed(links, shape.groups)));
        self.laid.transport.reassembly_chains = self.held(table);
        #[cfg(feature = "reassembly-router")]
        {
            self.laid.transport.routed_chains = self.held(least(stated, table));
        }
        // The links' receive buffers, as `link_buffers` reads them.
        #[cfg(wz_links_lent)]
        if LINKS_SHARE_POOLS {
            let pool = least(self.lent_asked(rx_pool_limit(limits)), links);
            self.laid.transport.rx_buffers = self.held(pool);
        }
        // The bytes of the keys' blocks are no row of the plan: they are read of the limits where they
        // are asked, and refused here, under the limit's name, where they are past the build's.
        self.lent_asked(key_bytes_limit(limits));
        let faces = self.sized(shape.faces());
        self.laid.session.face_sets = self.held(places_of(faces, shape.groups));
        // The texts of the endpoints the session dials and listens on, a text a row of one table
        // each, written once when it opens and named by place after
        // (`TransportRows::endpoints_from`): one row of the plan, the two tables' spans.
        let (dial_rows, listen_rows) = Count::both(self.laid.transport.endpoint_rows);
        let texts = self.sized(
            match (
                Arena::table_bytes::<EndpointRow>(dial_rows),
                Arena::table_bytes::<EndpointRow>(listen_rows),
            ) {
                (Some(dial), Some(listen)) => dial.checked_add(listen),
                _ => None,
            },
        );
        self.laid.transport.texts_at = self.put(ArenaPart::EndpointTexts, 1, texts);
        // The links' rows are lent when the session opens, in this order
        // (`TransportRows::links_from`). Where the links take their buffers of the heap (their
        // pipeline's) each link takes its own as it opens, and none is laid out.
        #[cfg(wz_links_lent)]
        {
            // Where the peers' slots meet them they lie past the peers' pools, below.
            if !self.laid.pools_meet_links() {
                #[cfg(feature = "host-pages")]
                self.lay_room(ArenaPart::LinkBufferRoom);
                self.lay_link_buffers(links, link_bytes);
            }
        }
        // A receive buffer for each group the session may join, lent after the links' tables
        // (`TransportRows::groups_from`): as many as the plan counts groups, each of
        // `GROUP_RX_SLOTS` slots of the largest batch a group the config names states in its Join.
        // Every member states the same one, so each may send that much, and a datagram longer than a
        // slot is dropped: a batch past what an ABI admits is that ABI's to refuse (zenoh-pico's
        // `PICO_MULTICAST_BATCH_BYTES`), and is not shortened here. The link a group
        // sends through takes a ring of its own, sized by the group's batch whatever batch the
        // session advertises its links' peers. A config that names no group has no table of them.
        #[cfg(feature = "group")]
        if shape.groups > 0 {
            let (buffers, bytes) = Count::both(self.laid.transport.group_rx);
            self.laid.transport.group_rx_at =
                self.put_table(ArenaPart::LinkGroupReceiveBuffers, buffers, bytes);
            #[cfg(wz_links_lent)]
            {
                self.laid.transport.group_tx_at = self.put_table(
                    ArenaPart::LinkGroupTransmitSlots,
                    buffers,
                    self.laid.transport.group_ring_bytes(),
                );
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
                // Each port reads into a slot of its own, and a datagram waits for its link in
                // another: of no more slots than ports, none is left to wait in and no port reads.
                let slots = if slots > shape.udp_listens {
                    slots
                } else {
                    shape.udp_listens.saturating_add(1)
                };
                self.laid.transport.port_rx = (self.held(slots), self.laid.transport.link_bytes);
                self.laid.transport.port_peers = self.laid.transport.links;
                self.laid.transport.udp_ports = self.held(shape.udp_listens);
                self.laid.transport.ports_at =
                    self.put_table(ArenaPart::LinkPortDatagramSlots, slots, link_bytes);
                let peer_rows = self.sized(Arena::table_bytes::<PortPeerRow>(links));
                self.put(ArenaPart::UdpPortPeers, 1, peer_rows);
                let queue_rows = self.sized(Arena::table_bytes::<QueuedDatagram>(slots));
                self.put(ArenaPart::UdpPortQueue, 1, queue_rows);
            }
        }
        // The session's reassembly buffers, which its links share (`TransportRows::chains_from`).
        // Where chains grow each chain takes its own, and none is laid out.
        #[cfg(not(feature = "grow-with-peers"))]
        {
            self.laid.transport.reassembly_at =
                self.put_table(ArenaPart::ReassemblyBuffers, table, chain_bytes);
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
            self.laid.transport.handed_legs = self.held(legs);
            self.laid.transport.handed_bytes = self.held(batch);
            self.laid.transport.handed_at = self.put_table(ArenaPart::HandedLegPlaces, legs, batch);
            let rows = self.sized(Arena::table_bytes::<Handed>(legs));
            self.laid.transport.handed_rows_at = self.put(ArenaPart::HandedLegs, 1, rows);
        }
        // The rows of the session's own declarations and of its pending gets, judged by the caller.
        if let Some(refused) = entities {
            self.refuse(refused);
        }
        // The watchers' lists of the application's observer, lent with its tables
        // (`SlotObserverOf::lent`): one row of their spans, as a face's gets are one of theirs.
        let watchers = self.lent_to::<{ caps::MAX_DECL_OBSERVERS }>(
            ArenaLimit::MaxDeclObservers,
            limits.max_decl_observers(),
        );
        // The region lays the lists out at the build's bound; the limit is still held, so a config
        // over the build's is refused under its name.
        let _laid_out_in_the_region = watchers;
        // The replies the gets that consolidate hold to their ends: a row for each reply, in one
        // table of the session's tables shared by every get, each tagged with its get's handle,
        // laid out with the tables (`EntityRows::table_rows`).
        #[cfg(feature = "query")]
        self.lent_asked(held_replies_limit(limits));
        // A row of tables, each what one face's peer is owed: a face takes one whole. What the
        // peers write by their own choice lies in pools the faces share, one area each.
        // A face's tables keep no reply: this engine's queryable answers outside the session's lock
        // and writes each reply onward as it is made, held to the session's payload bound (the
        // engine's `answer`), which is still held to the build's here, so a value over it refuses
        // the open by its name. A peer's queries owe their Finals in the rows of the queryables'
        // plane, one table for the session (`query::FinalHolds`): its tables stage none.
        #[cfg(feature = "queryable")]
        self.lent_asked(reply_payload_limit(limits));
        let pools = match pool_rows(limits, faces, shape.member_keyexpr_groups()) {
            Ok(pools) => pools,
            Err(refused) => {
                self.refuse(refused);
                NO_POOL_ROWS
            }
        };
        self.laid.session.dial_set = shape.dial_role();
        self.laid.session.peer_pools = PeerPoolRows {
            aliases: self.held(pools.aliases),
            shared_aliases: self.held(pools.shared_aliases),
            remote_decls: self.held(pools.remote_decls),
            shared_decls: self.held(pools.shared_decls),
            interests: self.held(pools.interests),
            shared_interests: self.held(pools.shared_interests),
        };
        #[cfg(all(feature = "host-pages", wz_links_lent))]
        if self.laid.pools_meet_links() {
            self.lay_room(ArenaPart::LinkBufferRoom);
        }
        // Each kind one area: a pool every face shares (`pool_rows`); none in a build whose one face
        // keeps those rows inline.
        #[cfg(wz_peer_pools)]
        if SHARES_ROWS {
            let aliases = self.sized(pools.alias_bytes());
            let at = self.put(ArenaPart::PeerAliasPool, 1, aliases);
            // The bytes of the pools whose slots lie beside one another past their own rows' are
            // the declarations'.
            let whole = self.sized(pools.laid_bytes(ROWS_BESIDE));
            let apart = self.sized(pools.laid_bytes(false));
            let declarations = self
                .sized(pools.decl_bytes())
                .saturating_add(whole.saturating_sub(apart));
            self.put(ArenaPart::PeerDeclarationPools, 1, declarations);
            // A build that answers no peer's Interest keeps none of their rows and is lent no span
            // of them (`KEEPS_INTEREST_ROWS`): its plan lays out no row of them, as one that binds
            // no udp port lays out none of a port's.
            if KEEPS_INTEREST_ROWS {
                let interests = self.sized(pools.interest_bytes());
                self.put(ArenaPart::PeerInterestPool, 1, interests);
            }
            self.laid.session.pools_at = (at, self.held(self.laid.laid_since(at)));
            // The directory the session's key arena names them by, and their heads: all the open
            // writes of the pools, in the head, apart from their rows.
            let directory = self.sized(pools.directory_bytes());
            self.laid.session.directory_at = self.put(ArenaPart::PeerRowDirectory, 1, directory);
        }
        // The links' buffers right past the pools, whose slots lie down from there: the first
        // buffer's page is written before any peer declares.
        #[cfg(wz_links_lent)]
        if self.laid.pools_meet_links() {
            self.lay_link_buffers(links, link_bytes);
        }
        #[cfg(feature = "queryable")]
        self.lent_asked(held_queries_limit(limits));
        // From here on the rows `SessionRows::rest_at` names, in the order it names them.
        #[cfg(any(wz_owes_answers, wz_gossip_rows, feature = "connectivity"))]
        {
            self.laid.session.rest_at = self.laid.body_end();
        }
        // What the session keeps in the lines of its links while they owe answers: streams' alone, whose peer
        // makes room only by reading what this session reads on for.
        #[cfg(wz_owes_answers)]
        if shape.streams {
            self.laid.session.keeps_requests = true;
            self.put(ArenaPart::KeptRecords, 1, self.laid.session.kept_bytes());
        }
        // The replies a link has no room for and the puts laid for it, a store for each place of the faces:
        // only their addresses, until one is held.
        #[cfg(wz_replies_by_link)]
        self.put(
            ArenaPart::UnsentReplies,
            self.laid.reply_stores(),
            crate::engine::REPLY_STORE_BYTES,
        );
        #[cfg(feature = "connectivity")]
        self.put(
            ArenaPart::FaceSeats,
            self.laid.seats(),
            core::mem::size_of::<wz_session_core::face_plane::Seat>(),
        );
        // The rows of the gossip of a session that may gossip, where it is held in rows: its
        // nodes, a row for each face that is a link's (the dial role's and each one beside it),
        // the ring of what it heard, and the span it owes in.
        #[cfg(wz_gossip_rows)]
        if shape.gossips {
            let faces = self.sized(
                (shape.dial_role() as usize)
                    .checked_add(faces_beside(shape.max_faces, shape.groups)),
            );
            self.laid.session.gossip = GossipRowCounts {
                nodes: self.held(gossip_rows::NODE_ROWS),
                faces: self.held(faces),
                owed_bytes: self.held(gossip_rows::OWED_BYTES),
            };
            let rows: [ArenaRow; GOSSIP_ROWS] = [
                ArenaRow {
                    name: ArenaPart::GossipNodes,
                    count: gossip_rows::NODE_ROWS,
                    entry_bytes: core::mem::size_of::<gossip_rows::NodeRowOf>(),
                },
                ArenaRow {
                    name: ArenaPart::GossipFaces,
                    count: faces,
                    entry_bytes: core::mem::size_of::<gossip_rows::FaceRowOf>(),
                },
                ArenaRow {
                    name: ArenaPart::GossipHeard,
                    count: wz_router_core::heard_again::HEARD,
                    entry_bytes: core::mem::size_of::<wz_router_core::heard_again::HeardCell>(),
                },
                ArenaRow {
                    name: ArenaPart::GossipOwed,
                    count: gossip_rows::OWED_BYTES,
                    entry_bytes: 1,
                },
                ArenaRow {
                    name: ArenaPart::GossipDials,
                    count: gossip_rows::DialRows::ROWS,
                    entry_bytes: gossip_rows::DIAL_BYTES,
                },
            ];
            // By name, so that a row of the array no line lays out is an unused binding.
            let [nodes, held, heard, owed, dials] = rows;
            self.put(nodes.name, nodes.count, nodes.entry_bytes);
            self.put(held.name, held.count, held.entry_bytes);
            self.put(heard.name, heard.count, heard.entry_bytes);
            self.put(owed.name, owed.count, owed.entry_bytes);
            self.put(dials.name, dials.count, dials.entry_bytes);
        }
        // The waits the session's read makes at once, held in the image where it holds the
        // tables, so the read gathers each wait into rows the open took nothing of the heap for.
        let waits = shape.read_waits();
        self.laid.places.waits = self.held(waits);
        self.laid.places.waits_at = self.put(
            ArenaPart::ReadWaits,
            waits,
            core::mem::size_of::<wz_runtime_coop::session_drive::LinkWait>(),
        );
        self.settled()
    }

    /// Add a row of no links, and answer where it lies in the arena ([`Self::put_span`]).
    // Always inlined, so the section of a row named where it is put is read by the compiler.
    #[inline(always)]
    const fn put(&mut self, name: ArenaPart, count: usize, entry_bytes: usize) -> At {
        self.put_span(
            #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
            name,
            count,
            entry_bytes,
            0,
            name.in_body(),
        )
    }

    /// Add a row of `count` entries of `entry_bytes` behind `links` bytes to the head, or to the
    /// `body`, and answer where it lies in the arena: the bytes the rows of its section before it
    /// take, a sum of their spans, so on [`ARENA_ALIGN`] with nothing to judge. A row that takes its
    /// section past the 32 bits an offset of the arena is counted in ([`At`]) leaves the sum at
    /// [`PAST`], which no row after it brings back, and is kept as the plan's refusal unless it holds
    /// an earlier one ([`Self::settled`]); it is answered at the arena's start, which no open of a
    /// refused plan reads. So a row costs its sum, and the plan is judged once. The two sections
    /// together are held to those bits as the plan is settled ([`Self::reserved_bytes`]). One body
    /// of every row, so the walk is calls.
    #[inline(never)]
    const fn put_span(
        &mut self,
        #[cfg(any(feature = "runtime-plan", wz_rows_held, test))] name: ArenaPart,
        count: usize,
        entry_bytes: usize,
        links: usize,
        body: bool,
    ) -> At {
        #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
        if !self.keep_row(name, count, entry_bytes) {
            self.refuse(ArenaRefused::TooLarge);
            return At::START;
        }
        let sum = if body {
            &mut self.laid.body
        } else {
            &mut self.laid.head
        };
        let at = *sum;
        let end = count
            .saturating_mul(entry_bytes)
            .saturating_add(links)
            .saturating_add(at as usize);
        if end > LAST_SUM {
            *sum = PAST;
            self.refuse(ArenaRefused::TooLarge);
            return At::START;
        }
        // At most `LAST_SUM`, which is on the alignment, so the sum passes no bit.
        *sum = (end as u32).saturating_add(ROUND_UP) & !ROUND_UP;
        At::after(at, body)
    }

    /// Keep the row in the plan's list, and answer whether it holds it: a plan has room for every
    /// row of the build with every feature (`ARENA_ROWS`), and a row past them adds nothing; one the
    /// list cannot state ([`ListedRows::list`]) is past what the plan can lay out, and its section
    /// with it. A plan that lists none holds each.
    #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
    const fn keep_row(&mut self, name: ArenaPart, count: usize, entry_bytes: usize) -> bool {
        if ROWS == 0 {
            return true;
        }
        let row = ArenaRow {
            name,
            count,
            entry_bytes,
        };
        let at = self.listed as usize;
        if at >= ARENA_ROWS {
            return false;
        }
        if !self.laid.rows.list(at, &row) {
            if name.in_body() {
                self.laid.body = PAST;
            } else {
                self.laid.head = PAST;
            }
            return false;
        }
        // Below `ARENA_ROWS`, checked above.
        self.listed = self.listed.saturating_add(1);
        true
    }

    /// Add a table of `count` entries of `entry_bytes`, its entries the part `entries`: its
    /// entries' links and its entries in the body, which the open does not write, one row
    /// ([`ArenaRow::span`]); its record lies in a slot of the head's records
    /// ([`TableRecord`], [`ArenaPart::AbiPlaceRecords`]). A table of no entry takes nothing.
    /// Answers where its links and its entries lie.
    #[inline(never)]
    const fn put_table(&mut self, entries: ArenaPart, count: usize, entry_bytes: usize) -> At {
        // What a table of cells is made without (`Laid`): a count its record's links hold, which
        // their bytes are none of past it, and a size its record's word holds, refused here, once,
        // as the plan is laid out.
        let links = if entry_bytes > u32::MAX as usize {
            usize::MAX
        } else {
            LentByteCells::links_bytes(count)
        };
        self.put_span(
            #[cfg(any(feature = "runtime-plan", wz_rows_held, test))]
            entries,
            count,
            entry_bytes,
            links,
            entries.in_body(),
        )
    }

    /// `count` as the plan keeps it; one past the 32 bits an offset of the arena is counted in is kept
    /// as the plan's refusal, and answers none.
    #[inline(always)]
    const fn held(&mut self, count: usize) -> Count {
        match Count::of(count) {
            Ok(count) => count,
            Err(refused) => {
                self.refuse(refused);
                Count::NONE
            }
        }
    }

    /// The rows the plan has laid out so far.
    #[cfg(all(feature = "host-pages", wz_face_spans))]
    pub(crate) const fn laid(&self) -> &LaidPlan<ROWS> {
        &self.laid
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

    /// [`Self::lent`] of the limit, value and ceiling `asked` names (`*_limit`): the judgement's
    /// answer, and its refusal, made in that body's frame and written into the plan, so the walk
    /// holds no refusal of its own for it.
    const fn lent_asked(&mut self, asked: (ArenaLimit, Quota, usize)) -> usize {
        let (limit, value, ceiling) = asked;
        self.lent(limit, value, ceiling)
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
        match self.laid.reserved_bytes() {
            Some(_) => Ok(()),
            None => Err(ArenaRefused::TooLarge),
        }
    }

    /// Lay out the ABI's places, `rows` ([`wz_capi_port::AbiPlaces::ROWS`]), counted by `kinds`
    /// (`CountedRows::kinds`): for each row one place of its layout for the session, one for the
    /// bytes the session gives its advanced caches, or a table of a place for each row the session
    /// keeps of its kind. A row of no bytes, of a kind the session keeps no row of, or for the caches of a
    /// session that gives them no byte takes none. Refused as past the address space for more rows
    /// than an ABI states at most ([`MOST_PLACE_ROWS`]), or for a row that asks for more alignment
    /// than a span of the arena starts on ([`ARENA_ALIGN`]), or as the plan keeps it otherwise. The
    /// plan is laid out where it lies; a refused one is no plan to open by.
    pub fn holding_places(
        &mut self,
        rows: &[PlaceRow],
        kinds: &KindRows,
    ) -> Result<(), ArenaRefused> {
        self.lay_places(rows, kinds)?;
        self.lay_kept_places(rows, kinds);
        self.settled()
    }

    /// The records of the places of `Self::holding_places` and those of them the open writes
    /// ([`PlacesPer::with_the_open`]), the plan not settled: refused here only for more rows than an
    /// ABI states or a row past the arena's alignment, and otherwise as the plan keeps it. The
    /// others are [`Self::lay_kept_places`]'s.
    pub(crate) const fn lay_places(
        &mut self,
        rows: &[PlaceRow],
        kinds: &KindRows,
    ) -> Result<(), ArenaRefused> {
        if rows.len() > MOST_PLACE_ROWS {
            return Err(ArenaRefused::TooLarge);
        }
        let mut rest = rows;
        // The records of the tables of a place or more, one row of the head, past the rows laid
        // out before it: where the ABI's places lie (`Session::ABI_PLACES_AT`).
        let mut tables = 0_usize;
        while let Some((row, after)) = rest.split_first() {
            rest = after;
            if row.layout.align() > ARENA_ALIGN {
                return Err(ArenaRefused::TooLarge);
            }
            if row.per.in_a_table() && row.count(kinds) != 0 {
                tables = tables.saturating_add(1);
            }
        }
        if tables != 0 {
            self.put(ArenaPart::AbiPlaceRecords, tables, RECORD_SLOT);
        }
        self.lay_places_run(rows, kinds, true);
        Ok(())
    }

    /// Lay out the places of [`Self::holding_places`] their first user writes, once: past every row
    /// of the body the open writes, so none of theirs lies between two of those. Their records lie
    /// with the others' ([`Self::lay_places`]). The plan is not settled.
    pub(crate) const fn lay_kept_places(&mut self, rows: &[PlaceRow], kinds: &KindRows) {
        #[cfg(all(feature = "host-pages", feature = "advanced"))]
        if PlacesMeet::of(rows, kinds).is_some() {
            self.lay_room(ArenaPart::AbiPlaceRoom);
        }
        self.laid.places.kept_places_at = self.laid.body_end();
        self.lay_places_run(rows, kinds, false);
    }

    /// Lay out the `rows` the open writes, or the others, one after another: a table for a row an
    /// entity's kind counts, and a place with neither record nor links for one of the session's own
    /// ([`PlacesPer::in_a_table`]).
    const fn lay_places_run(&mut self, rows: &[PlaceRow], kinds: &KindRows, opened: bool) {
        let mut rest = rows;
        while let Some((row, after)) = rest.split_first() {
            rest = after;
            let count = row.count(kinds);
            if count != 0 && row.per.with_the_open() == opened {
                let (part, bytes) = (ArenaPart::AbiPlaces(row.per), row.bytes(kinds));
                if row.per.in_a_table() {
                    self.put_table(part, count, bytes);
                } else {
                    self.put(part, count, bytes);
                }
            }
        }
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
        if sockets.size() == 0 || !self.laid.places.lookup_bytes.is_none() {
            return Ok(());
        }
        let cell = crate::look_up::cell_holding(sockets);
        // Only links whose buffers the arena lends have transmit slots in it.
        if !cfg!(wz_links_lent)
            || self.laid.transport.links.is_none()
            || self.laid.transport.slot_bytes.get() < cell
        {
            self.laid.places.lookup_bytes = self.held(cell);
            self.laid.places.lookup_at = self.put_table(ArenaPart::Lookup, 1, cell);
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
        if !self.laid.transport.cell_bytes.is_none() || bytes == 0 {
            return;
        }
        self.laid.transport.links_in_place = links_in_place;
        let count = self.laid.transport.cell_count();
        if count == 0 {
            return;
        }
        self.laid.transport.cells_at = self.put_table(ArenaPart::LinkCells, count, bytes);
        self.laid.transport.cell_bytes = self.held(bytes);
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

    /// Lay out the records of the transport's tables of cells, a slot for each ([`TableRecord`]):
    /// the first row of the head, laid out on a plan of no rows, so each record lies where its
    /// slot says whatever the plan lays out after it. Every plan an open lends tables by lays it
    /// out first (`crate::engine::lay_out_open`).
    pub(crate) const fn lay_table_records(&mut self) {
        debug_assert!(
            self.laid.head == 0,
            "the records' slots are the head's first row"
        );
        self.put(ArenaPart::TableRecords, TABLE_RECORDS, RECORD_SLOT);
    }

    /// The place of `Self::holding_rooms`, the plan not settled.
    pub(crate) const fn lay_rooms(&mut self, bytes: usize) {
        self.put(ArenaPart::LinkRooms, 1, bytes);
    }

    /// Lay out the storage of the rows of `links` ([`PlanShape::program_links`]), for a session whose links keep a table of them
    /// (a transport the program supplies, `SessionLinks::PROGRAM_QUEUES`): a row for each link and
    /// group the session may hold and one of no queue for each endpoint it listens on, so no link or
    /// listener the session opens takes a row of the heap. The queues, as long as a link of any kind
    /// takes, lie past the rows, or in rows of their own where a memory may give a link its own
    /// (`wz_queues_parted`) ([`Self::lay_first_queue`], [`Self::lay_further_queues`]). A bound of none lays out nothing. Laid out once, at the open, the plan not settled.
    #[cfg(feature = "app-transport")]
    pub(crate) const fn lay_program_rows(&mut self, links: QueueRows) {
        #[cfg(wz_queues_parted)]
        let bytes = LentQueues::parted_bytes(links);
        #[cfg(not(wz_queues_parted))]
        let bytes = LentQueues::bytes(links);
        match (bytes, links.queue.most()) {
            (Some(0), _) => {}
            (Some(bytes), Some(most)) => {
                self.laid.places.program_links = ProgramLinks {
                    rows: self.held(links.rows),
                    bare: self.held(links.bare),
                    held_to: self.held(most),
                    rows_at: self.put(ArenaPart::ProgramLinkRows, 1, bytes),
                    ..ProgramLinks::NONE
                };
            }
            _ => self.refuse(ArenaRefused::TooLarge),
        }
    }

    /// Lay out the queue of the first of the links whose rows [`Self::lay_program_rows`] laid, right
    /// past the engine's rows: the session's own from its open whichever memory its block is of, so
    /// that link never finds a memory with none to give.
    #[cfg(wz_queues_parted)]
    pub(crate) const fn lay_first_queue(&mut self) {
        if let Some(QueueRows {
            rows: 1.., queue, ..
        }) = self.laid.places.program_links.links()
        {
            self.laid.places.program_links.first_at =
                self.put(ArenaPart::FirstLinkQueue, 1, LentQueues::row_bytes(queue));
        }
    }

    /// Lay out the queues of the links past the first, the arena's last rows: an open of a memory
    /// that gives each of them its own ([`ArenaMemory::link_queues`]) takes the arena's end off
    /// ([`Self::reserved_over`]), and every row before it stands.
    #[cfg(wz_queues_parted)]
    pub(crate) const fn lay_further_queues(&mut self) {
        let (links, bytes) = self.laid.places.program_links.further();
        if links > 0 {
            self.laid.places.program_links.further_at =
                self.put(ArenaPart::FurtherLinkQueues, links, bytes);
        }
    }

    /// Lay out the span of `bytes` the session's runtime is placed in
    /// (`SessionArena::runtime_place`): its state, its task table and its timer table lie in the
    /// arena, and the block the arena lies in is given back once the session and the runtime's last
    /// holder (a waker or a join handle kept past the session among them) have let
    /// go. Laid out once; a size of `0` adds none. The plan is laid out
    /// where it lies; a refused one is no plan to open by.
    pub fn holding_runtime(&mut self, bytes: usize) -> Result<(), ArenaRefused> {
        self.lay_runtime(bytes);
        self.settled()
    }

    /// The span of `Self::holding_runtime`, the plan not settled.
    pub(crate) const fn lay_runtime(&mut self, bytes: usize) {
        if bytes != 0 {
            self.put(ArenaPart::RuntimeState, 1, bytes);
        }
    }

    /// Lay out the table of the groups' rows where the arena lends it, a row of `bytes` for each
    /// group the plan counts (`group`): each row holds its group's joins, the transport, transmit
    /// state and cells each join places there, and the group's member table, for the session's life
    /// (`crate::engine::group::GroupRows`). A plan that counts no group lays none out. Laid out
    /// once, at the open, the plan not settled.
    #[cfg(feature = "group")]
    pub(crate) const fn lay_group_rows(&mut self, bytes: usize) {
        let groups = self.laid.transport.group_rows();
        if groups > 0 {
            self.laid.transport.group_rows_at = self.put(ArenaPart::GroupRows, groups, bytes);
        }
    }

    /// Lay out the rows of the ports the session listens on where the arena lends them, a row of
    /// `row_bytes` for each port the plan counts (`wz_runtime_coop::faces::ListenRows`): each
    /// holds its port for the session's life. A plan that counts no port lays none out. Laid out once, at the open, the plan not settled.
    #[cfg(feature = "listen")]
    pub(crate) const fn lay_port_rows(&mut self, row_bytes: usize) {
        let listens = self.laid.transport.port_rows();
        if listens > 0 {
            let bytes = self.sized(wz_runtime_coop::faces::lent_port_bytes(listens, row_bytes));
            self.laid.transport.port_rows_at = self.put(ArenaPart::PortRows, 1, bytes);
        }
    }

    /// Lay out the session's table of its faces, a span of one place of `bytes` for each place, the
    /// dial role's first (`engine::registry::FaceTable`): a place holds the face's row, its told
    /// column and the engine's record of the face, whose bytes the engine names, so the open lays
    /// the places out with its holds. Where faces come and go the open lends the places as one
    /// run, a set holding no row of its own beside its place. Laid out once, at the open, the plan
    /// not settled, for the `sets` of the shape's faces ([`places_of`]), before the rows
    /// the limits size: the open writes the first face's row, so it lies ahead of theirs. Right ahead
    /// of them lie the places of the faces' rooms, as many, each written as its face first takes it: a
    /// session of few faces keeps those few among the rows its open writes, and none for the faces the
    /// build alone admits.
    #[cfg(wz_face_spans)]
    pub(crate) const fn lay_face_rows(&mut self, sets: usize, bytes: usize) {
        let rooms = self.sized(room_places_bytes(sets));
        self.put(ArenaPart::RoomPlaces, 1, rooms);
        let place_bytes = self.sized(Arena::span(bytes));
        let at = self.put(ArenaPart::FaceRows, sets, place_bytes);
        self.laid.session.face_rows_at = (at, self.held(self.laid.laid_since(at)));
    }

    /// Lay out the receive buffers of `links` links of `link_bytes` each and the rings they send
    /// from. Laid out once, by [`Self::lay_out`].
    #[cfg(wz_links_lent)]
    const fn lay_link_buffers(&mut self, links: usize, link_bytes: usize) {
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
        let pool = self.laid.transport.rx_buffers.get();
        self.laid.transport.rx_at = self.put(ArenaPart::LinkReceiveBuffers, pool, buffer);
        self.put(ArenaPart::LinkReceiveHeads, pool, CELL_HEAD);
        // A ring for each link, which bounds the links that open: a link the table has none
        // left for is not opened. Each holds the batches its ring is built for.
        // Where among the pool's cells they lie, `TransportRows::tx_at` says.
        self.put_table(
            ArenaPart::LinkTransmitSlots,
            links,
            self.laid.transport.ring_bytes(),
        );
    }

    /// Leave a page's places, less one span, ahead of the rows laid next, to move them within
    /// ([`Self::place_on_pages`]).
    #[cfg(feature = "host-pages")]
    const fn lay_room(&mut self, room: ArenaPart) {
        self.put(room, 1, PAGE_ROOM);
    }

    /// Move the rows that a session's first link and its first declarations write to where each run of
    /// them lies in one page of the session's block, whose arena starts `arena_at` bytes into it,
    /// once every row is laid out: the links' buffers, to where the page holds the first record the
    /// link sends too (`TransportRows::front_in`), and the peers' pools ahead of them where the two meet
    /// ([`LaidPlan::pools_meet_links`]), and the engine's rows of `engine` bytes, the program's
    /// queues and the queries held past them, which meet `engine_end` into one. The ABI's places no open writes move so
    /// that the two of them that meet do on one page, as `places` says. Each moves back by less than the
    /// page its room leaves ([`ArenaPart::LinkBufferRoom`], [`ArenaPart::EngineRowRoom`],
    /// `ArenaPart::AbiPlaceRoom`), so a row laid out before them that grows moves none over a page's
    /// end.
    #[cfg(feature = "host-pages")]
    pub(crate) const fn place_on_pages(
        &mut self,
        arena_at: usize,
        engine: usize,
        engine_end: usize,
        #[cfg(feature = "advanced")] places: Option<PlacesMeet>,
    ) {
        if self.refused.is_some() {
            return;
        }
        let body_at = arena_at.saturating_add(self.laid.head as usize);
        #[cfg(feature = "advanced")]
        if let Some(meet) = places {
            let kept_at = self.laid.places.kept_places_at;
            let end = body_at.saturating_add(kept_at.offset());
            // The places end on their own size and move by whole spans.
            let back = back_to(end.saturating_add(meet.end), meet.before) & !(ARENA_ALIGN - 1);
            self.laid.places.kept_places_at = kept_at.ahead(back);
        }
        #[cfg(wz_links_lent)]
        {
            let meet = self.laid.pools_meet_links();
            let rows = &mut self.laid.transport;
            let back = rows.back(body_at.saturating_add(rows.rx_at.offset()), meet);
            rows.rx_at = rows.rx_at.ahead(back);
            #[cfg(wz_peer_pools)]
            if meet {
                let (pools, bytes) = self.laid.session.pools_at;
                self.laid.session.pools_at = (pools.ahead(back), bytes);
            }
        }
        let places = &mut self.laid.places;
        let at = places.engine_rows_at;
        let end = body_at.saturating_add(at.offset()).saturating_add(engine);
        let back = back_to(end, engine_end);
        places.engine_rows_at = at.ahead(back);
        #[cfg(wz_queues_parted)]
        {
            let queues = &mut places.program_links;
            queues.first_at = queues.first_at.ahead(back);
            queues.further_at = queues.further_at.ahead(back);
        }
    }

    /// Lay out the place of `bytes` the admission of a session that listens lies in, which the
    /// session's state owns and its links' leases reach by handles that count nothing: the
    /// admission takes nothing of the heap. Its rows are [`Self::lay_admission_rows`]'s.
    /// Laid out once, at the open, the plan not settled: a refusal is kept for `Self::settled`.
    #[cfg(feature = "link-admission")]
    pub(crate) const fn lay_admission(&mut self, bytes: usize) {
        self.laid.places.admission_at = self.put(ArenaPart::LinkAdmissionState, 1, bytes);
    }

    /// Lay out the rows of the link admission, one for each of the `links` the session may hold at
    /// once ([`PlanShape::links`]), among the rows of the body the open writes: the first link of a
    /// session writes its row as it opens. Laid out once, as [`Self::lay_admission`] is.
    #[cfg(feature = "link-admission")]
    pub(crate) const fn lay_admission_rows(&mut self, links: usize) {
        self.laid.places.admission_rows_at = self.put(
            ArenaPart::LinkAdmissionRows,
            links,
            wz_session_core::link_admission::LinkBook::row_bytes(),
        );
    }

    /// Lay out a place of `bytes`, a face's claim, for each of the plan's `sets` of face tables
    /// ([`claim_rows`]), where a read that leads a pass holds what it claims: the claims take
    /// nothing of the heap. Laid out once, at the open, the plan not settled: a refusal is kept for
    /// `Self::settled`.
    #[cfg(wz_leaders)]
    pub(crate) const fn lay_claims(&mut self, sets: usize, bytes: usize) {
        self.laid.places.claims_at = self.put(ArenaPart::FaceClaims, claim_rows(sets), bytes);
    }

    /// Lay out the `bytes` of the rows of the engine's own tables (`engine::table_rows`), a constant
    /// of the build, among what the open does not write. Laid out once, at the open, the plan not
    /// settled: a refusal is kept for `Self::settled`.
    #[cfg(wz_rows_apart)]
    pub(crate) const fn lay_engine_rows(&mut self, bytes: usize) {
        self.lay_room(ArenaPart::EngineRowRoom);
        self.laid.places.engine_rows_at = self.put(ArenaPart::EngineRows, 1, bytes);
    }

    /// Lay out the `bytes` of the rows of the queries held, a constant of the build, taken from
    /// their first: past the engine's rows and the first program link's queue
    /// ([`Self::lay_first_queue`]), so that the first query held is written on the page those meet in,
    /// which the open writes, where the queue leaves it a place. Laid out once, at the open, the plan
    /// not settled: a refusal is kept for `Self::settled`.
    #[cfg(all(feature = "queryable", wz_rows_apart))]
    pub(crate) const fn lay_held_rows(&mut self, bytes: usize) {
        self.put(ArenaPart::HeldQueries, 1, bytes);
    }

    /// Lay out the cell of `bytes` the session's entropy source lies in, which every link of the
    /// session draws from by a handle that counts it: the image holds it, so the open takes
    /// nothing of the heap for it. A source of no cell (`bytes` 0: one of no bytes whose drop does
    /// nothing, as zenoh-pico's) has no row. Laid out once, at the open, the plan not settled: a
    /// refusal is kept for `Self::settled`.
    pub(crate) const fn lay_entropy(&mut self, bytes: usize) {
        if bytes > 0 {
            self.laid.places.entropy_at = self.put(ArenaPart::EntropyCell, 1, bytes);
        }
    }

    /// Lay out the place of `bytes` of the one wake the session's links park on, on an arena's
    /// alignment, which holds the wake's (`links_wake_bytes` in the engine), and which the links
    /// and every waker the program keeps of it hold a count of: the image holds it, so the open
    /// takes nothing of the heap for it. Links that make no wake (`bytes` 0) have no row. Laid out
    /// once, at the open, the plan not settled: a refusal is kept for `Self::settled`.
    #[cfg(feature = "app-transport")]
    pub(crate) const fn lay_links_wake(&mut self, bytes: usize) {
        if bytes > 0 {
            self.laid.places.links_wake =
                (self.put(ArenaPart::LinksWake, 1, bytes), self.held(bytes));
        }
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

/// [`lent`] with the build's value a value. Read where it is asked: it is a comparison, which an
/// open makes for each limit it lays its tables by, and a call of it cost more than it.
#[inline(always)]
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

/// The limit `limit` as the plan's walk and a report each ask for it: `value`, the session's, and
/// `CEILING`, the build's, a const of the caller's as every ceiling of storage is ([`lent`]).
const fn under<const CEILING: usize>(
    limit: ArenaLimit,
    value: Quota,
) -> (ArenaLimit, Quota, usize) {
    (limit, value, CEILING)
}

/// Whether a session's links share a pool of receive buffers, as a build that listens lends them
/// (`RX_POOL_BUFFERS`), rather than each link holding a buffer of its own. Each link's transmit
/// ring is its own in every form.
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
    /// The reassembly buffers of the session's table: every chain its links claim at once.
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
    let limits = LaidLimits::of(limits);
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

/// The buffers of the chain table a report reads for `claimed` chains under `limits`, as the plan
/// lays them out: the table [`chain_table`] answers, a value over the build's refused under its own
/// name and a claim past the address space refused, the table never falling short of it.
const fn reassembly_pool(
    claimed: Option<usize>,
    limits: LaidLimits<'_>,
) -> Result<usize, ArenaRefused> {
    let (limit, value, ceiling) = reassembly_chains_limit(limits);
    let stated = tried!(lent_under(limit, value, ceiling));
    match chain_table(stated, claimed) {
        Some(table) => Ok(table),
        None => Err(ArenaRefused::TooLarge),
    }
}

/// The limit the session's chains are lent under, the session's value of it and the build's, which
/// a session lowers and never raises.
const fn reassembly_chains_limit(limits: LaidLimits<'_>) -> (ArenaLimit, Quota, usize) {
    under::<{ caps::REASSEMBLY_CHAINS }>(ArenaLimit::ReassemblyChains, limits.reassembly_chains())
}

/// The chain buffers of a session whose links and groups claim `claimed` at once
/// ([`chains_claimed`]), `None` past the address space. The table is every claim, so a link that
/// rejoins in its own buffers takes one for each channel at a message's first fragment and
/// never finds the table empty, as zenoh-pico allocates a peer's buffer at that fragment and fails
/// only where the allocator does (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
/// `*dbuf = _z_wbuf_make(Z_FRAG_MAX_SIZE, false);`); the faces of a session read at once each
/// rejoin a message whatever their number. The session's `REASSEMBLY_CHAINS` (`stated`) is the
/// part of the table a session whose faces rejoin in Routers shares among them.
#[cfg(not(feature = "grow-with-peers"))]
const fn chain_table(stated: usize, claimed: Option<usize>) -> Option<usize> {
    let _ = stated;
    claimed
}

/// The chain count of a session whose chains grow: the allocator gives each chain its buffer and no
/// table is laid out, so the count is the session's `REASSEMBLY_CHAINS` (`stated`), up to what its
/// links claim where they claim a bound, which bounds what one face holds open at once.
#[cfg(feature = "grow-with-peers")]
const fn chain_table(stated: usize, claimed: Option<usize>) -> Option<usize> {
    Some(match claimed {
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
    // A build without groups refuses a config's joins by name at its open, so they claim nothing
    // and the plan still lays out for the refusal to be made there.
    #[cfg(not(feature = "group"))]
    let by_groups = {
        let _ = groups;
        Some(0)
    };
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
const fn receive_buffers(links: usize, limits: LaidLimits<'_>) -> Result<usize, ArenaRefused> {
    if LINKS_SHARE_POOLS {
        let (limit, value, ceiling) = rx_pool_limit(limits);
        Ok(least(tried!(lent_under(limit, value, ceiling)), links))
    } else {
        Ok(links)
    }
}

/// The limit the links' shared pool of receive buffers is lent under ([`receive_buffers`]), the
/// session's value of it and the build's.
const fn rx_pool_limit(limits: LaidLimits<'_>) -> (ArenaLimit, Quota, usize) {
    under::<{ caps::RX_POOL_BUFFERS }>(
        ArenaLimit::RxPoolBuffers,
        Quota::at_most(limits.rx_pool_buffers()),
    )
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
    limits: LaidLimits<'_>,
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

/// The most bytes one datagram of a group carries, over every transport the build joins groups on:
/// UDP's link MTU, or what a raw Ethernet frame carries, which is more.
#[cfg(feature = "group")]
pub(crate) const GROUP_DATAGRAM: usize = {
    #[cfg(feature = "raweth")]
    let most_of_all = wz_session_core::raweth_link::TAGGED_FRAME_BUDGET as usize;
    #[cfg(not(feature = "raweth"))]
    let most_of_all = UDP_LINK_MTU;
    most_of_all
};

/// The length of each transmit slot of the link a group of a session sends through, whose groups'
/// largest batch is `group_batch`: as much of it as one datagram holds.
#[cfg(feature = "group")]
const fn group_slot(group_batch: usize) -> usize {
    least(group_batch, GROUP_DATAGRAM)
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

/// The most bytes one handshake message of a session of `asks` takes: the build's own with the
/// authentication extension of the methods its config states, counted from its credentials.
#[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
fn handshake_of(asks: &OpenAsks) -> usize {
    let chains = wz_session_core::handshake_bound::AuthChains::NONE;
    #[cfg(feature = "auth-usrpwd")]
    let chains = asks
        .usrpwd
        .as_ref()
        .map_or(chains, |usrpwd| chains.and(usrpwd.handshake_chains()));
    #[cfg(feature = "auth-pubkey")]
    let chains = asks
        .pubkey
        .as_ref()
        .map_or(chains, |pubkey| chains.and(pubkey.handshake_chains()));
    chains.widest_message()
}

/// The bytes of blocks of the key arena every keyed row of a session of `limits` keeps its key in
/// (`KEY_ARENA_BYTES`). The plan's walk judges the limit where it lays the plan out
/// (`key_bytes_limit`), and the open takes them past its arena, no row of the plan
/// (`registry::placed::AfterArena`); the tests read the answer here, which a build without `std`
/// has none of.
#[cfg(all(test, feature = "std"))]
pub(crate) const fn key_bytes(limits: &SessionLimits) -> Result<usize, ArenaRefused> {
    let (limit, value, ceiling) = key_bytes_limit(LaidLimits::of(limits));
    lent_under(limit, value, ceiling)
}

/// The limit the session's key blocks are lent under, the session's value of it and the build's.
const fn key_bytes_limit(limits: LaidLimits<'_>) -> (ArenaLimit, Quota, usize) {
    under::<{ caps::KEY_ARENA_BYTES }>(
        ArenaLimit::KeyArenaBytes,
        Quota::at_most(limits.key_arena_bytes()),
    )
}

/// The limit the queries a session holds for its queryables' callbacks at once are lent under
/// (`MAX_PENDING_FINALS`), the session's value of it and the build's: the rows of the Finals held
/// and of the requests a dispatch refused for want of one. A build without `queryable` holds none.
#[cfg(feature = "queryable")]
const fn held_queries_limit(limits: LaidLimits<'_>) -> (ArenaLimit, Quota, usize) {
    under::<{ caps::MAX_PENDING_FINALS }>(ArenaLimit::MaxPendingFinals, limits.max_pending_finals())
}

/// The limit the replies the gets that consolidate hold to their Finals at once, of every get of
/// the session, are lent under (`MAX_PENDING_REPLIES`), the session's value of it and the build's.
#[cfg(feature = "query")]
const fn held_replies_limit(limits: LaidLimits<'_>) -> (ArenaLimit, Quota, usize) {
    under::<{ caps::MAX_PENDING_REPLIES }>(
        ArenaLimit::MaxPendingReplies,
        limits.max_pending_replies(),
    )
}

/// The rows [`lent_under`] gives `asked`, none where it refuses it: for a count made beside the
/// walk that refuses the open under the same limit where it lays the plan out, so nothing is lent
/// by the count.
#[cfg(any(feature = "query", feature = "queryable"))]
const fn none_where_refused(asked: (ArenaLimit, Quota, usize)) -> usize {
    let (limit, value, ceiling) = asked;
    match lent_under(limit, value, ceiling) {
        Ok(rows) => rows,
        Err(_) => 0,
    }
}

/// What a session's limits count of its own declarations: once for the plan that lays the ABI's
/// places out by it and the lend that makes the tables by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CountedRows {
    /// The rows of the session's one table set.
    pub(crate) tables: TableRows,
    /// What counts the ABI's places ([`PlaceRow::count`]).
    pub(crate) kinds: KindRows,
    /// How many queries the session holds for its queryables' callbacks at once.
    #[cfg(feature = "queryable")]
    pub(crate) held_queries: usize,
}

impl CountedRows {
    /// The rows of a session of the build's limits.
    pub(crate) const BUILD: Result<Self, ArenaRefused> = Self::of(LaidLimits::BUILD);

    /// No row of any kind.
    const NONE: Self = {
        let rows = EntityRows {
            kinds: [0; ENTITY_KINDS],
            keyexprs: 0,
            history_queryables: 0,
        };
        Self {
            tables: rows.table_rows(0),
            kinds: rows.kind_rows(),
            #[cfg(feature = "queryable")]
            held_queries: 0,
        }
    };

    /// The rows `limits` count, refused where a limit of the session's entities is over the
    /// build's value ([`entity_rows`]).
    pub(crate) const fn of(limits: LaidLimits<'_>) -> Result<Self, ArenaRefused> {
        let rows = tried!(EntityRows::counted(limits));
        #[cfg(feature = "query")]
        let held_replies = none_where_refused(held_replies_limit(limits));
        #[cfg(not(feature = "query"))]
        let held_replies = 0;
        Ok(Self {
            tables: rows.table_rows(held_replies),
            kinds: rows.kind_rows(),
            #[cfg(feature = "queryable")]
            held_queries: none_where_refused(held_queries_limit(limits)),
        })
    }

    /// The rows of a session that opens by a region under `limits`: the build's, a constant, where
    /// no session of the build holds other limits ([`SessionLimits::OF_BUILD`]), and counted into
    /// `place` elsewhere.
    #[cfg(not(feature = "runtime-plan"))]
    #[inline(always)]
    pub(crate) fn by_region<'p>(
        limits: &SessionLimits,
        place: &'p mut core::mem::MaybeUninit<Result<Self, ArenaRefused>>,
    ) -> Result<LentCounts<'p>, ArenaRefused> {
        if SessionLimits::OF_BUILD {
            return Ok(LentCounts::BUILD);
        }
        Self::lent(place.write(Self::of(LaidLimits::of(limits))))
    }

    /// What an open lends its tables by of the rows it `counted`, or what they were refused under.
    pub(crate) fn lent(
        counted: &Result<Self, ArenaRefused>,
    ) -> Result<LentCounts<'_>, ArenaRefused> {
        match counted {
            Ok(rows) => Ok(LentCounts {
                tables: &rows.tables,
                kinds: &rows.kinds,
                #[cfg(feature = "queryable")]
                held_queries: rows.held_queries,
            }),
            Err(refused) => Err(*refused),
        }
    }
}

/// The [`CountedRows`] an open lends its tables by, each part by itself: of the build's, constants,
/// an image holds the parts a lend keeps the address of and no other.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LentCounts<'p> {
    /// [`CountedRows::tables`].
    pub(crate) tables: &'p TableRows,
    /// [`CountedRows::kinds`].
    pub(crate) kinds: &'p KindRows,
    /// [`CountedRows::held_queries`].
    #[cfg(feature = "queryable")]
    pub(crate) held_queries: usize,
}

impl LentCounts<'static> {
    /// The rows of a session of the build's limits, which no limit of the build refuses.
    pub(crate) const BUILD: Self = {
        assert!(
            CountedRows::BUILD.is_ok(),
            "the build's limits are under the build's own bounds"
        );
        const ROWS: CountedRows = match CountedRows::BUILD {
            Ok(rows) => rows,
            // Never read: the assertion stops the build that would read it.
            Err(_) => CountedRows::NONE,
        };
        const TABLES: TableRows = ROWS.tables;
        const KINDS: KindRows = ROWS.kinds;
        Self {
            tables: &TABLES,
            kinds: &KINDS,
            #[cfg(feature = "queryable")]
            held_queries: ROWS.held_queries,
        }
    };
}

/// The rows of the one table set of a session of `limits` ([`CountedRows::tables`]), for the
/// tests, which are a host's.
#[cfg(all(test, feature = "std"))]
pub(crate) fn table_rows(limits: &SessionLimits) -> Result<TableRows, ArenaRefused> {
    CountedRows::of(LaidLimits::of(limits)).map(|rows| rows.tables)
}

/// The rows of each table of the engine's record of the session's declarations, under `limits`.
pub const fn entity_rows(limits: &SessionLimits) -> Result<EntityRows, ArenaRefused> {
    EntityRows::counted(LaidLimits::of(limits))
}

impl EntityRows {
    /// The rows `limits` count of each table, refused at the first limit over the build's value.
    const fn counted(limits: LaidLimits<'_>) -> Result<Self, ArenaRefused> {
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
        // As many as the session's table of pending gets holds rows: a get the ABI holds
        // pending, a query or a liveliness snapshot, takes one row of it.
        let pending_gets = if build_keeps(EntityKind::PendingGet) {
            tried!(lent::<{ caps::MAX_PENDING_QUERIES }>(
                ArenaLimit::MaxPendingQueries,
                limits.max_pending_queries(),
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

    /// The rows of the session's one table set, `held_replies` of them the replies its gets hold
    /// back: those of the kinds moved onto it, none of the others.
    const fn table_rows(&self, held_replies: usize) -> TableRows {
        // Each get the ABI holds pending, a query's or a liveliness snapshot's, is a row of the
        // tables' gets, and the replies the gets hold back
        // rows of the tables' held replies.
        TableRows {
            keyexprs: self.keyexprs,
            subscribers: self.of_kind(EntityKind::Subscriber),
            queryables: self.of_kind(EntityKind::Queryable),
            history_queryables: self.history_queryables,
            tokens: self.of_kind(EntityKind::Token),
            liveliness_subscribers: self.of_kind(EntityKind::LivelinessSubscriber),
            publishers: self.of_kind(EntityKind::Publisher),
            queriers: self.of_kind(EntityKind::Querier),
            matching_listeners: self.of_kind(EntityKind::MatchingListener),
            key_listeners: self.key_listeners(),
            pending_gets: self.of_kind(EntityKind::PendingGet),
            held_replies,
        }
    }

    /// What counts the ABI's places ([`PlaceRow::count`]): the rows of each kind of the session's
    /// entities, and, in a build with the advanced plane, the bytes of the arena its advanced
    /// publishers' caches always have to keep their samples in (`ADVANCED_CACHE_BYTES` in whole
    /// granules). What an advanced subscriber holds back lies in its own place, whose bytes the caches
    /// borrow while no subscriber is there.
    const fn kind_rows(&self) -> KindRows {
        let rows = KindRows::new(self.kinds);
        #[cfg(feature = "advanced")]
        let rows = rows.holding_cache(wz_session_core::cache_arena::table_bytes(
            caps::ADVANCED_CACHE_BYTES,
        ));
        rows
    }
}

/// The rows of each kind of what the peers of a session of `faces` faces write, under `limits`.
///
/// A session lends a pool of each kind its faces share, a session of one face among them: the
/// session's value of the kind's limit under the build's, and no more than the faces could hold
/// together, each at the bound of one peer the session resolved, and `groups` of them, the faces
/// of groups whose members' keyexprs are each their own, at `GROUP_FACE_ALIASES` aliases where
/// that is more.
///
/// A pool names its rows by `u16`, so a count past [`MAX_POOL_ROWS`] refuses the open by the limit
/// that set it. Refused too when a limit is over the build's value.
const fn pool_rows(
    limits: LaidLimits<'_>,
    faces: usize,
    groups: usize,
) -> Result<PeerPoolRows, ArenaRefused> {
    if !SHARES_ROWS {
        // A build whose faces keep what their peers write inline lends no pool and no span.
        return Ok(NO_POOL_ROWS);
    }
    let (aliases, shared_aliases) = tried!(alias_rows(
        faces,
        groups,
        tried!(limit_rows::<{ caps::MAX_PEER_KEYEXPR_ALIASES }>(
            ALIAS_LIMITS.face,
            limits.max_peer_keyexpr_aliases(),
        )),
        tried!(limit_rows::<{ caps::SESSION_MAX_PEER_KEYEXPR_ALIASES }>(
            ALIAS_LIMITS.session,
            limits.session_max_peer_keyexpr_aliases(),
        )),
    ));
    let (remote_decls, shared_decls) = tried!(decl_rows(
        faces,
        rows_of_a_peer(
            tried!(limit_rows::<{ caps::MAX_REMOTE_DECLS }>(
                DECL_LIMITS.face,
                limits.max_remote_decls()
            )),
            caps::INLINE_REMOTE_DECLS,
        ),
        tried!(limit_rows::<{ caps::SESSION_MAX_REMOTE_DECLS }>(
            DECL_LIMITS.session,
            limits.session_max_remote_decls(),
        )),
    ));
    let (interests, shared_interests) = tried!(kept_and_shared(
        1,
        faces,
        rows_of_a_peer(
            tried!(limit_rows::<{ caps::MAX_INBOUND_SUB_INTERESTS }>(
                INTEREST_LIMITS.face,
                limits.max_inbound_sub_interests(),
            )),
            caps::INLINE_SUB_INTERESTS,
        ),
        tried!(limit_rows::<{ caps::SESSION_MAX_INBOUND_SUB_INTERESTS }>(
            INTEREST_LIMITS.session,
            limits.session_max_inbound_sub_interests(),
        )),
    ));
    Ok(PeerPoolRows {
        aliases,
        shared_aliases,
        remote_decls,
        shared_decls,
        interests,
        shared_interests,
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
/// `GroupDeclarations::keeps_members_keyexprs`), where one peer's bound is not more:
/// `KEPT_MEMBER_KEYEXPRS` for each of the [`GROUP_MEMBERS`] members, shared by all of them. The face
/// of any other group holds one peer's.
#[cfg(feature = "multicast-declarations")]
pub(crate) const GROUP_FACE_ALIASES: usize =
    GROUP_MEMBERS.saturating_mul(caps::KEPT_MEMBER_KEYEXPRS);

/// The aliases `faces` faces hold together at most, `face` each, `groups` of them a group's
/// `GROUP_FACE_ALIASES` where that is more.
pub(crate) const fn faces_aliases(faces: usize, groups: usize, face: usize) -> usize {
    #[cfg(feature = "multicast-declarations")]
    {
        let group = if face > GROUP_FACE_ALIASES {
            face
        } else {
            GROUP_FACE_ALIASES
        };
        face.saturating_mul(faces.saturating_sub(groups))
            .saturating_add(group.saturating_mul(groups))
    }
    #[cfg(not(feature = "multicast-declarations"))]
    {
        let _ = groups;
        face.saturating_mul(faces)
    }
}

/// The rows of one kind a session's block lays out by the bound of one peer, `face` as the open
/// resolved it: all of them where the block is the host's pages, of which an untouched row is an
/// address, and no more than the `inline` a table that lies in its face holds where each byte of the
/// block is memory from the open on (a static block, a heap's).
const fn rows_of_a_peer(face: (ArenaLimit, usize), inline: usize) -> (ArenaLimit, usize) {
    if cfg!(feature = "host-pages") {
        face
    } else {
        (face.0, fewer(face.1, inline))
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

/// How many faces' bounds of one kind the faces of a session share at most past the rows kept for
/// each: a session of many faces reserves no more past the kept rows than one of a few, and one
/// that raises a face's bound raises what its faces share with it.
const SHARED_FACES: usize = 4;

/// The rows of what the peers of a session of `faces` faces declare, the three kinds of them in one
/// pool ([`kept_and_shared`]).
pub(crate) const fn decl_rows(
    faces: usize,
    face: (ArenaLimit, usize),
    session: (ArenaLimit, usize),
) -> Result<(usize, usize), ArenaRefused> {
    let of_one = PeerPoolRows {
        remote_decls: 1,
        ..NO_POOL_ROWS
    };
    kept_and_shared(of_one.decl_rows(), faces, face, session)
}

/// The rows of a pool of `kinds` kinds of what the peers of a session of `faces` faces write: those
/// kept of each kind, [`OWN_ROWS`] a face or the bound of one where that is less, and those any face
/// takes past them, none so many that the others are left without
/// ([`wz_session_core::row_pool`]). The face of a session of one may then hold its bound of a kind,
/// and the faces of a session of any number [`SHARED_FACES`] such bounds past what each was kept,
/// which no other takes; no kind holds more than the session's limit, nor the pool more rows than it
/// names. Refused as [`kind_rows`] is, and past the rows the one pool of the kinds holds.
pub(crate) const fn kept_and_shared(
    kinds: usize,
    faces: usize,
    face: (ArenaLimit, usize),
    session: (ArenaLimit, usize),
) -> Result<(usize, usize), ArenaRefused> {
    let own = fewer(face.1, OWN_ROWS);
    let kept = tried!(kind_rows(faces, (face.0, own), session));
    let every_kind = kept.saturating_mul(kinds);
    tried!(rows_within(
        every_kind,
        faces,
        face,
        (session.0, usize::MAX)
    ));
    let past = face.1.saturating_sub(own).saturating_mul(faces);
    let bounds = face.1.saturating_mul(SHARED_FACES);
    let under_session = session.1.saturating_sub(kept);
    let in_pool = MAX_POOL_ROWS.saturating_sub(every_kind);
    Ok((
        kept,
        fewer(fewer(past, bounds), fewer(under_session, in_pool)),
    ))
}

/// The rows of the aliases the peers of a session of `faces` faces declare, `groups` of them a
/// group's ([`faces_aliases`]): those kept, [`OWN_ROWS`] a face or the bound of one where that is
/// less, and those any face takes past them. A face alone may then hold its bound, and the faces
/// together theirs, the session's limit or what a pool names, whichever is the least. Refused as
/// [`kind_rows`] is.
pub(crate) const fn alias_rows(
    faces: usize,
    groups: usize,
    face: (ArenaLimit, usize),
    session: (ArenaLimit, usize),
) -> Result<(usize, usize), ArenaRefused> {
    let own = fewer(face.1, OWN_ROWS);
    let kept = tried!(kind_rows(faces, (face.0, own), session));
    let most = fewer(session.1, MAX_POOL_ROWS);
    let past = fewer(faces_aliases(faces, groups, face.1), most).saturating_sub(kept);
    Ok((kept, past))
}

/// The fewer of two counts of rows.
const fn fewer(one: usize, other: usize) -> usize {
    if one < other {
        one
    } else {
        other
    }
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

/// The limit a reply's payload is held to in a build with `queryable` (`MAX_REPLY_PAYLOAD_BYTES`),
/// the session's value of it and the build's: no row of a face's, a value over the build's refusing
/// the open by its name.
#[cfg(feature = "queryable")]
const fn reply_payload_limit(limits: LaidLimits<'_>) -> (ArenaLimit, Quota, usize) {
    under::<{ caps::MAX_REPLY_PAYLOAD_BYTES }>(
        ArenaLimit::MaxReplyPayloadBytes,
        limits.max_reply_payload_bytes(),
    )
}

/// The faces besides the dial role's that `limits` admit: the session's `MAX_FACES`, under the
/// build's. What an ABI states as [`CoopConfig::max_faces`] for a session that takes faces besides
/// its dial, which [`ArenaPlan::of`] holds the config to. Refused when the session's value is over
/// the build's. None in a build that takes no face beside its dial role's (`TAKES_FACES`),
/// whatever the session's value: such a session holds its dial role's face alone, so a config that
/// states one more is refused by the limit's name rather than lent places no face can take.
pub const fn admitted_faces(limits: &SessionLimits) -> Result<usize, ArenaRefused> {
    faces_admitted(LaidLimits::of(limits))
}

/// [`admitted_faces`] as a plan reads the limits.
const fn faces_admitted(limits: LaidLimits<'_>) -> Result<usize, ArenaRefused> {
    if !TAKES_FACES {
        return Ok(0);
    }
    lent::<{ caps::MAX_FACES }>(ArenaLimit::MaxFaces, limits.max_faces())
}

/// Whether the build takes faces beside its dial role's: the links a listener accepts and the
/// faces it attaches (`listen`), and the groups it joins (`group`). A build of neither holds
/// its dial role's face alone, in a table of one place (`wz_runtime_coop::faces::OneRow`).
pub(crate) const TAKES_FACES: bool = cfg!(any(feature = "listen", feature = "group"));

/// The most chains one face's stage holds open at once over a table that lends `pool` buffers:
/// the pool, up to the chains of a link's own buffers (`PEER_CHANNELS`) or of a Router's slots, which
/// its staging bounds them at, so one face never holds the whole of a pool larger than that. A
/// Routers' pool is one more than its slots by default, for the rejoined message a face's read keeps out of the
/// pool while it reads it where it lies (`SESSION_CHAIN_BUFFERS` of
/// `wz_runtime_coop::reassembly_rx`); a pool a session lowers bounds the chains themselves, so a
/// session that states one rejoins one chain at a time.
#[cfg(any(not(feature = "grow-with-peers"), feature = "reassembly-router"))]
const fn face_chains(pool: usize) -> usize {
    least(pool, PEER_CHANNELS)
}

/// The inbound links in their handshake at once that `limits` admit: the session's
/// `MAX_ACCEPT_PENDING`, under the build's. What an ABI states as
/// [`CoopConfig::accept_pending`], which [`ArenaPlan::of`] holds the config of a session that
/// listens to. Refused when the session's value is over the build's.
pub const fn admitted_handshakes(limits: &SessionLimits) -> Result<usize, ArenaRefused> {
    handshakes_admitted(LaidLimits::of(limits))
}

/// [`admitted_handshakes`] as a plan reads the limits.
const fn handshakes_admitted(limits: LaidLimits<'_>) -> Result<usize, ArenaRefused> {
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

/// Whether a session gives its dial role's face a link, by its counts: the endpoints it dials,
/// those it listens on and the groups it joins. It does when it lists an endpoint to dial, and
/// when it lists none and has neither a port to listen on nor a group to join, whose open then
/// fails for want of an endpoint (`Session::open_links`, which asks this of its endpoint texts).
/// A session that only listens or only joins groups never dials from that face: a face it
/// attaches later is one of `max_faces`.
pub(crate) const fn dials_of(endpoints: usize, listens: usize, groups: usize) -> bool {
    !(endpoints == 0 && (listens > 0 || groups > 0))
}

/// The most faces a session's plan counts ([`PlanShape::faces`]), and so the most sets of face tables
/// its arena lends: the dial role's, each face the build admits besides it (`MAX_FACES`, none in a
/// build that takes no face beside its dial role's, [`TAKES_FACES`], as [`admitted_faces`]
/// admits none there), and in a build that joins groups one for each group it counts
/// (`GROUP_FACES`). A session of groups alone counts no dial face but is lent the set of the place
/// before its groups' ([`places_of`]), so the bound is the same. Every set of faces a session keeps
/// is as wide as this bound ([`FACE_SLOT_WORDS`]), so a build that holds its dial role's face alone
/// keeps one word a set whatever its `MAX_FACES`.
pub(crate) const MAX_FACE_SETS: usize =
    1 + if TAKES_FACES { caps::MAX_FACES } else { 0 } + GROUP_FACES;

// A row on a key's list names the place of the face whose peer declared it.
#[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
const _: () = assert!(
    MAX_FACE_SETS <= wz_session_core::key_arena::MOST_FACES,
    "MAX_FACES and MAX_SESSION_GROUPS count more faces than a declaration's row names"
);

/// The places a session's table of faces has for `faces` faces ([`PlanShape::faces`]), `groups` of
/// them its groups': one for each. The groups lie past the first place
/// (`engine::group::FIRST_GROUP_PLACE`), so a session of groups alone has one more, which no face
/// takes.
pub(crate) const fn places_of(faces: usize, groups: usize) -> usize {
    let groups = group_rows(groups);
    if faces > groups {
        faces
    } else {
        groups.saturating_add(1)
    }
}

/// The places of the faces' claims for a plan of `face_sets` sets: one at least, and at most the
/// build's [`MAX_FACE_SETS`].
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
/// most ([`MAX_FACE_SETS`]). Stated in every build, so that no list of the builds that hold such a
/// set is kept beside the sets: the assertion below reads it in one that holds none.
pub(crate) const FACE_SLOT_WORDS: usize = MAX_FACE_SETS.div_ceil(u64::BITS as usize);

/// Every place has its bit.
const _: () = assert!(MAX_FACE_SETS <= FACE_SLOT_WORDS * u64::BITS as usize);

/// And its bit in each row of the session's tables, where they keep what each face was told.
#[cfg(not(wz_told_at_once))]
const _: () = assert!(MAX_FACE_SETS <= wz_session_core::session_tables::told::ROW_FACES);

/// The faces a droppable publish that found the session held was dropped on.
#[cfg(wz_face_sets)]
pub(crate) type DroppedOn = wz_session_core::handed::FaceSlots<FACE_SLOT_WORDS>;

/// The publishes a session keeps for the faces they were not dropped on, lent from its arena.
#[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
pub(crate) type HandedTable = wz_session_core::handed::HandedLegs<FACE_SLOT_WORDS, LinkCellFlag>;

/// One publish a session keeps for its other faces, in a row its arena lends.
#[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
pub(crate) type Handed = wz_session_core::handed::HandedLeg<FACE_SLOT_WORDS, LinkCellFlag>;

/// The members each group of a session holds, a row of its member table each: all of
/// `MAX_GROUP_MEMBERS` where the rows lie in the host's pages, of which an untouched row is an address,
/// and what a table that is memory from the open on holds elsewhere
/// (`caps::INLINE_GROUP_MEMBERS`).
#[cfg(any(feature = "group", feature = "link-settings"))]
pub(crate) const GROUP_MEMBERS: usize = MADE_MEMBERS
    .saturating_add(<crate::PeerGrowth as wz_session_core::table_growth::TableGrowth>::SPARE);

/// The rows of a group's member table made with it: none where each is made as a member takes it.
#[cfg(any(feature = "group", feature = "link-settings"))]
pub(crate) const MADE_MEMBERS: usize =
    if <crate::PeerGrowth as wz_session_core::table_growth::TableGrowth>::SPARE != 0 {
        0
    } else {
        caps::INLINE_GROUP_MEMBERS
    };

// A group of no row would turn every node away.
#[cfg(any(feature = "group", feature = "link-settings"))]
const _: () = assert!(GROUP_MEMBERS > 0, "MAX_GROUP_MEMBERS is at least 1");

/// The groups a session's plan counts at most: none in a build that joins no group; one, the
/// session's transport, in a build whose session holds one group or its links, as zenoh-pico's
/// holds one transport (docs/design/multicast-one-transport.md); and as many as its task cells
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

/// The ports a session `config` opens over its links: each endpoint it listens on and each group
/// it joins, each a row of a stack that keeps one for each (`SessionLinks::count_rows`).
#[cfg(feature = "app-transport")]
pub fn ports_of(config: &CoopConfig) -> usize {
    config.listen.count.saturating_add(config.groups)
}

/// The rows a session's gossip is lent where it is held in rows (`wz_gossip_rows`): its node rows,
/// its face rows and the bytes of the span it owes in, beside the ring of what it heard, which is of
/// one size ([`wz_router_core::heard_again::HEARD`]). All zero for a session that does not
/// gossip.
#[cfg(wz_gossip_rows)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GossipRowCounts<N = usize> {
    /// The node rows, the session's own among them.
    pub nodes: N,
    /// The face rows.
    pub faces: N,
    /// The bytes of the span it owes in.
    pub owed_bytes: N,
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
/// ([`ArenaPlan::planned`]). `N` is what a number of it is counted in: a region keeps its shape in
/// the plan's own counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanShape<N = usize> {
    /// The endpoints the session dials (at most `MAX_STATIC_CONNECT`).
    pub dials: N,
    /// The endpoints it listens on (at most `MAX_ADMIN_LOCATORS`).
    pub listens: N,
    /// How many of those are `udp/` ones, each a udp port the stack binds, which read into the
    /// datagram slots the arena lends (`UDP_PORT_SLOTS`): a session that listens on `tcp/` alone
    /// binds no port and is lent none. Only a build with the udp listener (`udp-listen`) binds
    /// one.
    #[cfg(feature = "udp-listen")]
    pub udp_listens: N,
    /// The multicast groups it joins.
    pub groups: N,
    /// How many of those keep the keyexprs their members declare
    /// (`GroupDeclarations::keeps_members_keyexprs`), whose faces each take `GROUP_FACE_ALIASES`
    /// rows of the session's alias pool; the face of any other takes one peer's.
    #[cfg(feature = "multicast-declarations")]
    pub member_keyexprs: N,
    /// The faces it admits besides the dial role's ([`CoopConfig::max_faces`]).
    pub max_faces: N,
    /// The inbound links in their handshake at once ([`CoopConfig::accept_pending`]).
    pub accept_pending: N,
    /// The batch it advertises ([`CoopConfig::batch_size`]).
    pub batch: u16,
    /// The largest batch a group it joins sends, `0` for none.
    #[cfg(feature = "group")]
    pub group_batch: N,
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
    pub handshake: N,
}

/// The shape as a region keeps it, its numbers in the width a plan counts in.
#[cfg(any(feature = "runtime-plan", test))]
impl PlanShape {
    /// The shape in counts, refused as past the address space where a number of it is past the bits a
    /// region holds.
    const fn counted(&self) -> Result<PlanShape<Count>, ArenaRefused> {
        Ok(PlanShape {
            dials: tried!(Count::of(self.dials)),
            listens: tried!(Count::of(self.listens)),
            #[cfg(feature = "udp-listen")]
            udp_listens: tried!(Count::of(self.udp_listens)),
            groups: tried!(Count::of(self.groups)),
            #[cfg(feature = "multicast-declarations")]
            member_keyexprs: tried!(Count::of(self.member_keyexprs)),
            max_faces: tried!(Count::of(self.max_faces)),
            accept_pending: tried!(Count::of(self.accept_pending)),
            #[cfg(feature = "group")]
            group_batch: tried!(Count::of(self.group_batch)),
            #[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
            handshake: tried!(Count::of(self.handshake)),
            batch: self.batch,
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            keeps_handed: self.keeps_handed,
            #[cfg(wz_gossip_rows)]
            gossips: self.gossips,
            #[cfg(feature = "lookup-walk")]
            looks_up: self.looks_up,
            streams: self.streams,
        })
    }
}

#[cfg(any(feature = "runtime-plan", test))]
impl PlanShape<Count> {
    /// The shape a config states.
    #[inline(always)]
    pub(crate) const fn whole(&self) -> PlanShape {
        PlanShape {
            dials: self.dials.get(),
            listens: self.listens.get(),
            #[cfg(feature = "udp-listen")]
            udp_listens: self.udp_listens.get(),
            groups: self.groups.get(),
            #[cfg(feature = "multicast-declarations")]
            member_keyexprs: self.member_keyexprs.get(),
            max_faces: self.max_faces.get(),
            accept_pending: self.accept_pending.get(),
            #[cfg(feature = "group")]
            group_batch: self.group_batch.get(),
            #[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
            handshake: self.handshake.get(),
            batch: self.batch,
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            keeps_handed: self.keeps_handed,
            #[cfg(wz_gossip_rows)]
            gossips: self.gossips,
            #[cfg(feature = "lookup-walk")]
            looks_up: self.looks_up,
            streams: self.streams,
        }
    }
}

impl PlanShape {
    /// The numbers of `config` and `asks`, under the build's default policies: an open handed
    /// others states its own ([`Self::under_held_publish_drop`]). `groups` are the ones the open is
    /// handed beside the config, which counts them.
    pub fn of(
        config: &CoopConfig,
        asks: &OpenAsks,
        groups: &[wz_capi_port::group::GroupJoin<&str>],
    ) -> Self {
        #[cfg(not(feature = "group"))]
        let _ = groups;
        Self {
            dials: crate::engine::dial_rows(config, asks),
            listens: config.listen.count,
            #[cfg(feature = "udp-listen")]
            udp_listens: config.listen.udp,
            groups: config.groups,
            #[cfg(feature = "multicast-declarations")]
            member_keyexprs: groups
                .iter()
                .filter(|join| join.declarations.keeps_members_keyexprs())
                .count(),
            max_faces: config.max_faces,
            // The handshakes of links taken off a port, which a session that listens on none has
            // none of, whatever its config states: its shape is that of any other such session.
            accept_pending: if config.listen.count == 0 {
                0
            } else {
                config.accept_pending
            },
            batch: config.batch_size,
            #[cfg(feature = "group")]
            group_batch: groups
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
            streams: false,
            #[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
            handshake: handshake_of(asks),
        }
        .opening(asks.endpoints, config.listen)
    }

    /// This session, whose endpoints to dial are `dials` and to listen on `listens`: whether it may
    /// open a stream link ([`Self::streams`]). It does over an endpoint that is not `udp/`, and where
    /// it learns its locators as it runs, by a lookup of its node or by gossip, which may name any
    /// scheme.
    pub const fn opening(
        self,
        dials: crate::open_source::Counted,
        listens: crate::open_source::Counted,
    ) -> Self {
        let streams = dials.udp < dials.count || listens.udp < listens.count;
        #[cfg(feature = "lookup-walk")]
        let streams = streams || self.looks_up;
        #[cfg(wz_gossip_rows)]
        let streams = streams || self.gossips;
        Self { streams, ..self }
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
    /// port, each group it joins and that group's room (`RowCells::for_room`), the session's wake
    /// waited on beside them (`EngineHalf::wake`),
    /// and the socket a build that answers Scouts binds for them, counted whether or not a config
    /// asks it, so a region laid out by a shape admits a config that does.
    pub(crate) const fn read_waits(&self) -> usize {
        faces_beside(self.max_faces, self.groups)
            .saturating_add(2)
            .saturating_add(self.listens)
            .saturating_add(group_rows(self.groups).saturating_mul(2))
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

    /// Whether the session gives its dial role's face a link ([`dials_of`]).
    pub(crate) const fn dial_role(&self) -> bool {
        dials_of(self.dials, self.listens, self.groups)
    }

    /// The faces the session may hold at once: the dial role's when it dials, as many besides as
    /// `max_faces` admits where a link may lie beside its groups ([`faces_beside`]), a link still
    /// in its handshake among them, and one for each group it joins up to [`GROUP_FACES`]. A
    /// group past them is refused at its join (`OpenError::NoTask`), as a build without `group`
    /// refuses any by name, so neither is counted. `None` past the address space.
    pub(crate) const fn faces(&self) -> Option<usize> {
        let groups = group_rows(self.groups);
        match (self.dial_role() as usize).checked_add(faces_beside(self.max_faces, self.groups)) {
            Some(faces) => faces.checked_add(groups),
            None => None,
        }
    }

    /// The links the session may hold at once, whose buffers its open reserves: the dial role's
    /// when it dials ([`dials_of`]), as many besides as `max_faces` admits (each a link it attaches
    /// or accepts), and for a listener as many in their handshake as `accept_pending` admits.
    /// `None` past the address space. The one count of them: the plan's link rows are sized by it.
    /// A link in its handshake past the faces holds buffers only, to be taken off its port and
    /// closed; the runtime's task cells are reserved for the faces (`engine::RuntimeTables`).
    pub(crate) const fn links(&self) -> Option<usize> {
        let handshakes = if self.listens == 0 {
            0
        } else {
            self.accept_pending
        };
        match (self.dial_role() as usize).checked_add(faces_beside(self.max_faces, self.groups)) {
            Some(faces) => faces.checked_add(handshakes),
            None => None,
        }
    }

    /// The rows a table of a program's links takes, each queue held to `queue`: one for each link and
    /// group the session may hold, and one of no queue for each endpoint it listens on. `None` past
    /// the address space.
    #[cfg(feature = "app-transport")]
    pub(crate) const fn program_links(&self, queue: Quota) -> Option<QueueRows> {
        let Some(links) = self.links() else {
            return None;
        };
        match links.checked_add(self.groups) {
            Some(rows) => Some(QueueRows::of(rows, self.listens, queue)),
            None => None,
        }
    }

    /// The handles the session may hold at once in its links' waits (`LinkWaits::hold_links`): each
    /// link it counts ([`Self::links`]), each endpoint it listens on, and the two sockets of each
    /// group it joins, the joined receiver and its sender. `None` past the address space.
    pub(crate) const fn handles(&self) -> Option<usize> {
        let (Some(links), Some(groups)) = (self.links(), self.groups.checked_mul(2)) else {
            return None;
        };
        match links.checked_add(self.listens) {
            Some(handles) => handles.checked_add(groups),
            None => None,
        }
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

/// What a face's peer is owed: no row of its own, in every plan.
const NO_PEER_ROWS: PeerRows = PeerRows { finals: 0 };

/// What the peers write, no row of it: a build whose faces keep it inline, or a refused plan.
const NO_POOL_ROWS: PeerPoolRows = PeerPoolRows {
    aliases: 0,
    shared_aliases: 0,
    remote_decls: 0,
    shared_decls: 0,
    interests: 0,
    shared_interests: 0,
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
    /// (`build.rs`, `wz_rows_late`): the block and the door its pages are committed by, none of them
    /// committed yet, or no door where the memory gives its blocks whole, as every memory does that says
    /// nothing here. A memory that hands a door out says its blocks zero
    /// ([`Self::reserves_zeroed`]), as its pages are once they are committed. Given back by
    /// [`Self::release`], whatever was committed.
    fn reserve_late(&self, layout: Layout) -> Option<(NonNull<u8>, Option<CommitDoor>)> {
        self.reserve(layout).map(|block| (block, None))
    }

    /// Whether an open may ask this memory for its session's block before it knows the block's size
    /// (`Session::take_ahead`), by the count of what the config states: a memory of pages, of which a
    /// block's untouched ones cost nothing. Any other is asked for the size the session's config came
    /// to, so a memory with a bound is never asked for more than it was planned for. A memory that
    /// says so gives its blocks zero
    /// ([`Self::reserves_zeroed`]). `false` unless the memory says so.
    #[cfg(feature = "host-pages")]
    fn takes_ahead(&self) -> bool {
        false
    }

    /// The memory each link over a program's transport but a session's first takes its queue of as
    /// it takes its row, where this memory gives each link its own: the open then reserves the rows
    /// of the links' table and the first link's queue (`ArenaPlan::reserved_over`), and a further
    /// link refused a block is refused as one that finds every row held. `None`, the default, lays
    /// every queue out in the arena, where a memory laid out when the build is compiled holds them.
    /// Asked on a target whose system gives pages at run time alone, as no other has such a memory.
    #[cfg(feature = "app-transport")]
    fn link_queues(&self) -> Option<AnyQueueMemory> {
        None
    }

    /// Whether a program uses its session's block again as the session's last holder lets go of it,
    /// told of the release by nothing else or promised it then: such a holder waits for the peers
    /// of a closed session's links, where any other leaves the session to the reads of the program's
    /// other sessions (`wz_runtime_coop::reading_out`). `false` unless the memory says so, by
    /// [`goes_back_at_the_drop!`](crate::goes_back_at_the_drop).
    #[cfg(wz_reads_out_beside)]
    fn goes_back_at_the_drop(&self) -> bool {
        false
    }

    /// Give back what [`Self::reserve`] gave.
    ///
    /// # Safety
    /// `base` is what [`Self::reserve`] gave for `layout`, it is given back once, and nothing
    /// uses it after.
    unsafe fn release(&self, base: NonNull<u8>, layout: Layout);
}

/// An [`ArenaMemory`] of any type, as a value: the memory's place, which its program keeps for
/// good, and the one function that answers what is asked of it. What a `&'static dyn ArenaMemory`
/// is, but for the table of the type's calls, which a library loaded at any address holds one of
/// for each type and the loader writes: this one is made where the memory is named, by code.
#[derive(Clone, Copy)]
pub struct AnyMemory {
    /// The memory ([`Self::of`]).
    at: NonNull<()>,
    /// [`Self::answer`] of the memory's type.
    answer: Answer,
}

/// [`AnyMemory::answer`]: the memory, the ask's own place, and a size and an alignment. The size and
/// the alignment of a block, with no place, reserve it, and with one give back the block that lies
/// there. An alignment of zero, which no block has, asks what the size numbers of the memory itself
/// ([`MemoryFact`]). Each is passed in a register where the platform has that many, so an ask writes
/// no record of itself.
type Answer = unsafe fn(NonNull<()>, *mut (), usize, usize) -> Option<NonNull<u8>>;

/// Set in the alignment of a block to reserve with the pages of its rows left to its owner
/// ([`ArenaMemory::reserve_late`]), whose door is written at the ask's place, an
/// `Option<CommitDoor>`. No alignment of a layout holds it: a block is no larger than an `isize`.
#[cfg(wz_rows_late)]
const RESERVED_LATE: usize = 1 << (usize::BITS - 1);

// SAFETY: the value is a shared reference to the memory (`Self::of`), which is `Sync`, and the
// address of a function.
unsafe impl Send for AnyMemory {}
// SAFETY: as for `Send`.
unsafe impl Sync for AnyMemory {}

/// What an [`AnyMemory`] asks of its memory itself, each the [`ArenaMemory`] call of its name. A yes
/// is answered by a block, which nothing reads, and a no by none.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
enum MemoryFact {
    ReservesZeroed,
    #[cfg(feature = "host-pages")]
    TakesAhead,
    /// The memory of the queues is written at the ask's place, an `Option<AnyQueueMemory>`.
    #[cfg(feature = "app-transport")]
    LinkQueues,
    #[cfg(wz_reads_out_beside)]
    GoesBackAtTheDrop,
}

impl AnyMemory {
    /// `memory`, of a type its readers do not name.
    pub const fn of<M: ArenaMemory>(memory: &'static M) -> Self {
        Self {
            at: NonNull::from_ref(memory).cast(),
            answer: Self::answer::<M>,
        }
    }

    /// Answer what `size` and `align` ask ([`Answer`]) of the memory at `at`.
    ///
    /// # Safety
    /// `at` is an `M` that is never moved nor dropped. `align` is zero, `size` then a
    /// [`MemoryFact`], or the two are those of a layout, `align` with [`RESERVED_LATE`] or without.
    /// `place` is what the ask says of it: writable where the answer is written there, null where a
    /// block is reserved whole, and a block given back is under the contract of
    /// [`ArenaMemory::release`].
    unsafe fn answer<M: ArenaMemory>(
        at: NonNull<()>,
        place: *mut (),
        size: usize,
        align: usize,
    ) -> Option<NonNull<u8>> {
        // SAFETY: the caller's.
        let memory = unsafe { at.cast::<M>().as_ref() };
        if align == 0 {
            #[cfg(feature = "app-transport")]
            if size == MemoryFact::LinkQueues as usize {
                let queues = memory.link_queues();
                // SAFETY: the caller's.
                unsafe { place.cast::<Option<AnyQueueMemory>>().write(queues) };
                return None;
            }
            #[cfg(feature = "host-pages")]
            if size == MemoryFact::TakesAhead as usize {
                return memory.takes_ahead().then_some(NonNull::dangling());
            }
            #[cfg(wz_reads_out_beside)]
            if size == MemoryFact::GoesBackAtTheDrop as usize {
                return memory
                    .goes_back_at_the_drop()
                    .then_some(NonNull::dangling());
            }
            return memory.reserves_zeroed().then_some(NonNull::dangling());
        }
        #[cfg(wz_rows_late)]
        if align & RESERVED_LATE != 0 {
            // SAFETY: the caller's: past the mark, the size and the alignment are a layout's.
            let layout = unsafe { Layout::from_size_align_unchecked(size, align & !RESERVED_LATE) };
            let (block, door) = memory.reserve_late(layout)?;
            // SAFETY: the caller's.
            unsafe { place.cast::<Option<CommitDoor>>().write(door) };
            return Some(block);
        }
        // SAFETY: the caller's: the size and the alignment are a layout's.
        let layout = unsafe { Layout::from_size_align_unchecked(size, align) };
        let Some(block) = NonNull::new(place) else {
            return memory.reserve(layout);
        };
        // SAFETY: the caller's.
        unsafe { memory.release(block.cast(), layout) };
        None
    }

    /// What the memory answers to `fact`, whose place is `place`.
    ///
    /// # Safety
    /// `place` is what the fact says of it, and writable there.
    unsafe fn told(self, fact: MemoryFact, place: *mut ()) -> bool {
        // SAFETY: `answer` is that of the type of the memory `at` refers to for good
        // (`Self::of`); the place is the caller's.
        unsafe { (self.answer)(self.at, place, fact as usize, 0) }.is_some()
    }

    /// Whether the memory answers yes to `fact`, which has no place.
    fn says(self, fact: MemoryFact) -> bool {
        // SAFETY: the fact writes nothing.
        unsafe { self.told(fact, core::ptr::null_mut()) }
    }

    /// See [`ArenaMemory::reserve`].
    pub fn reserve(self, layout: Layout) -> Option<NonNull<u8>> {
        // SAFETY: as [`Self::told`]'s; the size and the alignment are the layout's.
        unsafe {
            (self.answer)(
                self.at,
                core::ptr::null_mut(),
                layout.size(),
                layout.align(),
            )
        }
    }

    /// See [`ArenaMemory::reserves_zeroed`].
    pub fn reserves_zeroed(self) -> bool {
        self.says(MemoryFact::ReservesZeroed)
    }

    /// See [`ArenaMemory::reserve_late`]. In a build no owner of which commits a block in parts
    /// (`build.rs`, `wz_rows_late`) every block is given whole, as [`Self::reserve`] gives it.
    #[cfg(not(wz_rows_late))]
    pub fn reserve_late(self, layout: Layout) -> Option<(NonNull<u8>, Option<CommitDoor>)> {
        self.reserve(layout).map(|block| (block, None))
    }

    /// See [`ArenaMemory::reserve_late`].
    #[cfg(wz_rows_late)]
    pub fn reserve_late(self, layout: Layout) -> Option<(NonNull<u8>, Option<CommitDoor>)> {
        let mut door: Option<CommitDoor> = None;
        let place = core::ptr::from_mut(&mut door).cast();
        let align = layout.align() | RESERVED_LATE;
        // SAFETY: as [`Self::reserve`]'s; the place is the door's own.
        let block = unsafe { (self.answer)(self.at, place, layout.size(), align) }?;
        Some((block, door))
    }

    /// See [`ArenaMemory::takes_ahead`].
    #[cfg(feature = "host-pages")]
    pub fn takes_ahead(self) -> bool {
        self.says(MemoryFact::TakesAhead)
    }

    /// See [`ArenaMemory::link_queues`].
    #[cfg(feature = "app-transport")]
    pub fn link_queues(self) -> Option<AnyQueueMemory> {
        let mut queues: Option<AnyQueueMemory> = None;
        // SAFETY: the place is the answer's own.
        unsafe {
            self.told(
                MemoryFact::LinkQueues,
                core::ptr::from_mut(&mut queues).cast(),
            )
        };
        queues
    }

    /// See `ArenaMemory::goes_back_at_the_drop`.
    #[cfg(wz_reads_out_beside)]
    pub fn goes_back_at_the_drop(self) -> bool {
        self.says(MemoryFact::GoesBackAtTheDrop)
    }

    /// See [`ArenaMemory::release`].
    ///
    /// # Safety
    /// As that call's.
    pub unsafe fn release(self, base: NonNull<u8>, layout: Layout) {
        let place = base.as_ptr().cast();
        // SAFETY: as [`Self::reserve`]'s; the block and its contract are the caller's.
        unsafe { (self.answer)(self.at, place, layout.size(), layout.align()) };
    }
}

/// The method `ArenaMemory::goes_back_at_the_drop` of a memory outside this crate, which a build
/// whose sessions never outlast their last holder has not: the trait's, or nothing.
#[cfg(wz_reads_out_beside)]
#[macro_export]
macro_rules! goes_back_at_the_drop {
    ($method:item) => {
        $method
    };
}

/// The method `ArenaMemory::goes_back_at_the_drop` of a memory outside this crate, which a build
/// whose sessions never outlast their last holder has not: the trait's, or nothing.
#[cfg(not(wz_reads_out_beside))]
#[macro_export]
macro_rules! goes_back_at_the_drop {
    ($method:item) => {};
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
/// commit charge but for the parts an open leaves waiting (`LaidPlan::waits`), which are committed
/// as they are first used; the pages it writes become resident as it writes them.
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

    #[cfg(feature = "host-pages")]
    fn takes_ahead(&self) -> bool {
        true
    }

    /// The queue of each link past a session's first is a block of fresh pages of its own, mapped as
    /// it takes its row and unmapped when the row is free again: the reservation, the commit charge
    /// and the resident pages of a session grow with the links it holds, not with those its limits
    /// admit.
    #[cfg(feature = "app-transport")]
    fn link_queues(&self) -> Option<AnyQueueMemory> {
        Some(AnyQueueMemory::of(&HostLinkPages))
    }

    unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
        // SAFETY: the caller's contract: `reserve` mapped `base` for `layout.size()` bytes, and
        // it is given back once.
        unsafe { wz_host_sync::pages::release(base, layout.size()) }
    }
}

/// The memory of [`HostPages`] each link over a program's transport past a session's first takes its
/// queue of: a block of fresh pages for each ([`ArenaMemory::link_queues`]).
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
mod any_memory_tests {
    use super::{AnyMemory, ArenaMemory, StaticBlocks};
    use core::alloc::Layout;
    use core::ptr::NonNull;

    /// One block, of a memory that answers yes to every question the trait answers no to by itself.
    struct Says {
        blocks: StaticBlocks<1, 32>,
    }

    impl ArenaMemory for Says {
        fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
            self.blocks.reserve(layout)
        }

        fn reserves_zeroed(&self) -> bool {
            true
        }

        fn reserve_late(&self, layout: Layout) -> Option<(NonNull<u8>, Option<super::CommitDoor>)> {
            Some((self.blocks.reserve(layout)?, Some(door)))
        }

        #[cfg(feature = "host-pages")]
        fn takes_ahead(&self) -> bool {
            true
        }

        #[cfg(feature = "app-transport")]
        fn link_queues(&self) -> Option<super::AnyQueueMemory> {
            Some(super::AnyQueueMemory::of(&QUEUES))
        }

        #[cfg(wz_reads_out_beside)]
        fn goes_back_at_the_drop(&self) -> bool {
            true
        }

        unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
            // SAFETY: the caller's.
            unsafe { self.blocks.release(base, layout) };
        }
    }

    unsafe fn door(_: NonNull<u8>, bytes: usize) -> bool {
        bytes == 7
    }

    /// A memory of queues that gives each block at one address and takes back that one alone.
    #[cfg(feature = "app-transport")]
    struct Queues(core::sync::atomic::AtomicUsize);

    #[cfg(feature = "app-transport")]
    static QUEUES: Queues = Queues(core::sync::atomic::AtomicUsize::new(0));

    #[cfg(feature = "app-transport")]
    impl super::LinkQueueMemory for Queues {
        fn reserve(&self, bytes: usize) -> Option<NonNull<u8>> {
            self.0.store(bytes, core::sync::atomic::Ordering::Relaxed);
            Some(NonNull::from_ref(&self.0).cast())
        }

        unsafe fn release(&self, base: NonNull<u8>, bytes: usize) {
            assert_eq!(base, NonNull::from_ref(&self.0).cast());
            self.0
                .fetch_sub(bytes, core::sync::atomic::Ordering::Relaxed);
        }
    }

    /// One block, of a memory that states nothing of itself.
    struct Silent(StaticBlocks<1, 32>);

    impl ArenaMemory for Silent {
        fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
            self.0.reserve(layout)
        }

        unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
            // SAFETY: the caller's.
            unsafe { self.0.release(base, layout) };
        }
    }

    /// A memory held as a value answers each call as its type does: the blocks it gives and refuses
    /// and takes back, and each question, where the type says yes and where it says nothing. Turned
    /// red by an ask of the value answered by another call of the memory.
    #[test]
    fn a_memory_held_as_a_value_answers_as_its_type() {
        static SAYS: Says = Says {
            blocks: StaticBlocks::new(),
        };
        static SILENT: Silent = Silent(StaticBlocks::new());
        let layout = Layout::new::<[u8; 32]>();
        for (memory, says) in [
            (AnyMemory::of(&SAYS), true),
            (AnyMemory::of(&SILENT), false),
        ] {
            let block = memory.reserve(layout).expect("the one block");
            assert_eq!(memory.reserve(layout), None, "it is held");
            // SAFETY: the block was given for the layout, and is given back once.
            unsafe { memory.release(block, layout) };
            assert_eq!(memory.reserves_zeroed(), says);
            {
                let (late, commits) = memory.reserve_late(layout).expect("it was given back");
                assert_eq!(late, block);
                // A build whose rows are not late takes the block whole of either memory.
                assert_eq!(commits.is_some(), says && cfg!(wz_rows_late));
                if let Some(commits) = commits {
                    // SAFETY: the test's door reads nothing at the place.
                    assert!(unsafe { commits(late, 7) }, "the memory's own door");
                }
                // SAFETY: as above.
                unsafe { memory.release(late, layout) };
            }
            #[cfg(feature = "host-pages")]
            assert_eq!(memory.takes_ahead(), says);
            #[cfg(wz_reads_out_beside)]
            assert_eq!(memory.goes_back_at_the_drop(), says);
            #[cfg(feature = "app-transport")]
            {
                let queues = memory.link_queues();
                assert_eq!(queues.is_some(), says);
                if let Some(queues) = queues {
                    let queue = queues.reserve(9).expect("a queue");
                    assert_eq!(QUEUES.0.load(core::sync::atomic::Ordering::Relaxed), 9);
                    // SAFETY: the queue was given for the bytes, and is given back once.
                    unsafe { queues.release(queue, 9) };
                    assert_eq!(QUEUES.0.load(core::sync::atomic::Ordering::Relaxed), 0);
                }
            }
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

/// A place a session's arena lends for a use of the engine's own (the kept Requests): `bytes` bytes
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
    #[cfg(wz_owes_answers)]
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

/// A place the engine keeps for its own use for the session's life: one of the arena's, claimed
/// and never given back.
#[cfg(wz_owes_answers)]
pub(crate) type KeptPlace = HandlePlace;

/// A place of `bytes` a test keeps Requests in, standing to the process's end where it is no
/// allocation of the place's own.
#[cfg(all(test, wz_owes_answers))]
pub(crate) fn kept_place(bytes: usize) -> KeptPlace {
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
/// the session lets the arena go.
pub(crate) struct SessionArena {
    arena: Arena,
    /// The count of the block the arena lies in, which every value placed in it that may outlive
    /// the session takes one of its own of (`Self::runtime_place`).
    hold: KeptHold,
    /// Where the arena starts, which the tests read its bytes and its tables' offsets from.
    #[cfg(test)]
    start: NonNull<u8>,
}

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
        plan: &LaidPlan<ROWS>,
        memory: AnyMemory,
    ) -> Result<Self, ArenaRefused> {
        #[cfg(wz_queues_parted)]
        let bytes = plan.reserved_over(memory.link_queues().is_some());
        #[cfg(not(wz_queues_parted))]
        let bytes = plan.reserved_bytes();
        Self::of_bytes(bytes.ok_or(ArenaRefused::TooLarge)?, memory)
    }

    /// Reserve an arena of `bytes` from `memory`, after an image of no state, which is let go at
    /// once: the arena keeps the block. Refused, having taken nothing, when the memory has none to
    /// give.
    #[cfg(test)]
    pub(crate) fn of_bytes(bytes: usize, memory: AnyMemory) -> Result<Self, ArenaRefused> {
        let (_, _, tail) = crate::image::take_with_arena::<[u8; 0], crate::image::NoChildren>(
            0,
            bytes,
            #[cfg(wz_rows_late)]
            None,
            None,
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

    /// `queues`, rows this arena lent the session's links (`ProgramLinks::lent`), with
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
        wz_runtime_coop::session_drive::WakePlace {
            at,
            memory: self.hold.clone(),
        }
    }

    /// The bytes reserved: the plan's.
    pub(crate) fn bytes(&self) -> usize {
        self.arena.bytes()
    }

    /// The address the block the arena is the tail of starts at, its count its first bytes.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(crate) fn block_at(&self) -> usize {
        self.hold.kept().addr().get()
    }

    /// The arena's tables, each made where the plan it was reserved by laid it out ([`Laid`]),
    /// whose head takes the arena's first `head` bytes ([`ArenaPlan::head_bytes`]).
    ///
    /// # Safety
    /// The arena was reserved by the plan whose offsets the tables are made at, and whose head
    /// is `head` bytes, each table made once, and nothing is lent of it but through what this
    /// answers.
    pub(crate) unsafe fn laid(&self, head: usize) -> Laid {
        // SAFETY: the caller's contract, which is `Laid::over`'s.
        unsafe { Laid::over(&self.arena, head) }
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
    #[cfg(feature = "std")]
    #[test]
    fn a_session_arena_lends_its_buffers_without_writing_them() {
        let arena =
            SessionArena::of_bytes(4096, AnyMemory::of(&Marked)).expect("the memory answers");
        assert!(
            Arena::cells_body_bytes(1008, 3).is_some_and(|bytes| bytes <= 4096 - 1024),
            "CONTROL: the body holds the table's links and cells"
        );
        // SAFETY: the one table made lies at the arena's start, its record in the head's first
        // 1024 bytes and its links and cells in the body after them, inside its bytes.
        let laid = unsafe { arena.laid(1024) };
        let cells = laid.byte_cells(CellsAt::START, 1008, 3);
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
        // A table's links are counted with its entries, and a row past the address space is the
        // plan's refusal as it is put, answered at the arena's start.
        let mut table = empty_plan();
        assert_eq!(
            table.put_table(ArenaPart::ReassemblyBuffers, 3, 40),
            At::BODY
        );
        assert_eq!(table.reserved_bytes(), summed(&table));
        assert!(
            table.reserved_bytes() > Some(3 * 40),
            "its links are counted"
        );
        assert_eq!(table.put(ArenaPart::FaceRows, 1, usize::MAX), At::START);
        assert_eq!(table.refused, Some(ArenaRefused::TooLarge));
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
        use wz_capi_port::{AbiPlaces, EngineCallbacks, PortCallbacks};

        let mut plan = empty_plan();
        let without = plan.clone();
        plan.holding_places(<() as AbiPlaces>::ROWS, &KindRows::new([3; ENTITY_KINDS]))
            .expect("no place to lay out");
        assert_eq!(plan, without);
        assert_eq!(
            <<PortCallbacks as EngineCallbacks>::Places as AbiPlaces>::ROWS,
            <() as AbiPlaces>::ROWS
        );
    }

    /// The ABI's rows are laid out in the order it states them, the records of their tables one
    /// row ahead of them, each its places under the part of what counts them: one place for the
    /// session's row, with no record, and one for each row the session keeps of a kind for a kind's,
    /// read at the kind's own place; a row of a kind the session keeps none of, or of no bytes,
    /// takes none. The arena the plan reserves lends each row as the ABI lends it, every byte of the
    /// arena and no more. Turned red by a count read off another kind or limit, a row laid out for
    /// no place, a record laid for the session's own place, or a lend that differs from the plan.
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
        let kinds = KindRows::NONE
            .with(EntityKind::Publisher, 4)
            .with(EntityKind::Querier, 7);
        plan.holding_places(&of_none, &kinds)
            .expect("no place to lay out");
        assert_eq!(plan.rows().count(), 0);
        plan.holding_places(&rows, &kinds).expect("the places fit");
        let laid: alloc::vec::Vec<_> = plan
            .rows()
            .map(|row| (row.name, row.count, row.entry_bytes))
            .collect();
        let publishers = PlacesPer::RowOf(EntityKind::Publisher);
        assert_eq!(
            laid,
            [
                (ArenaPart::AbiPlaceRecords, 1, RECORD_SLOT),
                (ArenaPart::AbiPlaces(PlacesPer::Session), 1, 40),
                (ArenaPart::AbiPlaces(publishers), 4, 24),
            ]
        );
        assert_eq!(ArenaPart::AbiPlaces(publishers).basis(), "MAX_PUBLISHERS");
        assert_eq!(ArenaPart::AbiPlaces(PlacesPer::Session).basis(), "");
        assert_eq!(
            [
                ArenaPart::AbiPlaces(publishers).is_table(),
                ArenaPart::AbiPlaces(PlacesPer::Session).is_table(),
            ],
            [true, false],
            "a report counts links for a table's places alone"
        );
        assert_eq!(
            lent_from_plan(&plan, &[rows, of_none].concat(), &kinds),
            [1, 4, 0, 0]
        );
    }

    /// How many places each of `rows`, counted by `kinds`, is lent of the arena `plan` reserves,
    /// whose every byte the rows take.
    fn lent_from_plan(
        plan: &ArenaPlan,
        rows: &[PlaceRow],
        kinds: &KindRows,
    ) -> alloc::vec::Vec<usize> {
        let arena = SessionArena::reserve(plan, AnyMemory::of(&AllocatorMemory)).expect("an arena");
        // SAFETY: the arena was reserved by `plan`, which laid each table out from its places'
        // offset, and is lent through these tables alone.
        let laid = unsafe { arena.laid(plan.head_bytes()) };
        let mut at = wz_capi_port::PlacesAt {
            record: At::START,
            kept: plan.places().kept_places_at(),
        };
        let mut opened = At::BODY;
        let lent = rows
            .iter()
            .map(|row| {
                if row.per.in_a_table() {
                    let table: LentByteCells = row.lend(&laid, &mut at, kinds);
                    return table.capacity();
                }
                let run = if row.per.with_the_open() {
                    &mut opened
                } else {
                    &mut at.kept
                };
                usize::from(!row.place(&laid, run, kinds).is_empty())
            })
            .collect();
        assert_eq!(
            opened,
            plan.places().kept_places_at(),
            "the open's run ends where the other starts"
        );
        assert_eq!(
            (
                at.record.offset(),
                Some(at.record.offset() + at.kept.offset())
            ),
            (plan.head_bytes(), plan.reserved_bytes()),
            "the records take the head and the places every byte the plan reserved"
        );
        lent
    }

    /// The ABI's row for the session's advanced caches is laid out as one place, its head and
    /// after it the bytes the plan gives the caches, under the names of the limits that count
    /// them; a plan that gives them none lays out none. Turned red by a place of the row's layout
    /// alone, or one laid out for no bytes.
    #[cfg(feature = "advanced")]
    #[test]
    fn the_abis_place_for_the_caches_holds_the_bytes_the_session_gives_them() {
        let rows = [PlaceRow::session_cache(Layout::new::<[u64; 3]>())];
        let mut none = empty_plan();
        none.holding_places(&rows, &KindRows::NONE)
            .expect("no place to lay out");
        assert_eq!(none.rows().count(), 0);

        let mut plan = empty_plan();
        let kinds = KindRows::NONE.holding_cache(96);
        plan.holding_places(&rows, &kinds).expect("the place fits");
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
            Some("ADVANCED_CACHE_BYTES")
        );
        assert_eq!(lent_from_plan(&plan, &rows, &kinds), [1]);
    }

    /// How many pages of a block its bytes from `from` to `to` bytes into it lie on.
    #[cfg(all(feature = "host-pages", feature = "advanced"))]
    fn pages_over(from: usize, to: usize) -> usize {
        to.div_ceil(BLOCK_PAGE) - from / BLOCK_PAGE
    }

    /// The first of the advanced publishers' places, the links right past it and the start of the caches'
    /// memory lie on one page of the block, wherever in its page the arena starts and whatever the size
    /// and the count of the places: the kept places move back as one into the room laid ahead of them,
    /// and half the page is the caches' where the other holds a place. A session whose caches have no
    /// byte, or that keeps no such publisher, lays no room. Turned red by a start of the arena left out,
    /// a room too short, or the page parted by the count of the places.
    #[cfg(all(feature = "host-pages", feature = "advanced"))]
    #[test]
    fn a_first_publishers_place_and_the_caches_start_lie_on_one_page() {
        const KIND: EntityKind = EntityKind::AdvancedPublisher;
        const HEAD: usize = 48;
        for (bytes, count) in [(504, 100), (376, 7), (24, 1), (2_000, 3), (504, 1_000)] {
            let layout = |bytes| Layout::from_size_align(bytes, 8).expect("a layout");
            let rows = [
                PlaceRow::session(layout(64)),
                PlaceRow::row_of(EntityKind::AdvancedSubscriber, layout(9_000)),
                PlaceRow::row_of(KIND, layout(bytes)),
                PlaceRow::session_cache(layout(HEAD)),
            ];
            let kinds = KindRows::NONE
                .with(EntityKind::AdvancedSubscriber, 2)
                .with(KIND, count);
            let has_room =
                |plan: &ArenaPlan| plan.rows().any(|row| row.name == ArenaPart::AbiPlaceRoom);
            let none = kinds.with(KIND, 0).holding_cache(8_192);
            for kinds in [kinds, none] {
                let mut plan = empty_plan();
                plan.holding_places(&rows, &kinds).expect("the places fit");
                assert_eq!(PlacesMeet::of(&rows, &kinds), None);
                assert!(!has_room(&plan), "nothing meets");
            }
            let kinds = kinds.holding_cache(8_192);
            let mut laid = empty_plan();
            laid.holding_places(&rows, &kinds).expect("the places fit");
            assert!(has_room(&laid));
            let before = laid.places.kept_places_at.offset();
            for arena_at in (0..BLOCK_PAGE).step_by(ARENA_ALIGN) {
                let mut plan = laid.clone();
                plan.place_on_pages(arena_at, 0, 0, PlacesMeet::of(&rows, &kinds));
                let kept = plan.places.kept_places_at;
                assert!(before - kept.offset() <= PAGE_ROOM, "within the room");
                let publishers = kept.past_cells(9_000, 2);
                let end = publishers.offset() + bytes * count;
                let cache = publishers.past_cells(bytes, count).offset();
                assert!(cache - end >= count * 2, "past the links");
                let at = arena_at + plan.head_bytes();
                let first = at + end - bytes;
                assert_eq!(
                    pages_over(first, at + cache + HEAD),
                    1,
                    "{count} places of {bytes} at {arena_at}"
                );
                let left = BLOCK_PAGE - (at + cache) % BLOCK_PAGE;
                assert!(
                    bytes + count * 2 > BLOCK_PAGE / 2 - 32 || left >= BLOCK_PAGE / 2 - 32,
                    "{left} bytes are the caches'"
                );
            }
        }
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
            plan.holding_places(
                &[PlaceRow::session(place), PlaceRow::session(wide)],
                &KindRows::NONE,
            ),
            Err(ArenaRefused::TooLarge)
        );
        let most = [PlaceRow::session(place); MOST_PLACE_ROWS];
        let past = [PlaceRow::session(place); MOST_PLACE_ROWS + 1];
        assert_eq!(
            empty_plan().holding_places(&past, &KindRows::NONE,),
            Err(ArenaRefused::TooLarge)
        );
        let mut plan = empty_plan();
        assert_eq!(
            plan.holding_places(&most, &KindRows::NONE,),
            Ok(()),
            "CONTROL: as many as it has room for"
        );
        assert_eq!(
            plan.rows().count(),
            MOST_PLACE_ROWS,
            "a row for each place of the session's own, and none for a record"
        );
    }

    /// A region keeps every number of its shape as the shape states it, and a shape of a number past
    /// the 32 bits it holds is refused as past the address space, not kept as the smaller one a
    /// session of that number would then take the region by. Turned red by a number left out or put
    /// under another's name, or by a count cut to its low bits.
    #[test]
    fn a_region_keeps_its_shape_whole_or_refuses_it() {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let most = u32::MAX as usize;
        let shape = PlanShape {
            dials: 1,
            listens: most,
            groups: 3,
            max_faces: 4,
            accept_pending: 5,
            ..PlanShape::dial_only(1, 1024, &policy)
        };
        assert_eq!(shape.counted().map(|kept| kept.whole()), Ok(shape));
        #[cfg(target_pointer_width = "64")]
        assert_eq!(
            PlanShape {
                listens: most + 2,
                ..shape
            }
            .counted(),
            Err(ArenaRefused::TooLarge)
        );
    }

    /// A plan lays out the table of the links' drivers' cells once, one row of its links and its
    /// cells, a cell of the asked size for each link, and none for a size of `0`. Turned red by a
    /// table laid out twice, one laid out for a size of `0`, or a later size that replaces the
    /// first.
    #[test]
    fn a_plan_lays_out_the_table_of_cells_once() {
        let mut none = empty_plan();
        none.transport.links = Count(3);
        none.holding_cells(0).expect("nothing to fit");
        assert_eq!(none.rows().count(), 0, "a size of 0 adds no table");

        let mut plan = empty_plan();
        plan.transport.links = Count(3);
        plan.holding_cells(40).expect("the cells fit");
        plan.holding_cells(56).expect("held already");
        let parts: alloc::vec::Vec<_> = plan.rows().map(|row| row.part()).collect();
        assert_eq!(parts, ["link cells"]);
        assert_eq!(plan.rows().next().map(|row| row.entry_bytes), Some(40));
        assert_eq!(plan.rows().next().map(|row| row.count), Some(3));
        assert_eq!(
            plan.rows().next().and_then(|row| row.span()),
            Arena::cells_body_bytes(40, 3).and_then(Arena::span),
            "the row's span holds the cells' links ahead of them"
        );
    }

    /// Lay out on `plan` everything an open lays out of the links over a program's transport.
    #[cfg(feature = "app-transport")]
    fn lay_program_links(plan: &mut ArenaPlan, links: QueueRows) {
        plan.lay_program_rows(links);
        #[cfg(wz_queues_parted)]
        {
            plan.lay_first_queue();
            plan.lay_further_queues();
        }
    }

    /// The links `plan` laid out, lent of an arena `memory` gave for it, and the memory they take
    /// their further queues of.
    #[cfg(feature = "app-transport")]
    fn lent_program_links(plan: &ArenaPlan, memory: AnyMemory) -> Option<LentQueues> {
        let arena = SessionArena::reserve(plan, memory).expect("an arena");
        // SAFETY: the arena was reserved by `plan`, whose one table is made of it once.
        let laid = unsafe { arena.laid(plan.head_bytes()) };
        plan.places().program_links().lent(
            &laid,
            #[cfg(wz_queues_parted)]
            memory.link_queues(),
        )
    }

    /// A plan whose session's links keep a table of their rows lays out a row for each link and
    /// group, one of no queue for each endpoint the session listens on, and a queue of what a link of
    /// any kind takes for each of the first, which are the plan's whole reservation; a bound of none
    /// lays out and lends nothing, and rows past the address space are refused. Turned red by a
    /// table that leaves the listeners' rows out, or a queue laid for them.
    #[cfg(feature = "app-transport")]
    #[test]
    fn a_plan_lays_out_the_rows_and_the_queues_of_a_programs_links() {
        let queue = Quota::at_most(64);
        let mut unbounded = empty_plan();
        lay_program_links(&mut unbounded, QueueRows::of(3, 1, Quota::UNBOUNDED));
        assert_eq!(unbounded.rows().count(), 0, "a bound of none");
        assert!(lent_program_links(&unbounded, AnyMemory::of(&AllocatorMemory)).is_none());
        let mut past = empty_plan();
        lay_program_links(&mut past, QueueRows::of(usize::MAX, 1, queue));
        assert_eq!(past.rows().count(), 0, "rows past the address space");
        assert!(past.refused.is_some(), "refused by the plan");

        let mut plan = empty_plan();
        lay_program_links(&mut plan, QueueRows::of(3, 1, queue));
        let laid: alloc::vec::Vec<_> = plan
            .rows()
            .map(|row| (row.name, row.count, row.entry_bytes))
            .collect();
        #[cfg(wz_queues_parted)]
        assert_eq!(
            laid,
            [
                (
                    ArenaPart::ProgramLinkRows,
                    1,
                    LentQueues::parted_bytes(QueueRows::of(3, 1, queue)).expect("a span")
                ),
                (ArenaPart::FirstLinkQueue, 1, LentQueues::row_bytes(queue)),
                (
                    ArenaPart::FurtherLinkQueues,
                    2,
                    LentQueues::row_bytes(queue)
                ),
            ]
        );
        #[cfg(not(wz_queues_parted))]
        assert_eq!(
            laid,
            [(
                ArenaPart::ProgramLinkRows,
                1,
                LentQueues::bytes(QueueRows::of(3, 1, queue)).expect("a span")
            )]
        );
        let lent =
            lent_program_links(&plan, AnyMemory::of(&AllocatorMemory)).expect("a table laid out");
        assert_eq!(lent.links(), QueueRows::of(3, 1, queue));
        let mut alone = empty_plan();
        lay_program_links(&mut alone, QueueRows::of(1, 0, queue));
        assert_eq!(
            alone
                .rows()
                .filter(|row| row.name != ArenaPart::ProgramLinkRows)
                .count(),
            cfg!(wz_queues_parted) as usize,
            "a session of one link lays no further queue"
        );
        assert!(lent_program_links(&alone, AnyMemory::of(&AllocatorMemory)).is_some());
    }

    /// The first link's queue starts where the engine's rows before it end, at the place of a page the
    /// two were given to meet in, wherever in its page the arena starts: the rows, the queue and the
    /// others' behind it move back as one into the room the plan left ahead of the rows, and the queries
    /// held with them, whose first row lies on that page too. Turned red by a start of the arena left
    /// out, a room too short, a row left where it was laid, or the queries held laid anywhere but past
    /// that queue.
    #[cfg(all(feature = "host-pages", wz_queues_parted))]
    #[test]
    fn the_first_links_queue_lies_on_one_page_with_the_rows_end_before_it() {
        const ENGINE: usize = 6400;
        const END: usize = 4 * ARENA_ALIGN;
        let mut laid = empty_plan();
        laid.lay_program_rows(QueueRows::of(3, 1, Quota::at_most(2050)));
        laid.lay_engine_rows(ENGINE);
        laid.lay_first_queue();
        #[cfg(feature = "queryable")]
        laid.lay_held_rows(2 * BLOCK_PAGE);
        laid.lay_further_queues();
        let places = |plan: &ArenaPlan| {
            let links = plan.places.program_links;
            [
                plan.places.engine_rows_at,
                links.first_at,
                #[cfg(feature = "queryable")]
                plan.places.held_rows_at(ENGINE),
                links.further_at,
            ]
            .map(At::offset)
        };
        let before = places(&laid);
        assert_eq!(before[0] + ENGINE, before[1], "right past the rows");
        #[cfg(feature = "queryable")]
        {
            let held = |plan: &ArenaPlan| {
                let at = plan.places().held_rows_at(ENGINE);
                (offset_of(plan, ArenaPart::HeldQueries), Some(at))
            };
            let (laid_at, said) = held(&laid);
            assert_eq!(laid_at, said, "where the plan laid them");
            let mut none = empty_plan();
            none.lay_engine_rows(ENGINE);
            none.lay_held_rows(BLOCK_PAGE);
            let (laid_at, said) = held(&none);
            assert_eq!(laid_at, said, "past the rows of a session with no queue");
        }
        for arena_at in (0..BLOCK_PAGE).step_by(ARENA_ALIGN) {
            let mut plan = laid.clone();
            plan.place_on_pages(
                arena_at,
                ENGINE,
                END,
                #[cfg(feature = "advanced")]
                None,
            );
            let after = places(&plan);
            assert_eq!((arena_at + plan.head_bytes() + after[1]) % BLOCK_PAGE, END);
            #[cfg(feature = "queryable")]
            assert_eq!(
                (arena_at + plan.head_bytes() + after[2]) / BLOCK_PAGE,
                (arena_at + plan.head_bytes() + after[1]) / BLOCK_PAGE,
                "the first query held on the queue's page"
            );
            let back = before[0] - after[0];
            assert!(back <= PAGE_ROOM, "within the room ahead of them");
            assert_eq!(after, before.map(|at| at - back), "they move as one");
        }
    }

    /// The plan of a session that listens at the build's limits, the links of whose stack keep
    /// their queues in a table (`keep`, a program's transport) or keep none.
    #[cfg(feature = "app-transport")]
    fn listener_plan(keep: bool) -> ArenaPlan {
        let limits = SessionLimits::defaults();
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let faces = admitted_faces(&limits).expect("the build admits its own faces");
        let pending = admitted_handshakes(&limits).expect("the build admits its own handshakes");
        let shape = PlanShape::listening(0, faces, pending, 1024, &policy);
        let mut plan = ArenaPlan::planned(shape, &limits).expect("the build's limits are laid out");
        if keep {
            let links = shape
                .program_links(limits.app_link_queue_bytes())
                .expect("within the address space");
            lay_program_links(&mut plan, links);
        }
        plan
    }

    /// A session that listens at the build's limits over the program's transport reserves at its
    /// open, of a host's pages, the rows of its links' table and the first link's queue, and none for
    /// a further link it has not opened or accepted: what the open reserves does not grow by a queue
    /// for each face and handshake the limits admit. Turned red by a host's pages that lend no
    /// link its queue (`HostPages::link_queues`), or an open that reserves the queues the plan lays
    /// out for each link the limits admit (`ArenaPlan::reserved_over`).
    #[cfg(wz_queues_parted)]
    #[test]
    fn a_listener_reserves_no_queue_for_a_further_link_it_has_not_accepted() {
        let (kept, none) = (listener_plan(true), listener_plan(false));
        let apart = HostPages.link_queues().is_some();
        assert!(apart, "a host's pages give each further link its queue");
        let links = *kept.places().program_links();
        let rows = links.links().expect("the build bounds a link's queue");
        assert!(
            links.further().0 > 0,
            "CONTROL: the limits admit further links"
        );
        let table = LentQueues::parted_bytes(rows)
            .and_then(Arena::span)
            .expect("the rows");
        let first = Arena::span(LentQueues::row_bytes(rows.queue)).expect("a queue");
        assert_eq!(
            kept.reserved_over(apart)
                .zip(none.reserved_over(apart))
                .map(|(kept, none)| kept - none),
            Some(table + first),
            "{links:?}"
        );
    }

    /// CONTROL: a memory laid out when the build is compiled gives no link a block of its own, so
    /// the open of the same listener reserves every link's queue, the plan's whole reservation.
    /// Turned red by a static memory whose links take their queues apart
    /// (`ArenaMemory::link_queues`), which a build that reserves nothing at run time cannot give.
    #[cfg(wz_queues_parted)]
    #[test]
    fn a_static_memory_reserves_every_links_queue_at_the_open() {
        static BLOCKS: StaticBlocks<1, 64> = StaticBlocks::new();
        let apart = BLOCKS.link_queues().is_some();
        assert!(!apart, "a static memory gives no link a block of its own");
        let kept = listener_plan(true);
        let (links, bytes) = kept.places().program_links().further();
        assert_eq!(kept.reserved_over(apart), kept.reserved_bytes());
        assert_eq!(
            kept.reserved_over(false)
                .zip(kept.reserved_over(true))
                .map(|(whole, less)| whole - less),
            Arena::span(links * bytes),
            "every further link's queue"
        );
    }

    /// Where the memory gives each further link its queue, the arena reserved holds the rows and the
    /// first link's queue, and the table is lent of it. Turned red by a lend that reads a further queue's
    /// place in an arena reserved without them.
    #[cfg(wz_queues_parted)]
    #[test]
    fn a_plan_lends_its_links_over_an_arena_with_no_further_queue() {
        let queue = Quota::at_most(64);
        let mut plan = empty_plan();
        lay_program_links(&mut plan, QueueRows::of(3, 1, queue));
        let lent = lent_program_links(&plan, AnyMemory::of(&HostPages)).expect("a table laid out");
        assert_eq!(lent.links(), QueueRows::of(3, 1, queue));
        assert_eq!(
            plan.reserved_over(true),
            LentQueues::parted_bytes(QueueRows::of(3, 1, queue))
                .and_then(Arena::span)
                .zip(Arena::span(LentQueues::row_bytes(queue)))
                .map(|(rows, first)| rows + first)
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
        alone.transport.links = Count(3);
        alone.holding_cells(48).expect("the cells fit");
        assert_eq!(
            alone.rows().next().map(|row| row.count),
            Some(3),
            "CONTROL: a cell for each link"
        );

        let mut plan = empty_plan();
        plan.transport.links = Count(3);
        plan.transport.udp_ports = Count(2);
        plan.holding_cells(48).expect("the cells fit");
        assert_eq!(plan.rows().next().map(|row| row.count), Some(5));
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
        cells.transport.links = Count(3);
        cells.lay_cells(48, false);
        assert_eq!(
            cells.rows().next().map(|row| row.count),
            Some(3),
            "CONTROL: a cell for each link"
        );

        let mut in_place = empty_plan();
        in_place.transport.links = Count(3);
        in_place.lay_cells(48, true);
        assert_eq!(in_place.rows().count(), 0, "no table");
        assert!(in_place.transport.cell_bytes.is_none(), "no cell's bytes");
    }

    /// A plan whose links are written in their faces' rows and whose session listens on `udp/`
    /// ports lays a cell out for each port alone, lent as the plan counts it. Turned red by a table
    /// that counts the links beside the ports.
    #[cfg(all(feature = "udp-listen", wz_links_lent))]
    #[test]
    fn a_plan_whose_links_lie_in_their_rows_lays_out_the_ports_cells_alone() {
        let mut plan = empty_plan();
        plan.transport.links = Count(3);
        plan.transport.udp_ports = Count(2);
        plan.lay_cells(48, true);
        assert_eq!(plan.rows().next().map(|row| row.count), Some(2));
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
            plan.lay_table_records();
            plan.transport.links = Count(3);
            plan.transport.rx_buffers = Count(1);
            plan.transport.link_bytes = Count(16);
            plan.transport.slot_bytes = Count(8);
            let rx_bytes = plan.transport.rx_bytes();
            plan.transport.rx_at = plan.put(ArenaPart::LinkReceiveBuffers, 1, rx_bytes);
            plan.put(ArenaPart::LinkReceiveHeads, 1, CELL_HEAD);
            let rings =
                plan.put_table(ArenaPart::LinkTransmitSlots, 3, plan.transport.ring_bytes());
            assert_eq!(plan.transport.tx_at(), rings, "right past the one buffer");
            plan
        };
        let mut plan = links();
        plan.holding_cells(48).expect("the cells fit");
        let arena =
            SessionArena::reserve(&plan, AnyMemory::of(&AllocatorMemory)).expect("an arena");
        // SAFETY: the arena was reserved by `plan`, whose tables are made of it once.
        let records = plan
            .transport()
            .links_from(&unsafe { arena.laid(plan.head_bytes()) });
        assert_eq!(
            records.cells.map(|cells| (cells.size(), cells.capacity())),
            Some((48, 3))
        );

        let none = links();
        let arena =
            SessionArena::reserve(&none, AnyMemory::of(&AllocatorMemory)).expect("an arena");
        // SAFETY: as above, of `none`.
        let laid = unsafe { arena.laid(none.head_bytes()) };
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

    /// A table is one row of the plan, in the body: its entries' links and its entries, its record
    /// in a slot of the head's records, which take a row of their own at the head's front, a slot
    /// for each table of the build. A table of no entry reserves nothing. Turned red by a table's
    /// links left out of its row's span, by a record laid out with its table, by records laid
    /// anywhere but the head's first bytes, or by two tables whose records share a slot.
    #[test]
    fn a_tables_record_lies_in_its_slot_and_its_links_with_its_entries() {
        let mut plan = empty_plan();
        plan.lay_table_records();
        let tx = plan.put_table(ArenaPart::LinkTransmitSlots, 3, 40);
        let none = plan.put_table(ArenaPart::ReassemblyBuffers, 0, 40);
        let rows: alloc::vec::Vec<_> = plan
            .rows()
            .map(|row| (row.part(), row.count, row.entry_bytes))
            .collect();
        assert_eq!(
            rows,
            [
                ("table records", TABLE_RECORDS, RECORD_SLOT),
                ("link transmit slots", 3, 40),
                ("reassembly buffers", 0, 40),
            ]
        );
        assert_eq!(
            (tx, none.offset()),
            (At::BODY, 144),
            "the links and the cells, rounded"
        );
        assert_eq!(
            Arena::cells_body_bytes(40, 3).and_then(Arena::span),
            Some(144),
            "CONTROL: three cells of 40 bytes behind 16 of links, rounded"
        );
        assert_eq!(
            (plan.head_bytes(), plan.reserved_bytes()),
            (
                TABLE_RECORDS * RECORD_SLOT,
                Some(TABLE_RECORDS * RECORD_SLOT + 144)
            )
        );
        assert_eq!(
            ROOMS_AT,
            At::START.past(plan.head_bytes()),
            "the rooms after the records"
        );
        let slots = [TableRecord::Cells.at(), TableRecord::Past.at()];
        assert_eq!(
            slots.map(At::offset),
            [TableRecord::Cells as usize * RECORD_SLOT, plan.head_bytes()],
            "a slot of its own for each, the last ending the records"
        );
    }

    /// Random plans lay each row out where the rows of its section before it end, on an arena's
    /// alignment, and a lender's step past a row (`At::past_rows`, `CellsAt::past`) is the span
    /// the plan reserved for it, so no two tables overlap, the records and the rows end at the
    /// head's bytes and the links and the cells at the body's; each table made at its offset in the arena the
    /// plan reserves lies there, inside it, and a table of cells, made of its shape alone over the
    /// arena's zeros, lends each of its cells once, every one inside its row's span in the body.
    /// Turned red by an offset that is not the bytes before it in its section, a step that is not
    /// the row's span, a reservation no offset accounts for, a body that is not past the head, or
    /// an arena whose zeros are not every cell free.
    #[test]
    fn random_plans_lay_each_table_apart_inside_what_they_reserve() {
        /// Where a row was laid out: a table of cells, or rows of the head.
        enum Made {
            Cells(CellsAt),
            Rows(At),
        }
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
            let (mut head, mut body) = (At::START, At::BODY);
            // A table takes two rows, its record's, none for a table of no cell, and its own.
            for _ in 0..next(ARENA_ROWS / 2) {
                let (count, bytes, cells) = (next(6), 1 + next(300), next(2) == 1);
                if cells {
                    let record = plan.put(
                        ArenaPart::AbiPlaceRecords,
                        (count != 0) as usize,
                        RECORD_SLOT,
                    );
                    let at = CellsAt {
                        record,
                        cells: plan.put_table(ArenaPart::LinkTransmitSlots, count, bytes),
                    };
                    assert_eq!(
                        at,
                        CellsAt {
                            record: head,
                            cells: body
                        },
                        "a table lies where the tables before it end, in each section"
                    );
                    let past = at.past(bytes, count);
                    assert_eq!(
                        past.cells,
                        body.past_cells(bytes, count),
                        "a lender steps past the table's links and cells, none for none"
                    );
                    (head, body) = (past.record, past.cells);
                    tables.push((Made::Cells(at), count, bytes));
                } else {
                    let at = plan.put(ArenaPart::EndpointTexts, count, bytes);
                    assert_eq!(
                        at, head,
                        "a row lies where the rows of the head before it end"
                    );
                    head = at.past_rows(count, bytes);
                    tables.push((Made::Rows(at), count, bytes));
                }
            }
            for at in [head, body] {
                assert_eq!(at.offset() % ARENA_ALIGN, 0, "on an arena's alignment");
            }
            assert_eq!(plan.settled(), Ok(()), "CONTROL: the rows fit the plan");
            assert_eq!(
                (plan.head_bytes(), plan.reserved_bytes()),
                (head.offset(), Some(head.offset() + body.offset())),
                "the head ends at its rows' end and the arena at the body's"
            );
            if plan.reserved_bytes() == Some(0) {
                continue;
            }
            let arena =
                SessionArena::reserve(&plan, AnyMemory::of(&AllocatorMemory)).expect("an arena");
            // SAFETY: the arena was reserved by `plan`, each of whose tables is made once.
            let laid = unsafe { arena.laid(plan.head_bytes()) };
            let body_from = plan.head_bytes();
            for (at, count, bytes) in tables {
                match at {
                    Made::Cells(at) => {
                        let table = laid.byte_cells(at, bytes, count);
                        assert_eq!(table.capacity(), count, "a table of its row's cells");
                        if count > 0 {
                            assert_eq!(table.size(), bytes, "each of its row's bytes");
                        }
                        let held: alloc::vec::Vec<_> =
                            (0..count).map_while(|_| table.claim()).collect();
                        assert_eq!(held.len(), count, "every cell is free");
                        assert!(table.claim().is_none(), "none past the count");
                        let from = body_from + at.cells.offset();
                        let past = body_from + at.past(bytes, count).cells.offset();
                        for cell in &held {
                            let at =
                                (cell.raw().0 as usize).wrapping_sub(arena.start.as_ptr() as usize);
                            assert!(
                                at >= from && at + bytes <= past,
                                "a cell inside its row's span in the body"
                            );
                        }
                    }
                    Made::Rows(at) => {
                        let span = laid.span(at, count * bytes);
                        let from =
                            (span.as_ptr() as usize).wrapping_sub(arena.start.as_ptr() as usize);
                        assert_eq!(from, at.offset(), "a row lies at its offset in the head");
                        assert!(from + count * bytes <= body_from, "inside the head");
                    }
                }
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

    /// Where a plan laid the row of `part` out: the spans of the rows before it in its section,
    /// the head's rows read before the body's.
    fn offset_of(plan: &ArenaPlan, part: ArenaPart) -> Option<At> {
        let (mut head, mut body) = (0_usize, 0_usize);
        for row in plan.rows() {
            let in_body = row.name.in_body();
            let sum = if in_body { &mut body } else { &mut head };
            if row.name == part {
                return At::laid(*sum).map(|at| if in_body { at.in_body() } else { at });
            }
            *sum = sum.checked_add(row.span()?)?;
        }
        None
    }

    /// The rows past the peers' pools lie where the one place the plan keeps of them says, each past
    /// the bytes of those before it: a dial's, a peer's that gossips over streams and one's of
    /// datagrams alone, which keeps no Request. Turned red by a row put among them that their places do
    /// not count, or by one counted that the plan does not lay out.
    #[cfg(any(wz_owes_answers, wz_gossip_rows, feature = "connectivity"))]
    #[test]
    fn the_rows_past_the_pools_lie_where_the_first_of_them_says() {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let limits = SessionLimits::defaults();
        let dial = PlanShape::dial_only(1, 2048, &policy);
        for shape in [
            dial,
            PlanShape {
                #[cfg(wz_gossip_rows)]
                gossips: true,
                ..dial
            },
            PlanShape {
                streams: false,
                ..dial
            },
        ] {
            let plan = ArenaPlan::planned(shape, &limits).expect("the build lays a dial out");
            let mut laid = 0;
            let mut lies = |part, at: At| {
                let Some(found) = offset_of(&plan, part) else {
                    return;
                };
                assert_eq!(at, found, "{part:?} of {shape:?}");
                laid += 1;
            };
            #[cfg(wz_owes_answers)]
            lies(ArenaPart::KeptRecords, plan.session().kept_at());
            #[cfg(wz_replies_by_link)]
            lies(ArenaPart::UnsentReplies, plan.session().reply_stores_at());
            #[cfg(feature = "connectivity")]
            lies(ArenaPart::FaceSeats, plan.seats_at());
            #[cfg(wz_gossip_rows)]
            lies(ArenaPart::GossipNodes, plan.gossip_at());
            assert!(
                laid > 0 || cfg!(not(any(wz_replies_by_link, feature = "connectivity"))),
                "CONTROL: the plan lays one of them out: {shape:?}"
            );
        }
    }

    /// The bytes of the engine's rows the tests below place, and how far into a page they end.
    #[cfg(all(feature = "host-pages", wz_links_lent))]
    const ENGINE_ROWS: usize = 6400;
    #[cfg(all(feature = "host-pages", wz_links_lent))]
    const ENGINE_END: usize = 1024;

    /// The plans a page is shared in, of the batches the build admits: a dial's one face, a few faces'
    /// and as many as leave the first slot no place beside the receive buffer, and a group alone.
    #[cfg(all(feature = "host-pages", wz_links_lent))]
    fn placed_plans() -> alloc::vec::Vec<ArenaPlan> {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let limits = SessionLimits::defaults();
        let most = admitted_faces(&limits).expect("the build admits its own faces");
        let mut shapes = alloc::vec::Vec::new();
        for batch in [1024, 2048, 3000, u16::MAX] {
            for max_faces in [0, 1, 3, 700] {
                shapes.push(PlanShape {
                    max_faces: most.min(max_faces),
                    ..PlanShape::dial_only(1, batch, &policy)
                });
            }
        }
        #[cfg(feature = "group")]
        shapes.push(PlanShape {
            groups: 1,
            group_batch: 1450,
            dials: 0,
            ..PlanShape::dial_only(1, 2048, &policy)
        });
        let plans: alloc::vec::Vec<_> = shapes
            .into_iter()
            .filter_map(|shape| ArenaPlan::planned(shape, &limits).ok())
            .collect();
        assert!(
            plans.len() >= 4,
            "CONTROL: the build admits batches of these"
        );
        plans
    }

    /// What a session's first link and its first declarations write past its face's row lies on one
    /// page for each run of it, wherever in its page the arena starts and however many faces and receive
    /// buffers the session has: the first receive buffer and the first transmit slot, and the peers' pools
    /// where they meet them, at one place of a page, and the engine's rows end at another. The rows of a run keep their
    /// distance and stay in the room the plan left ahead of them. Turned red by a start of the arena
    /// left out, a room too short, a row of a run left behind, a run moved past the end it was laid out
    /// to, or receive buffers laid side by side with the rings past them all.
    #[cfg(all(feature = "host-pages", wz_links_lent))]
    #[test]
    fn a_first_links_rows_lie_on_one_page_wherever_the_arena_starts() {
        for mut laid in placed_plans() {
            laid.lay_engine_rows(ENGINE_ROWS);
            assert_eq!(laid.settled(), Ok(()));
            let rows = |plan: &ArenaPlan| {
                let links = &plan.transport;
                [links.rx_at, links.tx_at(), links.rx_rest_at()].map(At::offset)
            };
            let before = rows(&laid);
            if laid.transport.rx_buffers.get() > 0 {
                let cell = CountedByteCells::<core::cell::Cell<bool>>::stride_for(
                    laid.transport.rx_bytes(),
                )
                .expect("a batch is within the address space");
                assert_eq!(before[1] - before[0], cell, "the rings past one buffer");
            }
            for arena_at in (0..BLOCK_PAGE).step_by(ARENA_ALIGN) {
                let mut plan = laid.clone();
                plan.place_on_pages(
                    arena_at,
                    ENGINE_ROWS,
                    ENGINE_END,
                    #[cfg(feature = "advanced")]
                    None,
                );
                let body_at = arena_at + plan.head_bytes();
                let after = rows(&plan);
                let back = before[0] - after[0];
                assert!(back <= PAGE_ROOM, "within the room ahead of them");
                assert_eq!(after, before.map(|at| at - back), "they move as one");
                let start = body_at + after[0];
                let meet = plan.pools_meet_links();
                let LinksFront {
                    bytes: front,
                    sends,
                } = plan.transport.front_at(start, meet);
                let pools = if meet {
                    (BLOCK_PAGE - front) & !(ARENA_ALIGN - 1)
                } else {
                    0
                };
                assert!(
                    front == 0 || (start - pools) / BLOCK_PAGE == (start + front - 1) / BLOCK_PAGE,
                    "{:?} at {arena_at}: {pools} ahead and {front} past on one page",
                    plan.transport
                );
                if !sends && front > 0 {
                    assert!(
                        plan.transport.first_slot()
                            + LINK_HANDSHAKE_BYTES
                            + pools.min(POOL_FRONT_LEAST)
                            > BLOCK_PAGE,
                        "a slot the page has no place for"
                    );
                }
                #[cfg(wz_peer_pools)]
                if meet {
                    assert!(pools >= POOL_FRONT_LEAST);
                    let (at, bytes) = plan.session.pools_at();
                    assert_eq!(at.offset() + bytes, after[0], "right past the pools");
                    assert_eq!(
                        laid.session.pools_at().0.offset() - at.offset(),
                        back,
                        "the pools move with the buffers past them"
                    );
                }
                let at = plan.places.engine_rows_at.offset();
                assert_eq!((body_at + at + ENGINE_ROWS) % BLOCK_PAGE, ENGINE_END);
                let back = laid.places.engine_rows_at.offset() - at;
                assert!(back <= PAGE_ROOM, "within the room ahead of them");
                assert_eq!(plan.reserved_bytes(), laid.reserved_bytes());
            }
        }
    }

    /// The first transmit slot shares the page of the first receive buffer in a session of a few
    /// faces whatever the receive buffers its links share, and the pool's other buffers lie past the
    /// rings. Turned red by a page shared by a count of the buffers, or by a cell of the pool laid
    /// over a ring.
    #[cfg(all(feature = "host-pages", wz_links_lent, wz_face_spans))]
    #[test]
    fn a_first_slot_shares_its_page_however_many_buffers_the_links_share() {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let shape = PlanShape {
            max_faces: 3,
            ..PlanShape::dial_only(1, 1024, &policy)
        };
        let plan =
            ArenaPlan::planned(shape, &SessionLimits::defaults()).expect("the build's limits");
        let links = &plan.transport;
        assert!(links.links.get() > 2, "CONTROL: more links than two");
        assert!(links.front_at(0, plan.pools_meet_links()).sends);
        let rings =
            LentByteCells::links_bytes(links.links.get()) + links.links.get() * links.ring_bytes();
        assert!(
            links.rx_rest_at().offset() >= links.tx_at().offset() + rings,
            "the others past the rings"
        );
    }

    /// The buffers of a session of one face lie right past the rows ahead of them wherever the page those
    /// end on holds the first receive buffer and a handshake's bytes of the first transmit slot, so its
    /// first link writes no page of the block its open did not, and from the next page's start where it
    /// does not; its peer's pools lie past them. Those of one whose links share more buffers than an open
    /// commits lie past the pools, whose rows are committed before them. Turned red by buffers laid past
    /// the pools of a session of one face, by a longer front asked of that page than a handshake's, or by a
    /// page counted twice.
    #[cfg(all(feature = "host-pages", wz_links_lent, wz_face_spans))]
    #[test]
    fn one_faces_buffers_share_the_page_its_row_ends_on() {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let limits = SessionLimits::defaults();
        let mut laid = ArenaPlan::planned(PlanShape::dial_only(1, 1024, &policy), &limits)
            .expect("the build's limits");
        laid.lay_engine_rows(ENGINE_ROWS);
        assert_eq!(laid.settled(), Ok(()));
        assert!(!laid.pools_meet_links());
        let links = &laid.transport;
        let handshake = links.first_slot() + LINK_HANDSHAKE_BYTES;
        let mut counts = [0_usize; 2];
        for arena_at in (0..BLOCK_PAGE).step_by(ARENA_ALIGN) {
            let mut plan = laid.clone();
            plan.place_on_pages(
                arena_at,
                ENGINE_ROWS,
                ENGINE_END,
                #[cfg(feature = "advanced")]
                None,
            );
            let body_at = arena_at + plan.head_bytes();
            let rows_end = body_at + links.rx_at.offset() - PAGE_ROOM;
            let start = body_at + plan.transport.rx_at.offset();
            let front = plan.transport.front_at(start, false);
            assert!(front.sends, "the first slot lies with the first buffer");
            let shares = rows_end % BLOCK_PAGE + handshake <= BLOCK_PAGE;
            counts[usize::from(shares)] += 1;
            let next = rows_end.next_multiple_of(BLOCK_PAGE);
            assert_eq!(start, if shares { rows_end } else { next }, "at {arena_at}");
            let ahead = rows_end - (arena_at + plan.bytes_before_faces());
            assert_eq!(
                plan.opened_pages(arena_at, ahead),
                rows_end.div_ceil(BLOCK_PAGE)
                    + usize::from(!shares || rows_end.is_multiple_of(BLOCK_PAGE)),
                "at {arena_at}"
            );
            if SHARES_ROWS {
                let (pools, _) = plan.session.pools_at();
                assert!(pools.offset() >= plan.transport.rx_rest_at().offset());
            }
        }
        assert!(
            counts.iter().all(|starts| *starts > 0),
            "CONTROL: {counts:?} starts that leave no room and some"
        );
        #[cfg(feature = "listen")]
        {
            let pending = admitted_handshakes(&limits).expect("the build admits its own");
            let shape = PlanShape::listening(0, 1, pending, 1024, &policy);
            let plan = ArenaPlan::planned(shape, &limits).expect("the build's limits");
            assert_eq!(plan.face_sets(), 1, "CONTROL: one face");
            if POOLS_MEET_LINKS && plan.transport.rx_buffers.get() > RX_KEPT {
                let (pools, bytes) = plan.session.pools_at();
                assert_eq!(pools.past(bytes), plan.transport.rx_at);
            }
        }
    }

    /// The pages a session's open and its first link write are the block up to the face's row and
    /// those each run past it lies on: one more for a run that crosses a page. Turned red by a run that
    /// crosses a page counted as one, or by a page left out.
    #[cfg(all(feature = "host-pages", wz_face_spans, wz_links_lent))]
    #[test]
    fn the_pages_an_open_writes_count_each_run_of_its_first_links_rows() {
        if !POOLS_MEET_LINKS {
            return;
        }
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let shape = PlanShape {
            max_faces: 3,
            ..PlanShape::dial_only(1, 1024, &policy)
        };
        let mut plan =
            ArenaPlan::planned(shape, &SessionLimits::defaults()).expect("the build's limits");
        assert!(plan.pools_meet_links(), "CONTROL: the pools meet them");
        assert!(
            plan.transport.front_at(0, true).sends,
            "CONTROL: one run of buffers"
        );
        let pages = |plan: &ArenaPlan, arena_at: usize| {
            (arena_at + plan.bytes_before_faces()).div_ceil(BLOCK_PAGE)
        };
        let rx = plan.transport.rx_at.offset();
        let ends = BLOCK_PAGE - (plan.head_bytes() + rx) % BLOCK_PAGE;
        assert_eq!(
            plan.opened_pages(ends, 0),
            pages(&plan, ends) + 2,
            "the pools end the page before"
        );
        plan.lay_engine_rows(ENGINE_ROWS);
        plan.place_on_pages(
            0,
            ENGINE_ROWS,
            ENGINE_END,
            #[cfg(feature = "advanced")]
            None,
        );
        let before = pages(&plan, 0);
        assert_eq!(plan.opened_pages(0, 0), before + 1);
        assert_eq!(plan.opened_pages(0, 2 * BLOCK_PAGE), before + 3);
    }

    /// The first buffer of a session with a link is that link's receive buffer, past the head that
    /// counts its holders; of one that joins a group alone, the group's transmit ring, past the
    /// table's links; and none where it is shorter than what is asked. Turned red by a buffer of a
    /// table the session has no row of, or one that starts on the table's own words.
    #[cfg(all(wz_open_ahead, wz_links_lent))]
    #[test]
    fn a_sessions_first_buffer_is_its_links_or_its_groups() {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let limits = SessionLimits::defaults();
        let of = |shape| ArenaPlan::planned(shape, &limits).expect("the build's limits");
        let past = |plan: &ArenaPlan, part, words| {
            let at = offset_of(plan, part).expect("laid out");
            Some(plan.head_bytes() + at.offset() + words)
        };
        let dials = of(PlanShape::dial_only(1, 2048, &policy));
        assert_eq!(
            dials.first_buffer(2048),
            past(&dials, ArenaPart::LinkReceiveBuffers, CELL_HEAD)
        );
        let bytes = dials.transport.rx_bytes();
        assert_eq!(dials.first_buffer(bytes + 1), None);
        #[cfg(feature = "group")]
        {
            let joins = of(PlanShape::joining(
                2048,
                2048,
                wz_capi_port::group::GroupDeclarations::Entities,
                &policy,
            ));
            assert!(joins.transport.links.is_none(), "CONTROL: no link");
            let ring = joins.transport.group_ring_bytes();
            assert_eq!(
                joins.first_buffer(ring),
                past(
                    &joins,
                    ArenaPart::LinkGroupTransmitSlots,
                    LentByteCells::links_bytes(1)
                )
            );
            assert_eq!(joins.first_buffer(ring + 1), None);
        }
    }

    /// Each layer of a plan of a session's shape keeps, for each table it lays out, the offset of
    /// that table's first row, which the open makes the table at: the endpoints' texts, the links'
    /// receive cells and transmit rings, their drivers' cells and the reassembly buffers. Turned red by an offset kept for another row than the
    /// table's, or one kept before the row is laid out.
    #[test]
    fn each_layer_keeps_the_offset_of_its_tables_rows() {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let limits = SessionLimits::defaults();
        for (dials, batch) in [(1, 512_u16), (2, 2048), (1, 1000)] {
            let shape = PlanShape::dial_only(dials, batch, &policy);
            let mut plan = ArenaPlan::planned(shape, &limits).expect("the build's limits");
            plan.holding_cells(48).expect("the cells fit");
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
                let past_the_cells = offset_of(&plan, ArenaPart::LinkTransmitSlots);
                // The rings lie right past the first cell, and the others past the rings.
                #[cfg(feature = "host-pages")]
                let past_the_cells = past_the_cells.and_then(|_| {
                    let rx_bytes = transport.rx_bytes();
                    CountedByteCells::<core::cell::Cell<bool>>::stride_for(rx_bytes)
                        .map(|cell| transport.rx_at.past(cell))
                });
                assert_eq!(past_the_cells, Some(transport.tx_at()));
                assert_ne!(
                    TableRecord::Transmit.at(),
                    TableRecord::Cells.at(),
                    "a slot of its own for each table's record"
                );
            }
            assert_eq!(
                offset_of(&plan, ArenaPart::LinkCells),
                Some(transport.cells_at)
            );
            #[cfg(not(feature = "grow-with-peers"))]
            assert_eq!(
                offset_of(&plan, ArenaPart::ReassemblyBuffers),
                Some(transport.reassembly_at)
            );
            assert!(
                transport.cells_at.is_body() && !TableRecord::Cells.at().is_body(),
                "a record in the head, its links and its cells in the body"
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
    /// is made by. Turned red by a wait of the shape the plan holds no row for, or by a room's
    /// count that is not the row's.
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

    /// The link admission's rows are a row of the plan beside its place, one for each link the plan
    /// holds buffers for, of a book's row each: the admission takes nothing of the heap. Turned red
    /// by rows of another count or size, rows laid out where the place is not, or rows the plan
    /// does not say where it laid.
    #[cfg(feature = "link-admission")]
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
        plan.lay_admission_rows(plan.links());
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
    #[cfg(wz_leaders)]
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
        plan.lay_claims(plan.face_sets(), 48);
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

    /// The rows of the engine's own tables are one row of the plan, of the bytes the engine states,
    /// among what the open does not write. Turned red by a row of another size, one laid in the
    /// head, or one the plan does not say where it laid.
    #[cfg(wz_rows_apart)]
    #[test]
    fn a_plans_engine_rows_are_one_row_the_open_does_not_write() {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let mut plan = ArenaPlan::planned(
            PlanShape::dial_only(1, 2048, &policy),
            &SessionLimits::defaults(),
        )
        .expect("the build's limits");
        plan.lay_engine_rows(6400);
        assert_eq!(plan.settled(), Ok(()));
        let rows = plan
            .rows()
            .filter(|row| row.name == ArenaPart::EngineRows)
            .collect::<alloc::vec::Vec<_>>();
        assert_eq!(
            rows,
            [ArenaRow {
                name: ArenaPart::EngineRows,
                count: 1,
                entry_bytes: 6400,
            }]
        );
        let at = plan.places().engine_rows_at();
        assert!(at.is_body(), "past the head, which the open writes");
        assert_eq!(offset_of(&plan, ArenaPart::EngineRows), Some(at));
    }

    /// The links' wake is a row of the plan of its bytes, one place, which the plan says where it
    /// laid; links that make no wake lay none. Turned red by a wake of another size, or a row for
    /// links that make none.
    #[cfg(feature = "app-transport")]
    #[test]
    fn a_plans_links_wake_is_one_place_of_its_bytes() {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let plan_of = || {
            ArenaPlan::planned(
                PlanShape::dial_only(1, 2048, &policy),
                &SessionLimits::defaults(),
            )
            .expect("the build's limits")
        };
        let mut plan = plan_of();
        plan.lay_links_wake(72);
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
        assert_eq!(plan.places().links_wake.1, Count(72));
        let mut none = plan_of();
        none.lay_links_wake(0);
        assert_eq!(none.settled(), Ok(()));
        assert!(none.rows().all(|row| row.name != ArenaPart::LinksWake));
        assert_eq!(
            none.places().links_wake.1,
            Count::NONE,
            "no place of no bytes"
        );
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
    struct CountedReleases;

    static RELEASES: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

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
    struct Still;

    impl wz_runtime_coop::ClockSource for Still {
        fn now_us(&self) -> u64 {
            0
        }
    }

    /// A plan holds the runtime's span once, and an arena a runtime is placed
    /// in is given back once, after both the session and the runtime's last holder let go: the
    /// session letting go first gives nothing back. Turned red by a session that gives the arena
    /// back while the runtime still lies in it, by a runtime that never gives its count back, or by
    /// a plan that lays the rows out twice.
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
        assert_eq!(plan.rows().count(), 1, "the span, once");
        let arena =
            SessionArena::reserve(&plan, AnyMemory::of(&CountedReleases)).expect("the host has it");
        // SAFETY: the arena was reserved by `plan`, whose one span is made of it once.
        let at = unsafe { arena.laid(plan.head_bytes()) }.span(At::START, bytes);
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
