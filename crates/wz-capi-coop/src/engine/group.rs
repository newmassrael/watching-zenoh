// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The multicast groups a session joins, each a face of the session beside its links.
//!
//! A group's session is stepped as each link's session is: the read steps each face where it lies,
//! and the group's (`GroupPump`), the session core's dispatcher and the group's stage held in one
//! place made for the group. Its JOIN beacon, the members it admits, its lease sweep and the
//! per-member order of what they send follow the session core's rules (`multicast_dispatch`,
//! `multicast_rx`, `multicast_tx`). What the session sends on the group is sent by the thread
//! that sends it, as zenoh-pico's put writes a multicast message on its caller's thread, over the
//! link the join placed in the group's row of the face table: the stack's datagram link over the
//! group's send socket, whose actions frame, number and write it as every link's do. The
//! dispatcher keeps each member's declarations apart from the moment it is built
//! (`MulticastConfig::of_group`, the config the tokio engine's group face builds its dispatcher
//! from too), since two members number their entities alike.
//!
//! What this module adds is the hosting: the group's tables in the session's registry, where what
//! a member sends is dispatched as a peer's frames are; the members the group's JOINs admitted; and
//! the stop its leave makes, at which the session tells the group it leaves.

use core::cell::Cell;
use core::net::SocketAddr;
use wz_capi_port::EngineCallbacks;

#[cfg(feature = "reassembly-router")]
use super::SessionReassembly;
use wz_capi_port::group::{GroupDeclarations, GroupJoin};
use wz_capi_port::{FanoutError, WireKey};
#[cfg(feature = "app-transport")]
use wz_runtime_coop::group_transport::GroupOpen;
#[cfg(any(feature = "group-port-kept", feature = "app-transport"))]
use wz_runtime_coop::group_transport::{on_one_port, GroupsApart};
use wz_runtime_coop::group_transport::{
    GroupReceive, GroupTransport, InterfaceLook, JoinedGroup, LookedAt, SplitGroup,
};
use wz_runtime_coop::session_drive::{DynSink, LinkWait, WaitOn};
use wz_runtime_coop::sync::Lend;
use wz_runtime_coop::transport::{GroupPlan, GroupRecord};
use wz_runtime_coop::ClockSource;
use wz_runtime_coop::CoopRuntime;
use wz_session_core::bounded::BoundedVec;
#[cfg(any(wz_told_at_once, test))]
use wz_session_core::bounded::KeyBacking;
use wz_session_core::bounded::{At, Laid, Lent, UnmadeTable};
use wz_session_core::declare_ext_qos::DeclareForm;
use wz_session_core::driver_loop::{EventSink, IterationEvent};
use wz_session_core::face_read::{FaceRead, ReadInput};
use wz_session_core::face_table::{PlaceStore, Strided};
use wz_session_core::group_ask::{multicast_tx_ask, AsksBeside, GroupAsk};
use wz_session_core::group_hold::Hold;
#[cfg(feature = "reassembly-router")]
use wz_session_core::group_step::ChosenChains;
use wz_session_core::group_step::OwnDues;
use wz_session_core::interest_build::InterestKinds;
use wz_session_core::lent_control::{KeyexprExt, LentDeclaration, WrittenDeclaration};
use wz_session_core::member_duty::NodeDuties;
use wz_session_core::metadata::PushMetadata;
#[cfg(feature = "liveliness")]
use wz_session_core::multicast_dispatch::TokenSaid;
use wz_session_core::multicast_dispatch::{
    AnswerEnd, LapseWalk, MulticastConfig, JOINS_ANSWERED, JOINS_BEGUN, JOIN_BEGUN_MS,
};
use wz_session_core::multicast_join::{JoinLife, JoinSays};
use wz_session_core::multicast_params::MulticastParams;
#[cfg(feature = "queryable")]
use wz_session_core::multicast_reply_sink::MulticastReplySink;
#[cfg(feature = "transport-stats")]
use wz_session_core::multicast_stats::GroupStats;
use wz_session_core::multicast_tx::{multicast_tx_declaration_behind, multicast_tx_publication};
#[cfg(feature = "routing-namespace")]
use wz_session_core::namespace::Namespace;
use wz_session_core::owned_send::with_send;
use wz_session_core::policy::DeclareQosExt;
use wz_session_core::qos::Priority;
use wz_session_core::query_sink::ReplyError;
#[cfg(feature = "interest-answer")]
use wz_session_core::replay_pacing::ReplayPacing;
#[cfg(feature = "queryable")]
use wz_session_core::reply_stage::ReplyParts;
#[cfg(feature = "queryable")]
use wz_session_core::response_sink::ResponseSink;
use wz_session_core::sample::SampleKind;
#[cfg(feature = "access-acl-multicast")]
use wz_session_core::session_actions::EgressAsk;
use wz_session_core::session_tables::told::Telling;
use wz_session_core::session_tables::Plane;
#[cfg(any(wz_told_at_once, test))]
use wz_session_core::session_tables::Retracting;
#[cfg(wz_group_senders)]
use wz_session_core::session_zid::SessionZid;
#[cfg(feature = "group-key-form")]
use wz_session_core::shared_key_ids::GroupList;
use wz_session_core::table_growth::TableGrowth;
use wz_session_core::transport_tx::{NextNumbers, OutboundMessage};
use wz_session_core::tx_deadline::PushOutcome;
use {
    super::direct::LinkWord,
    crate::atomic::{AtomicU8, Ordering},
    wz_runtime_coop::CoopTime,
    wz_session_core::due_word::DueLend,
    wz_session_core::group_step::{
        ClockAsk, GroupChains, GroupHost, OwnSends, StepClock, StepParts, TickEnd,
    },
    wz_session_core::multicast_reply_sink::{Enqueued, MulticastReply, MulticastReplyEnqueue},
    wz_session_core::multicast_rx::GroupResume,
    wz_session_core::multicast_stats::MulticastStatsRecorder,
    wz_session_core::owned_send::OwnedSend,
};
#[cfg(wz_atomic_tx)]
use {
    super::push::atomic,
    super::push::put::{LinkLeg, PromisedPass, PutBody},
    wz_session_core::atomic_tx::LegRoom,
};

use super::direct::FaceRecords;
use super::direct::PlaceKey;
#[cfg(feature = "connectivity")]
use wz_session_core::face::{member_link_kind, EndpointId, FaceLinkRow};
#[cfg(feature = "connectivity")]
use wz_session_core::face_plane::FaceReports;
use wz_session_core::placed::{ValuePlace, ValueWritten};
use wz_session_core::session_init_params::{CookieKey, LentInitParams, TxQueueConf};
use wz_session_core::transport_refusal::LinkOpenError;
use wz_session_mcu::group_drive::ReplyOffer;
#[cfg(feature = "query")]
use {
    wz_session_core::lent_request::RequestWriter,
    wz_session_core::multicast_tx::multicast_tx_request,
    wz_session_core::query_parts::{GetParts, QueryParts},
    wz_session_core::wire_id::RequestId,
};

#[allow(unused_imports)]
use crate::prelude::*;

#[cfg(feature = "access-acl-multicast")]
use wz_session_core::judged::{JudgedFacts, JudgedKey, JudgedKind};
#[cfg(feature = "access-acl-multicast")]
use wz_session_core::session_actions::EgressVerdict;
#[cfg(feature = "access-acl-multicast")]
use {wz_router_core::interceptor::InterceptorChain, wz_session_core::link::LinkSubject};

use super::registry::{FaceId, HeldFace};
#[cfg(not(feature = "interest-answer"))]
use super::replay::OwedAnswer;
use super::replay::{AnswerProgress, Delta, MemberAsk, MemberReplies};
use super::room_wait::GroupsSent;
use wz_session_core::session_actions::RoomAsk;

/// The rows of each group's member table made with it (`MAX_GROUP_MEMBERS`, or none where each is made
/// as a member takes it: `crate::arena::GROUP_MEMBERS` is how many the table holds). Where what the
/// peers add is held to the build's rows (`crate::PeerGrowth`) a member whose JOIN finds them all held
/// is turned away, as a group whose `max_sessions` is reached turns one away, so that what a group holds is
/// what it was given when it was joined, and zenoh-pico states no cap; where it grows, the table
/// adds rows past them up to the group's `max_sessions`, as upstream's multicast transport holds
/// its peers in a map.
const MADE_MEMBERS: usize = crate::arena::MADE_MEMBERS;

/// A group's member table: the session core's dispatcher of the group's session, its peer rows the
/// members it admitted. One table for both forms of the session, so a holder reads either alike,
/// and the one record of the members for every reader: the walk of them, the router, and what the
/// session's watchers of its faces are told, which each row keeps in its told column
/// (`wz_session_core::face_plane::MemberChanges`).
type MemberTable = wz_session_core::multicast_dispatch::MulticastDispatcher<
    MADE_MEMBERS,
    crate::PeerGrowth,
    MemberColumns,
>;

/// What each row of a group's member table holds past the table's own columns: its member's gates
/// in a cell, and the buffers its member's fragments rejoin in where they do not rejoin in the
/// Router of the group's face (`reassembly-router` off, or its policy off): one for each channel
/// the member numbers its fragments on, claimed of the session's chain buffers at a message's first
/// fragment ([`MemberRejoin`]), as each of zenoh-pico's member entries holds its own.
type MemberColumns = wz_runtime_coop::reassembly_rx::SessionMemberRow<
    Cell<u64>,
    <crate::ChainPolicy as wz_runtime_coop::reassembly_rx::ChainStore<
        crate::arena::LinkCellFlag,
    >>::OwnChains,
    MemberToldColumn,
>;

/// What each row of a group's member table keeps of its member for the session's watchers of its
/// faces: its changes untold where the session tells them (`connectivity`), nothing where it does
/// not.
#[cfg(feature = "connectivity")]
type MemberToldColumn = wz_session_core::face_plane::MemberChanges;
/// See the form that tells the faces' changes.
#[cfg(not(feature = "connectivity"))]
type MemberToldColumn = ();

/// Where a group's member table lies for as long as the session does: in the group's row of the
/// session's table of groups ([`GroupSlot`]), built there once and renewed for each session after
/// (`TablePlace`), so no session of the group takes its kilobytes of the heap.
type MemberPlace =
    wz_session_core::multicast_dispatch::TablePlace<MADE_MEMBERS, crate::PeerGrowth, MemberColumns>;

/// What a group's index of its members hashes the addresses they send from under: the keys the
/// session draws once from its entropy source at its open (`crate::PeerGrowth`'s, nothing where
/// the table keeps no index), which every group's member table of the session is made with.
pub(super) type MemberKeys = <crate::PeerGrowth as TableGrowth>::IndexKeys;

/// What a group's members claim the buffers in their rows of ([`MemberColumns`]): the session's
/// chain buffers, and how many of them this group holds. It lies in the group's row of the
/// session's table of groups beside its member table, across the group's joins.
type MemberRejoin = wz_runtime_coop::reassembly_rx::SessionMemberRejoin<
    <crate::ChainPolicy as wz_runtime_coop::reassembly_rx::ChainStore<
        crate::arena::LinkCellFlag,
    >>::OwnChains,
>;

/// The most chain buffers one group claims of the session's pool at once, `None` where that grows:
/// its member rows' buffers, or, where its face's Router may stage its members' chains instead
/// (`reassembly-router`), the larger of the two, as the session chooses one at its open.
#[cfg(not(feature = "reassembly-router"))]
pub(crate) const GROUP_CHAINS: Option<usize> =
    <MemberTable as wz_session_core::chain_staging::ChainClaims>::AT_ONCE;
/// See the claims of a build without the Router.
#[cfg(feature = "reassembly-router")]
pub(crate) const GROUP_CHAINS: Option<usize> = wz_session_core::chain_staging::larger_claims(
    <MemberTable as wz_session_core::chain_staging::ChainClaims>::AT_ONCE,
    <SessionReassembly as wz_session_core::chain_staging::ChainClaims>::AT_ONCE,
);

/// What a group alone has, its row of the session's groups' rows ([`GroupRows`]), reached through
/// the face table's groups' store ([`GroupPlaces`]), made at the open for a group the config states and kept where it lies for the session's life: the group's current join, held
/// from its first and reached by the key its face's place names ([`GroupKey`]); the
/// transport, transmit state and
/// cells each join places in it ([`GroupRow`]); and the group's member table, which each join's
/// session is stepped over and renews. What a join hands its session, its read slot and its records reaches the row by a handle
/// ([`SlotRef`]); no `&mut` of a row is made, so a handle stays good while the join is replaced.
pub(super) struct GroupSlot<
    K: ?Sized + DynSink,
    C: ClockSource,
    G: SplitGroup,
    Abi: EngineCallbacks,
> {
    // The join goes first, then what its handles reached, the row in its own order, then the
    // member table.
    held: core::cell::UnsafeCell<Option<GroupFace<K, C, G, Abi>>>,
    /// The place of the group's session, where the read steps it, which the group's read slot
    /// alone reaches (`GroupPump`), across the group's joins.
    place: core::cell::UnsafeCell<GroupPlace<SessionLink<K, C, G>>>,
    row: GroupRow,
    /// What the row's current join received (`transport-stats`), renewed as the row's cells are:
    /// what it sent, its link counts (`GroupFace::stats_report`).
    #[cfg(feature = "transport-stats")]
    stats: core::cell::UnsafeCell<GroupStats<super::LinkRuntime<C, K>>>,
    members: MemberPlace,
    /// What the members' buffers are claimed of, which the group's read slot alone reaches, as it
    /// does the place.
    rejoin: core::cell::UnsafeCell<MemberRejoin>,
    /// The send place of the group's row in the face table, which the open names as it makes the
    /// group's face (`Session::make_groups`): what a step's own sends are tried through
    /// (`RowSends`), and a member's answer is written under, the place waited for
    /// (`GroupNotes::lend_row`). `None` before the open made that face. Held as a thin
    /// callback: the face table's row is `direct::DirectFace<L, C>`, of the stack `L`,
    /// and a row of groups is of the stack's sink, clock and group transport alone (`K`, `C`,
    /// `G`), from which `L` is not found (`K` and `G` are its associated types), so the
    /// row's type cannot be named here without every type of this module taking `L`.
    row_place: Cell<Option<GroupRowPlace<'static, K, C>>>,
    /// The group as the open was handed it, its endpoint read once into what each join is opened
    /// from ([`JoinsToRead::read_into`]): the session's one copy of the group, its endpoint's text as written
    /// in the plan, which a member's row is reported by too (`GroupEndpoints`), or why the
    /// endpoint names no group. Written after the open only by the join that names the interface the
    /// endpoint leaves to it (`EngineState::choose_interface`), and read through [`Self::join`].
    join: core::cell::UnsafeCell<ReadJoin>,
    /// The port the group's first join was joined on, kept for every join after it
    /// ([`JoinedGroup`]); `None` before the first join the stack kept. A build whose joiners
    /// keep no port (no `group-port-kept`, no program's transport) holds none.
    #[cfg(any(feature = "group-port-kept", feature = "app-transport"))]
    port: Cell<Option<u16>>,
}

impl<
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupSlot<K, C, G, Abi>
{
    /// A row that holds no join, made in `slot`, where it stays: the member table's room is left
    /// as it is, so a row of kilobytes is made with no copy of them in a frame. Its members'
    /// buffers are claimed of `chains`, and its member table's index hashes under the keys `drawn`
    /// for the session, whose joins of the group say the life drawn beside them.
    fn init_in(
        slot: &mut core::mem::MaybeUninit<Self>,
        join: (usize, &GroupJoin<&str>),
        joins: JoinsToRead<'_>,
        chains: &super::ChainSource,
        drawn: GroupsDrawn,
    ) {
        let at = slot.as_mut_ptr();
        // SAFETY: `at` is storage for one row, each field written once here; the member table's
        // place is made where it lies, as a `MaybeUninit` of its own type.
        unsafe {
            core::ptr::addr_of_mut!((*at).held).write(core::cell::UnsafeCell::new(None));
            GroupRow::init_in(
                &mut *core::ptr::addr_of_mut!((*at).row).cast::<core::mem::MaybeUninit<GroupRow>>(),
                drawn.life,
            );
            #[cfg(feature = "transport-stats")]
            core::ptr::addr_of_mut!((*at).stats)
                .write(core::cell::UnsafeCell::new(GroupStats::default()));
            core::ptr::addr_of_mut!((*at).row_place).write(Cell::new(None));
            joins.read_into(
                join,
                core::cell::UnsafeCell::raw_get(core::ptr::addr_of!((*at).join)),
            );
            let from = first_numbers(&*(*at).join.get());
            core::ptr::addr_of_mut!((*at).place)
                .write(core::cell::UnsafeCell::new(GroupPlace::empty(from)));
            #[cfg(any(feature = "group-port-kept", feature = "app-transport"))]
            core::ptr::addr_of_mut!((*at).port).write(Cell::new(None));
            MemberPlace::init_in_keyed(
                &mut *core::ptr::addr_of_mut!((*at).members)
                    .cast::<core::mem::MaybeUninit<MemberPlace>>(),
                drawn.member_keys,
            );
            core::ptr::addr_of_mut!((*at).rejoin).write(core::cell::UnsafeCell::new(
                MemberRejoin::new(
                    <crate::ChainPolicy as wz_runtime_coop::reassembly_rx::ChainStore<
                        crate::arena::LinkCellFlag,
                    >>::member_chains(
                        chains, GROUP_CHAINS.unwrap_or(usize::MAX)
                    ),
                ),
            ));
        }
    }

    /// The group as the open was handed it.
    fn join(&self) -> &ReadJoin {
        // SAFETY: the join lies whole in the row, written over only as the group is joined, under
        // the session's lock and with the row's read slot held (`EngineState::choose_interface`);
        // what reads it holds one of the two while the reference lives.
        unsafe { &*self.join.get() }
    }

    /// The UDP group the row's endpoint names, as the open read it; `None` for an endpoint of
    /// another kind or one that names no group.
    fn udp(&self) -> Option<&wz_session_core::group_locator::UdpGroup> {
        self.join().endpoint.as_ref().ok()?.locator().udp()
    }
}

/// The key of a group's row of the face table's groups' store, found from the place of the group's
/// face ([`Groups::key_at`]): how the face table, which holds what every face has, names what a
/// group alone has. The row's join is reached through the range by its key ([`Groups::group`]),
/// so a join is borrowed as the face table is.
#[cfg(feature = "multicast-beside-unicast")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GroupKey(usize);
/// Where the session's transport is its one group (no `multicast-beside-unicast`), the table holds
/// that group's row alone, and the key of its place names nothing past its being the group's.
#[cfg(not(feature = "multicast-beside-unicast"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GroupKey;

/// The place of the face table the first group's face lies at, the one after the dial role's: the
/// group in row `k` of the config's groups lies at `FIRST_GROUP_PLACE + k` (`group_place`),
/// taken at the open before any other face. A subtype row shares its supertype row's key, so the
/// table of groups needs no key stored in any face's record.
pub(super) const FIRST_GROUP_PLACE: usize = 1;

/// The place of the face table the group in row `row` of the config's groups lies at; `None` past
/// the address space. A session whose transport is its one group reads its place as
/// `FIRST_GROUP_PLACE` itself.
#[cfg(any(feature = "multicast-beside-unicast", test))]
pub(super) const fn group_place(row: usize) -> Option<usize> {
    FIRST_GROUP_PLACE.checked_add(row)
}

/// Which of the session's groups one is, in the order its config lists them: its row of the
/// session's table of groups, and what its link's slot is numbered by (`link_sets::group`). A type
/// of its own, as the place of the group's face in the face table counts the same groups from
/// [`FIRST_GROUP_PLACE`] on, and a place read for this names the next group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NthGroup(usize);

impl NthGroup {
    /// The group in row `row` of the config's groups.
    pub(super) const fn of_config(row: usize) -> Self {
        Self(row)
    }

    /// The group whose face lies at place `at` of the face table, as `group_place` places it;
    /// `None` for a place before the groups'. The one reading of a place as a group.
    pub(super) const fn at_place(at: usize) -> Option<Self> {
        match at.checked_sub(FIRST_GROUP_PLACE) {
            Some(row) => Some(Self(row)),
            None => None,
        }
    }

    /// The place of the face table its face lies at; `None` past the address space.
    #[cfg(feature = "call-cause")]
    pub(super) const fn place(self) -> Option<usize> {
        FIRST_GROUP_PLACE.checked_add(self.0)
    }

    /// Its row of the config's groups.
    pub(super) const fn row(self) -> usize {
        self.0
    }
}

/// A handle on a group's row of the session's table of groups ([`GroupSlot`]), which the row's
/// joins, the read slot that steps the group and the group's session task hold: the row lies where
/// the open made it until the session's state goes, after every holder of a handle.
pub(super) struct SlotRef<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup, Abi: EngineCallbacks>(
    core::ptr::NonNull<GroupSlot<K, C, G, Abi>>,
);

impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup, Abi: EngineCallbacks> Clone
    for SlotRef<K, C, G, Abi>
{
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup, Abi: EngineCallbacks> Copy
    for SlotRef<K, C, G, Abi>
{
}

impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup, Abi: EngineCallbacks>
    SlotRef<K, C, G, Abi>
{
    fn slot(&self) -> &GroupSlot<K, C, G, Abi> {
        // SAFETY: the row lies where the open made it while a handle is used (`Groups::slot`),
        // and is reached through shared references alone.
        unsafe { self.0.as_ref() }
    }

    /// What the row holds of its current join, and the join's cells.
    fn row(&self) -> &GroupRow {
        &self.slot().row
    }

    /// What the row's current join received, as its session counts it.
    #[cfg(feature = "transport-stats")]
    fn stats(&self) -> &GroupStats<super::LinkRuntime<C, K>> {
        // SAFETY: the counters lie whole in the row, written over only as a join begins
        // (`Self::begin`), which no reference made through the row is live across.
        unsafe { &*self.slot().stats.get() }
    }

    /// Renew what the row keeps of its current join for the one that begins, answering its cells.
    ///
    /// # Safety
    ///
    /// As [`GroupRow::begin`]'s.
    unsafe fn begin(&self) -> &RowCells {
        #[cfg(feature = "transport-stats")]
        // SAFETY: by the caller.
        unsafe {
            *self.slot().stats.get() = GroupStats::default()
        };
        // SAFETY: by the caller.
        unsafe { self.row().begin() }
    }

    /// The row's member table.
    fn members(&self) -> &MemberPlace {
        &self.slot().members
    }

    /// The place of the group's session in the row, which the group's read slot alone reaches.
    fn place(&self) -> core::ptr::NonNull<GroupPlace<SessionLink<K, C, G>>> {
        // SAFETY: an `UnsafeCell`'s pointer is never null.
        unsafe { core::ptr::NonNull::new_unchecked(self.slot().place.get()) }
    }

    /// Whether no wait holds the transport of a session the group's read slot let go of, so a join may
    /// write its own there (`GroupPlace::let_go`).
    #[cfg(wz_holds_reads)]
    pub(super) fn receive_is_free(&self) -> bool {
        // SAFETY: the place lies in the row (`Self::place`); the word is an atomic, which every
        // holder reaches.
        unsafe { &(*self.place().as_ptr()).held }.is_free()
    }

    /// Hold the socket the group receives on for a wait that names it (`GroupPlace::hold_for_wait`).
    #[cfg(wz_holds_reads)]
    pub(super) fn hold_receive(&self) -> bool {
        // SAFETY: the place lies in the row, which stands until the session's state goes; the wait
        // holds the session.
        unsafe { GroupPlace::hold_for_wait(self.place()) }
    }

    /// Let go of a hold [`Self::hold_receive`] gave: whether the group may be joined again for it
    /// (`GroupPlace::let_go_wait`).
    ///
    /// # Safety
    ///
    /// The caller has such a hold, and lets go of it once.
    #[cfg(wz_holds_reads)]
    pub(super) unsafe fn let_go_receive(&self) -> bool {
        // SAFETY: as [`Self::hold_receive`]'s, and the caller's.
        unsafe { GroupPlace::let_go_wait(self.place()) }
    }

    /// What the members' buffers are claimed of, which the group's read slot alone reaches.
    fn member_rejoin(&self) -> core::ptr::NonNull<MemberRejoin> {
        // SAFETY: an `UnsafeCell`'s pointer is never null.
        unsafe { core::ptr::NonNull::new_unchecked(self.slot().rejoin.get()) }
    }

    /// The send place of the group's row in the face table, once the open named it.
    fn row_place(&self) -> Option<GroupRowPlace<'_, K, C>> {
        self.slot().row_place.get()
    }

    /// Name the send place of the group's row in the face table, `row`, which the group's sends
    /// are written through: once, as the open makes the group's face, under the session's lock
    /// (`Session::make_groups`).
    pub(super) fn seat_row(&self, row: GroupRowPlace<'static, K, C>) {
        self.slot().row_place.set(Some(row));
    }

    /// The send part of the group's row (`GroupTx`) for the join whose link's actions are
    /// `actions`, `wake` what it leaves the row due by: placed beside the link it sends on, and let
    /// go of with it. What the join is, and its cells, it reaches where the group's row holds them. The
    /// link's frames are numbered on from the last join's, which the group's place holds until the
    /// join's session is written there.
    pub(super) fn send_part(
        &self,
        actions: super::LinkHandle<C, K>,
        wake: super::direct::RowWake,
    ) -> GroupTx<K, C> {
        // SAFETY: a part is made as its row is joined, under the session's lock with no step of the
        // group under way, so no reference that changes the place is live.
        if let Some(numbers) = unsafe { self.place().as_ref() }.left() {
            actions.go_on_from(numbers);
        }
        GroupTx {
            actions,
            // SAFETY: the row lies in the session's table of groups, where the open made it, and
            // does not move until the session's state goes, after the face table's rows, whose send
            // places hold the part; it is written with no holder of the part reading it
            // (`GroupRow::begin`).
            row: unsafe { InRow::at(core::ptr::NonNull::from(self.row())) },
            steps: RowSteps {
                wake,
                answered: Cell::new(false),
                answered_ms: Cell::new(0),
                let_go: LetGo(Cell::new(LetGo::NEVER)),
                #[cfg(any(feature = "interest-answer", feature = "liveliness"))]
                turn_ms: Cell::new(0),
                #[cfg(feature = "interest-answer")]
                answers_ms: Cell::new(0),
                #[cfg(feature = "interest-answer")]
                answers_wait: Cell::new(AnswerWait::Members),
                #[cfg(feature = "interest-answer")]
                answers_wide: Cell::new(0),
                // No count is zero then before it wrapped, which `stood` reads as no put that waits.
                #[cfg(all(wz_peer_progress, wz_face_places, wz_send_waits))]
                aside: Cell::new(u32::MAX),
                #[cfg(all(wz_peer_progress, wz_face_places, wz_send_waits))]
                stood: Cell::new(0),
                #[cfg(wz_group_beside)]
                dues: Cell::new(KeptDues::NONE_YET),
            },
        }
    }

    /// The group as the session's rules judge its current join, `None` where the session does not
    /// govern its groups: what a member's records are judged by as they are read
    /// (`direct::RecordActions::ingress_peer`).
    #[cfg(feature = "access-acl-multicast")]
    pub(super) fn governed(&self) -> Option<&RowCells> {
        let cells = self.row().cells();
        cells.governs().then_some(cells)
    }
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup, Abi: EngineCallbacks>
    SlotRef<K, C, G, Abi>
{
    /// What the group's session reads of the row as it is opened, stepped and stopped
    /// ([`RunRow`]): reached only by the row's read slot, whose session a join wrote once it
    /// placed its transmit state.
    fn run(&self) -> RunRow<'_> {
        let row = self.row();
        RunRow {
            table: self.members(),
            params: row.params(),
            cells: row.cells(),
            // SAFETY: by this body's contract, what the read slot's holder reads of the row.
            slot: unsafe { ReadSlot::held() },
            #[cfg(feature = "transport-stats")]
            stats: self.stats(),
            #[cfg(feature = "link-times")]
            keep_alives: row.facts().keep_alives,
            #[cfg(feature = "group-key-form")]
            list: row.facts().list.as_ref(),
        }
    }
}

/// The face table's groups' store: each place a group's row, of the rows the session's groups'
/// owner holds ([`GroupRows`]), one after another.
pub(super) type GroupPlaces<K, C, G, Abi> = Strided<GroupSlot<K, C, G, Abi>>;

/// A group a session joins, its endpoint read into what its joins are opened from, or why the
/// endpoint names no group: a refusal the open judges where it joins the group
/// (`Groups::group_judged`).
pub(super) type ReadJoin = GroupJoin<Result<GroupPlan, super::Refusal>>;

/// The numbers the first join of the group `join` numbers its frames from: the origin its endpoint
/// states.
fn first_numbers(join: &ReadJoin) -> NextNumbers {
    #[cfg(feature = "link-settings")]
    let origin = (join.endpoint.as_ref().ok()).and_then(|plan| plan.stated().initial_sn());
    #[cfg(not(feature = "link-settings"))]
    let origin = {
        let _ = join;
        None
    };
    NextNumbers::from_origin(origin.unwrap_or_default())
}

/// Say in the log that the session does not join its group `endpoint`, for `why`, and tries it no
/// more.
#[cold]
#[inline(never)]
pub(super) fn tell_not_joined(endpoint: &str, why: super::Refusal) {
    crate::host_refusal::tell(
        format_args!("group {endpoint}"),
        "the session does not join it",
        format_args!("{}; not tried again", why.told()),
    );
}

/// The groups an open joins, each read where its row lies ([`Self::read_into`]): the joins as the
/// open was handed them and what `statements` makes for each, held by reference, so no group's plan
/// is a value of the frame that makes the rows.
#[derive(Clone, Copy)]
pub(super) struct JoinsToRead<'a> {
    joins: &'a [GroupJoin<&'a str>],
    #[cfg(feature = "link-settings")]
    statements: &'a wz_session_core::link_settings::RowStatements,
}

impl<'a> JoinsToRead<'a> {
    /// `joins`, each to be read beside the statement `statements` makes for it.
    pub(super) fn of(
        joins: &'a [GroupJoin<&'a str>],
        #[cfg(feature = "link-settings")]
        statements: &'a wz_session_core::link_settings::RowStatements,
    ) -> Self {
        Self {
            joins,
            #[cfg(feature = "link-settings")]
            statements,
        }
    }

    /// `join`, the config's in its row `row`, with its endpoint read, once, beside the statement
    /// made for that row.
    fn read(self, (row, join): (usize, &GroupJoin<&str>)) -> ReadJoin {
        #[cfg(not(feature = "link-settings"))]
        let _ = row;
        join.with_endpoint(|endpoint| {
            GroupPlan::read(
                endpoint,
                wz_runtime_coop::group_transport::GroupOptions {
                    loopback: join.loopback,
                },
                #[cfg(feature = "link-settings")]
                self.statements.of(Some(super::EndpointAt::Group(row))),
            )
        })
    }

    /// `join` read into `place`, a row's join. Out of line, so the plan's copies are of this
    /// frame alone, gone before the row's next part is made.
    ///
    /// # Safety
    ///
    /// `place` is valid for a write of one join, which nothing reads before it.
    #[inline(never)]
    unsafe fn read_into(self, join: (usize, &GroupJoin<&str>), place: *mut ReadJoin) {
        let (_, stated) = join;
        // SAFETY: the caller's contract, which has the place hold the join written into it here.
        let read = unsafe {
            place.write(self.read(join));
            &(*place).endpoint
        };
        // Told here, as no row keeps the text of an endpoint that names no group, and of the row's
        // own plan: one kept to be asked is a second of them on this frame.
        if wz_session_core::diag::Doublings::TELLS {
            if let Err(why) = read {
                tell_not_joined(stated.endpoint, *why);
            }
        }
    }
}

/// The life of the rows the tests make.
#[cfg(test)]
const TEST_LIFE: u32 = 7;

/// What an open draws of its source for the session's groups.
#[derive(Clone)]
pub(super) struct GroupsDrawn {
    /// The keys the groups' members hash under.
    pub(super) member_keys: MemberKeys,
    /// The number of the life the session is ([`JoinLife`]): one for each of its groups and every
    /// join of them, as what the session declares stands from one to the next.
    pub(super) life: u32,
}

/// The number of a life, which no other session of this node has: drawn, so a node that starts again
/// and remembers nothing says another, and never 0, which says none.
pub(super) fn draw_life<E: wz_session_core::entropy::EntropySource>(
    entropy: &mut E,
) -> Result<u32, wz_session_core::entropy::EntropyUnavailable> {
    let mut number = [0; 4];
    entropy.try_fill_bytes(&mut number)?;
    Ok(u32::from_le_bytes(number).max(1))
}

#[cfg(test)]
mod life_tests;

/// The groups' rows, lent by the arena at the open. A row never moves while the rows stand.
type GroupRowStore<K, C, G, Abi> = BoundedVec<GroupSlot<K, C, G, Abi>, { usize::MAX }, Lent>;

/// The groups' rows as the open's lend lent them, none made: each is made where it lies once the
/// keys its member table hashes under are drawn (`GroupRows::over`).
pub(super) struct LentGroupRows<
    K: ?Sized + DynSink + 'static,
    C: ClockSource + 'static,
    G: SplitGroup + 'static,
    Abi: EngineCallbacks,
>(UnmadeTable<GroupSlot<K, C, G, Abi>, { usize::MAX }>);

/// No rows: what the open's hold keeps once the rows are made over what it held.
impl<
        K: ?Sized + DynSink + 'static,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > Default for LentGroupRows<K, C, G, Abi>
{
    fn default() -> Self {
        Self(UnmadeTable::default())
    }
}

/// The most bytes a group's state takes on a 32-bit MCU, but for the holders that name a type of the
/// stack, which are read on the host (`Session::GROUP_HELD_BYTES`). It is the sum that a device's
/// memory is held to, so a holder may grow by what another gives back. Raised only as a decision to
/// take more of every device.
#[cfg(all(target_pointer_width = "32", target_os = "none"))]
const GROUP_STATE_MOST: usize = 7_276;

// In the form `--no-default-features --features group` (`forms coop-group-image` of
// scripts/lib/lane_forms.toml, which Layer G checks).
#[cfg(all(target_pointer_width = "32", target_os = "none"))]
const _: () = {
    use core::mem::size_of;
    let state = size_of::<GroupRow>()
        + size_of::<MemberPlace>()
        + size_of::<MemberRejoin>()
        + size_of::<Option<GroupPlan>>();
    assert!(
        state <= GROUP_STATE_MOST,
        "a group's state takes more than it may"
    );
};

impl<L: super::CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    super::Session<L, C, Abi>
{
    /// The bytes of one group's row of the session's groups' rows, a row the open lays out where
    /// the arena holds it (`crate::arena::ArenaPlan::lay_group_rows`).
    pub(crate) const GROUP_ROW_BYTES: usize =
        core::mem::size_of::<GroupSlot<super::SinkOf<L>, C, super::GroupOf<L>, Abi>>();

    /// The bytes of each holder of a group's state in this session's form, by name: first the
    /// three held apart (the group's row of the table of groups, its row of the read slots and its
    /// send part), then the parts of the group's row.
    #[cfg(all(test, wz_group_bytes, target_os = "linux", target_pointer_width = "64"))]
    pub(crate) const GROUP_HELD_BYTES: [(&'static str, usize); 12] = [
        (
            "group row",
            core::mem::size_of::<GroupSlot<super::SinkOf<L>, C, super::GroupOf<L>, Abi>>(),
        ),
        (
            "read slot",
            core::mem::size_of::<GroupPump<super::SinkOf<L>, C, super::GroupOf<L>, Abi>>(),
        ),
        (
            "send part",
            core::mem::size_of::<GroupTx<super::SinkOf<L>, C>>(),
        ),
        (
            "join",
            core::mem::size_of::<Option<GroupFace<super::SinkOf<L>, C, super::GroupOf<L>, Abi>>>(),
        ),
        (
            "session place",
            core::mem::size_of::<GroupPlace<SessionLink<super::SinkOf<L>, C, super::GroupOf<L>>>>(),
        ),
        ("join row", core::mem::size_of::<GroupRow>()),
        (
            "join parameters",
            core::mem::size_of::<Option<MulticastParams>>(),
        ),
        ("join facts", core::mem::size_of::<Option<JoinFacts>>()),
        ("row cells", core::mem::size_of::<RowCells>()),
        ("member table", core::mem::size_of::<MemberPlace>()),
        ("member buffers", core::mem::size_of::<MemberRejoin>()),
        ("plan", core::mem::size_of::<Option<GroupPlan>>()),
    ];

    /// Where the session in the place of the group in row `row` of the config's groups holds its
    /// transport's receive half, by its address, and whether the session was opened: `None` where
    /// the place holds none. Read between two of a test's steps, with no read task, so no step of
    /// the group is under way.
    #[cfg(all(test, feature = "std", feature = "app-transport", feature = "listen"))]
    pub(crate) fn group_session_at(&self, row: usize) -> Option<(usize, bool)> {
        let held = self.lock();
        let slot = super::groups_of(&held.0.faces).slot(row)?;
        // SAFETY: the place lies in the group's row while the session stands, and no step of the
        // group, its one writer, is under way while the session's lock is held between two steps.
        let place = unsafe { slot.place().as_ref() };
        place.transport().map(|transport| {
            (
                core::ptr::from_ref(&transport.rx).cast::<()>() as usize,
                place.holds(),
            )
        })
    }
}

/// The rows of the session's groups (`EngineHalf::groups`), a row for each group the config
/// states, in the config's order, made at the open (`crate::arena::ArenaPlan::lay_group_rows`)
/// and dropped before the session's transport, each row's group part holding what a group alone
/// has. What owns the rows, and nothing more: they are read through the face table's groups' store
/// alone ([`Self::places`], [`Groups`]), so the session keeps no index of its groups beside its
/// faces.
pub(super) struct GroupRows<
    K: ?Sized + DynSink + 'static,
    C: ClockSource + 'static,
    G: SplitGroup + 'static,
    Abi: EngineCallbacks,
> {
    rows: GroupRowStore<K, C, G, Abi>,
}

/// The endpoints of the session's groups, as written, by the config's row of each: what a member's
/// row is reported by (`wz_session_core::face::RowTexts::endpoint`), read off the plan each
/// group's joins are opened from, the session's one copy of the text. A trait so the faces' texts
/// name the face table's groups' store with no type of its stack. Read by the connectivity reader alone.
#[cfg(feature = "connectivity")]
pub(super) trait GroupEndpoints {
    /// The endpoint of the config's group `row`, as written; empty where none is read.
    fn endpoint(&self, row: usize) -> &str;
}

#[cfg(feature = "connectivity")]
impl<
        K: ?Sized + DynSink + 'static,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupEndpoints for GroupPlaces<K, C, G, Abi>
{
    fn endpoint(&self, row: usize) -> &str {
        Groups::of(self)
            .plan(row)
            .map_or("", |plan| plan.locator().endpoint())
    }
}

impl<
        K: ?Sized + DynSink + 'static,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupRows<K, C, G, Abi>
{
    /// The rows of `rows` groups at `at` of `laid`, where the plan laid them out, none made.
    pub(super) fn laid_rows(laid: &Laid, at: At, rows: usize) -> LentGroupRows<K, C, G, Abi> {
        LentGroupRows(laid.unmade(at, rows))
    }

    /// The rows `lent` holds, one of them made where it lies for each of `joins`.
    pub(super) fn over(
        lent: LentGroupRows<K, C, G, Abi>,
        joins: JoinsToRead<'_>,
        chains: &super::ChainSource,
        drawn: GroupsDrawn,
    ) -> Self {
        Self::filled(lent.0.table(), joins, chains, drawn)
    }

    /// A row made in `table` for each of `joins`, as many as it takes and the build's groups count
    /// (`GROUP_FACES`), its members' buffers claimed of `chains` and what is of the session in it
    /// as `drawn`.
    fn filled(
        mut table: GroupRowStore<K, C, G, Abi>,
        joins: JoinsToRead<'_>,
        chains: &super::ChainSource,
        drawn: GroupsDrawn,
    ) -> Self {
        for join in joins
            .joins
            .iter()
            .take(crate::arena::GROUP_FACES)
            .enumerate()
        {
            let drawn = drawn.clone();
            let made = |row: &mut core::mem::MaybeUninit<GroupSlot<K, C, G, Abi>>| {
                GroupSlot::init_in(row, join, joins, chains, drawn);
            };
            // SAFETY: `made` leaves a whole row in the place it is handed, and does not unwind.
            if unsafe { table.push_in_place(made) }.is_none() {
                break;
            }
        }
        Self { rows: table }
    }

    /// The face table's groups' store over these rows: what an open lays the table's store over
    /// once the rows are made (`FaceTable::replace_group_store`).
    pub(super) fn places(&self) -> GroupPlaces<K, C, G, Abi> {
        let rows: &[GroupSlot<K, C, G, Abi>] = &self.rows;
        // SAFETY: the rows lie one after another in the table's buffer, a row apart, which stays
        // where it is while the rows stand; the face table that holds the store goes before the
        // rows (`Session`'s drop), and reaches them through shared references alone.
        unsafe {
            Strided::over(
                core::ptr::NonNull::from(rows).cast(),
                core::mem::size_of::<GroupSlot<K, C, G, Abi>>(),
                rows.len(),
            )
        }
    }

    /// The store of no row: what the face table's groups' store is written over before the rows
    /// are made.
    pub(super) fn no_places() -> GroupPlaces<K, C, G, Abi> {
        // SAFETY: a store of no row hands out no place.
        unsafe {
            Strided::over(
                core::ptr::NonNull::dangling(),
                core::mem::size_of::<GroupSlot<K, C, G, Abi>>(),
                0,
            )
        }
    }
}

/// The session's groups as the face table's groups' store reaches them ([`GroupPlaces`]): each
/// group's row by the config's row of the group, or by the key the place of the group's face
/// names. Read through shared references alone.
pub(super) struct Groups<
    'a,
    K: ?Sized + DynSink + 'static,
    C: ClockSource + 'static,
    G: SplitGroup + 'static,
    Abi: EngineCallbacks,
>(&'a GroupPlaces<K, C, G, Abi>);

impl<
        K: ?Sized + DynSink + 'static,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > Clone for Groups<'_, K, C, G, Abi>
{
    fn clone(&self) -> Self {
        *self
    }
}

impl<
        K: ?Sized + DynSink + 'static,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > Copy for Groups<'_, K, C, G, Abi>
{
}

impl<
        'a,
        K: ?Sized + DynSink + 'static,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > Groups<'a, K, C, G, Abi>
{
    /// The groups the face table's groups' store `places` reaches.
    pub(super) fn of(places: &'a GroupPlaces<K, C, G, Abi>) -> Self {
        Self(places)
    }

    /// The group part of the range's row `at`; `None` past the rows.
    fn at(self, at: usize) -> Option<&'a GroupSlot<K, C, G, Abi>> {
        let row = self.0.made(at)?;
        // SAFETY: a row the store names lies whole in the rows the open made (`GroupRows::filled`),
        // which stand while the face table that holds the store does, and is reached through shared
        // references alone.
        Some(unsafe { row.as_ref() })
    }

    /// How many rows the range holds.
    fn rows(self) -> usize {
        self.0.places()
    }

    /// The row of the config's group `row`; `None` past the rows.
    #[cfg(feature = "multicast-beside-unicast")]
    fn row(self, row: usize) -> Option<&'a GroupSlot<K, C, G, Abi>> {
        self.at(row)
    }

    /// The row of the config's group `row`: the session's one group's, the first; `None` past
    /// it, or where the config names no group.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    fn row(self, row: usize) -> Option<&'a GroupSlot<K, C, G, Abi>> {
        self.at(0).filter(|_| row == 0)
    }

    /// The row `key` names.
    #[cfg(feature = "multicast-beside-unicast")]
    fn keyed(self, key: GroupKey) -> Option<&'a GroupSlot<K, C, G, Abi>> {
        self.at(key.0)
    }

    /// The row `key` names: the session's one group's.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    fn keyed(self, GroupKey: GroupKey) -> Option<&'a GroupSlot<K, C, G, Abi>> {
        self.at(0)
    }

    /// The group the session joins by row `row`, as its open was handed it; `None` past the rows.
    pub(super) fn join(self, row: usize) -> Option<&'a ReadJoin> {
        self.row(row).map(GroupSlot::join)
    }

    /// What the joins of the group `row` are opened from; `None` past the rows, or for an
    /// endpoint that names no group.
    pub(super) fn plan(self, row: usize) -> Option<&'a GroupPlan> {
        self.join(row)?.endpoint.as_ref().ok()
    }

    /// What the rows say of the config's group `row` as a join of it hands it the stack: each
    /// UDP group a join was kept of, by its endpoint as the open read it, with the port kept in its
    /// row, and the place in `row`'s row its first join keeps its port in; `None` past the rows.
    /// The session holds a row for each group it joins, so the stack needs no table of its own.
    #[cfg(any(feature = "group-port-kept", feature = "app-transport"))]
    pub(super) fn joined_at(self, row: usize) -> Option<JoinedGroup<'a>> {
        let slot = self.row(row)?;
        let kept = (0..self.rows())
            .filter_map(move |at| self.at(at))
            .filter_map(|slot| Some((slot.udp()?, slot.port.get()?)));
        Some(JoinedGroup::read(slot.udp(), &slot.port, kept))
    }

    /// The first of the config's groups that is on the port of a group before it which links that
    /// give `apart` cannot tell it from: what refuses the config before any of them is joined, by
    /// the verdict a join reads of the groups joined before it ([`JoinedGroup::port_of`]).
    #[cfg(any(feature = "group-port-kept", feature = "app-transport"))]
    pub(super) fn shares_a_port(self, apart: GroupsApart) -> Option<usize> {
        let udp = move |at| self.at(at).and_then(GroupSlot::udp);
        (0..self.rows()).find(|row| {
            udp(*row).is_some_and(|group| {
                (0..*row).filter_map(udp).any(|before| {
                    on_one_port(group, before) && !apart.parts(GroupsApart::of_pair(group, before))
                })
            })
        })
    }

    /// The handle on the row of the config's group `row`; `None` past the rows.
    pub(super) fn slot(self, row: usize) -> Option<SlotRef<K, C, G, Abi>> {
        self.row(row)
            .map(|slot| SlotRef(core::ptr::NonNull::from(slot)))
    }

    /// The key of the row of the config's group `row`; `None` past the rows.
    pub(super) fn key(self, row: usize) -> Option<GroupKey> {
        #[cfg(feature = "multicast-beside-unicast")]
        let key = GroupKey(row);
        #[cfg(not(feature = "multicast-beside-unicast"))]
        let key = GroupKey;
        self.row(row).map(|_| key)
    }

    /// The key of the row of the group whose face lies at place `at` of the face table
    /// ([`group_place`]); `None` for a place before the groups' or past the rows. Whether the
    /// place holds a group is its kind's to say, which the caller reads.
    pub(super) fn key_at(self, at: usize) -> Option<GroupKey> {
        self.key(NthGroup::at_place(at)?.row())
    }

    /// The group the row `key` names holds, while it holds a join of it.
    pub(super) fn group(self, key: GroupKey) -> Option<&'a GroupFace<K, C, G, Abi>> {
        // SAFETY: a join is changed only with the face table borrowed unique (`GroupsMut`), and
        // the row's other handles (`SlotRef`) never reach it, so no unique borrow of it is live
        // beside this shared one.
        self.keyed(key)
            .and_then(|slot| unsafe { &*slot.held.get() }.as_ref())
    }

    /// The groups the rows hold, in the order of the rows: the session's walk of every group it
    /// joined, which needs no face.
    #[cfg(feature = "multicast-beside-unicast")]
    pub(super) fn joins(self) -> impl Iterator<Item = &'a GroupFace<K, C, G, Abi>> + 'a {
        // SAFETY: as in `Self::group`.
        (0..self.rows())
            .filter_map(move |at| self.at(at))
            .filter_map(|slot| unsafe { &*slot.held.get() }.as_ref())
    }

    /// The group the session's transport is, while a join of it is held: no walk, as the range
    /// holds its one row.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    pub(super) fn joins(self) -> impl Iterator<Item = &'a GroupFace<K, C, G, Abi>> + 'a {
        // SAFETY: as in `Self::group`.
        self.at(0)
            .and_then(|slot| unsafe { &*slot.held.get() }.as_ref())
            .into_iter()
    }
}

/// [`Groups`], to change: made of the face table borrowed unique (`super::groups_of_mut`), so it
/// is the one borrow of every group's join while it stands.
pub(super) struct GroupsMut<
    'a,
    K: ?Sized + DynSink + 'static,
    C: ClockSource + 'static,
    G: SplitGroup + 'static,
    Abi: EngineCallbacks,
>(Groups<'a, K, C, G, Abi>);

impl<
        'a,
        K: ?Sized + DynSink + 'static,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupsMut<'a, K, C, G, Abi>
{
    /// The groups the face table's groups' store `places` reaches, to change.
    ///
    /// # Safety
    ///
    /// The face table whose groups' store `places` is stays borrowed unique for `'a`, this
    /// shared borrow of its range made of that one.
    pub(super) unsafe fn of(places: &'a GroupPlaces<K, C, G, Abi>) -> Self {
        Self(Groups(places))
    }

    /// Hold `group` in the row of the config's group `row`, the join it replaces let go of.
    pub(super) fn hold(&mut self, row: usize, group: GroupFace<K, C, G, Abi>) {
        if let Some(slot) = self.0.row(row) {
            // SAFETY: the face table is borrowed unique for `'a` (`Self::of`), so this is the one
            // borrow of the row's join.
            unsafe { *slot.held.get() = Some(group) };
        }
    }

    /// Let go of the first join the rows hold, answering the place of its face; `None` once no
    /// row holds one. The rows stay.
    pub(super) fn let_go_next(&mut self) -> Option<usize> {
        let groups = self.0;
        // SAFETY: as in `Self::hold`.
        let group = (0..groups.rows())
            .filter_map(|at| groups.at(at))
            .find_map(|slot| unsafe { (*slot.held.get()).take() })?;
        Some(group.at())
    }
}

/// The tick of a group's lease sweep, in milliseconds, which its task is due on while it holds a
/// member (and while its socket holds back a datagram), and the longest a read waits for a group
/// whose stack gives no wait for its input: the tick of the tokio engine's group face, shorter
/// than any beacon interval an ABI advertises.
pub(crate) const GROUP_TICK_MS: u32 = 50;
/// The Interests of members met since the last JOIN, kept in the rows of the group's side
/// (`TableViewMut::owe_member_interest`): what `RowCells::awaits` says waits for the next.
pub(super) const AWAITS_ASKS: u8 = 1;
/// This session's own ask of what a member met again declared (`GroupFace::ask_returned`).
pub(super) const AWAITS_OWN_ASK: u8 = 2;
/// What stands of the session's declarations, told the members whose rows say they are owed it
/// (`GroupNotes::owe_newcomers`): one met in a life that heard none of them, and one whose Interest no
/// row could keep, in place of its answer.
pub(super) const AWAITS_TELLING: u8 = 4;
/// The longest the members' Interests wait for one answer to all of them
/// ([`GroupNotes::keep_asked`]): a member that asks waits for it.
#[cfg(feature = "interest-answer")]
const ANSWERS_APART_MS: u8 = 50;
/// How many members are answered one by one, as they ask.
#[cfg(feature = "interest-answer")]
const FEW_MEMBERS: u8 = 3;
/// How often a step looks whether it is time, and how far two datagrams of one round lie apart.
#[cfg(feature = "interest-answer")]
const ANSWERS_TICK_MS: u8 = 5;
/// Among how many such steps a datagram of a round draws its own, at most
/// ([`GroupNotes::answers_apart_ms`]).
#[cfg(feature = "interest-answer")]
const PART_SLOTS: u16 = 16;
/// How many times those are doubled at most, which one member that answers alone comes to them by.
#[cfg(feature = "interest-answer")]
const MOST_WIDE: u8 = PART_SLOTS.trailing_zeros() as u8;
/// How long after an answer the next ask that comes again is taken to be of what that one lost.
#[cfg(feature = "interest-answer")]
const LOST_LATELY_MS: u16 = 1 << 15;
/// What the members' next answer waits for, from the last on ([`RowSteps::answers_wait`]).
#[cfg(feature = "interest-answer")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnswerWait {
    /// For the others that may ask meanwhile, the longer the more members there are.
    Members,
    /// For the members to read the part of a round longer than one datagram that left last.
    Part,
    /// For the turn drawn for an ask that came again, which none waits for that asks besides.
    Drawn,
}
/// All that waits behind a JOIN.
const BEHIND_JOIN: u8 = AWAITS_ASKS | AWAITS_OWN_ASK | AWAITS_TELLING;
/// The JOIN left, and what waited behind it is to go.
const JOIN_LEFT: u8 = 8;
/// A member met is yet to hear a JOIN of this session, and drops all else it sends.
const JOIN_AWAITED: u8 = 16;
/// A JOIN left for a member met that may open its transport anew while it stands beside a node that holds the
/// group's list, or that node declared by a number ([`NUMBER_HEARD`]): what the session says within
/// `JOIN_APART_MS` of it takes another with it, in one datagram ([`GroupTx::lays_join`]).
#[cfg(feature = "group-key-form")]
const JOIN_GOES_ALONG: u8 = 32;
#[cfg(not(feature = "group-key-form"))]
const JOIN_GOES_ALONG: u8 = 0;
/// Every member that stands holds the session's list (`RowCells::naming`).
#[cfg(feature = "group-key-form")]
const BY_NUMBER: u8 = 1;
/// A member declared by a number (`GroupNotes::hear_numbered`), and nothing was said since.
#[cfg(feature = "group-key-form")]
const NUMBER_HEARD: u8 = 2;
/// A JOIN asked of the session (`RowCells::ask_join`) that has not left: the next message or the
/// session's next step sends it, whichever comes first.
const JOIN_ASKED: u8 = 128;
/// What is sent waits for the session's tokens (`GroupTx::hold_sends`): beside the marks of a JOIN, so that
/// each message asks of both at once.
#[cfg(wz_group_tokens_first)]
const SENDS_HELD: u8 = 64;
#[cfg(not(wz_group_tokens_first))]
const SENDS_HELD: u8 = 0;
/// What the group owes waits for its socket's room (`RowCells::for_room`).
const NO_ROOM: u8 = 1;
/// The host was asked for the group's interface for the JOIN that is yet to leave.
const IFACE_ASKED: u8 = 2;
/// The session began in the group: its first JOIN left.
const BEGUN: u8 = 4;
/// One of the beacons due sooner than the group's interval that are yet to leave ([`JOINS_BEGUN`]), the
/// first JOIN among them, counted by the bits [`BEACONS_NEAR`].
const BEACON_NEAR: u8 = 8;
const BEACONS_NEAR: u8 = 7 * BEACON_NEAR;
/// The next of those beacons is yet to be made due (`GroupTx::beacon_near`): a JOIN that answers a member
/// left, and no step behind it.
const BEACON_UNSET: u8 = 128;
/// A JOIN left that the member table is yet to be told of (`GroupHost::joined_beside`).
const JOIN_UNTOLD: u8 = 64;
// The marks of one word share no bit: two that did would be taken for one another.
const _: () = {
    assert!(are_apart(&[
        AWAITS_ASKS,
        AWAITS_OWN_ASK,
        AWAITS_TELLING,
        JOIN_LEFT,
        JOIN_AWAITED,
        JOIN_GOES_ALONG,
        JOIN_ASKED,
        SENDS_HELD,
    ]));
    assert!(are_apart(&[
        NO_ROOM,
        IFACE_ASKED,
        BEGUN,
        BEACONS_NEAR,
        JOIN_UNTOLD,
        BEACON_UNSET,
    ]));
    #[cfg(wz_group_tokens_first)]
    assert!(are_apart(&[
        HEEDS,
        HEEDS_HELD,
        #[cfg(feature = "liveliness-get")]
        GETS_AGAIN,
        #[cfg(feature = "liveliness-get")]
        GETS_DUE,
        TOKENS_FIRST,
        TOKENS_OWED,
        GIVES_UP,
        GOES_ONCE,
    ]));
};

/// Whether no two of `marks` share a bit.
const fn are_apart(mut marks: &[u8]) -> bool {
    let mut seen = 0;
    while let [mark, rest @ ..] = marks {
        if seen & *mark != 0 {
            return false;
        }
        seen |= *mark;
        marks = rest;
    }
    true
}
/// A member that owes a liveliness get its answer came again, and is asked for it once more behind the
/// next JOIN, by which it knows this session (`GroupNotes::ask_gets_again`).
#[cfg(feature = "liveliness-get")]
const GETS_AGAIN: u8 = 1 << 2;
/// That JOIN left.
#[cfg(feature = "liveliness-get")]
const GETS_DUE: u8 = 1 << 3;
/// The members know this node anew by its next JOIN, and the session holds tokens: what is sent behind
/// that JOIN waits for them (`GroupTx::tokens_go_first`).
#[cfg(wz_group_tokens_first)]
const TOKENS_FIRST: u8 = 1 << 4;
/// That JOIN left, and the walk that says them is yet to begin (`GroupTx::say_tokens_first`).
#[cfg(wz_group_tokens_first)]
const TOKENS_OWED: u8 = 1 << 5;
/// The put sent now comes back no more (`GroupTx::gives_up`).
#[cfg(wz_group_tokens_first)]
const GIVES_UP: u8 = 1 << 6;
/// What is sent now is offered no second time (`GroupTx::goes_once`).
#[cfg(wz_group_tokens_first)]
const GOES_ONCE: u8 = 1 << 7;
/// A liveliness subscriber hears the group's tokens from here on.
#[cfg(feature = "liveliness")]
const HEEDS: u8 = 1;
/// The end of an answer to the ask of one of the session's liveliness subscribers.
#[cfg(feature = "liveliness")]
pub(super) const ANSWERS_SUBSCRIBER: AnswerEnd = AnswerEnd {
    ours: false,
    again: false,
    rest: false,
    alone: false,
    held: true,
};
/// Beside it: one asked the group for those that stand.
#[cfg(feature = "liveliness")]
const HEEDS_HELD: u8 = 1 << 1;
/// The bit of the id of an ask of what the members declared that says that their tokens were asked for
/// ahead of it, by the two ids before it, which are of the same four (`multicast_dispatch::group_ask_id`).
const ASKED_TOKENS: wz_session_core::wire_id::InterestId = 1 << 1;
/// The one that says that a member named a key by a number this session did not hear it say: the keys the
/// members number, asked for at each ask, are asked for with each that another is read by, and the end of
/// its answer is read for them ([`GroupNotes::keys_told`]).
const ASKED_KEYS: wz_session_core::wire_id::InterestId = 1;

/// The asks for what the members hold on each key with a chunk that begins with `@`, which no wildcard
/// stands for: each a message of its own, which the group may lose alone, made one behind another by the
/// ids of counts that follow one another. Those for the tokens go first, those for what the write filters
/// count behind them, and the asks on every other key, which are one message, behind them all.
#[derive(Clone, Copy)]
pub(super) struct AskedApart {
    first: wz_session_core::wire_id::InterestId,
    tokens: u16,
    many: u16,
}

impl AskedApart {
    pub(super) const NONE: Self = Self {
        first: 0,
        tokens: 0,
        many: 0,
    };

    /// One more was made, by `id`: for `tokens`, or for what a write filter counts.
    pub(super) fn made(&mut self, id: wz_session_core::wire_id::InterestId, tokens: bool) {
        if self.many == 0 {
            self.first = id;
        }
        self.many = self.many.saturating_add(1);
        if tokens {
            self.tokens = self.many;
        }
    }

    /// Which of them has the id `id`.
    fn nth(self, id: u64) -> Option<u16> {
        let past = wz_session_core::multicast_dispatch::asks_since(self.first, id)?;
        u16::try_from(past).ok().filter(|nth| *nth < self.many)
    }
}

/// Which of the asks the session made its group last for what the members declare ([`GroupFace::asked`]).
#[derive(Clone, Copy)]
enum OwnAsk {
    /// For the rest they declare: `alone` with none for their tokens ahead of it.
    Rest { alone: bool },
    /// For each to say its tokens again.
    #[cfg(feature = "liveliness")]
    Again,
    /// For the tokens on every key a wildcard stands for.
    #[cfg(feature = "liveliness")]
    EveryToken,
    /// For what they hold on a key apart, the one of this place among those ([`AskedApart`]).
    Apart(u16),
}

/// What the members are asked for beside the rest they declare.
#[derive(Clone, Copy)]
pub(super) struct Beside {
    /// The keys they number, as one of them named one this session was not heard to be told.
    pub(super) keys: bool,
    /// Their tokens.
    pub(super) tokens: bool,
}

impl Beside {
    /// Whether the count `nth` of a session's ids is one the ask for the rest may have, which says what
    /// else was asked for ([`ASKED_TOKENS`], [`ASKED_KEYS`]).
    pub(super) const fn counts_ask(self, nth: wz_session_core::wire_id::InterestId) -> bool {
        (nth & ASKED_TOKENS != 0) == self.tokens && (nth & ASKED_KEYS != 0) == self.keys
    }

    /// How many counts before that one the asks ahead of it take ([`GroupRow::tokens_ask`],
    /// [`GroupRow::keys_ask`]).
    pub(super) const fn ahead(self) -> wz_session_core::wire_id::InterestId {
        if self.tokens {
            2
        } else {
            1
        }
    }
}

/// How soon the group's row is turned again after what it owes was left to another holder of its send
/// place, where nothing woke the thread that turns it: one of the read team, whom that holder's wake
/// does not reach.
pub(super) const BEHIND_TICK_US: u64 = GROUP_TICK_US;
/// `GROUP_TICK_MS` on the session's clock, in microseconds: a product the build evaluates, so
/// one that did not fit a `u64` would not compile.
const GROUP_TICK_US: u64 = GROUP_TICK_MS as u64 * 1_000;

/// What a group's session counts its receive into, as it reads them in the group's row: the
/// counters of the group's cells, whatever runtime their partitions are locked by
/// (`wz_session_core::multicast_stats::GroupStats`).
#[cfg(feature = "transport-stats")]
type RunStats = dyn MulticastStatsRecorder;

/// What the cells of a group's row are opened with. The row is reached by holders of three guards: the
/// session's lock (its face), the row's read slot (its pump, whose step holds the lock for a part of
/// it, and its notes), and the row's send place (its send part). A cell one of them guards is opened
/// with the proof that it is held; what a holder of another reads is a word.
mod row_guard {
    use core::marker::PhantomData;

    use wz_session_core::group_hold::Hold;

    use crate::atomic::{AtomicU8, Ordering};

    /// That the row's read slot is held for `'h`.
    #[derive(Clone, Copy)]
    pub(super) struct ReadSlot<'h>(PhantomData<&'h ()>);

    impl ReadSlot<'_> {
        /// # Safety
        ///
        /// The row's read slot is held, or nothing else reaches the row, while the answer or what was
        /// opened with it is used.
        pub(super) unsafe fn held() -> Self {
            Self(PhantomData)
        }
    }

    /// What the session's lock guards.
    pub(super) struct UnderLock<T>(T);

    impl<T> UnderLock<T> {
        pub(super) const fn new(value: T) -> Self {
            Self(value)
        }

        #[inline(always)]
        pub(super) fn at<'h>(&'h self, _: Hold<'h>) -> &'h T {
            &self.0
        }

        pub(super) fn get_mut(&mut self) -> &mut T {
            &mut self.0
        }
    }

    /// What the row's read slot guards.
    #[cfg(any(wz_group_senders, not(feature = "interest-answer")))]
    pub(super) struct InReadSlot<T>(T);

    #[cfg(any(wz_group_senders, not(feature = "interest-answer")))]
    impl<T> InReadSlot<T> {
        pub(super) const fn new(value: T) -> Self {
            Self(value)
        }

        #[inline(always)]
        pub(super) fn at<'h>(&'h self, _: ReadSlot<'h>) -> &'h T {
            &self.0
        }

        #[cfg(not(feature = "interest-answer"))]
        pub(super) fn get_mut(&mut self) -> &mut T {
            &mut self.0
        }
    }

    /// The join runs.
    const RUNS: u8 = 0;
    /// Its session ended, and its face is yet to read that.
    const ENDED: u8 = 1;
    /// It holds no session to read an end of any more.
    const OVER: u8 = 2;

    /// Whether a join's session ended, and whether that was read. A word, as the row's send part reads
    /// it under the send place alone, and no look writes it. Each move has one writer: the holder of
    /// the read slot moves a join that runs, and the holder of the session's lock one that ended, so a
    /// load and a store make it. `Relaxed`: what the end leaves behind it is read under the lock.
    pub(super) struct JoinEnd(AtomicU8);

    impl JoinEnd {
        /// The end of a join that runs.
        pub(super) fn new() -> Self {
            Self(AtomicU8::new(RUNS))
        }

        /// A join begins: it runs.
        pub(super) fn renew(&mut self) {
            *self.0.get_mut() = RUNS;
        }

        /// Whether the join's session ended with that not read yet.
        #[inline(always)]
        pub(super) fn written(&self) -> bool {
            self.0.load(Ordering::Relaxed) == ENDED
        }

        /// Whether the join's session ended, read or not, or the join was let go of unopened.
        #[inline(always)]
        pub(super) fn came(&self) -> bool {
            self.0.load(Ordering::Relaxed) != RUNS
        }

        /// Whether the join is over: its end was read, or it was let go of unopened.
        #[cfg(any(test, feature = "resource-snapshot", feature = "session-counts"))]
        #[inline(always)]
        pub(super) fn is_over(&self) -> bool {
            self.0.load(Ordering::Relaxed) == OVER
        }

        /// The session ended, for the join's face to read once.
        pub(super) fn write(&self, _: ReadSlot<'_>) {
            self.0.store(ENDED, Ordering::Relaxed);
        }

        /// Read the end: whether there was one, which none is after it.
        pub(super) fn take(&self, _: Hold<'_>) -> bool {
            let written = self.written();
            if written {
                self.0.store(OVER, Ordering::Relaxed);
            }
            written
        }

        /// The join is let go of with no end written, by the holder of the session's lock, who holds
        /// the read slot too: whether it ran until here.
        #[cfg(any(feature = "resource-snapshot", feature = "link-facts"))]
        pub(super) fn give_up(&self, _: Hold<'_>) -> bool {
            let ran = !self.came();
            if ran {
                self.0.store(OVER, Ordering::Relaxed);
            }
            ran
        }

        /// The join is let go of: over where its session left no end to read.
        pub(super) fn let_go(&self, _: ReadSlot<'_>) {
            if !self.came() {
                self.0.store(OVER, Ordering::Relaxed);
            }
        }
    }

    /// The end of a join read by the holder of the row's send place beside the face that takes it,
    /// every schedule of the threads run by the model checker.
    #[cfg(all(test, feature = "threads", feature = "model"))]
    mod searches {
        use super::*;
        use wz_host_sync::model::{check, scope};

        /// The session of a join ended; a sender looks at the end by `look` as the join's face takes
        /// it, and both find it.
        fn an_end_taken_beside_a_look_is_found_by_both(look: fn(&JoinEnd) -> bool) {
            check(move || {
                let end = JoinEnd::new();
                // SAFETY: the test reaches the end by the holders it makes alone.
                end.write(unsafe { ReadSlot::held() });
                scope(|threads| {
                    threads.spawn(|| assert!(look(&end), "an ended session sent over"));
                    // SAFETY: as above, the face's thread.
                    let taken = end.take(unsafe { Hold::assume() });
                    assert!(taken, "an end the face missed");
                });
                assert!(end.is_over(), "an end to be read again");
            });
        }

        /// Turned red by a look that writes the end (`JoinEnd::came`).
        #[test]
        fn an_end_taken_beside_a_senders_look_is_found_by_both() {
            an_end_taken_beside_a_look_is_found_by_both(JoinEnd::came);
        }

        /// CONTROL of the test above: a look that moves the end out and puts it back has the face miss
        /// it, or finds it again once it was taken.
        #[test]
        #[should_panic(expected = "an end")]
        fn an_end_moved_out_to_be_looked_at_is_missed() {
            an_end_taken_beside_a_look_is_found_by_both(|end| {
                let looked = end.0.swap(RUNS, Ordering::AcqRel);
                end.0.store(looked, Ordering::Release);
                looked != RUNS
            });
        }
    }
}
#[cfg(any(wz_group_senders, not(feature = "interest-answer")))]
use row_guard::InReadSlot;
use row_guard::{JoinEnd, ReadSlot, UnderLock};

/// That the session's lock is held for as long as `_core` is lent: the session's state is reached
/// through a hold of the lock, or with the session owned whole.
#[inline(always)]
pub(super) fn lock_held<'h, L, C, Abi>(_core: &'h super::EngineState<L, C, Abi>) -> Hold<'h>
where
    L: super::CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
{
    // SAFETY: as said of `_core`, which the answer borrows.
    unsafe { Hold::assume() }
}

/// The proofs of a test that reaches its row alone.
#[cfg(test)]
fn held_alone<'h>() -> (Hold<'h>, ReadSlot<'h>) {
    // SAFETY: nothing else reaches the row.
    unsafe { (Hold::assume(), ReadSlot::held()) }
}

/// What the group's current join shares between its face, the read that steps its session and its
/// receive half, held in the group's row and renewed where it lies by each join made
/// (`GroupRow::begin`): its members, the mark of input its socket may still hold, how its session
/// ended, the JOIN the face asks of the session between two beacons, and the spacing of what the
/// session receives. The face, the read slot that steps the session and the row's send part reach
/// it through the row, none by a handle of its own.
pub(super) struct RowCells {
    /// Whether the group's socket may hold a datagram not yet read ([`GroupFace::took_input`]).
    took: UnderLock<Cell<bool>>,
    /// Whether the group has something to send that waits for its program's room as the session's last
    /// step left it, a JOIN refused, a datagram its link keeps or what its members are owed: written as
    /// the row's due is made (`GroupPump::due_us`), and what the read waits for beside the group's
    /// input ([`GroupFace::input`], [`GroupFace::waits_apart_for_room`]). Until that room comes
    /// (`GroupNotes::room_came`) the session offers the group nothing it was refused, and wakes no
    /// read for it: a full socket would be asked without rest, and each answer would ask again.
    /// Cleared before what is owed is read, and read after what is owed is marked, each in the one
    /// order of every thread: what a send leaves the group either is seen by the read that settles its
    /// due, or finds the mark clear and wakes it (`GroupTx::arm_for_room`).
    /// Written in the read slot with the session's lock let go of, and cleared by a holder of the row's
    /// send place that found the room itself (`GroupTx::keep_beside`). Who waits for the room is the
    /// send at the front of the row's line where one stands (`LinkRooms::is_waited_on`), else the
    /// session's read, and its close once that began (`Session::rest_for_room`): each is woken by the
    /// stack as the room comes, and what is told of it asks the socket once.
    ///
    /// Beside it, in the same word ([`IFACE_ASKED`]), whether the JOIN that waits had the host asked for
    /// the group's interface (`GroupPump::look_at_interface`), until it leaves. And whether the session
    /// began in the group ([`BEGUN`]) and how many of its beacons are yet to come sooner than the group's
    /// interval ([`BEACONS_NEAR`]), which every join after keeps; and whether a JOIN left that the member
    /// table is yet to be told of ([`JOIN_UNTOLD`]).
    for_room: AtomicU8,
    /// Whether the group's session ended, written by the step that ended it (`GroupPlace::walk_ends`,
    /// or its begin where the member table is gone, `GroupPlace::walk_begins`) and
    /// taken once by the face (`GroupFace::take_end`). Kept across the leave of the session's run,
    /// which comes before the end is read, and holding a join of the group off until it is
    /// (`GroupPlace::vacant`).
    end: JoinEnd,
    /// The member the datagram being read came from, as the read names it ahead of each datagram's
    /// records (`IterationEvent::MulticastSource`): what a get addressed to one node, asked of the
    /// group, takes the replies and the Final of that member alone by ([`GroupNotes::sender`]).
    #[cfg(wz_group_senders)]
    sender: InReadSlot<Cell<Option<SessionZid>>>,
    /// Whether a JOIN is asked of the session ([`JOIN_ASKED`]) or a member met waits for one
    /// ([`JOIN_AWAITED`]), and what the group owes behind it ([`AWAITS_ASKS`], [`AWAITS_OWN_ASK`],
    /// [`AWAITS_TELLING`]), with the marks one that left leaves ([`JOIN_LEFT`], [`JOIN_GOES_ALONG`]): a
    /// word another thread may write while the session steps. What is asked or owed is marked by a holder of the row's send place, as
    /// one that sends the JOIN is; a member met, under the session's lock alone.
    awaits: AtomicU8,
    /// Whether a round of answers to the members goes on ([`GroupNotes::answers_begin`]): what is left of
    /// it waits for no JOIN, each of its askers having heard one. Written by a holder of the row's send
    /// place, and read without it as the row's due is made.
    #[cfg(feature = "interest-answer")]
    answering: crate::atomic::AtomicBool,
    /// The number of the life the session is ([`GroupsDrawn::life`]), and how often it said,
    /// or could not, by a word that names no Interest, that it made a declaration or took one back: what its JOINs say
    /// ([`Self::says`]). Both stand across its joins of the group: a member that kept its row counts
    /// on, and what the session declared or took back between two joins is what it counts short.
    life: u32,
    changes: crate::atomic::AtomicU32,
    /// What the session's liveliness subscribers heed of the group since its last step, which tells its
    /// member table (`GroupHost::heeds_tokens`): [`HEEDS`] and [`HEEDS_HELD`]. Beside them, whether a liveliness
    /// get is asked once more behind the next JOIN ([`GETS_AGAIN`], [`GETS_DUE`]), and whether that JOIN has the
    /// tokens said ahead of what is sent ([`TOKENS_FIRST`], [`TOKENS_OWED`]).
    #[cfg(feature = "liveliness")]
    heeds: AtomicU8,
    /// Whether the group is named keys by the numbers of the session's list ([`BY_NUMBER`]): every member that
    /// stands holds it, as the session's last step and each JOIN since found
    /// (`wz_session_core::peer_list`). Written under the session's lock, and read by the holder of
    /// the row's send place for each key it names. Beside it, [`NUMBER_HEARD`], which that holder takes.
    #[cfg(feature = "group-key-form")]
    naming: AtomicU8,
    /// Whether a message left the group's frame open for the messages after it
    /// ([`GroupTx::push`]), which the session's next step sends where its try of the row's send
    /// place takes it (`RowSends::tx`): written by holders of that place, so a word another
    /// thread may write while the session steps.
    #[cfg(wz_tx_coalesce)]
    drive_owed: crate::atomic::AtomicBool,
    /// What the group's sends dropped, where something reads it.
    #[cfg(any(
        feature = "link-facts",
        feature = "transport-stats",
        all(test, feature = "std", feature = "app-transport")
    ))]
    drops: GroupDrops,
    /// The spacing of the transport messages the session receives (`resource-snapshot`), retired
    /// into the session's reading when the join's end is read or the session closes
    /// (`LinkSupervisor::retire_reading`). It takes only differences of the session's clock, read on
    /// the session's epoch (`GroupPlace::reads`), and so holds no absolute time.
    #[cfg(feature = "resource-snapshot")]
    meter: wz_session_core::interval_meter::BuildIntervalMeter,
    /// The link the group runs over as the session's traffic policy reads it, the subject of each
    /// member's records and of the group's sends, where the session governs its groups
    /// (`govern-multicast`): written once by the join once its transport is placed
    /// (`Self::govern`), and empty otherwise, which no rule judges. The rules read no zid of a
    /// member, as its JOIN states one no handshake checks, and no name it authenticated as.
    #[cfg(feature = "access-acl-multicast")]
    governed: core::cell::OnceCell<LinkSubject>,
    /// One chain of rate limits for the whole governed group, made on its first ask: upstream's
    /// group transport is one face and keeps nothing per member, and a limit per member would be
    /// one its sender chooses.
    #[cfg(all(feature = "access-acl-multicast", feature = "access-downsampling"))]
    rate: core::cell::OnceCell<InterceptorChain>,
    /// The chain of the egress rules every send of the governed group asks
    /// (`super::egress::group_verdict`), the group's own as a link's gate is the link's; empty
    /// where no rule judges what the session sends.
    #[cfg(feature = "access-acl-multicast")]
    egress: core::cell::OnceCell<InterceptorChain>,
    /// The rest of the answer to a member's Interest the group had no room for, gone on with by
    /// the row's walk (`GroupNotes::answer_owed`): one at most, kept and gone on with where it
    /// lies. Reached by one body of the group's notes at a time (`GroupNotes::owed`). A build that answers
    /// a link's Interests keeps every member's in the rows of the group's side
    /// (`TableViewMut::owe_member_interest`).
    #[cfg(not(feature = "interest-answer"))]
    owed: InReadSlot<core::cell::UnsafeCell<Option<OwedAnswer>>>,
    /// Where the walk that tells the group again what stands goes on from, past one, once a
    /// declaration or an ask found no room within its wait (`GroupTx::owe_telling`), or a member's
    /// answer was cut (`GroupTx::owe_declarations`, marked [`DECLARATIONS_ALONE`]): `0` while the
    /// group is owed none. Beside the place, whether it is owed what it was never told, ahead of that
    /// walk ([`HELD`]), whether an answer may have named one of it ([`ANSWERED`]), the walk that members met
    /// since are owed behind this one ([`NEWCOMERS`]), and the kinds this one leaves out
    /// ([`LEAVES_OUT`]); and how many JOINs the tokens are yet to be said behind ([`TOKENS_BEHIND`]).
    /// Written under the session's lock, let go of under the row's send place too, and read without either as the row's due is made. A place
    /// counts rows of the session's tables ([`walk_place_past`]), so 32 bits hold it on every target.
    untold: crate::atomic::AtomicU32,
    /// Whether the group's read left what it owes to the next holder of the row's send place
    /// ([`GroupNotes::leave`]).
    #[cfg(wz_read_leaves)]
    left: crate::atomic::AtomicBool,
    /// The id of the last Interest in what the members declared, asked as the session joined and as
    /// what a member declared is owed (`GroupFace::ask_returned`): `0`, which no Interest has, before the first.
    asked_returned: UnderLock<Cell<wz_session_core::wire_id::InterestId>>,
    /// Those made ahead of it on a key apart.
    asked_apart: UnderLock<Cell<AskedApart>>,
    /// Whether the frame the group's read reads put off an answer its end writes
    /// (`GroupNotes::put_off_member`).
    #[cfg(not(feature = "interest-answer"))]
    put_off: InReadSlot<Cell<super::replay::PutOff>>,
    /// How many times an operation's send reached the group's send part through its row's send
    /// place (`GroupTx::count_told`), which the tests count across the row's joins.
    #[cfg(all(test, feature = "app-transport", feature = "threads"))]
    told: core::sync::atomic::AtomicUsize,
}

impl RowCells {
    /// The cells of a group joined first by a session of the life `life`: no input marked, no end, no
    /// due lent, no JOIN asked, nothing received.
    fn new(life: u32) -> Self {
        Self {
            took: UnderLock::new(Cell::new(false)),
            for_room: AtomicU8::new(0),
            end: JoinEnd::new(),
            #[cfg(wz_group_senders)]
            sender: InReadSlot::new(Cell::new(None)),
            awaits: AtomicU8::new(0),
            #[cfg(feature = "interest-answer")]
            answering: crate::atomic::AtomicBool::new(false),
            life,
            changes: crate::atomic::AtomicU32::new(0),
            #[cfg(feature = "liveliness")]
            heeds: AtomicU8::new(0),
            #[cfg(feature = "group-key-form")]
            naming: AtomicU8::new(0),
            #[cfg(wz_tx_coalesce)]
            drive_owed: crate::atomic::AtomicBool::new(false),
            #[cfg(any(
                feature = "link-facts",
                feature = "transport-stats",
                all(test, feature = "std", feature = "app-transport")
            ))]
            drops: GroupDrops::default(),
            #[cfg(feature = "resource-snapshot")]
            meter: wz_session_core::interval_meter::BuildIntervalMeter::new(),
            #[cfg(feature = "access-acl-multicast")]
            governed: core::cell::OnceCell::new(),
            #[cfg(all(feature = "access-acl-multicast", feature = "access-downsampling"))]
            rate: core::cell::OnceCell::new(),
            #[cfg(feature = "access-acl-multicast")]
            egress: core::cell::OnceCell::new(),
            #[cfg(not(feature = "interest-answer"))]
            owed: InReadSlot::new(core::cell::UnsafeCell::new(None)),
            untold: crate::atomic::AtomicU32::new(0),
            #[cfg(wz_read_leaves)]
            left: crate::atomic::AtomicBool::new(false),
            asked_returned: UnderLock::new(Cell::new(0)),
            asked_apart: UnderLock::new(Cell::new(AskedApart::NONE)),
            #[cfg(not(feature = "interest-answer"))]
            put_off: InReadSlot::new(Cell::new(super::replay::PutOff::default())),
            #[cfg(all(test, feature = "app-transport", feature = "threads"))]
            told: core::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Renew the cells where they lie for a join, as [`Self::new`] makes them: what the join
    /// before left in them goes, and no value of the whole is built to be copied over them.
    fn renew(&mut self) {
        self.took.get_mut().set(false);
        *self.for_room.get_mut() &= BEGUN | BEACONS_NEAR;
        self.end.renew();
        *self.awaits.get_mut() = 0;
        #[cfg(feature = "interest-answer")]
        {
            *self.answering.get_mut() = false;
        }
        // What the group was owed of the declarations as its link went is said there by none.
        if *self.untold.get_mut() & (HELD | WALK_PLACE) != 0 {
            self.count_unsaid();
        }
        #[cfg(feature = "liveliness")]
        {
            *self.heeds.get_mut() = 0;
        }
        #[cfg(feature = "group-key-form")]
        {
            *self.naming.get_mut() = 0;
        }
        #[cfg(wz_tx_coalesce)]
        {
            *self.drive_owed.get_mut() = false;
        }
        #[cfg(any(
            feature = "link-facts",
            feature = "transport-stats",
            all(test, feature = "std", feature = "app-transport")
        ))]
        {
            self.drops = GroupDrops::default();
        }
        #[cfg(feature = "resource-snapshot")]
        {
            self.meter = wz_session_core::interval_meter::BuildIntervalMeter::new();
        }
        #[cfg(feature = "access-acl-multicast")]
        {
            self.governed = core::cell::OnceCell::new();
            self.egress = core::cell::OnceCell::new();
        }
        #[cfg(all(feature = "access-acl-multicast", feature = "access-downsampling"))]
        {
            self.rate = core::cell::OnceCell::new();
        }
        #[cfg(not(feature = "interest-answer"))]
        {
            *self.owed.get_mut().get_mut() = None;
        }
        *self.untold.get_mut() = 0;
        #[cfg(wz_read_leaves)]
        {
            *self.left.get_mut() = false;
        }
        // An answer to an ask of the join before is none of this one's.
        self.asked_returned.get_mut().set(0);
        self.asked_apart.get_mut().set(AskedApart::NONE);
    }

    /// Govern this join of the group by the session's rules: the group over `transport`, of the
    /// group `locator` names, read as a UDP group on the NIC its `#iface=` names
    /// (`group_subject`), and a raw Ethernet group, which no link kind names, as a link its rules
    /// read as undetermined (`LinkSubject::UNKNOWN`), so a rule narrowed by protocol or NIC holds
    /// it as one it cannot tell, and NICs past `interfaces`, the runtime's bounds, as not told.
    /// Its sends are judged by the egress rules of `policy`, the policy a link of the session
    /// judges its own by. Written once a join, after the join renewed the cells.
    #[cfg(feature = "access-acl-multicast")]
    fn govern<T: GroupTransport + ?Sized>(
        &self,
        transport: &T,
        locator: &wz_session_core::group_locator::GroupLocator,
        interfaces: wz_session_core::link::InterfaceBounds,
        policy: Option<&super::SessionTrafficPolicy>,
    ) {
        let subject = match locator.udp() {
            Some(udp) => wz_runtime_coop::group_transport::group_subject(
                transport,
                wz_session_core::link::LinkKind::Udp,
                udp.iface(),
                interfaces,
            ),
            None => LinkSubject::UNKNOWN,
        };
        let _ = self.governed.set(subject);
        if let Some(chain) = policy
            .map(|policy| policy.build_chain(wz_router_core::interceptor::InterceptorFlow::Egress))
            .filter(|chain| !chain.is_empty())
        {
            let _ = self.egress.set(chain);
        }
    }

    /// Whether the session's rules judge this join of the group (`Self::govern`).
    #[cfg(feature = "access-acl-multicast")]
    fn governs(&self) -> bool {
        self.governed.get().is_some()
    }

    /// The chain of the egress rules the governed group's sends ask, `None` where none judges
    /// them or the group is not governed.
    #[cfg(feature = "access-acl-multicast")]
    fn egress(&self) -> Option<&InterceptorChain> {
        self.egress.get()
    }

    /// The link the governed group runs over as the rules read it: what the session's router
    /// judges the group by once it holds it (`Session::route_groups`); `None` for a group not
    /// governed.
    #[cfg(all(feature = "access-acl-multicast", feature = "router"))]
    pub(super) fn link_subject(&self) -> Option<&LinkSubject> {
        self.governed.get()
    }

    /// Count one message of the session the link told the group it dropped, in a build that reads
    /// the count.
    fn count_told_drop(&self) {
        self.count_told_drops(1);
    }

    /// [`Self::count_told_drop`] of `many`.
    #[inline(always)]
    fn count_told_drops(&self, many: usize) {
        #[cfg(feature = "link-facts")]
        self.drops.told.fetch_add(many, Ordering::Relaxed);
        #[cfg(not(feature = "link-facts"))]
        let _ = many;
    }

    /// Count one reply dropped, in a build that reads the count.
    fn count_reply_drop(&self) {
        #[cfg(any(
            feature = "link-facts",
            feature = "transport-stats",
            all(test, feature = "std", feature = "app-transport")
        ))]
        self.drops
            .replies
            .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    }

    /// What the JOIN says of the life the session is.
    fn says(&self) -> JoinLife {
        JoinLife {
            life: self.life,
            changes: self.changes.load(Ordering::Relaxed),
        }
    }

    /// A declaration was made or taken back that the group hears of by no word: its members ask, as
    /// the next JOIN counts it.
    fn count_unsaid(&self) {
        self.count_changes(1);
    }

    /// The group was told `changes` of the session's declarations.
    #[inline(always)]
    fn count_changes(&self, changes: u32) {
        if changes != 0 {
            let told = self.changes.load(Ordering::Relaxed);
            self.changes
                .store(told.wrapping_add(changes), Ordering::Relaxed);
        }
    }

    /// Ask the session for its JOIN at its next step, beside its cadence, as zenoh-pico's
    /// `zp_send_join` sends one asked of it; asks made before the session steps are one JOIN.
    fn ask_join(&self) {
        self.await_join(JOIN_ASKED);
    }

    /// Owe `what` behind the JOIN a member met waits for.
    fn await_join(&self, what: u8) {
        // In one order with the mark of the room (`Self::for_room`).
        self.awaits.fetch_or(what, Ordering::SeqCst);
    }

    /// Whether what the group owes waits for its socket's room (`Self::for_room`).
    #[inline(always)]
    fn waits_for_room(&self) -> bool {
        self.for_room.load(Ordering::SeqCst) & NO_ROOM != 0
    }

    /// Mark whether it does.
    fn mark_waits_for_room(&self, waits: bool) {
        if waits {
            self.for_room.fetch_or(NO_ROOM, Ordering::SeqCst);
        } else {
            self.for_room.fetch_and(!NO_ROOM, Ordering::SeqCst);
        }
    }

    /// How many beacons are yet to come sooner than the group's interval.
    fn beacons_near(&self) -> u8 {
        (self.for_room.load(Ordering::Relaxed) & BEACONS_NEAR) / BEACON_NEAR
    }

    /// As many beacons as `near` come sooner than the group's interval from here on, where fewer were to.
    fn come_nearer(&self, near: u8) {
        if self.beacons_near() < near {
            self.for_room.fetch_and(!BEACONS_NEAR, Ordering::Relaxed);
            let marks = near.saturating_mul(BEACON_NEAR) | BEACON_UNSET;
            self.for_room.fetch_or(marks, Ordering::Relaxed);
        }
    }

    /// Whether the next of them is yet to be made due.
    fn beacon_unset(&self) -> bool {
        self.for_room.load(Ordering::Relaxed) & BEACON_UNSET != 0
    }

    /// Mark that the host is asked for the interface for the JOIN that is due or waits: whether it was
    /// not since the last left.
    fn asks_iface(&self) -> bool {
        self.for_room.fetch_or(IFACE_ASKED, Ordering::Relaxed) & IFACE_ASKED == 0
    }

    /// A member met drops all this session sends until a JOIN of it, which the next message takes
    /// ahead (`MulticastDispatcher::tells_owed_join`).
    fn member_awaits_join(&self) {
        self.await_join(JOIN_AWAITED);
    }

    /// Whether Interests of members wait for their answer, and for no JOIN
    /// ([`GroupNotes::keep_asked`]).
    #[cfg(feature = "interest-answer")]
    fn keeps_asks(&self) -> bool {
        self.awaits(AWAITS_ASKS) && !self.awaits(JOIN_AWAITED)
    }

    /// Whether the members are owed an answer that waits for its time alone: the rest of the round under
    /// way, or the next ([`Self::keeps_asks`]).
    #[cfg(feature = "interest-answer")]
    fn owes_answers(&self) -> bool {
        self.answering.load(Ordering::Acquire) || self.keeps_asks()
    }

    /// Owe the group the tokens the session holds behind each of its next `joins` JOINs
    /// (`GroupNotes::say_tokens_owed`). Under the session's lock.
    #[cfg(feature = "liveliness")]
    fn owe_tokens_behind(&self, joins: u32) {
        let owed = self.untold.load(Ordering::Relaxed) & !TOKENS_BEHIND;
        let behind = (joins << TOKENS_BEHIND_AT) & TOKENS_BEHIND;
        self.untold.store(owed | behind, Ordering::Release);
        if behind != 0 {
            self.await_join(AWAITS_TELLING);
        }
    }

    /// Have the row's next walk tell the group the tokens the session holds then, as they were made,
    /// answering no Interest, and again behind each of its next `joins` JOINs: a member that let go
    /// of this one, or held it at another address, is told them by nothing else, as zenoh-pico says
    /// what it declared again over a transport it opened anew (`vendor/zenoh-pico/src/net/session.c` @
    /// `_z_network_message_slist_t *iter = s->_declaration_cache;`). One that holds a token hears nothing
    /// new. Under the session's lock.
    #[cfg(feature = "liveliness")]
    fn say_tokens(&self, joins: u32) {
        let owed = self.untold.load(Ordering::Relaxed);
        let left_out = (u32::from(!InterestKinds::TOKENS.bits()) << LEAVES_OUT_AT) & LEAVES_OUT;
        // A walk under way begins again, of all it tells.
        let marks = if owed & WALK_PLACE == 0 {
            DECLARATIONS_ALONE | left_out
        } else {
            owed & (DECLARATIONS_ALONE | left_out)
        };
        let behind = owed & (NEWCOMERS | HELD | ANSWERED);
        let owes = walk_place_past(0) | marks | behind;
        self.untold.store(owes, Ordering::Release);
        self.owe_tokens_behind(joins);
    }

    /// Whether `mark` stands in `Self::heeds`.
    #[cfg(wz_group_tokens_first)]
    fn has_tokens_mark(&self, mark: u8) -> bool {
        self.heeds.load(Ordering::SeqCst) & mark != 0
    }

    /// Have `mark` stand there or not: whether it did.
    #[cfg(wz_group_tokens_first)]
    fn set_tokens_mark(&self, mark: u8, stands: bool) -> bool {
        let before = if stands {
            self.heeds.fetch_or(mark, Ordering::SeqCst)
        } else {
            self.heeds.fetch_and(!mark, Ordering::SeqCst)
        };
        before & mark != 0
    }

    /// Name the group keys by the numbers of the session's list from here on, or in full.
    #[cfg(feature = "group-key-form")]
    fn name_by_number(&self, by_number: bool) {
        // Each step says it, and the holder of the session's lock alone writes it.
        if self.names_by_number() != by_number {
            self.naming.fetch_xor(BY_NUMBER, Ordering::AcqRel);
        }
    }

    /// Whether the group is named keys by those numbers.
    #[cfg(feature = "group-key-form")]
    #[inline(always)]
    fn names_by_number(&self) -> bool {
        self.naming.load(Ordering::Acquire) & BY_NUMBER != 0
    }

    /// A member declared by a number: what is said from here on takes a JOIN along.
    #[cfg(feature = "group-key-form")]
    fn note_number_heard(&self) {
        // Ahead of the mark that has the next message ask of it (`GroupTx::lays_join`).
        self.naming.fetch_or(NUMBER_HEARD, Ordering::SeqCst);
        self.await_join(JOIN_GOES_ALONG);
    }

    /// Whether any of `what` is marked.
    #[inline(always)]
    fn awaits(&self, what: u8) -> bool {
        self.awaits.load(Ordering::Acquire) & what != 0
    }

    /// Unmark `what`: what of it was marked.
    fn take_awaits(&self, what: u8) -> u8 {
        self.awaits.fetch_and(!what, Ordering::AcqRel) & what
    }

    /// Whether a JOIN left that the member table is yet to be told of.
    fn join_untold(&self) -> bool {
        self.for_room.load(Ordering::Acquire) & JOIN_UNTOLD != 0
    }

    /// [`Self::join_untold`], told from here on.
    fn take_join_untold(&self) -> bool {
        self.for_room.fetch_and(!JOIN_UNTOLD, Ordering::AcqRel) & JOIN_UNTOLD != 0
    }

    /// A JOIN left that the member table is told of at the session's next step.
    fn tell_joined(&self) {
        self.for_room.fetch_or(JOIN_UNTOLD, Ordering::Release);
    }

    /// A JOIN left, `asked` for by what waited for it: what waited behind it goes at the session's next
    /// look, and the session's next step takes it for its beacon where one came due meanwhile.
    fn note_joined(&self, asked: u8) {
        #[cfg(feature = "liveliness-get")]
        let gets = self.gets_fall_due();
        #[cfg(not(feature = "liveliness-get"))]
        let gets = false;
        let left = if gets || self.awaits(BEHIND_JOIN) {
            JOIN_LEFT
        } else {
            0
        };
        if asked | left != 0 {
            self.await_join(left);
            self.tell_joined();
        }
    }

    /// The gets asked once more behind a JOIN are due, one having left: whether there are any.
    #[cfg(feature = "liveliness-get")]
    fn gets_fall_due(&self) -> bool {
        if self.heeds.load(Ordering::SeqCst) & GETS_AGAIN == 0 {
            return false;
        }
        // Due first: a mark made between the two is of a member met before that JOIN left.
        self.heeds.fetch_or(GETS_DUE, Ordering::SeqCst);
        self.heeds.fetch_and(!GETS_AGAIN, Ordering::SeqCst);
        true
    }

    /// Whether the join was told a declaration it had no room to send, and has yet to
    /// ([`HELD`]).
    fn holds_declarations(&self) -> bool {
        let owed = self.untold.load(Ordering::Acquire);
        #[cfg(not(wz_told_at_once))]
        {
            owed & HELD != 0
        }
        // The walk of all that stands is what tells it there, and one of what a member's answer left
        // out is told again.
        #[cfg(wz_told_at_once)]
        {
            owed & WALK_PLACE != 0 && owed & DECLARATIONS_ALONE == 0
        }
    }

    /// Owe the session's next step the frame a message left open: whether it was owed none
    /// before, so the step is asked for once a frame.
    #[cfg(wz_tx_coalesce)]
    fn owe_drive(&self) -> bool {
        !self.drive_owed.swap(true, Ordering::AcqRel)
    }

    /// Whether the session's next step owes the socket a frame a message left open.
    #[cfg(wz_tx_coalesce)]
    fn owes_drive(&self) -> bool {
        self.drive_owed.load(Ordering::Acquire)
    }

    /// A step reached the group's stage, whose every reach sends the frame left open first: none
    /// is owed.
    #[cfg(wz_tx_coalesce)]
    fn drove(&self) {
        self.drive_owed.store(false, Ordering::Release);
    }

    /// The meter the transport messages the session receives are spaced on.
    #[cfg(feature = "resource-snapshot")]
    fn meter(&self) -> &wz_session_core::interval_meter::BuildIntervalMeter {
        &self.meter
    }

    /// Note `event` against the join's members, before it is handed out: where a get may take one
    /// member's answers alone, the member each datagram came from is kept.
    fn note_members(&self, event: &IterationEvent<'_, '_>, slot: ReadSlot<'_>) {
        #[cfg(wz_group_senders)]
        if let IterationEvent::MulticastSource(member) = event {
            self.sender.at(slot).set(Some(*member));
        }
        #[cfg(not(wz_group_senders))]
        let _ = (event, slot);
    }
}

/// What a join dropped that its link counts nowhere as lost: the session's own messages the link told
/// it found no room within their wait, and the replies. Written under the row's send place and
/// read with no hold of it.
#[cfg(any(
    feature = "link-facts",
    feature = "transport-stats",
    all(test, feature = "std", feature = "app-transport")
))]
#[derive(Default)]
struct GroupDrops {
    #[cfg(feature = "link-facts")]
    told: crate::atomic::AtomicUsize,
    replies: crate::atomic::AtomicUsize,
}

/// A governed group as the session's rules read each of its members, the join's cells being the
/// group's one face (`SlotRef::governed`, which hands them out only once `RowCells::govern` wrote
/// them): no zid and no name, the link the group runs over as the subject, and one chain of rate
/// limits for the whole group.
#[cfg(feature = "access-acl-multicast")]
impl super::ingress::FacePeer for RowCells {
    fn peer_zid_routing(&self) -> Option<wz_router_core::interceptor::Zid> {
        None
    }

    fn peer_username(&self) -> Option<alloc::string::String> {
        None
    }

    fn lend_link_subject(&self, read: &mut dyn FnMut(Option<&LinkSubject>)) {
        read(self.governed.get());
    }

    #[cfg(feature = "access-downsampling")]
    fn ingress_rate(&self) -> Option<&core::cell::OnceCell<InterceptorChain>> {
        Some(&self.rate)
    }
}

/// A handle on the cells of a group's join, as a test holds them apart from any row.
#[cfg(test)]
type JoinShared = InRow<RowCells>;

/// A handle on a value a group's row keeps in place for the group's current join
/// ([`GroupRow::begin`]), as what outlives any borrow it could name holds it: the join's face, the
/// read or the task that steps its session, its reply sinks. Copied, it is the same value, which
/// is reached through shared references alone.
pub(super) struct InRow<T: ?Sized>(core::ptr::NonNull<T>);

impl<T: ?Sized> Clone for InRow<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: ?Sized> Copy for InRow<T> {}

impl<T: ?Sized> InRow<T> {
    /// The handle of the value at `at`.
    ///
    /// # Safety
    ///
    /// The value lies whole at `at` and does not move for as long as the handle, a copy of it or
    /// a handle of a part of it ([`Self::part`]) is used; every other reference to it is a shared
    /// one, as the value is written through shared references alone. A value its holder renews in
    /// place through the cell that holds it (`GroupRow::begin`) is handed by that cell's own
    /// place, never by a shared reference to the value: such a reference freezes the value's bytes
    /// outside its cells, and the renewal ends every pointer made of it.
    unsafe fn at(at: core::ptr::NonNull<T>) -> Self {
        Self(at)
    }

    /// The handle of a value that lives as long as the program.
    #[cfg(test)]
    fn of(value: &'static T) -> Self {
        Self(core::ptr::NonNull::from(value))
    }
}

impl<T: ?Sized> core::ops::Deref for InRow<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: the value lies whole at the pointer while the handle is used (`Self::at`),
        // reached through shared references alone.
        unsafe { self.0.as_ref() }
    }
}

/// What a group's row of the session's table of groups ([`GroupSlot`]) holds of the group's current
/// join, kept in place across the group's joins: what the join is ([`JoinFacts`]) and its cells
/// ([`RowCells`]). The link the join sends by lies in the group's row of the face table, as every
/// face's does. What holds a join's handles (its face, the read that steps its session, the row's
/// send part, its records) is let go of before the table of groups, so a handle never outlives the
/// row; one of a join before reaches the current join's, whole.
pub(super) struct GroupRow {
    /// What the group's JOINs state and its sessions run on, written where it lies by the group's
    /// first join and read there by every join, none of which changes it: what it is read off
    /// stands while the session does (`GroupFaces::group_params`). `None` before the first.
    params: core::cell::UnsafeCell<Option<MulticastParams>>,
    /// What the current join is; `None` before the first.
    facts: core::cell::UnsafeCell<Option<JoinFacts>>,
    cells: core::cell::UnsafeCell<RowCells>,
    /// The ends of queries the current join owes its members for want of room.
    #[cfg(wz_owes_answers)]
    finals: super::owed_finals::OwedFinals,
}

/// What a join of the group is, written once in the group's row as the join's link is placed
/// (`GroupRow::hold`): the face it serves, how it answers its members, what a read waits on for its
/// input, and what its endpoint states, beside the parameters every join of the group runs on
/// (`GroupRow::params`). The join's face, the read slot
/// that steps its session and the row's send part each read it where it lies, and none keeps a
/// copy.
struct JoinFacts {
    face: HeldFace,
    answering: Answering,
    /// The generation a member's query is held and answered under (`queryable`): each join of the
    /// group is a generation of its own.
    #[cfg(feature = "queryable")]
    generation: u64,
    /// Whether a read may wait for that input in the group's receive itself while the session runs
    /// (`awaits_own_input`), read off the receive half as the join split it.
    awaited: bool,
    /// Whether the join sends from a port the host chose at it, which no session before it did
    /// (`JoinedGroup::is_sent_from_new_port`).
    new_port: bool,
    /// What a read waits on for the group socket's input, beside the session's links, as one word
    /// (`WaitOn::packed`); the clear word for a stack that gives none, whose group is looked at on
    /// its tick.
    input: u64,
    /// The group's address and the port its socket was bound on, as the stack said at the join:
    /// what the node lists the group by among its locators. `None` from a stack that names none.
    #[cfg(any(
        feature = "host-locators",
        all(feature = "admin-space", feature = "listen")
    ))]
    listed_at: Option<SocketAddr>,
    /// The address the group is sent to from, as the stack said at the join, or as its link was
    /// laid again (`GroupPump::sent_from`): this node's end of the link a member is reported on. `None` from a stack that names none, or that chooses the
    /// address at each send.
    #[cfg(feature = "connectivity")]
    sent_from: UnderLock<Cell<Option<SocketAddr>>>,
    /// How many keepalives the group sends in a lease where its endpoint states it
    /// (`link-times`), told the session's step as it is opened.
    #[cfg(feature = "link-times")]
    keep_alives: Option<u32>,
    /// Whether the group is one of shared memory (`GroupFaces::group_shm`), which a put of a
    /// buffer of shared memory is sent the descriptor of.
    #[cfg(feature = "transport-shm")]
    shm: bool,
    /// The list the numbers of the group's members are read by, and by which the session names its
    /// own keys there where its `group-key-form` is `shared`; `None` for a group that reads none.
    #[cfg(feature = "group-key-form")]
    list: Option<GroupList>,
    /// The number the group is asked for tokens by (`SessionTables::group_ask_number`); in a build
    /// whose session holds no list, the one of every session.
    #[cfg(feature = "shared-key-ids")]
    asks_by: Option<core::num::NonZero<wz_session_core::wire_id::ExprId>>,
}

impl JoinFacts {
    /// What a read waits on for the group socket's input ([`Self::input`]).
    fn input(&self) -> Option<WaitOn> {
        WaitOn::unpacked(self.input)
    }

    /// The link of the program's transport the group runs over, whose room its input's handle names.
    fn program_link(&self) -> Option<WaitOn> {
        self.input().filter(|on| matches!(on, WaitOn::AppLink(_)))
    }
}

impl GroupRow {
    /// A row no join began in yet, its cells those of a join that has not begun, made in `slot`,
    /// where it stays.
    fn init_in(slot: &mut core::mem::MaybeUninit<Self>, life: u32) {
        let at = slot.as_mut_ptr();
        // SAFETY: `at` is storage for one row, each field written once here, the Finals where they
        // lie, as a `MaybeUninit` of their own type.
        unsafe {
            core::ptr::addr_of_mut!((*at).params).write(core::cell::UnsafeCell::new(None));
            core::ptr::addr_of_mut!((*at).facts).write(core::cell::UnsafeCell::new(None));
            core::ptr::addr_of_mut!((*at).cells)
                .write(core::cell::UnsafeCell::new(RowCells::new(life)));
            #[cfg(wz_owes_answers)]
            super::owed_finals::OwedFinals::init_in(
                &mut *core::ptr::addr_of_mut!((*at).finals).cast(),
            );
        }
    }

    /// [`Self::init_in`] of a row on a test's frame.
    #[cfg(test)]
    fn vacant() -> Self {
        let mut row = core::mem::MaybeUninit::uninit();
        Self::init_in(&mut row, TEST_LIFE);
        // SAFETY: written whole just above.
        unsafe { row.assume_init() }
    }

    /// The turns the session tells what stands of its declarations in, a link's peer and a group
    /// told them again alike (`declaration-sync-pacing`); `None` where it tells them in one.
    #[cfg(feature = "interest-answer")]
    fn pace(&self) -> Option<ReplayPacing> {
        if !ReplayPacing::REACHABLE {
            return None;
        }
        let params = self.params();
        ReplayPacing::of_snapshot(&params.policy, &params.limits)
    }

    /// How long after a step the row is due while the group is owed something, in microseconds: the
    /// next turn of what is told again, once one was taken, and the group's tick otherwise.
    #[cfg(feature = "interest-answer")]
    fn tick_us(&self) -> u64 {
        if self.cells().untold.load(Ordering::Relaxed) & WALK_PLACE == 0 {
            return GROUP_TICK_US;
        }
        self.pace().map_or(GROUP_TICK_US, |pace| {
            pace.interval_ms().saturating_mul(1_000).min(GROUP_TICK_US)
        })
    }

    /// The parameters the group's joins run on, `write` writing them at the group's first join
    /// where the row keeps them; why it wrote none, and the row holds none then.
    ///
    /// # Safety
    ///
    /// No other thread reaches the row's parameters across this call: a join is made under the
    /// session's lock, and what reads them is made by a join that has them.
    unsafe fn params_or_write<E>(
        &self,
        write: impl FnOnce(&mut Option<MulticastParams>) -> Result<(), E>,
    ) -> Result<&MulticastParams, E> {
        // SAFETY: by the caller; no reference to a row's parameters is made before they are
        // written, and none written is written again.
        if unsafe { (*self.params.get()).is_none() } {
            // SAFETY: as above.
            write(unsafe { &mut *self.params.get() })?;
        }
        Ok(self.params())
    }

    /// The parameters the group's joins run on. Read only by a join of the group and by what one
    /// holds, as `Self::facts` is.
    fn params(&self) -> &MulticastParams {
        debug_assert!(
            // SAFETY: as below.
            unsafe { (*self.params.get()).is_some() },
            "read only once a join wrote its group's parameters"
        );
        // SAFETY: the parameters are `Some` from the first join on, which comes before every
        // reader of them, and written by no join after it (`Self::params_or_write`).
        unsafe { (*self.params.get()).as_ref().unwrap_unchecked() }
    }

    /// The id of the ask for the members to say their tokens again made right ahead of the ask `id`
    /// (`GroupFace::ask_every_token`): the one before it, and always one that says
    /// whose it is, by which a member
    /// knows the ask from what a program asks (`wz_session_core::interest_build::TOKENS_AGAIN`).
    #[cfg(any(feature = "liveliness", test))]
    fn tokens_ask(
        &self,
        id: wz_session_core::wire_id::InterestId,
    ) -> wz_session_core::wire_id::InterestId {
        wz_session_core::multicast_dispatch::group_ask_id(&self.params().zid, id.wrapping_sub(1))
    }

    /// The id of the ask for the keys the members number made ahead of the ask `id`
    /// (`wz_session_core::group_ask::KeyedAsk`'s `keys`): of the count before its own, by the name no member
    /// takes for an ask of its own, so it is none of [`Self::tokens_ask`]'s.
    fn keys_ask(
        &self,
        id: wz_session_core::wire_id::InterestId,
    ) -> wz_session_core::wire_id::InterestId {
        self.untaken_ask(id.wrapping_sub(1))
    }

    /// The id of the `nth` ask of the group where no member may take it for its own
    /// (`multicast_dispatch::untaken_ask_id`).
    fn untaken_ask(
        &self,
        nth: wz_session_core::wire_id::InterestId,
    ) -> wz_session_core::wire_id::InterestId {
        wz_session_core::multicast_dispatch::untaken_ask_id(&self.params().zid, nth)
    }

    /// Renew the row's cells for a join that begins.
    ///
    /// # Safety
    ///
    /// No reference made through a handle of the row is live across this call.
    unsafe fn begin(&self) -> &RowCells {
        // SAFETY: the cells lie whole in the row, and no reference to them is live (the caller's
        // contract).
        unsafe { (*self.cells.get()).renew() };
        // The queries of the join before ended with it.
        #[cfg(wz_owes_answers)]
        self.finals.let_go_all();
        self.cells()
    }

    /// End the join that began (`Self::begin`) and whose link was not placed: it holds no session
    /// to read an end of, as the join before it, whose facts stay. By the join, which `slot` lets
    /// write the row.
    fn refuse(&self, slot: ReadSlot<'_>) {
        self.cells().end.let_go(slot);
    }

    /// Hold `facts`, what the join that began is, once its link was placed.
    ///
    /// # Safety
    ///
    /// As [`Self::begin`]'s.
    unsafe fn hold(&self, facts: JoinFacts) {
        // SAFETY: by the caller.
        unsafe { *self.facts.get() = Some(facts) };
    }

    /// The cells of the row's current join, those of a join that has not begun before the first.
    fn cells(&self) -> &RowCells {
        // SAFETY: the cells lie whole in the row, written only as a join begins, which no
        // reference made through the row is live across (`Self::begin`).
        unsafe { &*self.cells.get() }
    }

    /// What the row's current join is. Read only by what a join of the group holds (its face, the
    /// read slot that steps its session, the row's send part), each made once the group's first
    /// join wrote them.
    fn facts(&self) -> &JoinFacts {
        debug_assert!(
            // SAFETY: as below.
            unsafe { (*self.facts.get()).is_some() },
            "read only once a join wrote its facts"
        );
        // SAFETY: the facts are `Some` from the first join on, which comes before every reader of
        // them, and written only by a join, which no reference made through the row is live across
        // (`Self::hold`).
        unsafe { (*self.facts.get()).as_ref().unwrap_unchecked() }
    }

    /// Whether a Final left in its query's row is still the current join's to send: its query
    /// came in under the join's generation, and the join's session has not ended
    /// (`GroupFace::has_ended`). Read by what holds the row's join: its face, or its send part
    /// under the row's send place.
    #[cfg(wz_owes_answers)]
    fn answers_unsent(&self, unsent: &wz_session_core::query_plane::UnsentFinal) -> bool {
        unsent.is_of(self.facts().generation) && !self.cells().end.came()
    }
}

/// The group's transport as its session holds it: the actions of the link the group's sends leave by,
/// which the row's send part holds too, so a publish on any thread writes through them, and the half
/// that receives held apart from it, so a reply the session answers inside a read reaches the socket
/// as zenoh-pico's read task sends one without the receive's lock
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `static z_result_t _z_transport_tx_send_n_msg_inner(`). The receive half is of the type `R`
/// the session holds it as, held by value.
pub(super) struct GroupSide<K: ?Sized + DynSink, C: ClockSource, R> {
    /// A handle that counts nothing on the link in the row's parts, let go of before they are
    /// (`GroupPump::let_go`).
    actions: super::LinkHandle<C, K>,
    rx: R,
}

/// The receive half of the stack's group transport `G` as its session reads it: the half the
/// transport hands out (`SplitGroup::Receive`), held by value.
type SessionReceive<G> = <G as SplitGroup>::Receive;

/// The group's transport as its session holds it.
type SessionLink<K, C, G> = GroupSide<K, C, SessionReceive<G>>;

impl<K: ?Sized + DynSink, C: ClockSource, R> GroupSide<K, C, R> {
    /// The session's side of the link of `actions`, receiving through `rx`.
    fn new(actions: super::LinkHandle<C, K>, rx: R) -> Self {
        Self { actions, rx }
    }
}

/// Whether a send leaves on the link of `actions` now: the group's first JOIN left on it, which
/// opens its gate (`GroupTx::join_at_once`), and no loss and no end closed it since.
fn carries<C: ClockSource, K: ?Sized + DynSink>(actions: &super::LinkHandle<C, K>) -> bool {
    actions.link.tx.transport_available.is_open()
}

/// Whether the link of `actions` carried the group's first JOIN and went since, by a write its
/// stack failed or by its end.
fn lost<C: ClockSource, K: ?Sized + DynSink>(actions: &super::LinkHandle<C, K>) -> bool {
    actions.is_established() && !carries::<C, K>(actions)
}

/// Whether a read may wait in the receive of `rx` itself (`GroupReceive::await_input`) for the
/// half's own input: on a half whose receive waits and that names its input. One whose receive
/// returns at once is waited on beside the session's links instead.
fn awaits_own_input(rx: &impl GroupReceive) -> bool {
    rx.awaits_input() && rx.input_wait().is_some()
}

impl<K: ?Sized + DynSink, C: ClockSource, R: GroupReceive> GroupTransport for GroupSide<K, C, R> {
    // The join placed the link before the session was written in its place.
    fn open(&mut self) -> bool {
        true
    }

    // The link's gate closes at once, so whatever holds the row's send place meanwhile sends nothing
    // more; the link itself goes with the row's parts, and the half that receives with the place
    // (`GroupPlace::let_go`), whose socket a wait may sleep on until then.
    fn close(&mut self) {
        self.actions.link.tx.transport_available.close();
    }

    fn service(&self) {
        self.rx.service();
    }

    /// The receive half's, which the session's reader holds, and the link's own: a write its stack
    /// failed for good ends the group's session as a lost carrier does.
    fn carrier_up(&self) -> bool {
        self.rx.carrier_up() && !lost::<C, K>(&self.actions)
    }

    // A step sends nothing on its link: its own sends go through the row's send place (`RowSends`).
    fn send_to_group(&mut self, _datagram: &[u8]) {}

    fn input_wait(&self) -> Option<WaitOn> {
        self.rx.input_wait()
    }

    // The session's step waits in the half's receive between two datagrams of one run
    // (`GroupStep::waits_until`), as the read waited in it before the step.
    fn await_input(
        &mut self,
        timeout_us: u64,
        since_us: u64,
        now_us: &mut dyn FnMut() -> u64,
    ) -> bool {
        #[cfg(all(test, feature = "std", feature = "threads", feature = "app-transport"))]
        if let Some(kept) = GROUP_WAIT.with(|wait| wait.borrow_mut().as_mut().map(|wait| wait())) {
            return kept;
        }
        self.rx.await_input(timeout_us, since_us, now_us)
    }

    #[inline]
    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        self.rx.recv_with(f)
    }

    fn keeps_input(&self) -> bool {
        self.rx.keeps_input()
    }

    fn keep(&mut self) {
        self.rx.keep();
    }

    fn lends_until_next_receive(&self) -> bool {
        self.rx.lends_until_next_receive()
    }
}

/// One group of the session: its face, its task, its stage, its members and its stop, and its
/// transmit state made in the runtime of the session's clock `C`, sending through the type the
/// session's links are sent through, `K` (`SinkOf`).
pub(super) struct GroupFace<
    K: ?Sized + DynSink,
    C: ClockSource,
    G: SplitGroup,
    Abi: EngineCallbacks,
> {
    /// The group's row of the session's table of groups: this join's transport, transmit state,
    /// facts and cells, which the group's next join places its own in, and the member table this
    /// join's session is stepped over and its face reads under the session's lock. What the join
    /// is (its face, its declarations, its row of the config's groups, its waits) is read there
    /// ([`JoinFacts`]), not kept here, and where the group stands is its face's life's.
    slot: SlotRef<K, C, G, Abi>,
    /// The link's actions, whose transmit half counts what the join sent and lost: read apart from
    /// the row's send place, as a link's record reads its own (`direct::KernelCount`), and let go
    /// of with the link (`Self::let_go_link`), whose room the next join of the group takes.
    #[cfg(any(feature = "link-facts", feature = "transport-stats"))]
    link: core::cell::RefCell<Option<super::LinkHandle<C, K>>>,
    /// What the link had lost and sent as it was let go of.
    #[cfg(feature = "link-facts")]
    lost: Cell<wz_runtime_coop::faces::LinkLoss>,
    /// Of those, the messages answered as sent, until the session takes them to say so
    /// ([`Self::take_never_left`]).
    #[cfg(feature = "link-facts")]
    never_left: Cell<wz_session_core::link::NeverLeft>,
    #[cfg(feature = "transport-stats")]
    sent: Cell<wz_session_core::stats::TransportStatsReport>,
}

/// What a join's link's parameters hold apart from a link's of the session: the width, batch,
/// lease and waits its JOIN states, the origin its endpoint states, and its own cookie key. Written
/// over a link's parameters where the join's kernel lies ([`Self::write`]), so the join's frames
/// hold these alone, never the whole of the parameters.
pub(super) struct JoinParams {
    seq_num_res: wz_session_core::policy::SnResolution,
    batch_size: u16,
    lease_ms: u64,
    tx_queue: TxQueueConf,
    key: CookieKey,
    /// The generation of the join (`JoinFacts::generation`).
    #[cfg(feature = "queryable")]
    pub(super) generation: u64,
}

impl JoinParams {
    /// The join's parameters, written at `place`, its kernel's: a link's of `engine`'s session
    /// with these over them.
    #[inline(always)]
    pub(super) fn write<'p, L, C, Abi>(
        self,
        engine: &super::EngineHalf<L, C, Abi>,
        place: ValuePlace<'p, LentInitParams>,
    ) -> ValueWritten<'p, LentInitParams>
    where
        L: super::CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    {
        let Self {
            seq_num_res,
            batch_size,
            lease_ms,
            tx_queue,
            key,
            #[cfg(feature = "queryable")]
                generation: _,
        } = self;
        let mut params = engine.link_params(key, place);
        params.seq_num_res = seq_num_res;
        params.batch_size = batch_size;
        params.lease_ms = lease_ms;
        params.tx_queue = tx_queue;
        params
    }
}

/// A group's face: made over the column of its join, and each of its members' rows.
pub(super) trait GroupFaces<
    L: super::CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
>
{
    /// `peer`, a member of `group` as the group's face holds it among its peers, as its row: the
    /// member's transport and its one link, labelled by the config's group read by its row. The
    /// group's endpoint is named by that row; this node's end of the member's link is the address
    /// the group is sent to from, or the group's locator where its stack names none, as a
    /// program's own does; the kind of link its members are reached on is read off the endpoint the
    /// group's joins are opened from, and whether its transports are shared-memory ones off the
    /// config's group.
    #[cfg(feature = "connectivity")]
    fn member_row(
        &self,
        group: &GroupFace<super::SinkOf<L>, C, super::GroupOf<L>, Abi>,
        peer: &wz_session_core::face_table::PeerFacts,
    ) -> FaceLinkRow;

    /// Join the group the config states in row `row` as the face `face` names, whose tables the
    /// registry holds at its place, where the read steps the group's session itself, each part
    /// written once, where it lies, by this one body: the stack joins the group; `seat` places the
    /// half that sends in the face's row as a link's is, and answers the link's actions; what the
    /// join is ([`JoinFacts`]) and the join's cells are placed in
    /// the group's row of the session's table of groups; the session's transport is written in the
    /// session's place there, unopened, which the handshake the group's life begins next opens
    /// where it lies (`GroupPump::open_join`), the slot given the row's pump `column` at the
    /// group's first join by the holder of the row's read slot; and the join is held in the group's
    /// row, in the place of the join before it, its socket's wait for room held at its place.
    ///
    /// [`TransportRefusal::Group`](super::TransportRefusal::Group) when the stack joins no such
    /// group, and when `seat` refuses the group's link;
    /// `TransportRefusal::NoTask` when the group has no row, or its place still holds a session,
    /// which a join never writes over, and the stack is asked for nothing then. A refused join
    /// holds nothing in the row: the join before stays.
    fn join_group(
        &mut self,
        face: HeldFace,
        row: usize,
        column: &mut GroupColumn<'_, super::SinkOf<L>, C, super::GroupOf<L>, Abi>,
        seat: impl FnOnce(
            &mut super::EngineState<L, C, Abi>,
            SlotRef<super::SinkOf<L>, C, super::GroupOf<L>, Abi>,
            super::GroupOf<L>,
            JoinParams,
        ) -> Result<super::LinkHandle<C, super::SinkOf<L>>, LinkOpenError>,
    ) -> Result<(), super::TransportRefusal>
    where
        C: Clone;

    /// Write in `place`, which holds none, the parameters the joins of the config's group `row` run
    /// on, read off the config and the group's `plan`, neither of which changes while the session
    /// stands, so its first join alone reads them: the group's profile over the session's, and what its endpoint states apart from them (`link-settings`), as
    /// zenoh-pico's `_z_multicast_transport_create` reads its config at each open of the
    /// transport. [`TransportRefusal::Group`](super::TransportRefusal::Group)
    /// naming the row for a member cap the member table cannot hold, before the stack is asked to
    /// join; `TransportRefusal::NoTask` past the config's groups. A refusal leaves `place` holding
    /// none.
    fn group_params(
        &self,
        row: usize,
        plan: &GroupPlan,
        place: &mut Option<MulticastParams>,
    ) -> Result<(), super::TransportRefusal>;

    /// The shared memory of the session where its group `row` is one of shared memory: the
    /// group's join says the session's transports on it are (`GroupJoin::is_shm`) and the session
    /// holds shared memory to read and send through. `None` for any other group.
    #[cfg(feature = "transport-shm")]
    fn group_shm(&self, row: usize) -> Option<&crate::SessionShm>;
}

/// The list the numbers of the members of the config's group `row` are read by, where the session
/// holds one, whatever form names its own keys: either form that says the group's members share the
/// list vouches for a member that says none.
#[cfg(feature = "group-key-form")]
fn group_list<L: super::CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    state: &super::EngineState<L, C, Abi>,
    row: usize,
) -> Option<GroupList> {
    use wz_session_core::policy::{GroupKeyForm, KeyWireForm};
    use wz_session_core::policy_binding::PolicyValue;
    use wz_session_core::shared_key_ids::GroupForms;
    use wz_session_core::transport_refusal::EndpointAt;
    let ids = super::tables(&state.app).shared_key_ids()?;
    let form = (state.engine.transport.key_forms).form_of(Some(EndpointAt::Group(row)));
    let names = state.engine.policy.group_key_form() == GroupKeyForm::Shared;
    let forms = GroupForms {
        names,
        vouched: names || form.in_build() == KeyWireForm::Shared,
    };
    let holders = state.engine.transport.key_forms.holders().clone();
    Some(GroupList::new(ids.clone(), forms).held_by(holders))
}

/// The interface a group is joined on where its endpoint leaves it to the stack (`#iface=auto`):
/// named in the group's row ahead of its join, so the join, each join after it and what reads the
/// group's endpoint have the name as if it were written there.
#[cfg(feature = "group-interface-auto")]
pub(super) trait GroupInterface {
    /// Have the stack name the interface of the config's group `row`, about to be joined, where its
    /// endpoint leaves it to the stack and no join of it was kept: whether it named one, whose join
    /// [`Self::settle_interface`] is told the end of. Called with the row's read slot held.
    fn choose_interface(&mut self, row: usize) -> bool;

    /// The join of the config's group `row` on the interface [`Self::choose_interface`] named came
    /// to a link, `joined`, or to none. The group keeps the interface it was joined on, and says so
    /// in the log; one it was not joined on is let go of, and chosen again at the next join.
    fn settle_interface(&mut self, row: usize, joined: bool);
}

// Out of line, so nothing of the choice lies on the frame the join runs under.
#[cfg(feature = "group-interface-auto")]
impl<L: super::CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> GroupInterface
    for super::EngineState<L, C, Abi>
{
    #[inline(never)]
    fn choose_interface(&mut self, row: usize) -> bool {
        let Some(slot) = super::groups_of(&self.faces).row(row) else {
            return false;
        };
        // Joined on an interface called `auto`, which the group stays on.
        #[cfg(any(feature = "group-port-kept", feature = "app-transport"))]
        if slot.port.get().is_some() {
            return false;
        }
        if !slot.udp().is_some_and(|group| group.iface_is_auto()) {
            return false;
        }
        // SAFETY: the state is the lock's, the caller holds the read slot, and the reference made
        // above is gone, so nothing else reads the join (`GroupSlot::join`).
        let join = unsafe { &mut *slot.join.get() };
        join.endpoint
            .as_mut()
            .is_ok_and(|plan| self.engine.transport.choose_group_interface(plan))
    }

    #[inline(never)]
    fn settle_interface(&mut self, row: usize, joined: bool) {
        let Some(slot) = super::groups_of(&self.faces).row(row) else {
            return;
        };
        // The stack joined it, whatever became of its link: the next join is of the same group.
        #[cfg(any(feature = "group-port-kept", feature = "app-transport"))]
        let joined = joined || slot.port.get().is_some();
        if joined {
            wz_session_core::diag_info!(
                "group {}: joined on the first interface of the host that carries it (#iface=auto)",
                slot.udp().map_or("", |group| group.endpoint())
            );
            return;
        }
        // SAFETY: as in `Self::choose_interface`.
        if let Ok(plan) = &mut unsafe { &mut *slot.join.get() }.endpoint {
            // No longer than the text the name took the place of.
            let _ = plan.name_iface(wz_session_core::group_locator::IFACE_AUTO);
        }
    }
}

impl<L: super::CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    GroupFaces<L, C, Abi> for super::EngineState<L, C, Abi>
{
    #[cfg(feature = "connectivity")]
    fn member_row(
        &self,
        group: &GroupFace<super::SinkOf<L>, C, super::GroupOf<L>, Abi>,
        peer: &wz_session_core::face_table::PeerFacts,
    ) -> FaceLinkRow {
        let row = group.nth().row();
        let from = group.sent_from();
        let endpoint = super::groups_of(&self.faces)
            .plan(row)
            .map_or("", |plan| plan.locator().endpoint());
        let is_shm = super::groups_of(&self.faces)
            .join(row)
            .is_some_and(|group| group.is_shm);
        // The list's rows are fewer than the build's task cells; a row past a handle names no
        // endpoint, and reads as none.
        let group = EndpointId::new(u16::try_from(row).unwrap_or(u16::MAX));
        FaceLinkRow::of_group_peer(peer, group, member_link_kind(endpoint), is_shm, from)
    }

    fn join_group(
        &mut self,
        face: HeldFace,
        row: usize,
        column: &mut GroupColumn<'_, super::SinkOf<L>, C, super::GroupOf<L>, Abi>,
        seat: impl FnOnce(
            &mut super::EngineState<L, C, Abi>,
            SlotRef<super::SinkOf<L>, C, super::GroupOf<L>, Abi>,
            super::GroupOf<L>,
            JoinParams,
        ) -> Result<super::LinkHandle<C, super::SinkOf<L>>, LinkOpenError>,
    ) -> Result<(), super::TransportRefusal>
    where
        C: Clone,
    {
        use super::{EndpointAt, EndpointRefusal, Refusal, TransportRefusal};
        // The group's row of the session's table of groups, made at the open for each group the
        // config states up to the build's task cells, which a join of the group again finds as the
        // join before left it; the group as the open was handed it, which no join copies; and the
        // plan the group's joins are opened from, read once at the open ([`JoinsToRead::read_into`]).
        let (Some(slot), Some(group), Some(plan)) = (
            super::groups_of(&self.faces).slot(row),
            super::groups_of(&self.faces).join(row),
            super::groups_of(&self.faces).plan(row),
        ) else {
            return Err(TransportRefusal::NoTask(
                wz_runtime_core::error::SpawnRefusal::NoTaskCell,
            ));
        };
        // SAFETY: the place lies in the group's row, which outlives every join; a join is made
        // under the session's lock, given the row's column by the holder of the row's read slot,
        // the place's one holder, so no other reference to the place is live.
        if !unsafe { slot.place().as_ref() }.vacant(slot.row().cells()) {
            return Err(TransportRefusal::NoTask(
                wz_runtime_core::error::SpawnRefusal::NoTaskCell,
            ));
        }
        let limits = self.engine.limits;
        // SAFETY: the join is made under the session's lock, and what reads the parameters is made
        // of a join that has them.
        let params = unsafe {
            slot.row()
                .params_or_write(|place| self.group_params(row, plan, place))
        }?;
        let refused = |why| {
            TransportRefusal::Group(EndpointRefusal::new(
                EndpointAt::Group(row),
                Refusal::Link(why),
            ))
        };
        // What the rows say of the group, where the stack keeps its first join's port; a build
        // whose joiners keep none hands a reading of nothing, kept nowhere.
        #[cfg(any(feature = "group-port-kept", feature = "app-transport"))]
        let joined =
            super::groups_of(&self.faces)
                .joined_at(row)
                .ok_or(TransportRefusal::NoTask(
                    wz_runtime_core::error::SpawnRefusal::NoTaskCell,
                ))?;
        #[cfg(not(any(feature = "group-port-kept", feature = "app-transport")))]
        let kept_nowhere = Cell::new(None);
        #[cfg(not(any(feature = "group-port-kept", feature = "app-transport")))]
        let joined = JoinedGroup::read(None, &kept_nowhere, []);
        let halves = self
            .engine
            .transport
            .open_group(plan, &joined)
            .map_err(refused)?;
        #[cfg(all(test, feature = "std"))]
        super::seams::group_join_answered(row);
        let declarations = group.declarations;
        // A member's query is held, and answered, under the group's own generation, as a link's
        // is under its; each join of the group is a generation of its own.
        #[cfg(feature = "queryable")]
        let generation = self.plane.next_generation();
        // The group's link runs on the parameters a link of the session does, of the width, batch,
        // lease and waits its JOIN states, written where its kernel lies (`JoinParams::write`). A
        // group's message past its wait is dropped alone, as zenoh-pico's group send drops one.
        let session = JoinParams {
            seq_num_res: wz_session_core::policy::SnResolution::from_wire_code(params.seq_num_res),
            batch_size: params.batch_size,
            lease_ms: params.lease_ms,
            tx_queue: TxQueueConf {
                expiry_keeps_session: true,
                ..params.tx_queue
            },
            key: self.engine.link_key()?,
            #[cfg(feature = "queryable")]
            generation,
        };
        let transport = halves.transport;
        let receive = halves.receive;
        #[cfg(all(feature = "transport-stats", feature = "admin-space"))]
        let counted_at = transport.source_addr().zip(transport.group_addr());
        #[cfg(any(
            feature = "host-locators",
            all(feature = "admin-space", feature = "listen")
        ))]
        let listed_at = transport.group_addr();
        #[cfg(feature = "connectivity")]
        let sent_from = transport
            .source_addr()
            .filter(|from| !from.ip().is_unspecified());
        let room = transport.room_wait();
        let input = receive.input_wait().and_then(WaitOn::packed).unwrap_or(0);
        let awaited = awaits_own_input(&receive);
        // SAFETY: the row lies in the session's table of groups, where the open made it, until the
        // session's state goes, after every holder of a handle of the join (the read slot, the
        // row's send part); a group is joined under the session's lock with no step of it under
        // way, so no reference made through a handle of the join before is live.
        unsafe { slot.begin() };
        let new_port = joined.is_sent_from_new_port();
        #[cfg(all(test, feature = "std"))]
        let new_port = new_port || super::seams::ports_are_own();
        // The group as the session's rules judge this join, where the session governs its groups:
        // its subject is read off the half that sends before the link takes it.
        #[cfg(feature = "access-acl-multicast")]
        if self.engine.policy.govern_multicast() {
            slot.row().cells().govern(
                &transport,
                plan.locator(),
                self.engine.interfaces,
                self.engine.config.link_traffic_policy(),
            );
        }
        #[cfg(feature = "link-times")]
        let keep_alives = plan.stated().group_keep_alive();
        #[cfg(feature = "transport-shm")]
        let shm = self.group_shm(row).is_some();
        let actions = match seat(self, slot, transport, session) {
            Ok(actions) => actions,
            Err(why) => {
                // SAFETY: a join is given the row's column by the holder of its read slot, which the
                // caller holds until the join is answered.
                slot.row().refuse(unsafe { ReadSlot::held() });
                return Err(refused(why));
            }
        };
        let facts = JoinFacts {
            face,
            answering: Answering {
                group: NthGroup::of_config(row),
                told: declarations,
                form: DeclareForm::of(params.policy.declare_qos_ext()),
            },
            #[cfg(feature = "queryable")]
            generation,
            awaited,
            new_port,
            input,
            #[cfg(any(
                feature = "host-locators",
                all(feature = "admin-space", feature = "listen")
            ))]
            listed_at,
            #[cfg(feature = "connectivity")]
            sent_from: UnderLock::new(Cell::new(sent_from)),
            #[cfg(feature = "link-times")]
            keep_alives,
            #[cfg(feature = "transport-shm")]
            shm,
            #[cfg(feature = "group-key-form")]
            list: group_list(self, row),
            #[cfg(feature = "shared-key-ids")]
            asks_by: super::tables(&self.app).group_ask_number(),
        };
        // SAFETY: as the cells' above.
        unsafe { slot.row().hold(facts) };
        // The group is a transport of the session's registry where its admin space reads one,
        // labelled by the addresses its datagrams go to and leave from.
        #[cfg(all(feature = "transport-stats", feature = "admin-space"))]
        if let (Some(_), Some((source, group))) = (&self.engine.face_stats, counted_at) {
            let (source, group) = (
                alloc::format!("udp/{source}"),
                alloc::format!("udp/{group}"),
            );
            slot.stats()
                .count_into(wz_session_core::multicast_stats::GroupPartitions::new(
                    &source, &group,
                ));
            actions.count_link_as(wz_session_core::stats_registry::LinkLabels::new(
                &source, &group,
            ));
        }
        #[cfg(any(feature = "link-facts", feature = "transport-stats"))]
        let counted = actions.clone();
        // A read that hands each record out as it is read needs no room for it: no input gate.
        // SAFETY: as the look at the place above, no other reference to it live.
        unsafe { slot.place().as_mut() }.join(GroupSide::new(actions, receive));
        // The row's read slot is given the group at its first join and keeps it: a join again is
        // found in the group's row, and its session opened there (`GroupPump::open_join`).
        if !*column.written {
            // The deploy's domain of the bound starts at one.
            let most = core::num::NonZeroUsize::new(limits.group_reads_per_move())
                .unwrap_or(core::num::NonZeroUsize::MIN);
            // The interface of a group that tries no join again is asked for as soon as at first.
            let looks_apart_us = (self.engine.group_redial_ms)
                .map_or(Looks::APART_US, |ms| ms.get().saturating_mul(1_000));
            let part = GroupRowPart::new(
                self.engine.local.runtime().clone(),
                self.engine.session_time.clone(),
                column.row_due,
                slot,
                most,
                looks_apart_us,
            );
            column.place.write(GroupPump::new(part));
            *column.written = true;
            #[cfg(all(
                test,
                feature = "std",
                feature = "app-transport",
                not(feature = "threads")
            ))]
            {
                self.engine.group_places_made += 1;
            }
        }
        if let Some(on) = room {
            self.engine.rooms.hold(face.at(), on);
        }
        // Written in the row whole, with no copy of the join in a frame on its way there.
        super::groups_of_mut(&mut self.faces).hold(
            row,
            GroupFace {
                slot,
                #[cfg(any(feature = "link-facts", feature = "transport-stats"))]
                link: core::cell::RefCell::new(Some(counted)),
                #[cfg(feature = "link-facts")]
                lost: Cell::default(),
                #[cfg(feature = "link-facts")]
                never_left: Cell::default(),
                #[cfg(feature = "transport-stats")]
                sent: Cell::default(),
            },
        );
        Ok(())
    }

    #[cfg(feature = "transport-shm")]
    fn group_shm(&self, row: usize) -> Option<&crate::SessionShm> {
        super::groups_of(&self.faces)
            .join(row)
            .filter(|group| group.is_shm)
            .and(self.engine.config.shared_memory.as_ref())
    }

    fn group_params(
        &self,
        row: usize,
        plan: &GroupPlan,
        place: &mut Option<MulticastParams>,
    ) -> Result<(), super::TransportRefusal> {
        use super::{EndpointAt, EndpointRefusal, Refusal, TransportRefusal};
        let Some(group) = super::groups_of(&self.faces).join(row) else {
            return Err(TransportRefusal::NoTask(
                wz_runtime_core::error::SpawnRefusal::NoTaskCell,
            ));
        };
        let params = place.insert(group.profile.params(
            self.engine.config.whatami,
            self.engine.transport.wire_zid,
            self.engine.config.tx_queue,
            self.engine.config.link_rx,
            *self.engine.policy,
            *self.engine.limits,
        ));
        // The width, batch, lease and beacon interval the group's Join states and the members the
        // session holds on it, where its endpoint states them apart from the group's profile
        // (`link-settings`). The open judged the batch and the member cap at most the profile's.
        #[cfg(feature = "link-settings")]
        let stated = plan.stated();
        #[cfg(not(feature = "link-settings"))]
        let _ = plan;
        #[cfg(feature = "link-settings")]
        {
            if let Some(width) = stated.sn_resolution() {
                params.seq_num_res = width as u8;
            }
            params.batch_size = stated.batch(params.batch_size);
            params.lease_ms = stated.lease(params.lease_ms);
            if let Some(interval_ms) = stated.join_interval_ms() {
                params.join_interval_ms = interval_ms;
            }
            params.max_sessions = stated.max_members().or(params.max_sessions);
            // A group's link is ended by no lease of its own, which bounds no wait.
            #[cfg(feature = "link-times")]
            if let Some(wait_us) = stated.send_wait_us(u64::MAX) {
                params.tx_queue.state_send_wait(wait_us);
            }
        }
        // A cap the member table cannot hold is refused by its name before the stack is asked to
        // join, as the table built from the same config would refuse to bring the group up.
        if let Err(beyond) =
            MulticastConfig::of_group(params, true).cap_fits::<crate::PeerGrowth>(MADE_MEMBERS)
        {
            *place = None;
            return Err(TransportRefusal::Group(EndpointRefusal::new(
                EndpointAt::Group(row),
                Refusal::GroupCapBeyondTable {
                    rows: beyond.rows as u32,
                },
            )));
        }
        Ok(())
    }
}

impl<
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupFace<K, C, G, Abi>
{
    /// The cells of this join, which the group's row holds: its session's and the face's own.
    fn cells(&self) -> &RowCells {
        self.slot.row().cells()
    }

    /// What this join is, where the group's row holds it.
    fn facts(&self) -> &JoinFacts {
        self.slot.row().facts()
    }

    /// Hand `tell` the group's send part by a try of its row's send place under `key`: what an
    /// operation that writes no plan tells the group through (`super::through_group`). Nothing while
    /// another holder has the place, or the place holds no group's.
    pub(super) fn tell_now(&self, key: PlaceKey<'_>, tell: impl FnOnce(&GroupTx<K, C>)) {
        let Some(row) = self.slot.row_place() else {
            return;
        };
        let mut tell = Some(tell);
        let _lent = row.call(
            PlaceTake::Try,
            key,
            LendTx::new(&mut |group| {
                if let Some(tell) = tell.take() {
                    #[cfg(all(test, feature = "app-transport", feature = "threads"))]
                    group.count_told();
                    tell(group);
                }
            }),
        );
    }

    /// How many times an operation's send reached the group's send part through its row's send
    /// place (`GroupTx::count_told`).
    #[cfg(all(test, feature = "std", feature = "app-transport", feature = "threads"))]
    pub(super) fn told(&self) -> usize {
        self.cells()
            .told
            .load(core::sync::atomic::Ordering::Relaxed)
    }

    /// How many messages the session put on the group its link dropped for want of room, as the link
    /// counts them. Read only by `Session::group_congestion_drops`, and compiled where it is.
    #[cfg(all(test, feature = "std", feature = "transport-stats"))]
    pub(super) fn congestion_drops(&self) -> usize {
        self.sent_report().tx.n_dropped
    }

    /// How many replies the group dropped, for want of a slot or of room, or of a place in its
    /// row: no drop of the link's, which a reply is only offered to.
    #[cfg(any(
        feature = "link-facts",
        feature = "transport-stats",
        all(
            test,
            feature = "std",
            feature = "app-transport",
            feature = "multicast-send-hold"
        )
    ))]
    pub(super) fn reply_drops(&self) -> usize {
        self.cells().drops.replies.load(Ordering::Relaxed)
    }

    /// What the group's link lost, as it counts it now or as it had when it was let go of.
    #[cfg(feature = "link-facts")]
    fn link_loss(&self) -> wz_runtime_coop::faces::LinkLoss {
        self.link.borrow().as_ref().map_or(self.lost.get(), |link| {
            super::direct::link_loss(&link.link.tx)
        })
    }

    /// The messages the group's link answered as sent and never sent, since this was last asked.
    #[cfg(feature = "link-facts")]
    pub(super) fn take_never_left(&self) -> wz_session_core::link::NeverLeft {
        let mut left = self.never_left.take();
        if let Some(link) = self.link.borrow().as_ref() {
            left.add(link.link.tx.take_never_left());
        }
        left
    }

    /// What the group's link sent, as it counts it now or as it had when it was let go of.
    #[cfg(feature = "transport-stats")]
    fn sent_report(&self) -> wz_session_core::stats::TransportStatsReport {
        self.link
            .borrow()
            .as_ref()
            .map_or(self.sent.get(), |link| link.stats_report())
    }

    /// Let go of the group's link as its join is, keeping what it counted.
    #[cfg(any(feature = "link-facts", feature = "transport-stats"))]
    pub(super) fn let_go_link(&self) {
        #[cfg(feature = "link-facts")]
        {
            self.lost.set(self.link_loss());
            self.never_left.set(self.take_never_left());
        }
        #[cfg(feature = "transport-stats")]
        self.sent.set(self.sent_report());
        *self.link.borrow_mut() = None;
    }

    /// The data messages the group's link lost in this join's life after a frame had taken them
    /// (`LinkLoss::framed_data_this_life`).
    #[cfg(feature = "link-loss-detail")]
    pub(super) fn framed_data_lost_this_life(&self) -> u64 {
        self.link_loss().framed_data_this_life
    }

    /// The messages the group accepted in this join's life and did not put on the wire, which each
    /// member of the group reports as its link's: those its link lost, those the link told the
    /// group it dropped, which the group's sender is not told of, and the replies.
    #[cfg(feature = "link-facts")]
    pub(super) fn messages_lost_this_life(&self) -> u64 {
        let told = self.cells().drops.told.load(Ordering::Relaxed);
        let dropped = told.saturating_add(self.reply_drops());
        self.link_loss()
            .messages_this_life
            .saturating_add(u64::try_from(dropped).unwrap_or(u64::MAX))
    }

    /// Count one message for the group that the session dropped before it reached the group's send
    /// part, among those the group's link told it it dropped: whether the join holds a link still, as
    /// what one let go of had lost was read already (`EngineState::read_group_end`).
    #[cfg(feature = "link-facts")]
    pub(super) fn count_dropped(&self) -> bool {
        let stands = self.link.borrow().is_some();
        if stands {
            self.cells().count_told_drop();
        }
        stands
    }

    /// What the group's join counted (`transport-stats`): what its link sent and dropped, the
    /// replies it dropped charged to the transport's dropped as the tokio engine's group charges
    /// them, and the bytes and messages of the datagrams its session received.
    #[cfg(feature = "transport-stats")]
    pub(super) fn stats_report(&self) -> wz_session_core::stats::TransportStatsReport {
        let mut report = self.sent_report();
        report.tx.n_dropped = report.tx.n_dropped.saturating_add(self.reply_drops());
        report.absorb(&self.slot.stats().report());
        report
    }

    /// The group's partitions of the session's registry as of now, and the members that left
    /// since the last call (`GroupStats::partitions`): `None` for a join the registry does not
    /// count.
    #[cfg(all(feature = "transport-stats", feature = "admin-space"))]
    pub(super) fn registry_partitions(
        &self,
    ) -> Option<(
        wz_session_core::stats_registry::MulticastMetrics,
        wz_session_core::stats_registry::DepartedPeers,
    )> {
        let (mut metrics, departed) = self.slot.stats().partitions()?;
        if let Some(link) = self.link.borrow().as_ref() {
            metrics.take_sent(&link.stats_metrics());
        }
        Some((metrics, departed))
    }

    /// What this join of the group received, spaced (`resource-snapshot`): cumulative, and
    /// nothing once its end was read, when the session retired it (`Self::ended_reading`).
    #[cfg(feature = "resource-snapshot")]
    pub(super) fn message_reading(
        &self,
    ) -> wz_session_core::resource_snapshot::BuildMessageReading {
        if self.cells().end.is_over() {
            return wz_session_core::resource_snapshot::BuildMessageReading::default();
        }
        self.ended_reading()
    }

    /// What this join of the group received, whatever its state: read as its end is read, for the
    /// session to retire, before a join of the group again places its cells in the group's row.
    #[cfg(feature = "resource-snapshot")]
    pub(super) fn ended_reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        self.cells().meter().reading()
    }

    /// What this join of the group counted so far (`session-counts`), as
    /// [`Self::ended_totals`] reads it, and nothing once its end was read, when the session
    /// retired it.
    #[cfg(feature = "session-counts")]
    pub(super) fn totals(&self) -> wz_runtime_coop::faces::LinkTotals {
        if self.cells().end.is_over() {
            return wz_runtime_coop::faces::LinkTotals::default();
        }
        self.ended_totals()
    }

    /// What this join of the group counted, whatever its state: what its link lost in the join's
    /// life, and its transport counters where the build keeps them, as the session's transport
    /// counters sum them (`Session::transport_stats`). Read as its end is read, for the session to retire, before a join of
    /// the group again places fresh counters in the group's row.
    #[cfg(feature = "session-counts")]
    pub(super) fn ended_totals(&self) -> wz_runtime_coop::faces::LinkTotals {
        wz_runtime_coop::faces::LinkTotals {
            #[cfg(feature = "transport-stats")]
            stats: self.stats_report(),
            ..wz_runtime_coop::faces::LinkTotals::lost(wz_runtime_coop::faces::LinkLoss {
                messages_this_life: self.messages_lost_this_life(),
                ..self.link_loss()
            })
        }
    }

    /// Whether a query that came in under `generation` came on this group, whose session has
    /// not ended: where its answer goes (`queryable`).
    #[cfg(feature = "queryable")]
    pub(super) fn answers_as(&self, generation: u64) -> bool {
        self.facts().generation == generation && !self.has_ended()
    }

    /// A get is asked of the group through `push`: behind a JOIN where a member left one before it with no
    /// word (`MulticastDispatcher::asks_members`).
    #[cfg(feature = "query")]
    #[inline]
    pub(super) fn asks_behind_join(&self, push: &GroupTx<K, C>) {
        let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&push.actions.clock);
        if (self.table()).is_some_and(|table| table.asks_members(now_ms)) {
            push.ask_join_ahead();
        }
    }

    /// How many members the group holds now, each of which owes a get asked of the group one Final, at
    /// however many addresses it stands (`MulticastDispatcher::members_met`).
    #[cfg(feature = "query")]
    pub(super) fn member_count(&self) -> u32 {
        if self.has_ended() {
            return 0;
        }
        let members = self.table().map_or(0, MemberTable::members_met);
        u32::try_from(members).unwrap_or(u32::MAX)
    }

    /// The Finals the group's members owe `query` asked of it: none where the query
    /// asks no peer (`remote`) or the group asks no queries; for a get that falls back to the
    /// groups holding the node `fallback` names, none where the group does not hold it, and that
    /// node's one where it does and the get takes its answers alone (`narrowed`); else one of each
    /// member the query's target counts.
    #[cfg(feature = "query")]
    pub(super) fn finals_of(
        &self,
        query: &wz_session_core::query_parts::QueryAsk<'_>,
        remote: bool,
        fallback: Option<wz_session_core::session_zid::SessionZid>,
        narrowed: bool,
    ) -> u16 {
        if !remote || !self.declarations().asks_queries() {
            return 0;
        }
        match fallback {
            Some(node) if !self.holds_member(&node) => 0,
            Some(_) if narrowed => 1,
            _ => u16::try_from(query.remote_finals(self.member_count())).unwrap_or(u16::MAX),
        }
    }

    /// The Finals the group's members owe a snapshot of the tokens alive asked of it: one of each
    /// member, as each ends its answer (`vendor/zenoh-pico/src/session/interest.c` @
    /// `_Z_SET_IF_OK(ret, _z_interest_send_declare_final(zn, id, NULL));`), and none where the group
    /// is asked no tokens.
    #[cfg(feature = "liveliness-get")]
    pub(super) fn token_finals(&self) -> u16 {
        if !self.declarations().asks_for_liveliness() {
            return 0;
        }
        u16::try_from(self.member_count()).unwrap_or(u16::MAX)
    }

    /// Whether a member of the group now is the node `node` names, by the id its JOIN gave: a get
    /// addressed to that node that no link reaches is asked of such a group alone, and a write so
    /// addressed is sent on one such group.
    // One body for its two callers, a get's Finals and a write's fallback to the groups.
    #[cfg(any(feature = "query", feature = "publish-fallback"))]
    #[inline(never)]
    pub(super) fn holds_member(&self, node: &wz_session_core::session_zid::SessionZid) -> bool {
        self.member_named(node).is_some()
    }

    /// The row of the group's member table the node `node` names stands at.
    #[cfg(any(feature = "query", feature = "publish-fallback"))]
    #[inline(never)]
    fn member_named(&self, node: &wz_session_core::session_zid::SessionZid) -> Option<usize> {
        let table = self.table().filter(|_| !self.has_ended())?;
        // By row, as a report walks the members: one loop, with no iterator of the table's shape.
        (0..)
            .map_while(|row| table.member_zid_at(row))
            .position(|member| {
                member.is_some_and(|member| {
                    wz_session_core::peer_target::names_node(node.as_slice(), member.as_slice())
                })
            })
    }

    /// Whether the node tagged `sender` is a member of the group now.
    #[cfg(all(feature = "advanced", feature = "query", feature = "liveliness"))]
    pub(super) fn is_member(&self, sender: u64) -> bool {
        self.table().is_some_and(|table| table.is_member(sender))
    }

    /// How many nodes the session had come to reach as the node `node` names, a member, came last, of the
    /// `nodes` it came to by now.
    #[cfg(wz_members_told)]
    pub(super) fn member_came(
        &self,
        node: &wz_session_core::session_zid::SessionZid,
        nodes: u32,
    ) -> Option<u32> {
        self.came_at(self.member_named(node)?, nodes)
    }

    /// The same of the member at row `row` of the group's member table.
    #[cfg(wz_members_told)]
    pub(super) fn came_at(&self, row: usize, nodes: u32) -> Option<u32> {
        let table = self.table()?;
        table.met_at(table.sender_at(row), nodes)
    }

    /// The node tagged `sender`, as a sample it sent states it, of a session that came to reach `nodes`.
    #[cfg(all(wz_members_told, feature = "push"))]
    pub(super) fn teller(
        &self,
        sender: u64,
        nodes: u32,
    ) -> Option<wz_session_core::sink::LinkPeer> {
        let table = self.table()?;
        let zid = table.member_zid_at(table.row_tagged(sender)?)??;
        let came = table.met_at(sender, nodes)?;
        Some(wz_session_core::sink::LinkPeer::member(*zid, came))
    }

    /// Ask the group for the tokens its members hold now on `keyexpr`, by the Interest `id`
    /// (`GroupTx::ask_on`), as zenoh-pico asks a liveliness get over whatever transport it holds, a
    /// group included (`vendor/zenoh-pico/src/net/liveliness.c` @
    /// `ret = _z_send_declare(zn, &n_msg);`).
    #[cfg(feature = "liveliness-get")]
    pub(super) fn ask_tokens(
        &self,
        (push, room): (&GroupTx<K, C>, RoomAsk),
        id: wz_session_core::wire_id::InterestId,
        keyexpr: &str,
    ) -> GroupAsked {
        #[cfg(feature = "access-acl-multicast")]
        if told_refused(
            push,
            JudgedKind::Interest {
                current: true,
                future: false,
                tokens: true,
            },
            Some(keyexpr),
        ) {
            return GroupAsked::Denied;
        }
        let ask = |message: &OutboundMessage<'_>| push.push(message, room);
        push.ask_on(
            InterestKinds::TOKENS,
            (u64::from(id), keyexpr),
            AsksBeside::NONE,
            &ask,
        )
        .map_or(GroupAsked::Unwritten, GroupAsked::of)
    }

    /// Ask the group the query `rid` on `keyexpr`, named to the peers as `wire`, asking what
    /// `query` states. The key is named as a put on the group names it: by the declaration the
    /// group was told when it is told the session's keyexprs, and in full otherwise
    /// (`GroupDeclarations::names`). Written straight into the group's stage by the writer a link's
    /// query is written by, and sent reliably on the group, as zenoh-pico sends one on its
    /// multicast transport, its timestamp stack included. One asked from inside another push's wait is kept by the
    /// stage and framed after it. A query whose value lies in the buffer of shared memory `shm` is
    /// sent, on a group of shared memory, with the buffer's descriptor for its value
    /// (`Self::ask_shm`). The group's room is asked for as `room` says.
    #[cfg(feature = "query")]
    pub(super) fn ask(
        &self,
        (push, room): (&GroupTx<K, C>, RoomAsk),
        rid: RequestId,
        keyexpr: &str,
        wire: &WireKey,
        query: &QueryParts<'_>,
        #[cfg(feature = "transport-shm")] shm: super::InShm<'_>,
    ) -> GroupAsked {
        #[cfg(all(feature = "access-acl-multicast", feature = "access-qos-overwrite"))]
        let overwritten;
        // A query the egress rules of a governed group refuse is not written, and is refused as a
        // link's refused query is; one they give a QoS of its own leaves with it.
        #[cfg(feature = "access-acl-multicast")]
        let query = {
            let verdict = push.egress(
                &JudgedFacts::of_sent(
                    JudgedKind::Request(wz_session_core::judged::RequestArm::Query),
                    Some(sent_literal(keyexpr)),
                    true,
                )
                .carrying(
                    query.qos,
                    query.value.map_or(0, |(_, payload)| payload.len()),
                    query.attachment,
                ),
            );
            match verdict {
                EgressVerdict::Refuse => return GroupAsked::Denied,
                #[cfg(feature = "access-qos-overwrite")]
                EgressVerdict::AdmitWith(qos) => {
                    overwritten = QueryParts { qos, ..*query };
                    &overwritten
                }
                _ => query,
            }
        };
        let named = if push.owes_telling() {
            (0, Some(keyexpr))
        } else {
            wire.names_in(keyexpr)
        };
        let key = push.names(self.declarations(), keyexpr, named);
        let Some(key) = wz_session_core::wire_key::WireKey::from_parts(key.mapping_id, key.suffix)
        else {
            return GroupAsked::Unwritten;
        };
        let parts = GetParts { rid, key, query };
        #[cfg(feature = "transport-shm")]
        if let Some(buffer) = shm.filter(|_| push.is_shm()) {
            return Self::ask_shm((push, room), parts, self.query_form(), buffer);
        }
        let writer = RequestWriter::new(parts, self.query_form());
        let sent =
            multicast_tx_request(&writer, query.qos, |message| push.push_here(message, room));
        GroupAsked::of(sent)
    }

    /// The form the group's session writes the Request of a query in: its parameters'
    /// `request-target`.
    #[cfg(feature = "query")]
    fn query_form(&self) -> wz_session_core::policy::QueryForm {
        wz_session_core::policy::QueryForm::of(&self.slot.row().params().policy)
    }

    /// [`Self::ask`] of a query whose value lies in `buffer`, on a group of shared memory: its
    /// value is the buffer's descriptor, which reaches every member, as upstream's multicast
    /// transport maps a Query's value as it maps a Push's payload
    /// (`io/zenoh-transport/src/common/shm/interop.rs` @ `impl MapShm for Query {`;
    /// `GroupTx::publish_shm`). The reference the descriptor carries is the members' once the
    /// group took the request, and given back otherwise.
    #[cfg(all(feature = "query", feature = "transport-shm"))]
    fn ask_shm(
        (push, room): (&GroupTx<K, C>, RoomAsk),
        parts: GetParts<'_>,
        form: wz_session_core::policy::QueryForm,
        buffer: &wz_session_core::extshm::ShmSendHandle,
    ) -> GroupAsked {
        let Ok((request, reservation)) = super::shm_request(parts, form, buffer) else {
            return GroupAsked::Unwritten;
        };
        let send = OwnedSend::new(
            wz_session_core::network_message::NetworkMessage::Request(alloc::boxed::Box::new(
                request,
            )),
            true,
            parts.query.qos.priority(),
        );
        let sent = with_send(&send, push.declare_form(), |message| {
            push.push_here(&message, room)
        });
        match sent {
            Some(sent @ (PushOutcome::Pushed | PushOutcome::Lost)) => {
                reservation.commit();
                GroupAsked::of(sent)
            }
            Some(PushOutcome::Refused(_)) | None => GroupAsked::Unwritten,
            Some(sent) => GroupAsked::of(sent),
        }
    }

    /// The face the group's tables are in.
    pub(super) fn id(&self) -> FaceId {
        self.facts().face.id()
    }

    /// The place of the group's face in the session's tables, its room's among them.
    pub(super) fn at(&self) -> usize {
        self.facts().face.at()
    }

    /// Which of the session's groups this is: a group is found by its face's place, and named by
    /// this in a set of links and to the program.
    pub(super) fn nth(&self) -> NthGroup {
        self.facts().answering.group
    }

    /// What the session tells the group of its declarations, as the config's group states it.
    pub(super) fn declarations(&self) -> GroupDeclarations {
        self.facts().answering.told
    }

    /// Whether the group's session has ended: it left the group, lost its link, or could not
    /// open it.
    pub(super) fn has_ended(&self) -> bool {
        self.cells().end.came()
    }

    /// That the session's lock is held while the face is borrowed.
    fn held(&self) -> Hold<'_> {
        // SAFETY: a join's face lies in the session's state and is borrowed out of it alone
        // (`Groups`), which its lock is held for.
        unsafe { Hold::assume() }
    }

    /// Read how the group's session ended, once: whether it had ended with that end unread. The
    /// members it held go with it.
    pub(super) fn take_end(&self) -> bool {
        self.cells().end.take(self.held())
    }

    /// The join is let go of by a look, which holds the row's read slot: whether it is one whose end
    /// none read, so what it counted is the session's to keep yet (`EngineState::retire_join`).
    #[cfg(any(feature = "resource-snapshot", feature = "link-facts"))]
    pub(super) fn give_up(&self) -> bool {
        self.cells().end.give_up(self.held())
    }

    /// The group's address and the port its socket was bound on, where its stack named them.
    #[cfg(any(
        feature = "host-locators",
        all(feature = "admin-space", feature = "listen")
    ))]
    pub(super) fn listed_at(&self) -> Option<SocketAddr> {
        self.facts().listed_at
    }

    /// The address the group is sent to from, where its stack named one.
    #[cfg(feature = "connectivity")]
    fn sent_from(&self) -> Option<SocketAddr> {
        self.facts().sent_from.at(self.held()).get()
    }

    /// Whether the group's socket may hold a datagram not yet read, since this was last asked:
    /// the read's last step of it read to its bound.
    pub(super) fn took_input(&self) -> bool {
        self.cells().took.at(self.held()).replace(false)
    }

    /// Whether the group's socket may hold a datagram not yet read, the mark `took_input` reads,
    /// left as it is.
    pub(super) fn holds_input(&self) -> bool {
        self.cells().took.at(self.held()).get()
    }

    /// What a read waits on for the group socket's next datagram, while the group's session runs
    /// and its stack gives one; and for the program's room beside it while the group has something to
    /// send that waits for that (`RowCells::for_room`), both sides of the one link the program opened.
    pub(super) fn input(&self) -> Option<LinkWait> {
        if self.has_ended() {
            return None;
        }
        let on = self.facts().input()?;
        if matches!(on, WaitOn::AppLink(_)) && self.waits_for_room() {
            return Some(LinkWait::input_or_room(on).of_face(self.at()));
        }
        Some(LinkWait::input(on))
    }

    /// Whether what the group owes waits for its room (`RowCells::for_room`).
    pub(super) fn waits_for_room(&self) -> bool {
        self.cells().waits_for_room()
    }

    /// Whether a read waits for that room by an entry apart from the group's input
    /// (`LinkRooms::room_of`): a stack of the system's sends by another socket than it receives by.
    pub(super) fn waits_apart_for_room(&self) -> bool {
        self.waits_for_room() && !self.has_ended() && self.facts().program_link().is_none()
    }

    /// Whether a read may wait in the group's receive itself for what it would wait on as `wait`
    /// (`GroupPump::await_input`): the session runs, and `wait` is its receive half's own input,
    /// on a half whose receive waits. Not while the group waits for its room, which ends no receive.
    #[cfg(feature = "multicast-beside-unicast")]
    pub(super) fn awaits(&self, wait: &LinkWait) -> bool {
        !self.has_ended()
            && !self.waits_for_room()
            && self.facts().awaited
            && (self.facts().input()).is_some_and(|on| LinkWait::input(on) == *wait)
    }

    /// Whether a read of a session whose transport is this group may wait in the group's receive
    /// itself (`GroupPump::await_input`): the session runs, on a half whose receive waits, and
    /// waits for no room, which ends no receive.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    pub(super) fn awaits_receive(&self) -> bool {
        !self.has_ended() && !self.waits_for_room() && self.facts().awaited
    }

    /// Whether the group's session runs over a stack that gives no wait for its input, so that it
    /// is looked at on its tick.
    pub(super) fn unwaited(&self) -> bool {
        !self.has_ended() && self.facts().input == 0
    }

    /// Whether the group's read left what it owes to the next holder of the row's send place
    /// ([`GroupNotes::leave`]).
    #[cfg(wz_read_leaves)]
    pub(super) fn read_left(&self) -> bool {
        self.cells().left.load(Ordering::Acquire)
    }

    /// The group's notes, for a sender that says what the read left ([`GroupNotes::leave`]).
    ///
    /// # Safety
    ///
    /// What lies in the row's read slot is not reached through them: the rest of an answer
    /// (`GroupNotes::answer_member`, `GroupNotes::answer_owed`) and the member read now.
    #[cfg(wz_read_leaves)]
    pub(super) unsafe fn notes_beside_the_read(&self) -> GroupNotes<K, C, G, Abi> {
        GroupNotes::of(self.slot)
    }

    /// The group's member table, which this face holds and the group's session is stepped over by
    /// the read; `None` before a session built it.
    fn table(&self) -> Option<&MemberTable> {
        // SAFETY: a face of the group is read under the session's lock. The read that steps the
        // group's session holds that lock whenever it changes the table's rows, and one that hands
        // a record out holds the table shared, so the reference made here is a shared one beside
        // another (`TableRef`). The reference is let go of before this face's caller lets the lock
        // go.
        unsafe { self.slot.members().read() }
    }

    /// The group's member table, for `engine::Session::group_read`.
    #[cfg(all(
        test,
        feature = "std",
        feature = "app-transport",
        feature = "liveliness",
        feature = "multicast-beside-unicast"
    ))]
    pub(super) fn table_read(&self) -> Option<&MemberTable> {
        self.table()
    }

    /// How many rows the group's member table has, held or free; none before a session built it.
    pub(super) fn member_rows(&self) -> usize {
        self.table().map_or(0, MemberTable::rows)
    }

    /// The tag of the node that stands at row `row`, which a get's debt is kept by
    /// (`MulticastDispatcher::node_tag`).
    #[cfg(feature = "query")]
    pub(super) fn node_tag(&self, row: usize) -> Option<u64> {
        self.table()?.node_tag(row)
    }

    /// The same of the node whose records are handed under the tag `sender`.
    #[cfg(feature = "query")]
    pub(super) fn node_tagged(&self, sender: u64) -> Option<u64> {
        self.table()?.node_tagged(sender)
    }

    /// The tag of each node that stands in the group (`Self::node_tag`), once for each address it stands at.
    #[cfg(feature = "query")]
    pub(super) fn nodes(&self) -> impl Iterator<Item = u64> + '_ {
        (0..self.member_rows()).filter_map(|row| self.node_tag(row))
    }

    /// The member that stands at row `row` of the group's member table.
    pub(super) fn member(&self, row: usize) -> Option<wz_session_core::face_table::PeerFacts> {
        self.table()?.member_at(row)
    }

    /// The node tagged `sender` as the member it is at the address it was met at last.
    #[cfg(any(all(feature = "liveliness", wz_counts_others), wz_two_ways))]
    pub(super) fn member_tagged(
        &self,
        sender: u64,
    ) -> Option<wz_session_core::face_table::PeerFacts> {
        let table = self.table()?;
        table.member_at(table.row_tagged(sender)?)
    }

    /// The tag of the node at row `row`: what the rows of what it declared name it by.
    #[cfg(all(feature = "liveliness", wz_counts_others))]
    pub(super) fn tag_at(&self, row: usize) -> Option<u64> {
        Some(self.table()?.sender_at(row))
    }

    /// The group's members that stand, each with its row of the group's member table, in the order
    /// of the rows: what every reader of the members walks, the one record of them.
    pub(super) fn members(
        &self,
    ) -> impl Iterator<Item = (usize, wz_session_core::face_table::PeerFacts)> + '_ {
        (0..self.member_rows()).filter_map(|row| Some((row, self.member(row)?)))
    }

    /// The told column of row `row` of the group's member table: what a history of the faces and
    /// the hand-out of their changes read a member by (`told::Telling::read_row`).
    #[cfg(feature = "connectivity")]
    pub(super) fn changes(
        &self,
        row: usize,
    ) -> Option<&wz_session_core::face_plane::MemberChanges> {
        self.table()?.told_at(row)
    }

    /// Whether one of `rows` keeps an address of the node of `member` that was announced, by the
    /// changes taken out so far, as one it stands at.
    #[cfg(feature = "connectivity")]
    pub(super) fn announced_in(
        &self,
        mut rows: impl Iterator<Item = usize>,
        member: &wz_session_core::face_table::PeerFacts,
    ) -> bool {
        rows.any(|row| {
            let announced = self.changes(row).and_then(|changes| changes.announced());
            announced.is_some_and(|other| other.zid == member.zid)
        })
    }

    /// The next node `walk` finds, of a group that holds no session, whose lease was over by `now_ms`, and
    /// what that has done to the lines of what it declared: its lease goes on whether this session hears
    /// it or not.
    pub(super) fn silent_by(&self, now_ms: u64, walk: &mut LapseWalk) -> Option<NodeDuties> {
        // SAFETY: under the session's lock, which every reader of the table reads it under, and with no
        // step of the group's session, which holds the table's other handle, as there is none.
        let mut table = unsafe { self.slot.members().handle() }?;
        let table = table.exclusive(self.held());
        (table.sweep_one(now_ms, walk, &mut |_, _| {})).map(|lapsed| lapsed.duties)
    }

    /// When the first lease of the group's nodes is over, on the session's epoch
    /// (`MulticastDispatcher::first_lapse_ms`); `u64::MAX` where none is.
    pub(super) fn first_lapse_ms(&self) -> u64 {
        (self.table()).map_or(u64::MAX, MemberTable::first_lapse_ms)
    }

    /// Every member of the group whose face is at place `at` went with its session, which lets its
    /// rows go and reports no departure of them: each departure is held untold by `reports`, its
    /// row kept until it is told. A member that went before is not told again.
    #[cfg(feature = "connectivity")]
    pub(super) fn members_went(&self, reports: &impl FaceReports, at: usize) {
        for row in 0..self.member_rows() {
            if let Some(changes) = self.changes(row) {
                changes.went(reports, super::told::RowAt::Member(at, row).seat());
            }
        }
    }

    /// Tell the group through `tx`, offered at once, the end of each row it was told that went
    /// ([`tell_ends_of`]): whether it is owed none after it.
    #[cfg(not(wz_told_at_once))]
    pub(super) fn tell_ends(
        &self,
        tx: &GroupTx<K, C>,
        tables: &mut super::CoopTables<Abi>,
    ) -> bool {
        tell_ends_of(tables, self.at(), self.declarations(), tx)
    }

    /// The session made or took back what `change` tells of, and the group, whose session ended, is told
    /// nothing. Under the session's lock.
    pub(super) fn count_unsaid(&self, change: &Delta<'_>) {
        if matches!(
            change,
            Delta::Keyexpr(..)
                | Delta::KeyexprGone(_)
                | Delta::Entity { .. }
                | Delta::EntityGone { .. }
        ) {
            self.cells().count_unsaid();
        }
    }

    /// Owe the group the ends [`Self::tell_ends`] had no room or no place for, told by its row's
    /// next walk (`GroupNotes::tell_untold`), with nothing it was told told again for them. Under
    /// the session's lock.
    #[cfg(not(wz_told_at_once))]
    pub(super) fn owe_ends(&self) {
        // In one order with the mark of the room (`RowCells::for_room`), which its caller reads next.
        self.cells().untold.fetch_or(HELD, Ordering::SeqCst);
    }

    /// Whether the group is owed what it was never told ([`HELD`]), which a declaration made now goes
    /// behind ([`Self::tell_held`]). Under the session's lock.
    #[cfg(not(wz_told_at_once))]
    #[inline(always)]
    pub(super) fn holds_back(&self) -> bool {
        self.cells().untold.load(Ordering::Relaxed) & HELD != 0
    }

    /// Whether an answer to a member may have named what the group was never told ([`ANSWERED`]).
    /// Under the session's lock.
    #[cfg(not(wz_told_at_once))]
    #[inline(always)]
    pub(super) fn answered_untold(&self) -> bool {
        self.cells().untold.load(Ordering::Relaxed) & ANSWERED != 0
    }

    /// Tell the group what it was never told ([`tell_held_of`]) through `tx`, held as
    /// [`Self::tell_ends`] holds it, for an operation whose declaration went behind it: what it has no
    /// room for stays owed, and is lost only where it is never told ([`Self::count_untold`]).
    #[cfg(not(wz_told_at_once))]
    pub(super) fn tell_held(&self, tx: &GroupTx<K, C>, tables: &mut super::CoopTables<Abi>) {
        if !tell_held_of(tables, (self.at(), self.nth()), self.declarations(), tx) {
            tx.owe_telling();
        }
    }

    /// Count lost what the group was never told as the session closes, one for each end and each
    /// declaration, which it is held as told from then on. Where nothing says what it was told
    /// (`wz_told_at_once`), one for the declarations it is owed. How many, and their bytes, read off
    /// the group's send part, whose place is tried under `key`. Under the session's lock.
    #[cfg(feature = "link-facts")]
    pub(super) fn count_untold(
        &self,
        tables: &mut super::CoopTables<Abi>,
        key: PlaceKey<'_>,
    ) -> wz_session_core::link::NeverLeft {
        let mut left = wz_session_core::link::NeverLeft::default();
        if self.has_ended() {
            return left;
        }
        #[cfg(not(wz_told_at_once))]
        if self.holds_back() {
            let bytes = Cell::new(0_u64);
            let measure = |message: &OutboundMessage<'_>| {
                let len = wz_session_core::tx_buf::encoded_len(message.body);
                bytes.set(bytes.get().saturating_add(len as u64));
                PushOutcome::Pushed
            };
            let mut count = |push: Option<&GroupTx<K, C>>| {
                let mut one = |change: &Delta<'_>| {
                    self.cells().count_told_drop();
                    left.messages = left.messages.saturating_add(1);
                    if let Some(push) = push {
                        tell_group(self.declarations(), push, change, &measure);
                    }
                    true
                };
                let at = self.at();
                super::replay::tell_group_ends(tables, at, &mut one);
                super::replay::tell_group_held(tables, (at, self.nth()), &mut one);
            };
            self.tell_now(key, |push| count(Some(push)));
            // What another holder of the place kept from being measured.
            count(None);
            left.bytes = bytes.get();
        }
        #[cfg(wz_told_at_once)]
        {
            let _ = (tables, key);
            let owed = self.cells().untold.load(Ordering::Relaxed);
            if owed & WALK_PLACE != 0 && owed & DECLARATIONS_ALONE == 0 {
                self.cells().count_told_drop();
                left.messages = 1;
            }
        }
        left
    }

    /// Tell the group `change` in its own words ([`tell_group`]), through `push`, as its
    /// declarations say: one it had no room for is owed it (`GroupTx::owe_telling`). A group whose
    /// session ended is told nothing. Under the session's lock.
    pub(super) fn tell(&self, push: &GroupTx<K, C>, change: &Delta<'_>) {
        if !self.has_ended() && !tell_group_as_made(self.declarations(), push, change) {
            push.owe_telling();
        }
    }

    /// Ask the group for its members' keyexprs, the ones held now, by `interest_id`, as
    /// zenoh-pico asks when it opens its multicast transport
    /// (`vendor/zenoh-pico/src/session/interest.c` @
    /// `z_result_t _z_interest_pull_resource_from_peers(_z_session_t *zn) {`).
    pub(super) fn ask_keyexprs(&self, push: &GroupTx<K, C>, interest_id: u64) {
        push.asks(&GroupAsk::Keyexprs { id: interest_id });
    }

    /// Whether the group is to be asked at `now_ms` for what its members declare, and whether for the
    /// tokens of one of those that are to be too (`MulticastDispatcher::ask_due`). Under the session's
    /// lock.
    pub(super) fn ask_due(&self, now_ms: u64) -> Option<bool> {
        self.table()?.ask_due(now_ms)
    }

    /// Whether the group is to be asked for frames of no member
    /// (`MulticastDispatcher::asks_unmet`). Under the session's lock.
    pub(super) fn asks_unmet(&self) -> bool {
        self.table().is_some_and(MemberTable::asks_unmet)
    }

    /// A group that is asked nothing said its JOIN for them, which is all it says
    /// (`MulticastDispatcher::unmet_told`). Under the session's lock.
    pub(super) fn unmet_told(&self) {
        if let Some(table) = self.table() {
            table.unmet_told();
        }
    }

    /// Those on keys apart were asked for ahead of the ask that is about to be told ([`Self::asked`]). Under
    /// the session's lock.
    pub(super) fn asked_apart(&self, apart: AskedApart) {
        self.cells().asked_apart.at(self.held()).set(apart);
        if let Some(table) = self.table() {
            table.asked_apart();
        }
    }

    /// The group is asked by the ask of the id `interest_id` ([`Self::ask_returned`]): the ends of its
    /// answers are read by that, and of the keys too where those were asked for
    /// (`MulticastDispatcher::keys_asked`). Under the session's lock.
    pub(super) fn asked(&self, interest_id: wz_session_core::wire_id::InterestId) {
        self.cells().asked_returned.at(self.held()).set(interest_id);
        if interest_id & ASKED_KEYS != 0 {
            if let Some(table) = self.table() {
                table.keys_asked();
            }
        }
    }

    /// What that ask is at `now_ms` to the first member past seat `from` that is to be asked by now, and
    /// the seat to go on from. `None` past the last, with which the ask is noted
    /// (`MulticastDispatcher::asks_node`). Under the session's lock.
    pub(super) fn asks_node(&self, from: usize, now_ms: u64) -> Option<(usize, NodeDuties)> {
        let table = self.table()?;
        let asked = table.asks_node(from, now_ms);
        if asked.is_none() {
            table.note_asked(now_ms);
        }
        asked
    }

    /// What the member whose records are handed under the tag `sender` said by a number it is not known
    /// to have said the key of was dropped (`MulticastDispatcher::number_unread`). Under the session's lock.
    #[cfg(feature = "group-key-form")]
    #[cold]
    pub(super) fn number_unread(&self, sender: u64) {
        if let Some(table) = self.table() {
            table.number_unread(sender);
        }
    }

    /// Whether the group is next asked for the keys its members number too
    /// (`MulticastDispatcher::asks_keys`). Under the session's lock.
    pub(super) fn asks_keys(&self) -> bool {
        self.table().is_some_and(MemberTable::asks_keys)
    }

    /// Whether that has every one of them end an answer (`MulticastDispatcher::asks_keys_of_all`). Under
    /// the session's lock.
    #[cfg(feature = "liveliness")]
    pub(super) fn asks_keys_of_all(&self) -> bool {
        self.table().is_some_and(MemberTable::asks_keys_of_all)
    }

    /// Ask the group by `interest_id`, and for no token, for all its members declared and hold, as what one of
    /// them declared may have gone unheard (`MulticastDispatcher::takes_ask`) and as this session joins: every
    /// kind a loss takes back, and the keyexprs where no ask ahead is for them, which they answer ahead
    /// of what is named by them. One
    /// Interest, so one datagram. Not the declarations to come, which a member says unasked: one that
    /// held the ask for them would say its own once more to a session that may be gone, and that no
    /// end of it reaches where another member never ends its answer. A node of zenoh's rules refuses
    /// an ask of these kinds held alone
    /// (`zenoh/src/net/routing/dispatcher/interests.rs` @
    /// `Current interests may only refer to tokens (illegal)`), and answers a member of a group none
    /// either way (`zenoh/src/net/routing/gateway.rs` @ `Arc::new(DummyPrimitives),`). Whether it was
    /// asked: not where the session's egress rules refuse it, nor where the group had no room for it.
    /// Under the row's send place and the session's lock.
    pub(super) fn ask_returned(
        &self,
        push: &GroupTx<K, C>,
        interest_id: wz_session_core::wire_id::InterestId,
        keys: Option<u64>,
    ) -> bool {
        let kinds = InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES;
        let ask = (u64::from(interest_id), EVERY_KEY);
        !self.refuses_rest(push)
            && push.asks_on(
                kinds,
                ask,
                AsksBeside {
                    keys,
                    ..AsksBeside::NONE
                },
            )
    }

    /// Ask the group by `id` for the queryables its members hold on `key`, a write filter's, or the
    /// subscribers, ahead of the ask for those on every key (`Self::ask_returned`), which is for none on
    /// it, and with `keys` for the keys they number: whether it was asked. Under the row's send place and the session's lock.
    pub(super) fn ask_met(
        &self,
        push: &GroupTx<K, C>,
        (id, key): (wz_session_core::wire_id::InterestId, &str),
        (queryables, keys): (bool, Option<u64>),
    ) -> bool {
        #[cfg(feature = "access-acl-multicast")]
        if told_refused(
            push,
            JudgedKind::Interest {
                current: true,
                future: false,
                tokens: false,
            },
            Some(key),
        ) {
            return false;
        }
        let kinds = if queryables {
            InterestKinds::QUERYABLES
        } else {
            InterestKinds::SUBSCRIBERS
        };
        push.asks_on(
            kinds,
            (u64::from(id), key),
            AsksBeside {
                keys,
                ..AsksBeside::NONE
            },
        )
    }

    /// Whether the session's egress rules refuse it that ask.
    pub(super) fn refuses_rest(&self, push: &GroupTx<K, C>) -> bool {
        #[cfg(feature = "access-acl-multicast")]
        let refuses = {
            let kind = JudgedKind::Interest {
                current: true,
                future: false,
                tokens: false,
            };
            told_refused(push, kind, None)
        };
        #[cfg(not(feature = "access-acl-multicast"))]
        let refuses = {
            let _ = push;
            false
        };
        refuses
    }

    /// Ask the group for the tokens its members hold on every key a wildcard stands for, and beside it
    /// for each to say its own again (`wz_session_core::interest_build::TOKENS_AGAIN`), by the two ids before
    /// `ask_id`, and ahead of both by that one for the rest they declare, all in one message: a turn whose
    /// tokens a member ended its answer to, and whose rest it did not hear asked for, would be made no more.
    /// With `keys` one for the keys they number goes ahead of them. `None` where it was not asked: the lists
    /// leave no number to ask by, or the group had no room for it; else whether it was asked for the tokens
    /// said again too, which rules of their own judge. Asked where [`Self::may_ask_tokens`], with `keys`
    /// where none refuse that ([`Self::refuses_rest`]), and for no rest where they do. Under the row's send
    /// place and the session's lock.
    #[cfg(feature = "liveliness")]
    pub(super) fn ask_every_token(
        &self,
        push: &GroupTx<K, C>,
        ask_id: wz_session_core::wire_id::InterestId,
        keys: Option<u64>,
    ) -> Option<bool> {
        let again_id = push.tokens_ask(ask_id);
        let says_again = self.may_ask_again(push);
        let beside = AsksBeside {
            keys,
            rest: (!self.refuses_rest(push)).then_some(u64::from(ask_id)),
            again: says_again.then_some(u64::from(again_id)),
        };
        self.ask_tokens_held(push, (push.tokens_ask(again_id), EVERY_KEY), beside)
            .then_some(says_again)
    }

    /// Whether the session's egress rules let it ask the group's members to say their tokens again.
    #[cfg(feature = "liveliness")]
    fn may_ask_again(&self, push: &GroupTx<K, C>) -> bool {
        #[cfg(feature = "access-acl-multicast")]
        let says_again = {
            let ask = wz_session_core::interest_build::TOKENS_AGAIN;
            let kind = JudgedKind::Interest {
                current: ask.current,
                future: ask.future,
                tokens: true,
            };
            !told_refused(push, kind, None)
        };
        #[cfg(not(feature = "access-acl-multicast"))]
        let says_again = {
            let _ = push;
            true
        };
        says_again
    }

    /// Ask the group, by the Interest and on the key `ask` names, for the tokens its members hold there,
    /// with the asks `beside` it, offered at once.
    /// Whether it was asked. Under the row's send place and the session's lock.
    #[cfg(feature = "liveliness")]
    pub(super) fn ask_tokens_held(
        &self,
        push: &GroupTx<K, C>,
        ask: (wz_session_core::wire_id::InterestId, &str),
        beside: AsksBeside,
    ) -> bool {
        let (id, key) = ask;
        if !self.may_ask_held(push, key) {
            return false;
        }
        push.asks_on(InterestKinds::TOKENS, (u64::from(id), key), beside)
    }

    /// Whether the session's egress rules let it ask the group for the tokens that stand on `key`.
    #[cfg(feature = "liveliness")]
    fn may_ask_held(&self, push: &GroupTx<K, C>, key: &str) -> bool {
        #[cfg(feature = "access-acl-multicast")]
        {
            let kind = JudgedKind::Interest {
                current: true,
                future: false,
                tokens: true,
            };
            !told_refused(push, kind, Some(key))
        }
        #[cfg(not(feature = "access-acl-multicast"))]
        {
            let _ = (push, key);
            true
        }
    }

    /// The same of those on every key, which an ask of what the members declared has ahead of it where
    /// this session hears them ([`Self::ask_every_token`]).
    #[cfg(feature = "liveliness")]
    pub(super) fn may_ask_tokens(&self, push: &GroupTx<K, C>) -> bool {
        self.may_ask_held(push, EVERY_KEY)
    }

    /// The group had no room for all this session asks it: it is asked again after the pause since the
    /// last ask (`MulticastDispatcher::wants_ask`). Under the session's lock.
    pub(super) fn wants_ask(&self) {
        if let Some(table) = self.table() {
            table.wants_ask();
        }
    }

    /// Whether a member that hears this session ask may take the ask as its own: this session answers
    /// it too ([`Self::answer_own`]), as the member may wait for what this one declares above all. Not
    /// where it met no two: a third is what would ask besides it.
    fn asks_for_all(&self) -> bool {
        cfg!(feature = "interest-answer")
            && self.table().is_some_and(|table| table.members_met() > 1)
    }

    /// The id of the `nth` ask of the group for what its members declared, by the name they may take it for
    /// theirs by (`multicast_dispatch::group_ask_id`) only where that is so. Either says whose it is, as the
    /// end of an answer to another node's ask shows nothing of what this one asked for.
    pub(super) fn ask_id(
        &self,
        push: &GroupTx<K, C>,
        nth: wz_session_core::wire_id::InterestId,
    ) -> wz_session_core::wire_id::InterestId {
        if self.asks_for_all() {
            wz_session_core::multicast_dispatch::group_ask_id(&push.row.params().zid, nth)
        } else {
            push.row.untaken_ask(nth)
        }
    }

    /// Say what this session declares in answer to `ask`, one of its own
    /// ([`Self::asks_for_all`]). Under the row's send place and the session's lock.
    // Out of line: the answers to an ask's tokens and to the rest of it are written by this one body.
    #[inline(never)]
    pub(super) fn answer_own(
        &self,
        push: &GroupTx<K, C>,
        tables: &super::CoopTables<Abi>,
        ask: &MemberAsk<'_>,
    ) {
        if self.asks_for_all() {
            // One cut short is said again with its ask (`GroupTx::together`).
            let _ = answer_at_once(push, tables, ask, self.slot.row().facts().answering);
        }
    }
}

/// The send part of a group's row (`direct::RowTx`), placed beside the group's link in the row's
/// send place as a join is made and let go of with it (`SlotRef::send_part`): the actions of that
/// link, which every send of the group leaves by as a link's sends do, and a handle on the group's
/// row of the table of groups, where the join's cells and what the session tells the group of its
/// declarations (which a put's key is named by) are reached where they lie ([`GroupRow`]). The
/// row's send place owns the part, so one thread at a time sends on the group.
pub(super) struct GroupTx<K: ?Sized + DynSink, C: ClockSource> {
    /// A handle that counts nothing on the link in the parts the part lies in, let go of before it.
    actions: super::LinkHandle<C, K>,
    row: InRow<GroupRow>,
    steps: RowSteps,
}

/// How much of what was said together left ([`GroupTx::together`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Left {
    All,
    /// Some of its datagrams, the socket having no room for one after them.
    Part,
    None,
}

/// Answer `ask` from its first row as it is read, nothing of it kept: up to the reply the socket
/// refused, with no Final sent then. The place it stopped at, `None` where it is written whole.
fn answer_at_once<K: ?Sized + DynSink, C: ClockSource + 'static, Abi: EngineCallbacks>(
    tx: &GroupTx<K, C>,
    tables: &super::CoopTables<Abi>,
    ask: &MemberAsk<'_>,
    answering: Answering,
) -> Option<usize> {
    let mut progress = AnswerProgress::start(tables);
    #[cfg(not(wz_told_at_once))]
    tx.answers_untold();
    let whole = super::replay::answer_member(
        tables,
        ask,
        &mut progress,
        answering,
        MemberReplies::new(&|reply| StageReplies::of(tx).offer(reply)),
    );
    (!whole).then(|| progress.stopped_at())
}

/// What a group's send part and the steps of its row tell each other.
struct RowSteps {
    /// What leaves the row due where a send through the part leaves the group work
    /// (`GroupTx::join_now`), as a link's parts are lent their row's due word and the reader's
    /// waker as they are placed.
    wake: super::direct::RowWake,
    /// Whether a JOIN a member met waited for left, and when the last did (`GroupTx::join_met`): apart,
    /// so what the first leaves of its word holds [`Self::answers_ms`]. The time is cut to the word,
    /// and read within [`JOIN_APART_MS`] alone: the group's own sends unmark one past it
    /// (`GroupTx::own_sends`).
    ///
    /// [`JOIN_APART_MS`]: wz_session_core::multicast_dispatch::JOIN_APART_MS
    answered: Cell<bool>,
    answered_ms: Cell<u32>,
    /// When the group's members may let go of this node: never before the group's first step and once
    /// its Close left. Written by whichever makes the group's own sends, and read ahead of each
    /// message, under the row's send place.
    let_go: LetGo,
    /// When the last turn of what the group is told again was taken ([`Self::turn_begins`]), in
    /// milliseconds of the session's clock cut to the word: under the row's send place.
    #[cfg(any(feature = "interest-answer", feature = "liveliness"))]
    turn_ms: Cell<u32>,
    /// When the members' Interests were answered last ([`GroupTx::answered`]), on the same clock cut to
    /// this word: under the row's send place.
    #[cfg(feature = "interest-answer")]
    answers_ms: Cell<u16>,
    /// What the next answer waits for from then on ([`GroupNotes::answers_apart_ms`]).
    #[cfg(feature = "interest-answer")]
    answers_wait: Cell<AnswerWait>,
    /// How many times the steps an answer's datagrams are drawn among were doubled, for asks made again
    /// ([`GroupTx::asked_again`]).
    #[cfg(feature = "interest-answer")]
    answers_wide: Cell<u8>,
    /// How many of the frames the group's link took are not told a send that waits for the group's
    /// room as the link's going on ([`GroupTx::taken`]), a count that wraps: what the session said to
    /// the group while a put waited that found no room ([`GroupTx::put_waits`]).
    #[cfg(all(wz_peer_progress, wz_face_places, wz_send_waits))]
    aside: Cell<u32>,
    /// The count of [`GroupTx::taken`] as the put that waits for the group's room left it, zero while
    /// none does ([`GroupTx::put_waits`]).
    #[cfg(all(wz_peer_progress, wz_face_places, wz_send_waits))]
    stood: Cell<u32>,
    /// When the group's own sends are due next, as the last of them left it: whichever makes them,
    /// a step of the group or a sender beside it ([`GroupTx::keep_beside`]), reads them here under
    /// the row's send place, so each is made once.
    #[cfg(wz_group_beside)]
    dues: Cell<KeptDues>,
}

// The mark of a first JOIN and the answers' two lie in one word, beside the three of a word each.
#[cfg(feature = "interest-answer")]
const _: () = {
    type Marks = (Cell<bool>, Cell<u16>, Cell<bool>);
    assert!(core::mem::size_of::<(Marks, Cell<u32>, Cell<u32>, Cell<u32>)>() == 16);
};

/// When a group's members may let go of this node (`OwnDues::let_go_ms`), in a word: in turns of
/// [`Self::GRAIN_MS`] of the session's clock, which no session outlives the word of.
struct LetGo(Cell<u32>);

impl LetGo {
    /// How finely it tells time: a word lasts two thousand years, and it is early by less than this.
    const GRAIN_MS: u64 = 16;
    /// At no time.
    const NEVER: u32 = u32::MAX;

    /// They may at `at_ms`.
    fn set(&self, at_ms: u64) {
        let turns = at_ms / Self::GRAIN_MS;
        self.0.set(u32::try_from(turns).unwrap_or(Self::NEVER));
    }

    /// When they may, `None` for never.
    fn at_ms(&self) -> Option<u64> {
        let turns = self.0.get();
        (turns != Self::NEVER).then(|| u64::from(turns).saturating_mul(Self::GRAIN_MS))
    }

    /// Whether they may have by `now_ms`.
    fn by(&self, now_ms: u64) -> bool {
        self.at_ms().is_some_and(|at_ms| now_ms >= at_ms)
    }
}

impl RowSteps {
    /// Whether the last JOIN a member met waited for left less than `JOIN_APART_MS` before `now_ms`.
    fn answers_near(&self, now_ms: u64) -> bool {
        self.answered.get() && is_near(self.answered_ms.get(), now_ms)
    }
}

/// Whether `now_ms` is less than `JOIN_APART_MS` past the time whose low word is `at`.
fn is_near(at: u32, now_ms: u64) -> bool {
    use wz_session_core::multicast_dispatch::JOIN_APART_MS;
    u64::from((now_ms as u32).wrapping_sub(at)) < JOIN_APART_MS
}

#[cfg(any(feature = "interest-answer", feature = "liveliness"))]
impl RowSteps {
    /// Whether the group is due its next turn of what stands at `now_ms`, `apart_ms` after the last,
    /// which it is then the last of.
    fn turn_begins(&self, now_ms: u64, apart_ms: u64) -> bool {
        let now = now_ms as u32;
        let since_ms = now.wrapping_sub(self.turn_ms.get());
        let begins = u64::from(since_ms) >= apart_ms.min(u64::from(u32::MAX));
        if begins {
            self.turn_ms.set(now);
        }
        begins
    }
}

/// When a group's own sends are due next, kept with what sends them ([`GroupTx::keep_beside`]).
#[cfg(wz_group_beside)]
#[derive(Clone, Copy)]
struct KeptDues {
    /// Both 0 before the group's first step made any, and never once its Close left.
    next: OwnDues,
    /// How long its keep-alive tick lasts.
    interval_ms: u64,
}

#[cfg(wz_group_beside)]
impl KeptDues {
    /// What a group none of whose steps sent anything yet owes.
    const NONE_YET: Self = Self {
        next: OwnDues {
            join_ms: 0,
            alive_ms: 0,
        },
        interval_ms: 0,
    };

    /// What a group that left owes: nothing leaves behind its Close.
    const LEFT: Self = Self {
        next: OwnDues {
            join_ms: u64::MAX,
            alive_ms: u64::MAX,
        },
        interval_ms: 0,
    };
}

impl<K: ?Sized + DynSink, C: ClockSource> GroupTx<K, C> {
    /// The cells of the row's current join, where a JOIN the socket had no room for is asked of
    /// the session's next step (`Self::join_or_owe`).
    fn cells(&self) -> &RowCells {
        self.row.cells()
    }

    /// What the row's current join is.
    fn facts(&self) -> &JoinFacts {
        self.row.facts()
    }

    /// Whether a Final left in its query's row is the row's current join's to send
    /// (`GroupRow::answers_unsent`), read under the row's send place.
    #[cfg(wz_owes_answers)]
    pub(super) fn answers_unsent(
        &self,
        unsent: &wz_session_core::query_plane::UnsentFinal,
    ) -> bool {
        self.row.answers_unsent(unsent)
    }

    /// What the session tells the group of its declarations.
    fn declarations(&self) -> GroupDeclarations {
        self.facts().answering.told
    }

    /// How the group is named the key `keyexpr`, which the session's tables name as `names`: by the
    /// list its nodes share or in full where the session names its keys so (`group-key-form`,
    /// `GroupList::name`), and else as `told` says (`GroupDeclarations::names`).
    #[inline]
    fn names<'k>(
        &self,
        told: GroupDeclarations,
        keyexpr: &'k str,
        names: (wz_session_core::wire_id::ExprId, Option<&'k str>),
    ) -> wz_session_core::declare_form::GroupKey<'k> {
        #[cfg(feature = "group-key-form")]
        if let Some(list) = &self.facts().list {
            if let Some(key) = list.name(keyexpr, names, self.cells().names_by_number()) {
                return key;
            }
        }
        told.names(keyexpr, names)
    }

    /// How the group is named `named`, the key of a leg of a put: as [`Self::names`] names a put's.
    #[cfg(wz_atomic_tx)]
    fn leg_key<'p>(
        &self,
        named: wz_session_core::named_key::NamedKey<'p>,
    ) -> wz_session_core::named_key::NamedKey<'p> {
        #[cfg(feature = "group-key-form")]
        if let Some(list) = &self.facts().list {
            if let Some(by_list) = list.renamed(named, self.cells().names_by_number()) {
                return by_list;
            }
        }
        wz_session_core::named_key::NamedKey::literal(named.text())
            .filter(|_| !self.declarations().declares_keyexprs())
            .unwrap_or(named)
    }

    /// The list the group is named its keys by, where the session names them so: it is told no key
    /// expression then, whose number no send names (`GroupList::name`).
    #[cfg(feature = "group-key-form")]
    fn naming(&self) -> Option<&wz_session_core::shared_key_ids::KeyIds> {
        self.facts().list.as_ref()?.naming()
    }

    /// The list a reply names its key by now: [`Self::naming`], while every member has shown that it
    /// holds the list (`RowCells::names_by_number`). Every reply reads it here, as one that leaves
    /// under a number a member lacks is unread there, and a zenoh-pico opens its transport anew at it.
    #[cfg(feature = "group-key-form")]
    fn names_replies_by(&self) -> Option<&wz_session_core::shared_key_ids::KeyIds> {
        self.naming().filter(|_| self.cells().names_by_number())
    }
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static> GroupTx<K, C> {
    /// Ask the group `ask`, offered at once. Whether it had room for it.
    fn asks(&self, ask: &GroupAsk<'_>) -> bool {
        found_room(multicast_tx_ask(ask, |message| {
            self.push(message, RoomAsk::Tries)
        }))
    }

    /// [`Self::ask_on`], offered at once. Whether the group had room for it.
    fn asks_on(&self, kinds: InterestKinds, ask: (u64, &str), beside: AsksBeside) -> bool {
        let send = |message: &OutboundMessage<'_>| self.push(message, RoomAsk::Tries);
        self.ask_on(kinds, ask, beside, &send)
            .is_some_and(found_room)
    }

    /// Ask the group, by the Interest and on the key `ask` names, for the `kinds` its members hold there
    /// (`wz_session_core::group_ask::KeyedAsk`), and `beside` it for what those say: what `send`, handed them
    /// as one message, made of it. A key one
    /// datagram of the group does not hold beside the ask is asked for by a wider one
    /// (`wz_session_core::group_ask::widened`), as the group is asked in no other form; the asker takes
    /// of the answers what its own key meets. `None` where none is made: the lists leave no number to
    /// ask by, or the key has none wider.
    fn ask_on(
        &self,
        kinds: InterestKinds,
        ask: (u64, &str),
        beside: AsksBeside,
        send: &dyn Fn(&OutboundMessage<'_>) -> PushOutcome,
    ) -> Option<PushOutcome> {
        let (id, key) = ask;
        #[cfg(feature = "shared-key-ids")]
        let number = self.facts().asks_by?;
        #[cfg(not(feature = "shared-key-ids"))]
        let number = wz_session_core::group_ask::ask_number(|_| false)?;
        let wide = if key.len() <= self.ask_room() {
            None
        } else {
            Some(wz_session_core::group_ask::widened(key, self.ask_room())?)
        };
        let ask = wz_session_core::group_ask::KeyedAsk {
            id,
            kinds,
            key: wide.as_deref().unwrap_or(key),
            number,
            beside,
            form: self.declare_form(),
            #[cfg(feature = "routing-namespace")]
            namespace: (self.actions.egress_namespace()).map(|namespace| namespace.as_str()),
        };
        Some(multicast_tx_ask(&GroupAsk::Keyed(ask), send))
    }

    /// Whether an ask for the tokens on `key` names it whole ([`Self::ask_on`]).
    #[cfg(feature = "liveliness-get")]
    pub(super) fn asks_whole(&self, key: &str) -> bool {
        key.len() <= self.ask_room()
    }

    /// The longest key such an ask names in one datagram of the group, under the session's namespace.
    fn ask_room(&self) -> usize {
        let room = self.actions.frame_room().unwrap_or(0);
        #[cfg(feature = "routing-namespace")]
        let room = match self.actions.egress_namespace() {
            // The namespace and the `/` behind it.
            Some(namespace) => room.saturating_sub(namespace.as_str().len().saturating_add(1)),
            None => room,
        };
        room
    }

    /// Send the group its JOIN now (`Self::join_or_owe`) where no step of the group is under
    /// way: one the socket had no room for leaves the row due at once, so the session's next step
    /// sends it, as one that met the end of the group's link does (`Self::arm_if_lost`).
    pub(super) fn join_now(&self) {
        if self.join_or_owe() {
            self.arm_if_lost();
        } else {
            self.arm_for_room();
        }
    }

    /// Send the group a KeepAlive now, as zenoh-pico's `zp_send_keep_alive` writes one on its multicast
    /// transport, where no step of the group is under way: behind the JOIN its members wait for, without
    /// which they would drop it. One the socket did not take is owed the session's next step as a JOIN,
    /// speech as a KeepAlive.
    pub(super) fn keep_alive_now(&self) {
        let mut sink = wz_session_core::driver_loop::Unread;
        if self.join_if_awaited() && self.actions.send_keep_alive(&mut sink).is_ok() {
            self.arm_if_lost();
        } else {
            self.cells().ask_join();
            self.arm_for_room();
        }
    }

    /// The id of the ask made right ahead of the ask `id` ([`GroupRow::tokens_ask`]).
    #[cfg(feature = "liveliness")]
    pub(super) fn tokens_ask(
        &self,
        id: wz_session_core::wire_id::InterestId,
    ) -> wz_session_core::wire_id::InterestId {
        self.row.tokens_ask(id)
    }

    /// The id of the `nth` ask of the group, one on a key apart ([`GroupRow::untaken_ask`]).
    pub(super) fn ask_apart(
        &self,
        nth: wz_session_core::wire_id::InterestId,
    ) -> wz_session_core::wire_id::InterestId {
        self.row.untaken_ask(nth)
    }

    /// The id of the ask for the keys the members number made ahead of the ask `id`
    /// ([`GroupRow::keys_ask`]).
    pub(super) fn keys_ask(
        &self,
        id: wz_session_core::wire_id::InterestId,
    ) -> wz_session_core::wire_id::InterestId {
        self.row.keys_ask(id)
    }

    /// `say`, which sends the group several messages it hears as one, each asking for room once: they
    /// leave in as few datagrams as hold them. How much of it left: what did not, `say`'s messages
    /// answered as sent among it, is its caller's to say again and counted nowhere. Under the row's send
    /// place.
    pub(super) fn together<U>(&self, say: impl FnOnce() -> U) -> (U, Left) {
        self.said_as_one(false, |_| say())
    }

    /// [`Self::together`] of one datagram: the message that fills it, and each after it, finds no room,
    /// and is its sender's to say in its next turn. `say` is handed the count that says whether a datagram
    /// left ([`Self::turn_is_over`]).
    #[cfg(feature = "interest-answer")]
    pub(super) fn in_turn<U>(&self, say: impl FnOnce(u32) -> U) -> (U, Left) {
        self.said_as_one(true, say)
    }

    /// Whether a datagram left since the turn that `begun` counts from began. One too long for a datagram
    /// leaves as it is said, and a window the program keeps open has what it holds leave as it fills:
    /// neither refuses what comes behind it.
    #[cfg(feature = "interest-answer")]
    fn turn_is_over(&self, begun: u32) -> bool {
        self.actions.frames_numbered() != begun
    }

    fn said_as_one<U>(&self, turn: bool, say: impl FnOnce(u32) -> U) -> (U, Left) {
        // Sent among them, these would be told as gone with a datagram that was refused.
        let room = self.join_if_awaited();
        #[cfg(wz_owes_answers)]
        let room = room && (self.row.finals.is_empty() || self.send_finals());
        #[cfg(wz_lays_on_groups)]
        if room && self.steps.wake.laid.any() {
            let _ = self.send_laid(RoomAsk::Tries);
        }
        let numbered = self.actions.frames_numbered();
        if turn {
            self.actions.begin_told_turn(room);
        } else {
            self.actions.begin_told_window(room);
        }
        #[cfg(wz_lays_on_groups)]
        let said = self.steps.wake.laid.with_none_among(|| say(numbered));
        #[cfg(not(wz_lays_on_groups))]
        let said = say(numbered);
        let all = self.actions.end_told_window();
        self.arm_if_lost();
        let left = if all {
            Left::All
        } else if self.actions.frames_numbered() != numbered {
            Left::Part
        } else {
            Left::None
        };
        (said, left)
    }

    /// The members were answered `since_ms` ago, and the next answer waits for `wait`.
    #[cfg(feature = "interest-answer")]
    fn answered(&self, since_ms: u16, wait: AnswerWait) {
        let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&self.actions.clock) as u16;
        self.steps.answers_ms.set(now_ms.wrapping_sub(since_ms));
        self.steps.answers_wait.set(wait);
    }

    /// A member asks again for what it did not hear whole, and nothing is to be answered yet: the answer
    /// waits a turn of its own, as the next part of one does, and the turns are drawn among twice as many,
    /// as the receivers of a loss back off where its repair was lost too (`multicast_dispatch::answer_slot`).
    /// So members that answer together come apart, and one that reads seldom is told no more between two
    /// reads than it keeps.
    #[cfg(feature = "interest-answer")]
    fn asked_again(&self) {
        let wide = self.steps.answers_wide.get();
        self.steps
            .answers_wide
            .set(if self.answers_due(LOST_LATELY_MS) {
                wide / 2
            } else {
                wide.saturating_add(1).min(MOST_WIDE)
            });
        self.answered(0, AnswerWait::Drawn);
    }

    /// Something other than such an ask is to be answered: a program may wait for that, so what waits a turn
    /// drawn for it goes with it, as soon as the others that may ask have.
    #[cfg(feature = "interest-answer")]
    fn asked_besides(&self) {
        let wait = &self.steps.answers_wait;
        if wait.get() == AnswerWait::Drawn {
            wait.set(AnswerWait::Members);
        }
    }

    /// When the last datagram of a round of more than one left, which the next of it or the next round waits
    /// behind, or an ask came again: `None` where the last round was one datagram.
    #[cfg(feature = "interest-answer")]
    fn last_part(&self) -> Option<u16> {
        let waits = self.steps.answers_wait.get() != AnswerWait::Members;
        waits.then(|| self.steps.answers_ms.get())
    }

    /// Whether that is `apart_ms` ago ([`Self::answered`]).
    #[cfg(feature = "interest-answer")]
    fn answers_due(&self, apart_ms: u16) -> bool {
        let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&self.actions.clock) as u16;
        now_ms.wrapping_sub(self.steps.answers_ms.get()) >= apart_ms
    }

    /// Send `message`, its keys as the session names them, on the group's link: under the session's
    /// namespace where it has one, as upstream decorates a session's face whatever transport it is
    /// of (`zenoh/src/net/routing/namespace.rs` @ `impl Primitives for Namespace {`). The one door
    /// every message the group is sent whole leaves by; a put under a promise is decorated where it
    /// is made (`LinkLeg::promise_to`).
    ///
    /// The ends the group owes go first (`Self::send_finals`), whichever thread's send this is: where
    /// they find no room a message that asks once finds none either, so its sender, which offers it
    /// again, does not take the room they wait for.
    // Out of line: what the session tells and asks the group, and each reply, leave by this one body.
    #[inline(never)]
    fn send(&self, message: &OutboundMessage<'_>, ask: RoomAsk) -> PushOutcome {
        self.send_here(message, ask)
    }

    /// [`Self::send`] in its caller's frame, for a put, the deepest of the group's sends, and for a
    /// query and what the router relays, which are sent as often.
    #[inline(always)]
    fn send_here(&self, message: &OutboundMessage<'_>, ask: RoomAsk) -> PushOutcome {
        #[cfg(wz_owes_answers)]
        if !self.owed_first(message.outbound.conduit.priority, ask) && ask == RoomAsk::Tries {
            return PushOutcome::Congested;
        }
        self.write(message, ask)
    }

    /// Whether nothing the group owes its members stands before a message of `priority` sent now, what it
    /// owes offered to its link first: the ends it owes left, or wait behind a chain the group's link
    /// keeps, which its sender goes on with first, and so did the puts of that priority laid for it
    /// ([`Self::send_laid`]), asking for room as `ask` says.
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    fn owed_first(&self, priority: Priority, ask: RoomAsk) -> bool {
        let first = self.row.finals.is_empty() || self.send_finals() || self.keeps_a_chain();
        #[cfg(wz_lays_on_groups)]
        if self.steps.wake.laid.any() {
            return !self.send_laid(ask).has(priority) && first;
        }
        let _ = (priority, ask);
        first
    }

    /// Send the puts laid for the group while another held its row's send place
    /// (`Session::laid_on_group`), in the order they were laid: the priorities whose first found no room,
    /// the rest of which stays laid behind it. One a group that carries nothing was to send, or made for
    /// a join before, never leaves ([`Self::count_laid_gone`]). Under the row's send place.
    #[cfg(wz_lays_on_groups)]
    #[cold]
    #[inline(never)]
    pub(super) fn send_laid(&self, ask: RoomAsk) -> wz_session_core::laid_puts::Priorities {
        let mut past = wz_session_core::laid_puts::Priorities::NONE;
        while let Some(mut hand) = self.steps.wake.laid.first(past) {
            let put = hand.put();
            if put.generation != self.facts().generation || !self.is_live() {
                self.count_laid_gone(hand.bytes());
                hand.sent();
                continue;
            }
            if super::direct::goes_behind_a_chain(&self.actions, &put) {
                break;
            }
            let named = (self.actions).set_chain_sender(super::room_wait::KEPT_PUTS);
            let write = || {
                (put.written).with_message(hand.bytes(), |message| {
                    self.leaving_open(|| self.write(message, ask))
                })
            };
            #[cfg(feature = "link-facts")]
            let sent = self.actions.link.tx.sends_told(write);
            #[cfg(not(feature = "link-facts"))]
            let sent = write();
            self.actions.set_chain_sender(named);
            match sent {
                // The link counts what it lost.
                PushOutcome::Pushed | PushOutcome::Lost => {}
                PushOutcome::Congested | PushOutcome::ChainExpired | PushOutcome::Held
                    if ask == RoomAsk::Tries =>
                {
                    past.add(put.written.send.priority);
                    hand.note_offered();
                    continue;
                }
                // Behind the session's tokens it is not offered (`Self::settle_join`).
                #[cfg(wz_group_tokens_first)]
                PushOutcome::Congested if self.cells().awaits(SENDS_HELD) => {
                    past.add(put.written.send.priority);
                    continue;
                }
                _ => self.cells().count_told_drop(),
            }
            hand.sent();
        }
        past
    }

    /// Count lost a put of `bytes` whose caller was told it went, and that never left as the group's
    /// link went before it: by that link, whose end says it (`GroupFace::take_never_left`).
    #[cfg(wz_lays_on_groups)]
    fn count_laid_gone(&self, bytes: &[u8]) {
        #[cfg(feature = "link-facts")]
        (self.actions.link.tx).count_never_left(1, bytes.len() as u64);
        #[cfg(not(feature = "link-facts"))]
        let _ = bytes;
    }

    /// Whether the group's link keeps a chain its sender goes on with, which nothing the group owes its
    /// members goes before: it was begun first.
    fn keeps_a_chain(&self) -> bool {
        self.actions.keeps_chain_of(&|sender| sender != 0)
    }

    /// [`Self::send`] of a message nothing the group owes goes before.
    #[inline(always)]
    fn write(&self, message: &OutboundMessage<'_>, ask: RoomAsk) -> PushOutcome {
        #[cfg(feature = "routing-namespace")]
        if let Some(namespace) =
            (self.actions.egress_namespace()).filter(|_| !message.under_namespace)
        {
            return self.send_under(namespace, message, ask);
        }
        self.send_on_link(message, ask)
    }

    /// Send the ends the group owes its members, the oldest first and as many in one datagram as it
    /// holds, by the holder of the row's send place, asking for room once: whether none is left. Those
    /// of a join that is over are let go of.
    // Out of line and cold: a group whose socket takes what it is sent owes none as it sends.
    #[cfg(wz_owes_answers)]
    #[cold]
    #[inline(never)]
    pub(super) fn send_finals(&self) -> bool {
        let finals = &self.row.finals;
        if self.cells().end.came() {
            finals.let_go_all();
            return true;
        }
        let form = wz_session_core::policy::ErrForm::of(&self.actions.params.policy);
        while let Some(first) = finals.nth(0) {
            let fit = if self.judges_each() {
                Together::NONE
            } else {
                finals.together(form, |bytes| self.holds_together(bytes))
            };
            if fit.messages == 0 {
                if !self.send_end(&first) {
                    return false;
                }
                finals.let_go(1);
                continue;
            }
            let write = |out: &mut wz_session_core::tx_buf::Layout<'_>| {
                finals.write(fit.messages, form, out)
            };
            let ends = OutboundMessage::response_final(
                first.qos(),
                true,
                wz_session_core::transport_tx::size_hint(|| fit.bytes),
                wz_session_core::tx_buf::WireWriter::new(&write),
            );
            if reply_offer(self.write(&ends, RoomAsk::Tries)) == ReplyOffer::Refused {
                return false;
            }
            finals.let_go(fit.messages);
        }
        finals.is_empty()
    }

    /// Whether the egress rules of a governed group judge each message sent, so none shares another's.
    #[cfg(any(wz_owes_answers, wz_replies_together))]
    fn judges_each(&self) -> bool {
        #[cfg(feature = "access-acl-multicast")]
        return self.judges_egress();
        #[cfg(not(feature = "access-acl-multicast"))]
        false
    }

    /// Send `end`, the first the group owes, in datagrams of its own, its Err before it: whether it is
    /// over, the socket's want of room alone leaving it, or its Final where its Err went, to be sent
    /// again.
    #[cfg(wz_owes_answers)]
    fn send_end(&self, end: &wz_session_core::query_plane::UnsentFinal) -> bool {
        let to = StageReplies::ends(self);
        if let Some(err) = super::owed_finals::err_before(end) {
            let err = err.with_err_form(wz_session_core::policy::ErrForm::of(
                &self.actions.params.policy,
            ));
            if to.offer(MulticastReply::Parts(&err)) == ReplyOffer::Refused {
                return false;
            }
            self.row.finals.err_told();
        }
        let last = MulticastReply::ResponseFinal {
            request_id: end.rid(),
            qos: end.qos(),
        };
        to.offer(last) != ReplyOffer::Refused
    }

    /// Keep `end`, the Final of an answer that is over, with the Err it leaves behind, among the ends
    /// the group owes, by the holder of the row's send place, which sends them (`Self::send_finals`):
    /// whether there was a place for it, made by sending them where there was none.
    #[cfg(wz_owes_answers)]
    pub(super) fn owes_end(&self, end: &wz_session_core::query_plane::UnsentFinal) -> bool {
        let finals = &self.row.finals;
        finals.keep(end) || self.send_finals() && finals.keep(end)
    }

    /// [`Self::send`] under `namespace`: `message` read back as the owned message the decorator
    /// rewrites. One the namespace takes past what a message holds is refused as one its own key does.
    // Out of line: a session with no namespace, which most have, runs none of it.
    #[cfg(feature = "routing-namespace")]
    #[inline(never)]
    fn send_under(
        &self,
        namespace: &wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr,
        message: &OutboundMessage<'_>,
        ask: RoomAsk,
    ) -> PushOutcome {
        let decorated = OwnedSend::written(message).and_then(|mut send| {
            wz_session_core::namespace::apply_egress(namespace, send.message_mut()?)?;
            Ok(send)
        });
        match decorated {
            Ok(send) => with_send(&send, self.actions.declare_form(), |message| {
                self.send_on_link(&message, ask)
            })
            // A kind this build frames no owned form of names no key, and no session sends one.
            .unwrap_or(PushOutcome::Refused(
                sce_forge_runtime::codec::CodecError::LengthOutOfRange,
            )),
            Err(refused) => PushOutcome::Refused(refused),
        }
    }

    /// Send `message` as it is on the group's link (`SessionLinkActions::send_message`). A frame the
    /// link keeps after it leaves the row due, so a step writes it (`GroupPump::due_us`), and so does
    /// a link the send found lost (`Self::arm_if_lost`).
    #[inline(always)]
    fn send_on_link(&self, message: &OutboundMessage<'_>, ask: RoomAsk) -> PushOutcome {
        if self.let_go_by() {
            self.ask_join_ahead();
        }
        let near_a_join = JOIN_AWAITED | JOIN_ASKED | JOIN_GOES_ALONG | SENDS_HELD;
        let settled = if !self.cells().awaits(near_a_join) {
            Ok((ask, false))
        } else {
            self.settle_join(message, ask)
        };
        // One send for both: a second would keep a body of it beside the one that lies here.
        let sent = match settled {
            Ok((ask, laid)) => {
                let sent = self.actions.send_message(message, ask);
                self.end_settled_join(message, laid);
                sent
            }
            Err(refused) => refused,
        };
        // What was written holds its number, or takes it as the next JOIN sends the open frame
        // ahead of itself: no JOIN says of a change that its members may still be about to hear.
        if matches!(sent, PushOutcome::Pushed | PushOutcome::Lost) {
            self.cells().count_changes(message.count.changes());
        }
        self.arm_if_lost();
        #[cfg(any(feature = "fragment-pacing", feature = "multicast-send-hold"))]
        if self.actions.link_pace_due_ms().is_some() {
            self.arm_row();
        }
        sent
    }

    /// Put the JOIN a member waits for, one asked of the session, or one that goes along with it
    /// ([`Self::lays_join`]) ahead of `message`: how the message asks for room behind it, and whether
    /// the JOIN lies in its datagram ([`Self::end_settled_join`]), or what a message it holds up is
    /// answered.
    ///
    /// Where the group's link had no room for the JOIN, `message` is answered with nothing
    /// offered, as a message that found none (`SessionLinkActions::refuse_message`), but for one that
    /// waits in place (`RoomAsk::Waits`), which waits for the JOIN's room first, for as long as it
    /// would for its own. One that may be dropped has spent its wait then. Where the link keeps a chain
    /// its sender goes on with, the message is offered as if no JOIN waited: the chain was begun before
    /// it, so its own message goes on or is cut there, and any other finds no room behind it.
    // Returned before the message goes: the send, the deepest of a message's calls, stands on nothing
    // of it.
    #[cold]
    #[inline(never)]
    fn settle_join(
        &self,
        message: &OutboundMessage<'_>,
        ask: RoomAsk,
    ) -> Result<(RoomAsk, bool), PushOutcome> {
        let goes = self.join_if_awaited() || self.keeps_a_chain();
        // Neither sent nor counted: a put whose wait is spent is offered once more, and one laid stays so.
        // Asked behind the JOIN, which may be the one the tokens go behind.
        #[cfg(wz_group_tokens_first)]
        if ask == RoomAsk::Spent
            && message.told == wz_session_core::transport_tx::LossAnswer::ByPolicy
            && (self.comes_back() || self.sends_one_laid())
        {
            return Err(self.actions.refuse_message(message, RoomAsk::Tries));
        }
        let offered = goes.then_some(ask);
        #[cfg(any(wz_told_at_once, wz_one_send_place, wz_send_lock))]
        let offered = offered.or_else(|| {
            use wz_session_core::link::{LinkRoom, RoomWait};
            if ask != RoomAsk::Waits {
                return None;
            }
            let queue = &self.actions.params.tx_queue;
            let droppable = message.outbound.droppable(queue);
            let wait = if droppable {
                RoomWait::Drop {
                    wait_us: queue.wait_before_drop_us,
                }
            } else {
                RoomWait::Block {
                    wait_us: queue.wait_before_close_us,
                }
            };
            let link = self.actions.link.tx.hold();
            let came = link.is_some_and(|link| {
                link.wait_for_room(Priority::DEFAULT, wait).room != LinkRoom::Congested
            });
            (came && self.join_if_awaited()).then_some(if droppable { RoomAsk::Spent } else { ask })
        });
        let Some(ask) = offered else {
            return Err(self.actions.refuse_message(message, ask));
        };
        #[cfg(feature = "group-key-form")]
        let laid = self.lays_join(message.outbound.conduit);
        #[cfg(not(feature = "group-key-form"))]
        let laid = false;
        Ok((ask, laid))
    }

    /// The message [`Self::settle_join`] answered for was sent: a JOIN `laid` in its datagram is
    /// taken back where the message did not take it along.
    #[inline(always)]
    fn end_settled_join(&self, message: &OutboundMessage<'_>, laid: bool) {
        #[cfg(feature = "group-key-form")]
        if laid {
            self.actions.take_back_join(message.outbound.conduit);
        }
        #[cfg(not(feature = "group-key-form"))]
        let _ = (message, laid);
    }

    /// `say`, which asks the group what its members hold, all of it reliable and the first of a window
    /// told whole ([`Self::together`]), behind this session's JOIN in one datagram. Where the JOIN finds no
    /// place there, as behind what the program holds in a batch of its own, it goes without one.
    ///
    /// A zenoh-pico that opened its transport anew lately has lost every JOIN heard before, and answers no
    /// node it heard none of. It keeps no key a node of an earlier JOIN numbered either, so an ask says the
    /// key it names each time (`wz_session_core::group_ask::KeyedAsk`).
    pub(super) fn behind_a_join<U>(&self, say: impl FnOnce() -> U) -> U {
        #[cfg(feature = "group-key-form")]
        let conduit = wz_session_core::transport_tx::Conduit::new(Priority::DEFAULT, true);
        #[cfg(feature = "group-key-form")]
        let laid = self.lay_join(conduit, true);
        let said = say();
        #[cfg(feature = "group-key-form")]
        if laid {
            self.actions.take_back_join(conduit);
        }
        said
    }

    /// Lay this session's JOIN ahead of the message sent next on `conduit`, the first of a window told
    /// whole (`begins`) or not (`SessionLinkActions::lay_join_saying`): whether it lies there.
    #[cfg(feature = "group-key-form")]
    fn lay_join(&self, conduit: wz_session_core::transport_tx::Conduit, begins: bool) -> bool {
        (self.actions).lay_join_saying(conduit, begins, self.row.params(), &self.join_says())
    }

    /// Lay a JOIN ahead of `message` in its datagram where one left lately for a member that may open its
    /// transport anew ([`JOIN_GOES_ALONG`]), or where a member declared by a number since the last message
    /// ([`NUMBER_HEARD`]), whose time begins with this one: whether it lies there
    /// (`SessionLinkActions::lay_join_saying`).
    ///
    /// A zenoh-pico opens its transport anew at each declaration that names a key by a number it was not
    /// told, and a node that holds the group's list says such a declaration at each JOIN of one it does not
    /// know, so beside it the zenoh-pico opens once more as soon as it says it did, a socket that hears
    /// nothing of the JOIN that left before. Apart from the JOIN ahead of it a message may reach a
    /// socket that opened between the two; in one datagram it is heard with it or both are not.
    #[cfg(feature = "group-key-form")]
    fn lays_join(&self, conduit: wz_session_core::transport_tx::Conduit) -> bool {
        let cells = self.cells();
        // Taken ahead of what set it, and set behind that (`RowCells::note_number_heard`): a number heard
        // meanwhile is taken here or leaves it set for the next message.
        if cells.take_awaits(JOIN_GOES_ALONG) == 0 {
            return false;
        }
        let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&self.actions.clock);
        if cells.naming.fetch_and(!NUMBER_HEARD, Ordering::SeqCst) & NUMBER_HEARD != 0 {
            self.steps.answered.set(true);
            self.steps.answered_ms.set(now_ms as u32);
        }
        if !self.steps.answers_near(now_ms) {
            return false;
        }
        cells.await_join(JOIN_GOES_ALONG);
        self.lay_join(conduit, false)
    }

    /// How many frames the group's link took, a count that wraps and is no other while it takes
    /// nothing: a frame takes its number as the link takes it, so the numbers are the count
    /// (`SessionLinkActions::frames_numbered`). While a put waits for the group's room it is what
    /// the puts' own passes made of it (`Self::put_waits`).
    #[cfg(any(wz_peer_progress, wz_owes_answers))]
    pub(super) fn taken(&self) -> u32 {
        #[cfg(all(wz_peer_progress, wz_face_places, wz_send_waits))]
        if self.steps.stood.get() != 0 {
            return self.steps.stood.get();
        }
        #[cfg(all(wz_peer_progress, wz_face_places, wz_send_waits))]
        return self.counted();
        #[cfg(not(all(wz_peer_progress, wz_face_places, wz_send_waits)))]
        self.actions.frames_numbered()
    }

    /// The count (`Self::taken`) before a pass after the first of a put that waits for the group's
    /// room, for `Self::put_waits` to read what the pass made of it.
    #[cfg(all(wz_peer_progress, wz_face_places, wz_send_waits))]
    pub(super) fn counted(&self) -> u32 {
        let aside = self.steps.aside.get();
        self.actions.frames_numbered().wrapping_sub(aside)
    }

    /// A pass of a put asked the group for room, `before` its count ahead of a pass after the first,
    /// and the put `waits` for it still. What the session itself says to the group meanwhile is no
    /// room of the put's: a message short enough may leave where the put does not. Counted, it would
    /// have the put wait as long as the session talks. So the count stands from the put's first pass
    /// but for what the passes of the puts in the group's line take, whose number is finite, and is
    /// that again once the wait is over.
    // The first pass stands ahead of every other put, or was passed over behind one.
    #[cfg(all(wz_peer_progress, wz_face_places, wz_send_waits))]
    #[cold]
    #[inline(never)]
    pub(super) fn put_waits(&self, before: Option<u32>, waits: bool) {
        let steps = &self.steps;
        let (now, stood) = (self.counted(), steps.stood.get());
        let took = before != Some(now);
        if waits {
            if took || stood == 0 {
                steps.stood.set(now);
            }
        } else {
            if !took && stood != 0 {
                let said = now.wrapping_sub(stood);
                steps.aside.set(steps.aside.get().wrapping_add(said));
            }
            steps.stood.set(0);
        }
    }

    /// `send`, its messages named by `sender` (`SessionLinkActions::set_chain_sender`).
    #[cfg(all(
        wz_send_waits,
        not(wz_one_link),
        any(feature = "query", wz_face_places)
    ))]
    pub(super) fn named<T>(&self, sender: u64, send: impl FnOnce() -> T) -> T {
        let named = self.actions.set_chain_sender(sender);
        let sent = send();
        self.actions.set_chain_sender(named);
        sent
    }

    /// Whether the group is owed a declaration it had no room for (`Self::owe_telling`), or a member
    /// met is one of a key (`GroupNotes::owe_newcomers`), so its members may not know the id of a key.
    fn owes_telling(&self) -> bool {
        let owed = self.cells().untold.load(Ordering::Relaxed) & !(ANSWERED | TOKENS_BEHIND);
        #[cfg(feature = "interest-answer")]
        let owed = if owed & (HELD | KEYS_KNOWN) == KEYS_KNOWN {
            0
        } else {
            owed
        };
        owed != 0
    }

    /// Have the session's next step end the group where a send met the end of its link
    /// (`GroupSide::carrier_up`), or ask what became of its interface where the host refused one
    /// (`GroupPump::look_at_interface`), the reader woken for it: the socket the group sends by receives
    /// nothing, so a read that waits would hear of its end only at the group's own next send. What
    /// each send a step does not make ends with.
    #[inline(always)]
    fn arm_if_lost(&self) {
        if lost::<C, K>(&self.actions) || self.actions.has_refused_send() {
            self.arm_row();
        }
    }

    /// Whether the group's members may have let go of this node by now ([`RowSteps::let_go`]): read off the clock under the row's send place, and judged by what the
    /// own sends before those under way left, whose stamp would hide the silence they end.
    #[inline(always)]
    fn let_go_by(&self) -> bool {
        let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&self.actions.clock);
        self.steps.let_go.by(now_ms)
    }

    /// The group's members may let go of this node at `let_go_ms` from here on, by its own sends made:
    /// not where a JOIN of those waits for room yet, or the silence it is to end is forgotten.
    fn goes_on(&self, let_go_ms: u64) {
        if !self.cells().awaits(JOIN_ASKED) {
            self.steps.let_go.set(let_go_ms);
        }
    }

    /// Ask a JOIN of the message under way, which goes ahead of it behind what the link keeps, whose
    /// numbers it states: where by its time the members may have let go of this node, or where a member
    /// may not know this node that it asks ([`GroupFace::asks_behind_join`]). Until it leaves, it stays
    /// asked ([`JOIN_ASKED`]), and the silence it ends goes on ([`Self::join_at_once`]).
    #[cold]
    #[inline(never)]
    fn ask_join_ahead(&self) {
        if !self.cells().awaits(JOIN_ASKED) {
            self.drive_held();
            self.cells().ask_join();
        }
    }

    /// Send the JOIN a member met waits for, or one asked of the session, ahead of what the session says
    /// next, which the member would drop: a JOIN or a KeepAlive the socket had no room for asks one, and
    /// so does a message by whose time the members may have let go of this node, which its thread was
    /// kept from running past the lease before. That is read off the clock at each message, as no step
    /// of the group ran meanwhile to tell the time: said behind no JOIN, the message would reach no
    /// member, and its sender be answered that it went. Whether what is said next may be offered the
    /// link: not behind a JOIN the socket refused, which a shorter datagram would overtake
    /// ([`Self::join_met`]).
    #[inline(always)]
    pub(super) fn join_if_awaited(&self) -> bool {
        if self.let_go_by() {
            self.ask_join_ahead();
        }
        !self.cells().awaits(JOIN_AWAITED | JOIN_ASKED) || self.join_met()
    }

    /// Send the JOIN that ends a silence by which the members may have let go of this node, where one
    /// stands: ahead of what the group is owed, which waits for the tokens that go behind it.
    #[cfg(wz_group_tokens_first)]
    pub(super) fn end_silence(&self) {
        if self.let_go_by() {
            let _ = self.join_if_awaited();
        }
    }

    /// Whether the group's read left what it owes to this holder of the row's send place
    /// ([`GroupNotes::leave`]), or the session's router what it routed to the group meanwhile.
    #[cfg(wz_read_leaves)]
    #[inline(always)]
    pub(super) fn read_left(&self) -> bool {
        #[cfg(feature = "router")]
        if self.steps.wake.routed().any() {
            return true;
        }
        self.cells().left.load(Ordering::Acquire)
    }

    /// What wakes that read, where it left something, once this holder lets go.
    #[cfg(wz_read_leaves)]
    pub(super) fn read_that_left(&self) -> Option<&core::task::Waker> {
        (self.steps.wake.reader()).filter(|_| self.read_left())
    }

    /// [`Self::join_if_awaited`], where one is: at once for one asked of the session, and for a
    /// member met, which drops what goes ahead of it, however often it opens again. `false` where the
    /// socket had no room for it: a link that is gone, or whose host refused what it was sent, tells the
    /// next message so itself.
    #[cold]
    #[inline(never)]
    fn join_met(&self) -> bool {
        if self.join_or_owe() {
            // The step's own JOIN, due later, is let go of and what waited behind this one goes.
            self.arm_row();
            return true;
        }
        self.arm_for_room();
        !self.is_live() || self.actions.has_refused_send()
    }

    /// Whether what the group owes waits for its room (`RowCells::for_room`).
    #[cfg(all(wz_face_places, wz_send_waits))]
    #[inline(always)]
    pub(super) fn waits_for_room(&self) -> bool {
        self.cells().waits_for_room()
    }

    /// The link of the program's transport the group runs over ([`JoinFacts::program_link`]).
    #[cfg(all(wz_face_places, wz_send_waits))]
    pub(super) fn program_link(&self) -> Option<WaitOn> {
        self.facts().program_link()
    }

    /// Have the session's read wait for the room the group's socket had none of, for the JOIN asked
    /// of its next step or what the group is owed: woken once, as a read that waits for it already (`RowCells::for_room`) ends
    /// at the room, and one woken at each refusal would offer the full socket another.
    #[cold]
    #[inline(never)]
    fn arm_for_room(&self) {
        if !self.cells().waits_for_room() {
            self.arm_row();
        }
    }

    /// A liveliness subscriber hears the group's tokens from here on, `held` where it asked for those that
    /// stand: told the member table by the session's next step, due at once, ahead of what that reads
    /// (`MulticastDispatcher::tokens_heard`).
    #[cfg(feature = "liveliness")]
    pub(super) fn note_heeds(&self, held: bool) {
        let heeds = HEEDS | if held { HEEDS_HELD } else { 0 };
        self.cells().heeds.fetch_or(heeds, Ordering::Relaxed);
        self.arm_row();
    }

    /// The session's clock as the member table counts it.
    pub(super) fn now_ms(&self) -> u64 {
        wz_runtime_core::TimeSource::now_monotonic_ms(&self.actions.clock)
    }

    /// Whether the last turn of what is told again (`GroupNotes::tell_untold`) is less than an interval
    /// of the group's JOINs ago, a quarter of one short, as its beacon may have left just ahead of it.
    #[cfg(feature = "liveliness")]
    fn told_lately(&self) -> bool {
        let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&self.actions.clock) as u32;
        let since_ms = now_ms.wrapping_sub(self.steps.turn_ms.get());
        let interval_ms = self.row.params().join_interval_ms;
        u64::from(since_ms) < interval_ms.saturating_sub(interval_ms / 4)
    }

    /// The row due at once and the session's reader woken, once the part was placed.
    fn arm_row(&self) {
        self.steps.wake.arm();
    }

    /// Whether a message sent through the part leaves its frame open for the messages after it,
    /// as the group's `group-tx-coalesce` on asks: where the session's next step
    /// owes the group a frame left open already, or a read of the session waits on its wake, which
    /// the frame left open rings (`direct::RowWake`), so the frame leaves at that read's next
    /// step. With no such read (none runs, or it waits in the group's receive, which the wake does
    /// not end) each message leaves as it is sent, as with the policy off.
    #[cfg(wz_tx_coalesce)]
    fn coalesces(&self) -> bool {
        self.row.params().policy.group_tx_coalesce()
            && (self.cells().owes_drive() || self.steps.wake.reader_waits())
    }

    /// Count one send of an operation that reached the part through the row's send place.
    #[cfg(all(test, feature = "app-transport", feature = "threads"))]
    pub(super) fn count_told(&self) {
        self.cells()
            .told
            .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    }

    /// Whether the session governs the group and some egress rule judges what it sends, so a
    /// reply is judged by the rules before it is written (`StageReplies`).
    #[cfg(feature = "access-acl-multicast")]
    fn judges_egress(&self) -> bool {
        self.cells().egress().is_some()
    }

    /// Whether the egress rules of a governed group admit the owned reply `send`, read off the
    /// message as a link's gate of replies reads it; a send that is no message (a relayed Push,
    /// which no reply is) is not theirs to judge.
    #[cfg(feature = "access-acl-multicast")]
    fn admits_reply(&self, send: &OwnedSend) -> bool {
        send.message().is_none_or(|message| {
            self.egress(&JudgedFacts::of_message(message, send.reliable)) != EgressVerdict::Refuse
        })
    }

    /// Put a publication on the group, naming its key by the declaration the group was told when
    /// it is told the session's keyexprs (`GroupDeclarations::declares_keyexprs`), and in full
    /// otherwise, as a group whose session tells it its entities, or less, is. Written from its
    /// parts by the session core's publication writer, as a link's is, framed with the sequence
    /// number of its channel and written by this call.
    /// A group whose first JOIN did not leave yet, or whose session ended, is sent nothing
    /// (`GroupsSent::MISSED`): one joined again answers as its row does (`Session::lost_group`). A group whose link was lost, before the put
    /// or by its send, answers so (`FanoutError::LinkLost`) in a session that tells of a write its
    /// link failed (`SessionLinkActions::fails_unsent`), as zenoh-pico's put answers a send its
    /// link failed (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `static z_result_t _z_transport_tx_flush_buffer(`), and is passed over in one that does not,
    /// as a face whose link was lost is; one not joined yet lost nothing. The
    /// group took the put where its link was open, still is and the send did not fail. Its room is
    /// asked for as `ask` says: `None`, with nothing dropped, where there was none for a put that
    /// tries, which its caller offers again.
    // Out of line: inlined in the walk of the faces, the put's bytes would be counted by a writer of
    // their own.
    #[inline(never)]
    pub(super) fn publish(&self, put: &GroupPut<'_>, ask: RoomAsk) -> Option<GroupsSent> {
        // A drop before this put was another send's.
        #[cfg(wz_write_reports)]
        if put.report.is_some() {
            let _ = self.actions.take_untold_drop();
        }
        let sent = if self.is_live() {
            let sent = self.write_put(put, ask);
            // A put the link lost or dropped was noted as it was (`Self::dropped_put`).
            #[cfg(feature = "call-cause")]
            if let Some(Err(failed @ FanoutError::ExceedsCapacity)) = sent {
                self.note_unsent(failed);
            }
            let row = |sent: Result<usize, FanoutError>| GroupsSent::row(sent, sent.is_ok());
            #[cfg(wz_write_reports)]
            let row = |sent| {
                let dropped = put.report.is_some() && self.actions.take_untold_drop();
                row(sent).dropped_where(dropped)
            };
            sent.map(row)
        } else {
            Some(GroupsSent::MISSED)
        };
        // Read once behind the send, which answers for the loss before it and by it alike.
        if lost::<C, K>(&self.actions) {
            if !self.actions.fails_unsent() {
                // One the link was offered was counted as it met the loss.
                return Some(match sent {
                    Some(sent) if !sent.is_missed() => GroupsSent::NONE,
                    _ => GroupsSent::MISSED,
                });
            }
            // A send that met the loss was noted by what its stack said.
            #[cfg(feature = "call-cause")]
            if !sent.is_some_and(|sent| sent.failed()) {
                self.actions
                    .note_send_failed(wz_session_core::link::LinkCauseKind::Other);
            }
            Some(GroupsSent::row(Err(FanoutError::LinkLost), false))
        } else {
            sent
        }
    }

    /// Answer `send`, a send on the group whose message waits for its room for `left_us` at most, as on
    /// a link (`SessionLinkActions::with_wait_left`).
    #[cfg(any(wz_one_send_place, wz_send_lock))]
    #[inline(always)]
    pub(super) fn with_wait_left<T>(&self, left_us: Option<u64>, send: impl FnOnce() -> T) -> T {
        self.actions.with_wait_left(left_us, send)
    }

    /// Write `put` on the group's open link ([`Self::publish`]).
    #[inline]
    fn write_put(&self, put: &GroupPut<'_>, ask: RoomAsk) -> Option<Result<usize, FanoutError>> {
        // A put the egress rules of a governed group refuse is not written, and answers as one
        // that was, as a link's refused put does; one they give a QoS of its own leaves with it.
        #[cfg(feature = "access-acl-multicast")]
        let verdict = self.egress(&put_facts(
            put.keyexpr,
            put.kind,
            put.payload,
            put.meta,
            put.reliable,
        ));
        #[cfg(feature = "access-acl-multicast")]
        if verdict == EgressVerdict::Refuse {
            return Some(Ok(0));
        }
        #[cfg(all(feature = "access-acl-multicast", feature = "access-qos-overwrite"))]
        let overwritten;
        #[cfg(all(feature = "access-acl-multicast", feature = "access-qos-overwrite"))]
        let judged;
        #[cfg(all(feature = "access-acl-multicast", feature = "access-qos-overwrite"))]
        let put = match verdict {
            EgressVerdict::AdmitWith(qos) => {
                overwritten = PushMetadata {
                    qos: Some(qos),
                    ..put.meta.clone()
                };
                judged = GroupPut {
                    meta: &overwritten,
                    priority: qos.priority(),
                    ..*put
                };
                &judged
            }
            _ => put,
        };
        // A group told the session's keyexprs is sent the key by its declaration, as the tokio
        // engine's group is; any other by its literal, as is one whose declaration the group may be
        // owed still.
        let named = if self.owes_telling() {
            (0, Some(put.keyexpr))
        } else {
            put.wire.names_in(put.keyexpr)
        };
        let key = self.names(self.declarations(), put.keyexpr, named);
        // Written from its parts, the bytes of the owned Push the builders would make; a key, a
        // payload or a field past its bound is refused as the builders refuse it.
        let suffix = match key.mapping_id {
            0 => Some(put.keyexpr),
            _ => key.suffix,
        };
        #[cfg(feature = "transport-shm")]
        if let Some(buffer) = put
            .shm
            .filter(|_| self.facts().shm && put.kind == SampleKind::Put)
        {
            return self.publish_shm(put, (key.mapping_id, suffix), buffer, ask);
        }
        let mut droppable = false;
        #[cfg(wz_two_ways)]
        let meta = self.actions.numbered_meta(
            (key.mapping_id, suffix),
            put.kind,
            &wz_session_core::byte_run::RunRef::of(put.payload),
            put.meta,
            put.reliable,
        );
        #[cfg(not(wz_two_ways))]
        let meta = put.meta;
        let sent = multicast_tx_publication(
            wz_session_core::declare_form::GroupKey {
                mapping_id: key.mapping_id,
                suffix,
            },
            put.kind,
            put.payload,
            meta,
            put.reliable,
            put.priority,
            |message| {
                droppable = message.outbound.droppable(&self.actions.params.tx_queue);
                self.leaving_open(|| self.send_here(message, ask))
            },
        );
        if unwritable(sent) {
            return Some(Err(FanoutError::ExceedsCapacity));
        }
        self.dropped_put(sent, droppable, ask)
    }
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static> GroupTx<K, C> {
    /// [`Self::publish`] of a put whose payload lies in `buffer`, on a group of shared memory: ONE
    /// descriptor reaches every member, as one send of the bytes does, with nothing asked of a
    /// member first, as upstream's multicast transport maps every Push it schedules once it holds
    /// a shared-memory context, a partner that reads every protocol
    /// (`io/zenoh-transport/src/multicast/tx.rs` @ `if let Some(shm_context) = &self.shm_context {`;
    /// `io/zenoh-transport/src/common/shm/interop.rs` @
    /// `impl PartnerShmConfig for MulticastTransportShmConfig {`). A member that cannot read the
    /// segment drops the message, as upstream's does. The reference the descriptor carries is the
    /// members' once the group took the Push, and given back otherwise; no handoff keeps the
    /// buffer, as upstream's multicast send keeps none (`TxHandoffStorage::new_disabled()`).
    #[cfg(feature = "transport-shm")]
    fn publish_shm(
        &self,
        put: &GroupPut<'_>,
        (mapping_id, suffix): (wz_session_core::wire_id::ExprId, Option<&str>),
        buffer: &wz_session_core::extshm::ShmSendHandle,
        ask: RoomAsk,
    ) -> Option<Result<usize, FanoutError>> {
        let reservation = buffer.reserve_for_receiver();
        let descriptor = reservation.descriptor();
        let push = match (mapping_id, suffix) {
            (0, Some(keyexpr)) => {
                wz_session_core::push_build::build_push_shm_literal(keyexpr, &descriptor, put.meta)
            }
            (0, None) => return Some(Err(FanoutError::ExceedsCapacity)),
            (mapping_id, suffix) => wz_session_core::push_build::build_push_shm_aliased(
                mapping_id,
                suffix,
                &descriptor,
                put.meta,
            ),
        };
        let Ok(push) = push else {
            return Some(Err(FanoutError::ExceedsCapacity));
        };
        let send = OwnedSend::publication(push, put.reliable, put.priority);
        // A Push the group dropped for want of room is answered as one of bytes is, the reference
        // given back with the reservation.
        let mut droppable = false;
        match with_send(&send, self.actions.declare_form(), |message| {
            droppable = message.outbound.droppable(&self.actions.params.tx_queue);
            self.leaving_open(|| self.send_here(&message, ask))
        }) {
            // The frame the link lost may be one the message was not in: the reference stays the
            // members', as of one sent.
            Some(sent @ (PushOutcome::Pushed | PushOutcome::Lost)) => {
                reservation.commit();
                self.dropped_put(sent, droppable, ask)
            }
            Some(
                sent @ (PushOutcome::Congested | PushOutcome::ChainExpired | PushOutcome::Held),
            ) => self.dropped_put(sent, droppable, ask),
            Some(PushOutcome::Refused(_)) | None => Some(Err(FanoutError::ExceedsCapacity)),
        }
    }

    /// What a put the group's link was offered answers, `sent` being what its send came to: one
    /// the link dropped for want of room is told to its caller where the group's queue profile
    /// tells a drop (`HeldDrop::tells`), a `droppable` one as a drop and any other as its wait
    /// spent, no session closed by it; and is the put's success where it does not. One the link
    /// lost (a datagram longer than the socket sends) is told as a drop whatever the queue profile
    /// says, as a put on a link that lost its frame alone is (`leg_failure_on`): a send answers a
    /// loss only in a session that tells of one (`SessionLinkActions::fails_unsent`), and a group
    /// whose link went with it is answered so by the caller. `None` for one that tries and found no
    /// room, which is dropped by none (`Self::publish`).
    ///
    /// A dropped put is counted here, but for one that may not be dropped and is refused past its wait
    /// where the pass that sends it counts it (`Session::count_groups_refused`): lost only where another
    /// group or link took it.
    fn dropped_put(
        &self,
        sent: PushOutcome,
        droppable: bool,
        ask: RoomAsk,
    ) -> Option<Result<usize, FanoutError>> {
        if matches!(sent, PushOutcome::Lost) {
            #[cfg(feature = "call-cause")]
            self.actions
                .note_send_failed(wz_session_core::link::LinkCauseKind::Other);
            return Some(Err(FanoutError::HeldConduit));
        }
        let dropped = matches!(
            sent,
            PushOutcome::Congested | PushOutcome::ChainExpired | PushOutcome::Held
        );
        if dropped && ask == RoomAsk::Tries {
            return None;
        }
        #[cfg(wz_group_tokens_first)]
        if dropped && ask == RoomAsk::Spent && self.comes_back() {
            return None;
        }
        let tells = dropped && self.actions.params.tx_queue.held_drop.tells();
        let refused = cfg!(all(wz_face_places, wz_send_waits))
            && tells
            && !droppable
            && ask == RoomAsk::Spent;
        if !refused && matches!(sent, PushOutcome::Congested | PushOutcome::ChainExpired) {
            self.cells().count_told_drop();
        }
        if !tells {
            #[cfg(wz_write_reports)]
            if dropped {
                self.actions.note_untold_drop();
            }
            return Some(Ok(0));
        }
        let failed = if droppable {
            FanoutError::HeldConduit
        } else {
            FanoutError::Expired
        };
        #[cfg(feature = "call-cause")]
        self.note_unsent(failed);
        Some(Err(failed))
    }

    /// The group's link did not take the calling thread's put, which came to `failed` on it.
    #[cfg(feature = "call-cause")]
    fn note_unsent(&self, failed: FanoutError) {
        super::room_wait::note_leg(&self.actions, failed);
    }

    /// The wait of a get's message to the group for its room, begun at `now_us`: of its query of
    /// `qos`, or of the Interest of a get of tokens, which states none.
    #[cfg(all(wz_send_waits, not(wz_one_link), feature = "query"))]
    pub(super) fn asked_wait(
        &self,
        qos: Option<wz_session_core::sample::QosLevel>,
        now_us: u64,
    ) -> super::room_wait::AskWait {
        let queue = &self.actions.params.tx_queue;
        let congestion = qos
            .unwrap_or(wz_session_core::sample::QosLevel::DEFAULT)
            .congestion();
        let droppable = queue.drops(/*reliable=*/ true, congestion);
        super::room_wait::AskWait {
            #[cfg(wz_peer_progress)]
            droppable,
            whole_us: if droppable {
                queue.wait_before_drop_us
            } else {
                queue.wait_before_close_us
            },
            window_us: queue.no_progress_us.unwrap_or(u64::MAX),
            from_us: now_us,
            until_us: u64::MAX,
        }
    }

    /// What was sent under the name `sender` is not come back with, a get's own time over or a put's
    /// last pass made: a chain the group's link keeps for it is no one's, and gives way to the next
    /// message.
    #[cfg(any(wz_request_waits, all(wz_face_places, wz_send_waits)))]
    #[cold]
    pub(super) fn asks_no_more(&self, sender: u64) {
        self.actions.give_chain(&|kept| kept == sender, 0);
    }

    /// What the group, whose row lies at place `at`, answers a pass of the put of `leg` sent to
    /// every face and group it reaches or to none, as each link answers it
    /// (`LinkLeg::promise_on`): the egress rules of a governed group are asked of the put as
    /// `verdicts` says, and the group's link then to promise room for its frames, kept in
    /// `promises`. The put is the one [`Self::publish`] sends: its key as the group is told it, and
    /// the descriptor of its buffer on a group of shared memory. A group not joined yet, or whose
    /// session ended, takes no part, and one whose rules refuse the put none either; one whose link
    /// was lost ends the put before anything of it is sent where the session tells of the loss, and
    /// takes no part in it where it does not, as every put on it is answered ([`Self::publish`]).
    /// One joined again is asked once its first JOIN left (`Session::group_part`).
    #[cfg(wz_atomic_tx)]
    #[inline(never)]
    pub(super) fn promise_put(
        &self,
        leg: &LinkLeg<'_>,
        at: usize,
        verdicts: &mut atomic::Verdicts,
        promises: &mut atomic::Promises,
    ) -> Result<LegRoom, FanoutError> {
        if lost::<C, K>(&self.actions) && self.actions.fails_unsent() {
            #[cfg(feature = "call-cause")]
            self.actions
                .note_send_failed(wz_session_core::link::LinkCauseKind::Other);
            return Err(FanoutError::LinkLost);
        }
        if !self.is_live() {
            return Ok(LegRoom::Absent);
        }
        // As a message that asks once finds none (`Self::send`).
        if !self.join_if_awaited() {
            return Ok(LegRoom::NoRoom);
        }
        #[cfg(wz_owes_answers)]
        if !self.owed_first(leg.put.send.priority, RoomAsk::Tries) {
            return Ok(LegRoom::NoRoom);
        }
        let put = leg.put;
        let (meta, send) = (put.meta.clone(), put.send);
        #[cfg(feature = "access-acl-multicast")]
        let (meta, send) = {
            let Some(ask) = verdicts.ask_at(at) else {
                return Ok(LegRoom::Absent);
            };
            let facts = put_facts(
                leg.named.text(),
                put.kind,
                put.payload,
                &put.meta,
                send.reliable,
            );
            match self.egress_asked(&facts, ask) {
                EgressVerdict::Refuse => {
                    verdicts.note(at, false);
                    return Ok(LegRoom::Absent);
                }
                #[cfg(feature = "access-qos-overwrite")]
                EgressVerdict::AdmitWith(qos) => (
                    PushMetadata {
                        qos: Some(qos),
                        ..meta
                    },
                    wz_session_core::session_actions::SendAs {
                        express: qos.is_express(),
                        priority: qos.priority(),
                        ..send
                    },
                ),
                _ => (meta, send),
            }
        };
        let body = PutBody {
            payload: put.payload,
            kind: put.kind,
            meta,
            send,
            shm: self.put_in_shm(put.shm),
            #[cfg(not(wz_face_places))]
            reach: put.reach,
        };
        leg.to_group(&body, |named| self.leg_key(named)).promise_to(
            &self.actions,
            at,
            verdicts,
            promises,
            true,
        )
    }

    /// Send the group the put of `leg` under the promise `promises` keep of its place `at`
    /// (`LinkLeg::send_under_promise_at`), in the pass `pass` of its sends: put in `rest` where the
    /// group's link has more of it to take. A chain cut once the wait for its room was spent is
    /// counted as a message the group had no room for, and a group whose link was lost, before the
    /// send or by it, answers as its put does ([`Self::publish`]).
    #[cfg(wz_atomic_tx)]
    #[inline(never)]
    pub(super) fn send_promised_put(
        &self,
        leg: &LinkLeg<'_>,
        at: usize,
        promises: &mut atomic::Promises,
        pass: &PromisedPass<'_>,
        rest: &mut super::DroppedOn,
    ) -> Result<usize, FanoutError> {
        let leg = leg.to_group(leg.put, |named| self.leg_key(named));
        let sent = self.leaving_open(|| {
            leg.send_under_promise_at(&self.actions, at, promises, pass, rest, true)
        });
        // A step writes what the link keeps of the put (`Self::send`).
        #[cfg(any(feature = "fragment-pacing", feature = "multicast-send-hold"))]
        if self.actions.link_pace_due_ms().is_some() {
            self.arm_row();
        }
        if sent == Err(FanoutError::Expired) {
            self.cells().count_told_drop();
        }
        self.arm_if_lost();
        if lost::<C, K>(&self.actions) {
            if !self.actions.fails_unsent() {
                return Ok(0);
            }
            #[cfg(feature = "call-cause")]
            if sent.is_ok() {
                self.actions
                    .note_send_failed(wz_session_core::link::LinkCauseKind::Other);
            }
            return Err(FanoutError::LinkLost);
        }
        sent
    }

    /// How many fragments left of the chain the group's link keeps for the send `sender` names.
    #[cfg(all(wz_face_places, wz_send_waits))]
    pub(super) fn kept_chain_sent(&self, sender: u64) -> Option<usize> {
        self.actions.kept_chain_sent(sender)
    }

    /// Whether the group's link keeps a chain under a name `of` answers for. Built where its reader is
    /// (`Session::keeps_chain_of`).
    #[cfg(all(
        test,
        feature = "std",
        any(
            wz_request_waits,
            all(
                wz_owes_answers,
                any(
                    wz_runtime_link_owes,
                    all(feature = "replay-cache", feature = "link-facts")
                )
            )
        )
    ))]
    pub(super) fn keeps_chain_of(&self, of: &dyn Fn(u64) -> bool) -> bool {
        self.actions.keeps_chain_of(of)
    }

    /// Whether the group's link keeps a chain of the send `sender` names, which it goes on with.
    #[cfg(any(wz_atomic_tx, all(wz_face_places, wz_send_waits)))]
    pub(super) fn keeps_chain_for(&self, sender: u64) -> bool {
        self.actions.keeps_chain_for(sender)
    }

    /// The buffer of shared memory a put on the group is sent the descriptor of, `shm` where the
    /// group shares memory.
    #[cfg(wz_atomic_tx)]
    fn put_in_shm<'s>(&self, shm: super::InShm<'s>) -> super::InShm<'s> {
        #[cfg(feature = "transport-shm")]
        {
            shm.filter(|_| self.facts().shm)
        }
        #[cfg(not(feature = "transport-shm"))]
        {
            shm
        }
    }

    /// Whether the group's link carries what is sent on it: the join's first JOIN left, and its
    /// session did not end.
    pub(super) fn is_live(&self) -> bool {
        carries::<C, K>(&self.actions)
    }

    /// Whether the join's first JOIN is yet to leave, so nothing sent on the group leaves.
    #[inline(always)]
    pub(super) fn awaits_first_join(&self) -> bool {
        !self.is_live() && !self.actions.is_established()
    }

    /// Send `send`, what the session's router routes to the group (`CoopHost::group_push`),
    /// through the group's stage in the form the group writes its declarations in, as the
    /// session's own put is sent, by a holder of the row's send place: whether the group took it. A group whose link is not
    /// open takes nothing, and one with no room drops it as a congested put is dropped.
    #[cfg(feature = "router")]
    pub(super) fn relay(&self, send: &OwnedSend) -> bool {
        // The router says the tokens itself, in the order of what it routes.
        #[cfg(wz_group_tokens_first)]
        self.let_sends_go();
        let push = || {
            with_send(send, self.actions.declare_form(), |message| {
                self.push_here(&message, RoomAsk::Spent)
            })
        };
        if !self.is_live() {
            return false;
        }
        #[cfg(wz_group_tokens_first)]
        let sent = self.goes_once(push);
        #[cfg(not(wz_group_tokens_first))]
        let sent = push();
        matches!(sent, Some(PushOutcome::Pushed))
    }

    /// Send what the router handed the group while another send held the row's place
    /// (`wz_router_core::group_held::GroupHeld`), each as [`Self::relay`] sends one, by a holder of that place.
    #[cfg(all(wz_read_leaves, feature = "router"))]
    pub(super) fn relay_kept(&self) {
        let routed = self.steps.wake.routed();
        if !routed.any() {
            return;
        }
        let kept = routed.take();
        self.cells().count_told_drops(kept.dropped);
        for send in &kept.sends {
            let _ = self.relay(send);
        }
    }

    /// Send the group its JOIN now, through the row's send place its caller holds, as zenoh-pico's
    /// `zp_send_join` sends one: whether it left. One the socket had no room for is asked of the
    /// session's next step, in the join's cells (`RowCells::ask_join`).
    pub(super) fn join_or_owe(&self) -> bool {
        if self.join_at_once() {
            return true;
        }
        self.cells().ask_join();
        false
    }

    /// What each JOIN of the session says of its node beside its numbers.
    fn join_says(&self) -> JoinSays {
        JoinSays {
            life: Some(self.cells().says()),
            #[cfg(feature = "group-key-form")]
            list: self.facts().list.as_ref().and_then(GroupList::said),
            #[cfg(not(feature = "group-key-form"))]
            list: None,
        }
    }

    /// Send the group its JOIN now, with no wait: whether the link took it. The first one it takes
    /// establishes the link, which a handshake does for a link to one peer, since a member drops
    /// every frame of a node whose JOIN it has not heard.
    ///
    /// The JOIN the session begins with goes behind a Close (`SessionLinkActions::send_join`), and once
    /// more by itself: a node of the release before reads nothing of a datagram behind a Close. A Close
    /// goes once in the session, and a group joined again hears none: it would end the session's own
    /// tokens. None goes from an address that no life before had.
    ///
    /// Behind the first, whatever its address, the next few go sooner than the group's interval
    /// ([`JOIN_BEGUN_MS`]): a member that lost the first knows nothing of this node until another. So do
    /// those behind one that ends a silence by which the members may have let go of this node.
    ///
    /// What is sent behind one the members know this node anew by waits for the tokens the session holds
    /// ([`Self::tokens_go_first`]), and so behind one that ends such a silence.
    fn join_at_once(&self) -> bool {
        let marks = self.cells().for_room.load(Ordering::Relaxed);
        let ends_former = marks & BEGUN == 0 && !self.facts().new_port;
        // A member met from here on may join the group behind it, and awaits another.
        let asked = self.cells().take_awaits(JOIN_AWAITED | JOIN_ASKED);
        let (params, says) = (self.row.params(), self.join_says());
        if !self.actions.send_join(params, &says, ends_former) {
            self.cells().await_join(asked);
            return false;
        }
        if !self.actions.is_established() {
            self.actions.enter_established();
        }
        if marks & BEGUN == 0 {
            self.cells().come_nearer(JOINS_BEGUN + 1);
        }
        (self.cells().for_room).fetch_or(BEGUN, Ordering::Relaxed);
        (self.cells().for_room).fetch_and(!IFACE_ASKED, Ordering::Relaxed);
        #[cfg(wz_group_beside)]
        if asked & JOIN_ASKED != 0 {
            self.beacon_left();
        }
        let met = asked & !JOIN_ASKED;
        self.cells().note_joined(asked);
        let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&self.actions.clock);
        let silent = self.steps.let_go.by(now_ms);
        if met != 0 || silent {
            self.cells().come_nearer(JOINS_ANSWERED + 1);
        }
        // A step moves that time on for no JOIN that waits.
        if silent || asked & JOIN_ASKED != 0 {
            let lease_ms = self.row.params().lease_ms;
            self.steps.let_go.set(now_ms.saturating_add(lease_ms));
        }
        if met != 0 {
            // Whether this session holds the group's list or none: the one that has the member open anew
            // is another node's, which nothing it sends tells of.
            self.cells().await_join(JOIN_GOES_ALONG);
            self.steps.answered.set(true);
            self.steps.answered_ms.set(now_ms as u32);
        }
        #[cfg(wz_group_tokens_first)]
        // A message may end the silence, and holds no lock to ask by whether the session has any.
        let tokens_first = self.cells().has_tokens_mark(TOKENS_FIRST)
            && self.cells().set_tokens_mark(TOKENS_FIRST, false)
            || silent;
        if ends_former {
            let _ = self.join_or_owe();
        }
        #[cfg(wz_group_tokens_first)]
        if tokens_first {
            self.cells().set_tokens_mark(TOKENS_OWED, true);
            if !self.cells().has_tokens_mark(GOES_ONCE) {
                self.hold_sends(true);
            }
            // Whoever sent the JOIN may leave them to the row's next turn.
            self.arm_row();
        }
        true
    }

    /// A beacon left or is owed: the one after it is due at `due_ms`, or sooner while the session began
    /// lately ([`JOIN_BEGUN_MS`]).
    fn beacon_near(&self, due_ms: &mut u64) {
        let near = self.cells().beacons_near();
        if near == 0 {
            return;
        }
        (self.cells().for_room).fetch_sub(BEACON_NEAR, Ordering::Relaxed);
        let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&self.actions.clock);
        if self.cells().beacon_unset() {
            (self.cells().for_room).fetch_and(!BEACON_UNSET, Ordering::Relaxed);
            // The JOIN that left is the beacon that was due next: one a moment behind it would be taken
            // for the first of those behind it.
            *due_ms = now_ms.saturating_add(self.row.params().join_interval_ms);
        }
        // The last of them: the next is an interval on.
        if near == 1 {
            return;
        }
        let after_ms = JOIN_BEGUN_MS << JOINS_BEGUN.saturating_add(1).saturating_sub(near);
        *due_ms = (*due_ms).min(now_ms.saturating_add(after_ms));
    }

    /// The JOIN asked of the session left beside the group's own sends: it is the beacon they are due
    /// next, and the one after it is due an interval on, as a step's own is.
    #[cfg(wz_group_beside)]
    fn beacon_left(&self) {
        let mut kept = self.steps.dues.get();
        // The first JOIN, which begins the group, is its step's.
        if kept.next.join_ms != 0 {
            let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&self.actions.clock);
            let interval_ms = self.row.params().join_interval_ms;
            kept.next.join_ms = wz_session_core::dues::next_due(0, now_ms, interval_ms);
            self.beacon_near(&mut kept.next.join_ms);
            self.steps.dues.set(kept);
        }
    }

    /// A step's own sends at its due: the group's JOIN where `join`, then the end of its link's
    /// keep-alive tick where `end_tick`, whose rule reads the JOIN as speech. What the link takes
    /// neither of is owed the session's next step.
    ///
    /// The JOIN goes too where the members may have let go of this node ([`RowSteps::let_go`]), whatever
    /// time the caller judged by: its thread may have been kept from running since, waiting for the
    /// place or in it, and the group is told nothing by the KeepAlive that ends such a silence, whose
    /// stamp has the group look as if it had heard this node all along.
    // Out of line: reached through a lent closure, whose vtable's two entries would each inline it.
    #[inline(never)]
    fn own_sends(&self, join: bool, end_tick: Option<TickEnd<'_>>) {
        let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&self.actions.clock);
        if !self.steps.answers_near(now_ms) {
            self.steps.answered.set(false);
        }
        let join = join || self.steps.let_go.by(now_ms);
        // A socket that is full yet is offered none of them: the JOIN goes as its room comes, and is
        // speech as a KeepAlive.
        if self.cells().waits_for_room() {
            if join || end_tick.is_some() {
                self.cells().ask_join();
            }
            return;
        }
        if join {
            let _ = self.join_or_owe();
        }
        if let Some(end) = end_tick {
            let tick = wz_session_core::drive::end_group_tick(
                &self.actions,
                end.now_ms,
                end.interval_ms,
                *end.next_ms,
            );
            *end.next_ms = tick.next_ms;
            // Silent so for its lease, the group's members let go of this node: a JOIN goes ahead of
            // what it says next, or at the session's next step, speech as a KeepAlive.
            if tick.refused {
                self.cells().ask_join();
            }
            // Kept from running between the look above and the KeepAlive.
            if !join && !tick.refused && self.let_go_by() {
                let _ = self.join_or_owe();
            }
        }
    }

    /// Send what other threads left the program's step (`SessionLinkActions::step_writes`), through
    /// the row's send place its caller holds.
    #[cfg(feature = "app-transport")]
    pub(super) fn step_writes(&self) {
        self.actions.step_writes();
    }

    /// When the first frame the group's link keeps is due, on the session's clock in microseconds,
    /// through the row's send place its caller holds.
    #[cfg(any(feature = "fragment-pacing", feature = "multicast-send-hold"))]
    pub(super) fn kept_due(&self) -> KeptDue {
        self.actions
            .link_pace_due_ms()
            .map_or(KeptDue::Nothing, |kept_ms| {
                KeptDue::At(kept_ms.saturating_mul(1000))
            })
    }

    /// Whether the link keeps a datagram its socket has no room for still, offered it once more here.
    #[cfg(feature = "multicast-send-hold")]
    fn keeps_refused(&self) -> bool {
        use wz_session_core::link::{LinkRoom, RoomWait};
        if self.actions.link_pace_due_ms().is_none() {
            return false;
        }
        let now = RoomWait::Drop { wait_us: 0 };
        let link = self.actions.link.tx.hold();
        link.is_some_and(|link| {
            link.wait_for_room(Priority::DEFAULT, now).room == LinkRoom::Congested
        })
    }

    /// Whether the group holds something its link did not take yet of what it was sent, beside the
    /// answers its row owes (`OwesMark`): what the session's read left for the next holder of the send
    /// place, a declaration, the end of a query, a frame a message left open, or what the link keeps
    /// for its pacing or its socket's room, offered it once more here. Read through the row's send
    /// place its caller holds.
    #[cfg(feature = "send-wait")]
    pub(super) fn holds_unsent(&self) -> bool {
        #[cfg(wz_read_leaves)]
        if self.read_left() {
            return true;
        }
        #[cfg(wz_owes_answers)]
        if !self.row.finals.is_empty() {
            return true;
        }
        #[cfg(wz_tx_coalesce)]
        if self.cells().owes_drive() {
            return true;
        }
        #[cfg(feature = "fragment-pacing")]
        if self.actions.link_keeps_paced() {
            return true;
        }
        #[cfg(feature = "multicast-send-hold")]
        if self.keeps_refused() {
            return true;
        }
        self.cells().holds_declarations()
    }

    /// Send what the link keeps that came due, and a frame a message left open: ahead of the group's
    /// own sends, through the row's send place its caller holds. None is owed after it.
    fn drive_held(&self) {
        #[cfg(any(feature = "fragment-pacing", feature = "multicast-send-hold"))]
        self.actions.pace_link();
        #[cfg(wz_tx_coalesce)]
        if self.cells().owes_drive() {
            self.actions.end_auto_batching();
            self.cells().drove();
        }
    }

    /// Make the group's own sends due by `now_ms` as its step would, while a callback of the
    /// program's keeps the step that reads its members: its JOIN, whose numbers are the next to be
    /// sent as the row's send place, which the caller holds, lets no send between, then the end of
    /// its keep-alive tick. When the first of them is due next, `u64::MAX` for a group that owes
    /// none.
    #[cfg(wz_group_beside)]
    pub(super) fn keep_beside(
        &self,
        now_ms: u64,
        has_room: impl FnOnce(Option<WaitOn>) -> bool,
    ) -> u64 {
        use wz_session_core::dues::next_due;
        let mut kept = self.steps.dues.get();
        // The first JOIN, which begins the group, is its step's.
        if kept.next.join_ms == 0 {
            return u64::MAX;
        }
        if now_ms >= kept.next.join_ms.min(kept.next.alive_ms) {
            // The step that finds the room is kept by that callback.
            let cells = self.cells();
            if cells.waits_for_room() && has_room(self.facts().program_link()) {
                cells.mark_waits_for_room(false);
            }
            self.drive_held();
            let join = now_ms >= kept.next.join_ms;
            if join {
                let interval_ms = self.row.params().join_interval_ms;
                kept.next.join_ms = next_due(kept.next.join_ms, now_ms, interval_ms);
            }
            let mut alive_ms = kept.next.alive_ms;
            let end_tick = (now_ms >= alive_ms).then(|| {
                alive_ms = next_due(alive_ms, now_ms, kept.interval_ms);
                TickEnd {
                    now_ms,
                    interval_ms: kept.interval_ms,
                    next_ms: &mut alive_ms,
                }
            });
            self.own_sends(join, end_tick);
            if join || self.cells().beacon_unset() {
                self.beacon_near(&mut kept.next.join_ms);
            }
            if self.cells().awaits(JOIN_ASKED) {
                self.arm_for_room();
            }
            kept.next.alive_ms = alive_ms;
            self.steps.dues.set(kept);
            self.goes_on(kept.next.let_go_ms(self.row.params(), kept.interval_ms));
        }
        kept.next.join_ms.min(kept.next.alive_ms)
    }

    /// Send the group a JOIN ahead of what a member's Interest is answered with, at once, where none
    /// left since a member was met (`MulticastDispatcher::take_owed_join`): a member that has not
    /// admitted this session yet admits it from the JOIN, and so takes the answer behind it.
    /// zenoh-pico pushes one before it reads any Interest but its end, whatever it asks and whoever
    /// heard it before (`vendor/zenoh-pico/src/session/interest.c` @
    /// `// Push a join in case it's a new node`), so the members that open together, each asking the
    /// group, would call for as many JOINs of each as there are asks. One the socket has no room for
    /// is asked of the session's next step, which comes before the answer is written again.
    pub(super) fn join_ahead(&self) {
        let _ = self.join_beside();
    }

    /// Ask for the JOIN that goes ahead of the ask of the group for frames of no member
    /// (`MulticastDispatcher::asks_unmet`): not while the next beacon is near, which their node hears as
    /// soon, and one more would be taken for.
    pub(super) fn join_for_unmet(&self) {
        if self.cells().beacons_near() == 0 {
            self.cells().ask_join();
        }
    }

    /// [`Self::join_or_owe`] beside the group's own sends: the beacon behind a JOIN that answered a member
    /// is made due by the session's next step, which is due at once.
    pub(super) fn join_beside(&self) -> bool {
        let left = self.join_or_owe();
        if self.cells().beacon_unset() {
            self.arm_row();
        }
        left
    }

    /// One reply dropped: a member's answer not kept to be written again
    /// (`GroupNotes::answer_member`), or a reply the group refused that nothing owes, a query's
    /// answer among them (`StageReplies`).
    pub(super) fn count_reply_drop(&self) {
        self.cells().count_reply_drop();
    }

    /// Write `send`, an owned reply framed in the form the group's session writes its Declares
    /// in, onto the group's stage with no wait for the socket, as a reply is offered there under
    /// the row's send place: what a test of a full group's drops stages
    /// (`Session::stage_group_replies`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "app-transport",
        feature = "transport-stats"
    ))]
    pub(super) fn stage_reply(&self, send: &OwnedSend) {
        if with_send(send, self.actions.declare_form(), |message| {
            self.offer(&message)
        }) == Some(ReplyOffer::Refused)
        {
            self.count_reply_drop();
        }
    }

    /// Tell the group `change` in its own words ([`tell_group`]), as its declarations say: what a
    /// plan's leg to the group's row writes, under the row's send place
    /// (`Session::write_group_leg`). Whether it had room for it.
    #[cfg(wz_plans)]
    pub(super) fn tell(&self, change: &Delta<'_>) -> bool {
        tell_group_as_made(self.declarations(), self, change)
    }

    /// Offer `message`, a reply lent for the call, at once, with no wait for the socket.
    fn offer(&self, message: &OutboundMessage<'_>) -> ReplyOffer {
        reply_offer(self.send(message, RoomAsk::Tries))
    }

    /// `step` on the group's batch window, zenoh-pico's on its multicast transport: opened, what it
    /// holds written and it kept open, or closed and what it held written. What it came to is noted in
    /// `steps` at the row's place `at`, as a link's window is.
    pub(super) fn batch(
        &self,
        step: wz_capi_port::BatchStep,
        at: usize,
        steps: &super::BatchSteps,
    ) {
        // A group's put is told of its drop whoever makes it (`Session::past_its_drop`). A start opens
        // the window of a group joined again since the program's window opened.
        if super::batch_link(&self.actions, step, (at, true), steps) {
            steps.opened.set(true);
        }
        self.arm_if_lost();
    }

    /// Whether the group's link has no room yet for what a batch window left on it
    /// (`super::direct::send_wait::holds_window`).
    #[cfg(all(wz_windows_wait, feature = "send-wait"))]
    pub(super) fn holds_window(&self) -> bool {
        super::direct::send_wait::holds_window(&self.actions)
    }
}

/// What the egress rules of a governed group judge a put of `value` on `key` by.
#[cfg(feature = "access-acl-multicast")]
#[inline(always)]
fn put_facts<'f>(
    key: &'f str,
    kind: SampleKind,
    value: &'f [u8],
    meta: &'f PushMetadata<'f>,
    reliable: bool,
) -> JudgedFacts<'f> {
    JudgedFacts::of_sent(
        JudgedKind::Push(match kind {
            SampleKind::Put => wz_session_core::judged::DataArm::Put,
            SampleKind::Del => wz_session_core::judged::DataArm::Delete,
        }),
        Some(sent_literal(key)),
        reliable,
    )
    .carrying(
        meta.qos.unwrap_or_default(),
        value.len(),
        meta.attachment.unwrap_or_default(),
    )
}

/// The messages one frame of a group takes together, and the bytes they are written as.
#[cfg(any(wz_owes_answers, wz_replies_together))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Together {
    pub(super) messages: usize,
    pub(super) bytes: usize,
}

#[cfg(any(wz_owes_answers, wz_replies_together))]
impl Together {
    /// None: the first leaves in datagrams of its own.
    pub(super) const NONE: Self = Self {
        messages: 0,
        bytes: 0,
    };

    /// Take one more message, of `bytes`, where the frame `holds` as many as it is written in with
    /// those taken: whether it did.
    pub(super) fn takes(&mut self, bytes: usize, holds: &impl Fn(usize) -> bool) -> bool {
        let bytes = self.bytes.saturating_add(bytes);
        let takes = holds(bytes);
        if takes {
            self.messages = self.messages.wrapping_add(1);
            self.bytes = bytes;
        }
        takes
    }
}

/// The reply of `answer`, one its maker sends after that of `parts`, where it goes as that one goes:
/// under its key, with its QoS, and stamped by nobody.
#[cfg(wz_replies_together)]
fn reply_after<'p>(
    parts: &ReplyParts<'p>,
    answer: &'p wz_session_core::query_sink::AnswerParts<'p>,
) -> Option<ReplyParts<'p>> {
    let alike = answer.key.is_none_or(|key| key == parts.keyexpr)
        && answer.qos == Some(parts.qos)
        && !answer.wants_stamp();
    alike.then_some(ReplyParts {
        kind: wz_session_core::reply_stage::PartsKind::Reply {
            answer,
            stamp: None,
        },
        ..*parts
    })
}

/// Whether the group had room for a message whose send came to `sent`, or will have none for it
/// however often it is sent.
fn found_room(sent: PushOutcome) -> bool {
    reply_offer(sent) != ReplyOffer::Refused
}

/// What became of a reply whose send was `sent`.
fn reply_offer(sent: PushOutcome) -> ReplyOffer {
    match sent {
        // One sent on a link that went is lost with it, as what is sent after it is.
        PushOutcome::Pushed | PushOutcome::Lost => ReplyOffer::Taken,
        PushOutcome::Refused(_) => ReplyOffer::Unwritten,
        PushOutcome::Congested | PushOutcome::ChainExpired | PushOutcome::Held => {
            ReplyOffer::Refused
        }
    }
}

/// Whether `sent` is a message its writer refused for a key, a payload or a field past its bound,
/// which its sender is told; one past the group's batch in a build that cuts no chain is told
/// nobody, as zenoh-pico's is (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `_Z_INFO("Sending the message required fragmentation feature that is deactivated.");`).
fn unwritable(sent: PushOutcome) -> bool {
    matches!(
        sent,
        PushOutcome::Refused(sce_forge_runtime::codec::CodecError::LengthOutOfRange)
    )
}

/// What a send to a group writes its messages through: the group's send part, as a hold of the
/// group's row's send place reaches it where the read steps each face itself
/// (`direct::FaceTx::tell_group`), or as the group's join holds it where each face's session is a
/// task, which keeps no row's place.
impl<K: ?Sized + DynSink, C: ClockSource + 'static> GroupTx<K, C> {
    /// Send `message`, a message of the session written from its parts and lent for the call,
    /// through the group's stage, as zenoh-pico's put writes a multicast message on its caller's
    /// thread (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `static z_result_t _z_transport_tx_send_n_msg_inner(`): nothing of it is built on the
    /// heap, its conduit is asked for room within the message's `wait_before_drop` when it may be
    /// dropped and its `wait_before_close` when it may not, and the frame is offered to the socket
    /// from where it was encoded, the driver waiting on the socket with the session's tasks and
    /// clock while it is full. A message that finds no room is a congestion drop, counted on its
    /// conduit, blocking or not: a multicast transport closes nothing on one, where a unicast one
    /// closes its link
    /// (`io/zenoh-transport/src/multicast/tx.rs` @ `fn schedule_on_link(&self, msg: NetworkMessageRef) -> ZResult<bool> {`).
    /// What is sent once the group's link was let go is lost with it. A batch window that holds
    /// the message hands it over at its flush.
    ///
    /// All of that holds where `ask` waits. A session whose sends wait with nothing held has each ask
    /// once: one that tries is its sender's to offer again, and counted by none.
    pub(super) fn push(&self, message: &OutboundMessage<'_>, ask: RoomAsk) -> PushOutcome {
        self.told(ask, || self.send(message, ask))
    }

    /// [`Self::push`] in its caller's frame ([`Self::send_here`]).
    #[cfg(any(feature = "query", feature = "router"))]
    #[inline(always)]
    fn push_here(&self, message: &OutboundMessage<'_>, ask: RoomAsk) -> PushOutcome {
        self.told(ask, || self.send_here(message, ask))
    }

    /// What `send`, asking for room as `ask` says, made of a message: its frame left open where the
    /// group coalesces, and one that waited and found no room counted.
    #[inline(always)]
    fn told(&self, ask: RoomAsk, send: impl FnOnce() -> PushOutcome) -> PushOutcome {
        let sent = self.leaving_open(send);
        if ask != RoomAsk::Tries
            && matches!(sent, PushOutcome::Congested | PushOutcome::ChainExpired)
        {
            self.cells().count_told_drop();
        }
        sent
    }

    /// Send `message`, which tells the group what the session declares or asks, offered at once: its
    /// teller holds the session or the turn of every change after it, and the group is owed what it
    /// had no room for (`GroupNotes::tell_untold`), so none is counted lost here. Where nothing says
    /// what it was told (`wz_told_at_once`) one told as it is made waits for the group's room instead.
    fn tells(&self, message: &OutboundMessage<'_>, telling: Telling) -> PushOutcome {
        match telling {
            #[cfg(wz_told_at_once)]
            Telling::AsMade => self.leaving_open(|| self.send(message, RoomAsk::Waits)),
            #[cfg(not(wz_told_at_once))]
            Telling::AsMade => self.push(message, RoomAsk::Tries),
            Telling::Again => self.send(message, RoomAsk::Tries),
        }
    }

    /// Owe the group what it was never told of the session's declarations and asks, told by the row's
    /// next walk (`GroupNotes::tell_untold`): one of them, which no member keeps asking for, found no
    /// room. Where nothing says what it was told (`wz_told_at_once`), all that stands is told again.
    /// The row is due at once and the session's reader woken, but where that waits for the group's room
    /// already ([`Self::arm_for_room`]). Under the session's lock.
    pub(super) fn owe_telling(&self) {
        let untold = &self.cells().untold;
        // In one order with the mark of the room (`RowCells::for_room`).
        #[cfg(not(wz_told_at_once))]
        untold.fetch_or(HELD, Ordering::SeqCst);
        #[cfg(wz_told_at_once)]
        untold.store(
            1 | (untold.load(Ordering::Relaxed) & TOKENS_BEHIND),
            Ordering::SeqCst,
        );
        self.arm_for_room();
    }

    /// A member is answered from the session's tables, which may name what the group was not told
    /// ([`ANSWERED`]): what it is owed, or a declaration decided and not written yet, which the socket
    /// may refuse behind the answer. Under the row's send place and the session's lock.
    #[cfg(not(wz_told_at_once))]
    fn answers_untold(&self) {
        let untold = &self.cells().untold;
        if cfg!(wz_plans) || untold.load(Ordering::Relaxed) & HELD != 0 {
            untold.fetch_or(ANSWERED, Ordering::Release);
        }
    }

    /// Owe the group the declarations that stand from the place `from` on, where a member's answer
    /// stopped with no Final: told by the row's next walk as they were made, answering no Interest,
    /// so the member hears what its answer left out, and a get, which hears its own answer alone,
    /// ends at its deadline. What the session asks is not asked again for it: each member would
    /// answer, and two members whose answers are cut would have each other answer without end. Under
    /// the row's send place and the session's lock.
    #[cfg(not(feature = "interest-answer"))]
    pub(super) fn owe_declarations(&self, from: usize) {
        let untold = &self.cells().untold;
        let owed = untold.load(Ordering::Relaxed);
        let past = walk_place_past(from);
        let owes = if owed & WALK_PLACE == 0 {
            past | DECLARATIONS_ALONE | (owed & (NEWCOMERS | HELD | ANSWERED | TOKENS_BEHIND))
        } else {
            // A walk under way goes back no further than the answer it had not told the rest of.
            past.min(owed & WALK_PLACE)
                | (owed & (DECLARATIONS_ALONE | NEWCOMERS | HELD | ANSWERED | TOKENS_BEHIND))
        };
        // In one order with the mark of the room (`RowCells::for_room`).
        untold.store(owes, Ordering::SeqCst);
        self.arm_for_room();
    }

    /// Say the tokens the session `holds` as it joins the group, its first JOIN having left, and once
    /// more an interval of JOINs later, for a member that lost the first
    /// (`GroupNotes::say_tokens_owed`). A session that began with a Close says those it holds by then
    /// behind its next beacon as well, for a member that read it behind the first. Under the row's send
    /// place and the session's lock.
    #[cfg(feature = "liveliness")]
    pub(super) fn say_tokens(&self, holds: bool) {
        // Said ahead of this, or being said (`Self::say_tokens_first`).
        #[cfg(wz_group_tokens_first)]
        if self.cells().untold.load(Ordering::Relaxed) & TOKENS_BEHIND != 0 {
            return;
        }
        let begun = self.cells().beacons_near() > JOINS_ANSWERED + 1 && !self.facts().new_port;
        if holds {
            self.cells().say_tokens(if begun { 2 } else { 1 });
            self.arm_row();
        } else if begun {
            self.cells().owe_tokens_behind(2);
        }
    }

    /// Ahead of a JOIN: where the members know this node anew by it, the group's first or one from
    /// another address, what is sent behind it waits for the tokens if the session `holds` some
    /// (`Self::say_tokens_first`). A member that hears a value before the token of its publisher holds
    /// that publisher for one it knows nothing of, and asks it for no history. Asked of no JOIN
    /// besides. Under the row's send place and the session's lock.
    #[cfg(wz_group_tokens_first)]
    pub(super) fn tokens_go_first(&self, holds: impl FnOnce() -> bool) {
        let marked = self.cells().has_tokens_mark(TOKENS_FIRST);
        if marked || self.awaits_first_join() {
            let holds = holds();
            if holds != marked {
                self.cells().set_tokens_mark(TOKENS_FIRST, holds);
            }
        }
    }

    /// Whether what is sent on the group waits for the session's tokens.
    #[cfg(wz_group_tokens_first)]
    pub(super) fn holds_sends(&self) -> bool {
        self.cells().awaits(SENDS_HELD)
    }

    /// Have what is sent on the group wait for the session's tokens, or wait no more.
    #[cfg(wz_group_tokens_first)]
    fn hold_sends(&self, held: bool) {
        self.actions.hold_sends(held);
        if held {
            self.cells().awaits.fetch_or(SENDS_HELD, Ordering::AcqRel);
        } else {
            self.cells().take_awaits(SENDS_HELD);
        }
    }

    /// Whether a put refused now, its wait spent, is offered once more: the sends wait for the tokens,
    /// which its sender says then (`Session::groups_until_room`), and no chain goes on ahead of them.
    #[cfg(wz_group_tokens_first)]
    fn comes_back(&self) -> bool {
        self.holds_sends() && !self.cells().has_tokens_mark(GIVES_UP) && !self.keeps_a_chain()
    }

    /// Whether the message sent now is a put laid for the group (`Self::send_laid`).
    #[cfg(wz_group_tokens_first)]
    fn sends_one_laid(&self) -> bool {
        #[cfg(wz_lays_on_groups)]
        {
            let sender = self.actions.set_chain_sender(0);
            self.actions.set_chain_sender(sender);
            self.holds_sends() && sender == super::room_wait::KEPT_PUTS
        }
        #[cfg(not(wz_lays_on_groups))]
        false
    }

    /// `send`, a put's last offer: one the tokens hold back still is dropped and counted as any that found
    /// no room.
    #[cfg(wz_group_tokens_first)]
    pub(super) fn gives_up<T>(&self, send: impl FnOnce() -> T) -> T {
        self.cells().set_tokens_mark(GIVES_UP, true);
        let sent = send();
        self.cells().set_tokens_mark(GIVES_UP, false);
        sent
    }

    /// `send`, what no one offers again: the tokens it has wait, where the JOIN ahead of it is one its
    /// members know this node anew by, hold back what is sent behind it and not itself.
    #[cfg(all(wz_group_tokens_first, any(feature = "queryable", feature = "router")))]
    pub(super) fn goes_once<T>(&self, send: impl FnOnce() -> T) -> T {
        self.cells().set_tokens_mark(GOES_ONCE, true);
        let sent = send();
        self.cells().set_tokens_mark(GOES_ONCE, false);
        if self.cells().has_tokens_mark(TOKENS_OWED) && !self.holds_sends() {
            self.hold_sends(true);
        }
        sent
    }

    /// Nothing sent on the group waits for the session's tokens from here on.
    #[cfg(all(wz_group_tokens_first, feature = "router"))]
    fn let_sends_go(&self) {
        if self.cells().has_tokens_mark(TOKENS_FIRST | TOKENS_OWED) {
            self.cells()
                .set_tokens_mark(TOKENS_FIRST | TOKENS_OWED, false);
        }
        self.hold_sends(false);
    }

    /// Say the tokens of `tables` the group's sends wait for, all of them at once whatever pace its
    /// other declarations are told at, and let the sends go: whether they go. Those the socket had no
    /// room for are said from there on the next time, and the sends wait on. A session that `holds` none
    /// lets them go at once. The tokens are owed behind the JOINs to come as ever
    /// (`GroupNotes::say_tokens_owed`). Under the row's send place and the session's lock.
    #[cfg(wz_group_tokens_first)]
    #[cold]
    #[inline(never)]
    pub(super) fn say_tokens_first<Abi: EngineCallbacks>(
        &self,
        tables: &mut super::CoopTables<Abi>,
        holds: bool,
    ) -> bool {
        let cells = self.cells();
        if cells.set_tokens_mark(TOKENS_OWED, false) {
            if !holds {
                self.hold_sends(false);
                return true;
            }
            let behind = (cells.untold.load(Ordering::Relaxed) & TOKENS_BEHIND) >> TOKENS_BEHIND_AT;
            let begun = cells.beacons_near() > JOINS_ANSWERED + 1 && !self.facts().new_port;
            cells.say_tokens(behind.checked_sub(1).unwrap_or(if begun { 2 } else { 1 }));
        }
        let owed = cells.untold.load(Ordering::Relaxed);
        let from = (owed & WALK_PLACE).saturating_sub(1) as usize;
        let Answering { group, told, .. } = self.facts().answering;
        let group = (self.facts().face.at(), group);
        let again = super::replay::ToldAgain {
            asks: false,
            kinds: InterestKinds::TOKENS.bits(),
            #[cfg(feature = "interest-answer")]
            most: usize::MAX,
        };
        self.hold_sends(false);
        let say = || {
            super::replay::tell_group_again(tables, group, again, from, &mut |change| {
                tell_group(told, self, change, &|said| self.tells(said, Telling::Again))
            })
        };
        // A put laid meanwhile goes behind them.
        #[cfg(wz_lays_on_groups)]
        let stopped = self.steps.wake.laid.with_none_among(say);
        #[cfg(not(wz_lays_on_groups))]
        let stopped = {
            let mut say = say;
            say()
        };
        let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&self.actions.clock);
        self.steps.turn_ms.set(now_ms as u32);
        if let Some(at) = stopped {
            self.hold_sends(true);
            let owes = walk_place_past(at) | (owed & !WALK_PLACE);
            cells.untold.store(owes, Ordering::Release);
            return false;
        }
        // The walk of the other kinds they were said in the midst of begins again, without them.
        let left_out = owed & LEAVES_OUT
            | (u32::from(InterestKinds::TOKENS.bits()) << LEAVES_OUT_AT) & LEAVES_OUT;
        let all = (u32::from(u8::MAX) << LEAVES_OUT_AT) & LEAVES_OUT;
        let walk = if left_out == all {
            0
        } else {
            walk_place_past(0) | (owed & DECLARATIONS_ALONE) | left_out
        };
        let beside = owed & (NEWCOMERS | HELD | ANSWERED | TOKENS_BEHIND);
        cells.untold.store(walk | beside, Ordering::Release);
        #[cfg(wz_lays_on_groups)]
        if self.steps.wake.laid.any() {
            let _ = self.send_laid(RoomAsk::Tries);
        }
        true
    }

    /// `send`, a send of a message of the session, whose frame is left open for the messages after
    /// it where the group coalesces (`Self::coalesces`), and the session's next step owed it then.
    #[inline(always)]
    fn leaving_open<U>(&self, send: impl FnOnce() -> U) -> U {
        #[cfg(wz_tx_coalesce)]
        let leaves_open = self.coalesces();
        #[cfg(wz_tx_coalesce)]
        if leaves_open {
            self.actions.set_auto_batching(true);
        }
        let sent = send();
        // The read is woken once the message lies in the frame: one woken before finds the row's
        // send place held for as long as the send takes, and ends with the frame still owed.
        #[cfg(wz_tx_coalesce)]
        if leaves_open && self.cells().owe_drive() {
            self.arm_row();
        }
        sent
    }

    /// The form the group's session writes its Declares in and reads an unstamped one by
    /// (`SessionLinkActions::declare_form`).
    pub(super) fn declare_form(&self) -> DeclareQosExt {
        self.actions.declare_form()
    }

    /// Whether one frame of the group's link holds two messages whose texts take `text` bytes
    /// together. Not under a namespace, which each message is read back alone to be sent under
    /// (`Self::send_under`).
    fn holds_together(&self, text: usize) -> bool {
        #[cfg(feature = "routing-namespace")]
        if self.actions.egress_namespace().is_some() {
            return false;
        }
        self.actions.frame_holds(text)
    }

    /// What the session's egress rules answer of the message of `facts` the group is about to
    /// send, where the session governs its groups (`govern-multicast`): admitted where it does not,
    /// or where no rule judges what it sends (`egress::group_verdict`).
    #[cfg(feature = "access-acl-multicast")]
    pub(super) fn egress(&self, facts: &JudgedFacts<'_>) -> EgressVerdict {
        self.egress_asked(facts, EgressAsk::Admission)
    }

    /// [`Self::egress`], asked as `ask` says.
    // Judged at the clock of the group's link, the session's.
    #[cfg(feature = "access-acl-multicast")]
    fn egress_asked(&self, facts: &JudgedFacts<'_>, ask: EgressAsk) -> EgressVerdict {
        let cells = self.cells();
        match cells.egress() {
            Some(chain) => super::egress::group_verdict(
                chain,
                cells,
                facts,
                wz_runtime_core::TimeSource::now_monotonic_us(&self.actions.clock),
                ask,
            ),
            None => EgressVerdict::Admit,
        }
    }

    /// Whether the group is one of shared memory, which a query whose value lies in a buffer of
    /// shared memory is sent the descriptor of (`GroupFace::ask_shm`); a put reads its group's own
    /// mark where it is sent (`GroupTx::publish_shm`).
    #[cfg(all(feature = "transport-shm", feature = "query"))]
    pub(super) fn is_shm(&self) -> bool {
        self.facts().shm
    }

    /// Send one reply to a member's query, its `parts` lent for the call, at once: dropped and
    /// counted where the socket has no room for it, and answered as the session's
    /// `unwritable-reply` says where its own bytes cannot be written (`MulticastReplySink`). Refused
    /// to its caller, as a link's reply is, where what was written was dropped or lost with the link
    /// (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`), or where
    /// nothing could be written.
    #[cfg(feature = "queryable")]
    pub(super) fn reply(&self, parts: &ReplyParts<'_>) -> Result<(), ReplyError> {
        let sink = MulticastReplySink::new(
            StageReplies::of(self),
            self.actions.declare_form(),
            wz_session_core::policy::ErrForm::of(&self.actions.params.policy),
        );
        // The queue holds why it took none, which the answer names no closer than a link's does.
        let _ = sink.send_reply_parts(parts);
        sink.queue().1.get()
    }

    /// Send the reply `parts` with as many of those its maker sends after it
    /// (`AnswerParts::after`) as one datagram holds beside it, each of which `admits`, `most` with it, in
    /// one message offered once, and answer how many went: a socket is charged for each datagram it
    /// holds, and a member's is read no faster for an answer in many. `None`, with nothing sent, for a reply that leaves alone
    /// ([`Self::reply`]): one that is to leave at once, one no other rides with, and one its writer
    /// refuses with those.
    #[cfg(wz_replies_together)]
    #[inline(never)]
    pub(super) fn replies(
        &self,
        parts: &ReplyParts<'_>,
        most: usize,
        admits: &dyn Fn(&ReplyParts<'_>) -> bool,
    ) -> Option<Result<usize, ReplyError>> {
        use wz_session_core::lent_response::ResponseWriter;
        use wz_session_core::tx_buf::Layout;
        let wz_session_core::reply_stage::PartsKind::Reply { answer, .. } = parts.kind else {
            return None;
        };
        let after = answer.after?;
        if parts.qos.is_express() || self.judges_each() {
            return None;
        }
        #[cfg(feature = "group-key-form")]
        let list = self.names_replies_by();
        let encoded = |parts: &ReplyParts<'_>, out: &mut Layout<'_>| {
            #[cfg(feature = "group-key-form")]
            let writer = match list {
                Some(ids) => wz_session_core::multicast_tx::multicast_reply_writer(parts, ids),
                None => ResponseWriter::new(parts).ok(),
            };
            #[cfg(not(feature = "group-key-form"))]
            let writer = ResponseWriter::new(parts).ok();
            // Refused as a field past its bound is: the reply is not one the wire carries.
            writer
                .ok_or(sce_forge_runtime::codec::CodecError::LengthOutOfRange)?
                .write_wire(out)
        };
        let mut fit = Together::NONE;
        let mut rides = |parts: &ReplyParts<'_>| {
            let mut out = Layout::count();
            fit.messages < most
                && encoded(parts, &mut out).is_ok()
                && fit.takes(out.counted(), &|bytes| self.holds_together(bytes))
        };
        if !rides(parts) {
            return None;
        }
        after.each(&mut |answer| {
            reply_after(parts, answer).is_some_and(|next| admits(&next) && rides(&next))
        });
        let behind = fit.messages.checked_sub(1).filter(|behind| *behind > 0)?;
        let write = |out: &mut Layout<'_>| {
            encoded(parts, out)?;
            let mut left = behind;
            let mut wrote = Ok(());
            after.each(&mut |answer| {
                let Some(next) = reply_after(parts, answer).filter(|_| left > 0) else {
                    return false;
                };
                left = left.saturating_sub(1);
                wrote = encoded(&next, out);
                wrote.is_ok()
            });
            wrote
        };
        let sent = wz_session_core::multicast_tx::multicast_tx_reply_written(
            parts,
            || fit.bytes,
            &write,
            |message| self.send(message, RoomAsk::Tries),
        );
        match reply_offer(sent) {
            ReplyOffer::Unwritten => return None,
            ReplyOffer::Refused => self.count_reply_drop(),
            _ => {}
        }
        if sent == PushOutcome::Pushed {
            after.went(behind);
            return Some(Ok(fit.messages));
        }
        Some(Err(ReplyError::NoRoom))
    }

    /// Send the Final of the query `rid`, of `qos`, at once, as a reply is: dropped and counted where
    /// the socket has no room for it, as nothing in this build keeps it.
    #[cfg(all(feature = "queryable", not(wz_owes_answers)))]
    pub(super) fn last_reply(
        &self,
        rid: wz_session_core::wire_id::RequestId,
        qos: wz_session_core::sample::QosLevel,
    ) {
        let _ = StageReplies::of(self).enqueue_reply(MulticastReply::ResponseFinal {
            request_id: rid,
            qos,
        });
    }
}

/// A group's link as every reply is written to it through its send part: each reply offered at
/// once (`GroupTx::offer`). A member's answer (`replay::answer_member`) counts a
/// refusal nowhere, as the answer it stops is owed whole; a query's answer and a reply of the
/// group's session count it as the replies' drop (`MulticastReplyEnqueue`). A query's reply the
/// wire cannot carry is answered as the session's `unwritable-reply` says (`MulticastReplySink`).
/// Beside it, whether the last reply offered went, and why not (`GroupTx::reply`).
struct StageReplies<'t, K: ?Sized + DynSink, C: ClockSource>(
    &'t GroupTx<K, C>,
    Cell<Result<(), ReplyError>>,
    // Whether what is offered is itself what the group owes, which nothing goes before
    // (`GroupTx::send_finals`).
    #[cfg(wz_owes_answers)] bool,
);

impl<'t, K: ?Sized + DynSink, C: ClockSource> StageReplies<'t, K, C> {
    fn of(tx: &'t GroupTx<K, C>) -> Self {
        Self(
            tx,
            Cell::new(Ok(())),
            #[cfg(wz_owes_answers)]
            false,
        )
    }

    /// The door of the ends the group owes.
    #[cfg(wz_owes_answers)]
    fn ends(tx: &'t GroupTx<K, C>) -> Self {
        Self(tx, Cell::new(Ok(())), true)
    }
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static> StageReplies<'_, K, C> {
    // Out of line: the one body that encodes every kind of reply onto the group, whichever door
    // the reply comes by.
    #[inline(never)]
    fn offer(&self, reply: MulticastReply<'_>) -> ReplyOffer {
        // A governed group's egress rules judge a reply by the facts of the message it is sent
        // as, read off its parts as a link's gate of replies reads them: one they refuse is
        // written nowhere, and an offer of it again is refused the same.
        #[cfg(feature = "access-acl-multicast")]
        if self.0.judges_egress() {
            match reply.judged(|facts| self.0.egress(facts) != EgressVerdict::Refuse) {
                None => {
                    self.1.set(Err(ReplyError::Unwritable));
                    return ReplyOffer::Unwritten;
                }
                Some(false) => return ReplyOffer::Denied,
                Some(true) => {}
            }
        }
        #[cfg(feature = "group-key-form")]
        if self.0.naming().is_some() && reply.declares_keyexpr() {
            self.1.set(Ok(()));
            return ReplyOffer::Taken;
        }
        let send = |message: &OutboundMessage<'_>| {
            #[cfg(wz_owes_answers)]
            if self.2 {
                return self.0.write(message, RoomAsk::Tries);
            }
            self.0.send(message, RoomAsk::Tries)
        };
        #[cfg(feature = "group-key-form")]
        let sent = match self.0.names_replies_by() {
            Some(ids) => reply.encoded_by(ids, send),
            None => reply.encoded(send),
        };
        #[cfg(not(feature = "group-key-form"))]
        let sent = reply.encoded(send);
        self.1.set(match sent {
            Some(PushOutcome::Pushed) => Ok(()),
            None | Some(PushOutcome::Refused(_)) => Err(ReplyError::Unwritable),
            Some(_) => Err(ReplyError::NoRoom),
        });
        sent.map_or(ReplyOffer::Unwritten, reply_offer)
    }
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static> MulticastReplyEnqueue
    for StageReplies<'_, K, C>
{
    fn enqueue(&self, send: OwnedSend) {
        #[cfg(feature = "access-acl-multicast")]
        if !self.0.admits_reply(&send) {
            return;
        }
        let offered = with_send(&send, self.0.actions.declare_form(), |message| {
            self.0.offer(&message)
        });
        if offered == Some(ReplyOffer::Refused) {
            self.0.count_reply_drop();
        }
    }

    // A reply refused for want of room is counted as dropped; one its codec refuses is the
    // sink's to answer, and one the group's rules refuse is sent nowhere.
    fn enqueue_reply(&self, reply: MulticastReply<'_>) -> Enqueued {
        match self.offer(reply) {
            ReplyOffer::Taken | ReplyOffer::Denied => Enqueued::Taken,
            ReplyOffer::Refused => {
                self.0.count_reply_drop();
                Enqueued::Taken
            }
            ReplyOffer::Unwritten => Enqueued::Unwritable,
        }
    }

    // Answered by the Err in its place or told to its replier, it is no drop.
    fn count_unwritable_reply(&self) {}
}

/// The records the group's read hands out, read beside its row, whose cells say how the
/// session's rules judge the current join: nothing of a record is answered through them, as a
/// member's query is answered by the program's replies and the Final left in its row, and a
/// member's Interest through the row's send place (`GroupNotes::answer_member`), each sent with
/// the session's lock let go of.
pub(super) type GroupRecords<K, C, G, Abi> = FaceRecords<SlotRef<K, C, G, Abi>, Abi>;

#[cfg(feature = "queryable")]
impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup, Abi: EngineCallbacks>
    GroupRecords<K, C, G, Abi>
{
    /// The generation the members' queries the records read are answered under: the current
    /// join's, as the join wrote it in the group's row, of which the records are made anew.
    pub(super) fn generation(&self) -> u64 {
        self.actions.row().facts().generation
    }
}

/// Where a join of a group is given its row (`GroupFaces::join_group`), lent by the holder of the
/// group row's read slot: the place of the group's handles in the row's read column, whether they
/// are written there, and the word of that row its session holds its due in.
pub(super) struct GroupColumn<
    'a,
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: SplitGroup,
    Abi: EngineCallbacks,
> {
    place: &'a mut core::mem::MaybeUninit<GroupPump<K, C, G, Abi>>,
    written: &'a mut bool,
    row_due: core::ptr::NonNull<LinkWord>,
}

impl<'a, K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup, Abi: EngineCallbacks>
    GroupColumn<'a, K, C, G, Abi>
{
    /// The column whose group's handles lie in `place`, written while `written` holds, and whose
    /// row holds its due in `row_due`.
    ///
    /// # Safety
    ///
    /// `place` holds a written `GroupPump` exactly while `*written` is `true`.
    pub(super) unsafe fn over(
        place: &'a mut core::mem::MaybeUninit<GroupPump<K, C, G, Abi>>,
        written: &'a mut bool,
        row_due: core::ptr::NonNull<LinkWord>,
    ) -> Self {
        Self {
            place,
            written,
            row_due,
        }
    }
}

/// The place of a group's session, made once for the group and kept across its joins: the
/// transport a join writes in it and what the session core's one step body keeps between the
/// session's steps. The rest the session reads lies in the group's row, written once by each join
/// ([`RunRow`]). The read steps the dispatcher and the stage itself, as it steps a link's session;
/// the MCU image's loop over the same parts (`wz_session_mcu::group_drive::MulticastPump`) is that
/// image's. The dispatcher is the group's member table: built at the group's first session and
/// renewed for each one after (`MulticastDispatcher::renew`). The members' fragment chains are not
/// the place's: a member is a peer of the group's face, and its chains lie in the face's Router,
/// keyed by the member, staged in the session's chain buffers under the session's one bound
/// (`reassembly-router`), or in the member's own buffers in the group's row (`MemberRejoin`),
/// whichever each step is lent (`Self::step`).
struct GroupPlace<T> {
    /// The transport of the session the last join wrote in the place, opened or not; `None`
    /// while the place holds none.
    transport: Option<T>,
    step: PlaceStep,
    /// Whether the session has not stepped yet: the chains its first step is lent may still hold
    /// the messages of the members of a session before it, whose rows are this one's members'
    /// again.
    fresh: bool,
    /// Who holds the transport of the session the place holds: the read slot, from the join to its
    /// leave, and each wait that names the socket the transport receives on.
    #[cfg(wz_holds_reads)]
    held: super::direct::LinkHeld,
}

/// What a group's place keeps of a session between its steps, or, in the room of that, between two
/// sessions what the next goes on from. Apart from the transport, which a wait may hold past its session.
enum PlaceStep {
    /// No session: the numbers the frames of the next one's link are numbered from, those the last
    /// one's would have taken next, or the origin the group's endpoint states before the first.
    Left(NextNumbers),
    /// The session a join wrote in the place is not opened (`GroupPlace::open`): the stack has not
    /// said whether it joined.
    Joined,
    /// What the session core's one step body steps ([`wz_session_core::group_step::GroupStep`]): when
    /// the session's last JOIN left, its one due, held in the word of the group's row the read slot
    /// lends it, which the group's wait reads, where the walk of a datagram the transport keeps
    /// stopped, and whether its link did not open.
    Opened(SessionStep),
}

/// What a group's session reads of the group's row as it is opened, stepped and stopped, read where
/// it lies at each call, so the session keeps none of it: the member table it is stepped over, and
/// what its join wrote in the row, the parameters the transmit state holds, the join's cells (the
/// JOIN its face asks, the end, the meter it spaces what it receives on), the transmit
/// state's counters (`transport-stats`) and the keepalives its endpoint states (`link-times`).
#[derive(Clone, Copy)]
struct RunRow<'r> {
    /// The group's member table, a dispatcher whose members' gates are the type a link's are
    /// (`RxConduitWords`) in the dispatcher's own word, a cell: each member's frame is judged
    /// under the session's lock, so no two judges meet at a gate, and the links' word, an atomic
    /// where threads share the session, would add a compare-and-swap to each frame for an order
    /// nothing needs.
    table: &'r MemberPlace,
    params: &'r MulticastParams,
    cells: &'r RowCells,
    slot: ReadSlot<'r>,
    #[cfg(feature = "transport-stats")]
    stats: &'r RunStats,
    #[cfg(feature = "link-times")]
    keep_alives: Option<u32>,
    #[cfg(feature = "group-key-form")]
    list: Option<&'r GroupList>,
}

/// Run `f` on the chains a step of the group's session stages its members' messages in: `reasm`,
/// the Router of the group's face (`reassembly-router`, its policy on), or else the members' own
/// buffers in the group's row `slot`.
#[cfg(feature = "reassembly-router")]
fn with_chains<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup, Abi: EngineCallbacks, T>(
    slot: &SlotRef<K, C, G, Abi>,
    reasm: Option<&mut SessionReassembly>,
    f: impl FnOnce(&mut ChosenChains<'_, SessionReassembly, MemberRejoin>) -> T,
) -> T {
    let mut rejoin = slot.member_rejoin();
    let mut chains = match reasm {
        Some(reasm) => ChosenChains::Router(reasm),
        // SAFETY: the buffers lie in the group's row, which outlives the step, apart from the
        // place; the holder of the group's read slot alone reaches them, as it does the place.
        None => ChosenChains::Own(unsafe { rejoin.as_mut() }),
    };
    f(&mut chains)
}

/// [`with_chains`] where the members' messages rejoin in their own buffers alone.
#[cfg(not(feature = "reassembly-router"))]
fn with_chains<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup, Abi: EngineCallbacks, T>(
    slot: &SlotRef<K, C, G, Abi>,
    f: impl FnOnce(&mut MemberRejoin) -> T,
) -> T {
    let mut rejoin = slot.member_rejoin();
    // SAFETY: as the form's with a Router.
    f(unsafe { rejoin.as_mut() })
}

/// The state the session core's one step body keeps for a group's session between its steps.
type SessionStep = wz_session_core::group_step::GroupStep<LinkWord, GroupResume>;

/// A group's transport as the session core's one step body uses it.
struct StepLink<'a, T: ?Sized> {
    transport: &'a mut T,
    /// The datagrams a wait of the session's read off the socket, which the step reads first; none
    /// from where they ran out.
    #[cfg(wz_reads_on)]
    kept: Option<super::parked::KeptDatagrams<'a>>,
}

impl<'a, T: ?Sized> StepLink<'a, T> {
    /// `transport`, no datagram of it kept.
    fn of(transport: &'a mut T) -> Self {
        Self {
            transport,
            #[cfg(wz_reads_on)]
            kept: None,
        }
    }
}

impl<T: GroupTransport + ?Sized> wz_session_core::group_step::GroupLink for StepLink<'_, T> {
    fn open(&mut self) -> bool {
        self.transport.open()
    }

    fn close(&mut self) {
        self.transport.close();
    }

    fn service(&self) {
        self.transport.service();
    }

    fn carrier_up(&self) -> bool {
        self.transport.carrier_up()
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        self.transport.send_to_group(datagram);
    }

    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        #[cfg(wz_reads_on)]
        if let Some(kept) = &mut self.kept {
            if let Some((datagram, source)) = kept.lend_next() {
                f(datagram, source);
                return true;
            }
            self.kept = None;
        }
        self.transport.recv_with(f)
    }

    fn keeps_input(&self) -> bool {
        self.transport.keeps_input()
    }

    fn keep(&mut self) {
        #[cfg(wz_reads_on)]
        if let Some(kept) = &mut self.kept {
            kept.keep();
            return;
        }
        self.transport.keep();
    }

    fn await_input(
        &mut self,
        timeout_us: u64,
        since_us: u64,
        now_us: &mut dyn FnMut() -> u64,
    ) -> bool {
        self.transport.await_input(timeout_us, since_us, now_us)
    }
}

#[cfg(all(test, feature = "std", feature = "threads", feature = "app-transport"))]
std::thread_local! {
    /// What a test runs in place of each wait this thread's steps make in a group's receive
    /// (`Session::reading_a_group_run`): whether the receive holds a datagram after it.
    pub(super) static GROUP_WAIT: core::cell::RefCell<
        Option<alloc::boxed::Box<dyn FnMut() -> bool>>,
    > = const { core::cell::RefCell::new(None) };
}

/// A hold of a group's row's send place, as the read takes it for a step's own sends
/// (`direct::GroupRowHold`): the group's send part, held until the hold drops.
pub(super) trait HeldRow {
    /// The kind of sink the group's runtime hands its records to.
    type Sink: ?Sized + DynSink;
    /// The session's clock.
    type Clock: ClockSource + 'static;

    /// The group's send part the held place holds.
    fn tx(&mut self) -> Option<&GroupTx<Self::Sink, Self::Clock>>;
}

/// What a step of a group's session sends of its own (what the socket refused, the beacon, a batch
/// window's open frames ahead of the Close) as the host of the session core's one step body: the
/// group's stage, through the hold of the group's row's send place taken for the step, let go of
/// once those sends are made. Everything else the group sends leaves through the stage on the
/// thread that sends it, so the step sends nothing of its own but these, and reads no pull seam.
/// With no hold another holder has the place, or it holds no group's send part, and the step
/// sends nothing.
struct RowSends<'r, H> {
    held: Option<H>,
    /// The cells of the join, which a beacon that found the place held is asked of again.
    shared: &'r RowCells,
}

impl<H: HeldRow> RowSends<'_, H> {
    /// The group's send part, while the place is held.
    fn tx(&mut self) -> Option<&GroupTx<H::Sink, H::Clock>> {
        let tx = self.held.as_mut()?.tx()?;
        tx.drive_held();
        Some(tx)
    }
}

impl<L, H> GroupHost<L> for RowSends<'_, H>
where
    L: wz_session_core::group_step::GroupLink + ?Sized,
    H: HeldRow,
{
    // Every message of the session leaves by the row's send part (`GroupTx::join_if_awaited`).
    const JOINS_AHEAD: bool = true;

    fn join_awaited(&mut self) {
        self.shared.member_awaits_join();
    }

    #[cfg(feature = "group-key-form")]
    fn names_by_list(&mut self, by_number: bool) {
        self.shared.name_by_number(by_number);
    }

    fn joined_beside(&mut self) -> Option<bool> {
        (self.shared.join_untold() && self.shared.take_join_untold())
            .then(|| !self.shared.awaits(JOIN_AWAITED))
    }

    // A place another sender holds is reached at a later step, which is told of the JOIN again.
    fn beacon_behind(&mut self, next_join_ms: &mut u64) {
        // One due at once is made so behind its own JOIN.
        if !self.shared.beacon_unset() || *next_join_ms == 0 {
            return;
        }
        let Some(tx) = self.held.as_mut().and_then(H::tx) else {
            self.shared.tell_joined();
            return;
        };
        tx.beacon_near(next_join_ms);
        #[cfg(wz_group_beside)]
        {
            let mut kept = tx.steps.dues.get();
            kept.next.join_ms = *next_join_ms;
            tx.steps.dues.set(kept);
        }
    }

    #[cfg(feature = "liveliness")]
    fn heeds_tokens(&mut self) -> Option<bool> {
        let heeds = &self.shared.heeds;
        if heeds.load(Ordering::Relaxed) & (HEEDS | HEEDS_HELD) == 0 {
            return None;
        }
        Some(heeds.fetch_and(!(HEEDS | HEEDS_HELD), Ordering::Relaxed) & HEEDS_HELD != 0)
    }

    // A row's place the step could not reach is another sender's: the beacon waits for a step that
    // reaches it.
    fn offer_held<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        _link: &mut L,
        _stats: &R,
    ) -> bool {
        self.tx().is_none()
    }

    // The beacon is the JOIN the send part sends ahead of an answer, offered by the same body: a
    // batch window's open frames are handed to the link first, so it advertises their numbers as
    // well. One the socket has no room for at this beacon waits for the next. The KeepAlive is the
    // link's own, its tick judged by what left on it. A place the step could not reach is another
    // sender's: the beacon is asked again, and that sender's send is speech in the tick, which ends
    // at a step that reaches it.
    fn write_own<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        _link: &mut L,
        sends: OwnSends<'_>,
        _stats: &R,
    ) -> bool {
        let join = sends.join.is_some();
        if let Some(tx) = self.tx() {
            // The step's own is no JOIN left beside it (`Self::joined_beside`).
            if join {
                tx.cells().take_awaits(JOIN_ASKED);
            }
            tx.own_sends(join, sends.end_tick);
            if join || tx.cells().beacon_unset() {
                tx.beacon_near(sends.next_join_ms);
            }
            return true;
        }
        if join {
            self.shared.ask_join();
        }
        false
    }

    // What a sender beside the steps sent meanwhile is not sent again. A JOIN owed at once is owed
    // whatever it sent: a member met since heard none.
    #[cfg(wz_group_beside)]
    fn dues_beside(&mut self, dues: OwnDues) -> OwnDues {
        let Some(tx) = self.held.as_mut().and_then(H::tx) else {
            return dues;
        };
        let kept = tx.steps.dues.get().next;
        OwnDues {
            join_ms: match dues.join_ms {
                0 => 0,
                // One that left beside brought the next forward.
                _ if tx.cells().beacons_near() != 0 && kept.join_ms != 0 => kept.join_ms,
                join_ms => join_ms.max(kept.join_ms),
            },
            alive_ms: dues.alive_ms.max(kept.alive_ms),
        }
    }

    fn let_go_ms(&mut self, dues_ms: u64) -> u64 {
        let tx = self.held.as_mut().and_then(H::tx);
        let kept_ms = tx.and_then(|tx| tx.steps.let_go.at_ms());
        kept_ms.map_or(dues_ms, |kept_ms| dues_ms.max(kept_ms))
    }

    fn dues_stand(&mut self, dues: OwnDues, interval_ms: Option<u64>, let_go_ms: Option<u64>) {
        let Some(tx) = self.held.as_mut().and_then(H::tx) else {
            return;
        };
        if let Some(let_go_ms) = let_go_ms {
            tx.goes_on(let_go_ms);
        }
        #[cfg(wz_group_beside)]
        tx.steps.dues.set(KeptDues {
            next: dues,
            interval_ms: interval_ms.unwrap_or_else(|| tx.steps.dues.get().interval_ms),
        });
        #[cfg(not(wz_group_beside))]
        let _ = (dues, interval_ms);
    }

    // The Close is the link's last send, behind what it and a batch window's open frames hold.
    fn end_link<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        _link: &mut L,
        close: Option<&[u8]>,
        _stats: &R,
    ) {
        if let Some(tx) = self.tx() {
            tx.actions.end_behind(close);
            tx.steps.let_go.set(u64::MAX);
            #[cfg(wz_group_beside)]
            tx.steps.dues.set(KeptDues::LEFT);
        }
    }

    fn sent(&mut self) {
        self.held = None;
    }
}

impl<T> GroupPlace<T> {
    /// A place that holds no session yet, whose first sends from the numbers `from`.
    const fn empty(from: NextNumbers) -> Self {
        Self {
            transport: None,
            step: PlaceStep::Left(from),
            fresh: false,
            #[cfg(wz_holds_reads)]
            held: super::direct::LinkHeld::new(),
        }
    }

    /// The transport of the session the place holds, opened or not; `None` while it holds none.
    fn transport(&self) -> Option<&T> {
        self.transport.as_ref()
    }

    /// What the session keeps between its steps; `None` while the place holds none opened.
    fn step_of(&self) -> Option<&SessionStep> {
        match &self.step {
            PlaceStep::Opened(step) => Some(step),
            PlaceStep::Left(_) | PlaceStep::Joined => None,
        }
    }

    /// [`Self::step_of`], to change.
    fn step_mut(&mut self) -> Option<&mut SessionStep> {
        match &mut self.step {
            PlaceStep::Opened(step) => Some(step),
            PlaceStep::Left(_) | PlaceStep::Joined => None,
        }
    }

    /// The numbers the next session's link goes on from; `None` while the place holds a session.
    fn left(&self) -> Option<&NextNumbers> {
        match &self.step {
            PlaceStep::Left(numbers) => Some(numbers),
            PlaceStep::Joined | PlaceStep::Opened(_) => None,
        }
    }

    /// Whether the place holds a session opened: from its open to the next leave.
    fn holds(&self) -> bool {
        self.step_of().is_some()
    }

    /// Whether the session's last step read to its bound; `false` while the place holds none.
    fn read_to_bound(&self) -> bool {
        self.step_of().is_some_and(SessionStep::read_to_bound)
    }

    /// Whether a join may write its session in the place ([`Self::join`]): not while it holds a
    /// session, opened or not, which no join writes over (the session a join again takes the
    /// place of was let go of as its end was read, `GroupPump::let_go`), nor while `cells`, the
    /// group's row's, hold an end not read yet, which a join's renewed cells would write over
    /// (`GroupFace::take_end`).
    fn vacant(&self, cells: &RowCells) -> bool {
        self.transport.is_none() && !cells.end.written()
    }

    /// Write a join's session in the place, which holds none ([`Self::vacant`]): its `transport`,
    /// unopened. What else it runs with its join wrote in the group's row, where each open, step
    /// and stop reads it ([`RunRow`]). It is opened where it lies (`Self::open`).
    fn join(&mut self, transport: T) {
        self.transport = Some(transport);
        self.step = PlaceStep::Joined;
        self.fresh = true;
        #[cfg(wz_holds_reads)]
        self.held.place();
    }

    /// Let go of the session the place at `at` holds, and keep the place: its transport goes with it,
    /// or, while waits hold the socket the transport receives on, with the last of them
    /// ([`Self::let_go_wait`]), whose the transport is until then. The next session's frames are numbered
    /// from `next` on; nothing where the place holds no session.
    ///
    /// # Safety
    ///
    /// `at` lies in the group's row, no reference to what it holds is live, and the caller holds the
    /// group's read slot, the place's one user beside the waits.
    unsafe fn let_go(at: core::ptr::NonNull<Self>, next: NextNumbers) {
        let at = at.as_ptr();
        #[cfg(wz_holds_reads)]
        {
            // SAFETY: the caller's; the word is an atomic, which every holder reaches.
            let held = unsafe { &(*at).held };
            if held.parts_went() {
                return;
            }
            // SAFETY: the caller's; the last wait reaches the transport and the word alone.
            unsafe { *core::ptr::addr_of_mut!((*at).step) = PlaceStep::Left(next) };
            if held.end() {
                // SAFETY: no wait holds the transport, nor takes a hold of it from here on.
                unsafe { Self::drop_transport(at) };
            }
        }
        #[cfg(not(wz_holds_reads))]
        // SAFETY: the caller's.
        unsafe {
            if (*at).transport.take().is_some() {
                (*at).step = PlaceStep::Left(next);
            }
        }
    }

    /// [`Self::let_go`] of a place no other holds.
    #[cfg(test)]
    fn leave(&mut self, next: NextNumbers) {
        // SAFETY: the place is borrowed alone, and no wait names what it holds.
        unsafe { Self::let_go(core::ptr::NonNull::from(self), next) };
    }

    /// Hold the transport of the session the place at `at` holds for a wait that names the socket it
    /// receives on: `false` once the session was let go of, and past the most waits the word counts.
    ///
    /// # Safety
    ///
    /// `at` lies in the group's row, which stands until the wait let go of it.
    #[cfg(wz_holds_reads)]
    unsafe fn hold_for_wait(at: core::ptr::NonNull<Self>) -> bool {
        // SAFETY: the caller's; the word is an atomic, which every holder reaches.
        unsafe { &(*at.as_ptr()).held }.hold()
    }

    /// Let go of a hold [`Self::hold_for_wait`] gave: whether it was the last of a session let go of,
    /// whose transport went with it, so the group may be joined again.
    ///
    /// # Safety
    ///
    /// As [`Self::hold_for_wait`]'s, with a hold it gave, let go of once.
    #[cfg(wz_holds_reads)]
    unsafe fn let_go_wait(at: core::ptr::NonNull<Self>) -> bool {
        let at = at.as_ptr();
        // SAFETY: as above.
        let last = unsafe { &(*at).held }.let_go();
        if last {
            // SAFETY: the read slot let go of the session, and this was the last wait to hold it.
            unsafe { Self::drop_transport(at) };
        }
        last
    }

    /// Drop the transport of the session the place at `at` held, whose last holder the caller is, and
    /// free the place for the next join.
    ///
    /// # Safety
    ///
    /// `at` lies in the group's row and the caller was the last to hold the transport.
    #[cfg(wz_holds_reads)]
    unsafe fn drop_transport(at: *mut Self) {
        // SAFETY: the caller's: nothing else reaches the transport until the word below says the place
        // is free, and it is written after. The handle on the link's actions it holds counts nothing and
        // reads nothing as it drops, so the link may have gone before.
        unsafe {
            *core::ptr::addr_of_mut!((*at).transport) = None;
            (*at).held.free();
        }
    }
}

impl<K: ?Sized + DynSink, C: ClockSource, R: GroupReceive + 'static>
    GroupPlace<GroupSide<K, C, R>>
{
    /// Whether the link of the session the place holds carries what is sent on it ([`carries`]).
    fn carries(&self) -> bool {
        self.transport()
            .is_some_and(|transport| carries::<C, K>(&transport.actions))
    }

    /// The receive half of the transport of the session the place holds, which the group's read
    /// slot waits in before a step (`GroupPump::await_input`); `None` while it holds none.
    fn receive(&self) -> Option<&(dyn GroupReceive + 'static)> {
        self.step_of()?;
        self.transport()
            .map(|transport| &transport.rx as &(dyn GroupReceive + 'static))
    }

    /// [`Self::receive`], to wait in.
    fn receive_mut(&mut self) -> Option<&mut (dyn GroupReceive + 'static)> {
        self.step_of()?;
        (self.transport.as_mut())
            .map(|transport| &mut transport.rx as &mut (dyn GroupReceive + 'static))
    }

    /// Where a program's answer stands for the session the place holds unopened
    /// (`GroupReceive::opening`): `None` where it holds none, or one opened.
    #[cfg(feature = "app-transport")]
    fn opening(&self) -> Option<GroupOpen> {
        if self.holds() {
            return None;
        }
        self.transport().map(|transport| transport.rx.opening())
    }
}

impl<T: GroupTransport> GroupPlace<T> {
    /// Open the session the last join wrote in the place, where it lies, its due held in the word
    /// `due` lends (`None` keeps a word of its own): the dispatcher, the member table of `run`,
    /// comes up where it lies, built at the group's first session and renewed for each after,
    /// under the config the parameters of `run` make, and opens the transport as its link, and its
    /// first JOIN is owed at once, at whatever reading of the clock its first step is made at. What
    /// its members send is read under `namespace`, the session's own (`routing-namespace`). A
    /// transport that does not open is reported by the first step. Nothing where the place holds
    /// no session unopened.
    fn open(
        &mut self,
        due: Option<DueLend<LinkWord>>,
        run: RunRow<'_>,
        #[cfg(feature = "routing-namespace")] namespace: Option<&Namespace>,
    ) {
        let (Some(transport), step @ PlaceStep::Joined) = (self.transport.as_mut(), &mut self.step)
        else {
            return;
        };
        // SAFETY: a session is opened under the session's lock with no step of the group under
        // way, so no handle of the table and no reader's reference to it is live.
        let mut prepared = unsafe {
            run.table
                .prepare(MulticastConfig::of_group(run.params, true))
        };
        // SAFETY: as above, under the session's lock, and nothing is handed out while the session is
        // opened.
        let dispatcher = prepared.exclusive(unsafe { Hold::assume() });
        // Each session of the group is told it anew: the table lets go of the last one's.
        #[cfg(feature = "routing-namespace")]
        if let Some(namespace) = namespace {
            dispatcher.set_namespace(namespace.clone());
        }
        #[cfg(feature = "group-key-form")]
        dispatcher.set_key_list(run.list.cloned());
        *step = PlaceStep::Opened(SessionStep::opened(
            dispatcher,
            &mut StepLink::of(transport),
            due,
        ));
        #[cfg(feature = "link-times")]
        if let PlaceStep::Opened(step) = step {
            step.state_keep_alives(run.keep_alives);
        }
    }

    /// Begin the walk of a step of the session the place holds at `now_us`, the read's reading of
    /// `clock`, the session's clock and epoch, its reads one run up to `deadline_us`, `most`
    /// datagrams after each wait (`GroupStep::waits_until`), and its members' chains staged in
    /// `chains`, the Router of the group's face or the members' own buffers: a JOIN the face asked
    /// is made due, and with no `most` the step stops the session and reads nothing
    /// (`GroupStep::begin`), as a leave of the group has it do. What the session reads of the
    /// group's row is `run`'s. The step's reading in the session's milliseconds, which its walk is made at; `None`, with nothing to
    /// walk, where the place holds no session, or where its member table is gone, the session
    /// stopped then and its end left in the join's cells.
    ///
    /// The chains are the group's across its joins, and a member's chains are keyed by its
    /// row in the dispatcher, which the next session gives again: a session's first step ends
    /// every chain a session before it left, and a session's end ends its own
    /// ([`Self::walk_ends`]). Each step bounds a message by the group's
    /// `transport/link/rx/max_message_size`, as a link's receive bounds it at each fragment.
    fn walk_begins<C: ClockSource + 'static, X>(
        &mut self,
        clock: GroupClock<'_, C>,
        most: Option<core::num::NonZeroUsize>,
        now_us: u64,
        deadline_us: u64,
        chains: &mut X,
        run: RunRow<'_>,
    ) -> Option<u64>
    where
        X: GroupChains<MADE_MEMBERS, crate::PeerGrowth, MemberColumns, Resume = GroupResume>,
    {
        let Self {
            transport,
            step,
            fresh,
            ..
        } = self;
        let (Some(transport), PlaceStep::Opened(step)) = (transport.as_mut(), step) else {
            return None;
        };
        // SAFETY: the handle is let go of at once, and the walk is begun under the session's lock,
        // which every reader of the member table reads it under.
        if unsafe { run.table.handle() }.is_none() {
            run.cells.end.write(run.slot);
            return None;
        }
        if core::mem::take(fresh) {
            chains.let_go_every();
        }
        chains.bound_messages(run.params.link_rx.max_message_size);
        // Asked until it leaves (`GroupTx::join_at_once`), but for the time the socket has no room for
        // it: a message sent before the step's own sends takes it ahead.
        if run.cells.awaits(JOIN_ASKED) && !run.cells.waits_for_room() {
            step.ask_join();
        }
        let now_ms = clock.ms_at(now_us);
        step.reading(
            now_ms,
            most.unwrap_or(core::num::NonZeroUsize::MIN),
            &StepLink::of(transport),
            most.is_none(),
        );
        step.waits_until(now_us, deadline_us);
        Some(now_ms)
    }

    /// The walk of the reads of the step [`Self::walk_begins`] began at `now_ms`, into `hand`,
    /// made once for the walk (`wz_session_core::group_step::StepReads`): over the member table,
    /// the session's transport, `host`, which what the step sends of its own leaves through
    /// ([`RowSends`], told once those sends are made, before anything the step reads is handed
    /// out), the members' chains in `chains`, the group's counters and `clock`, which a run of
    /// waits reads, as a link's walk walks its receive (`FaceRead::walk`), those `kept` holds first.
    /// The datagrams it read; `None`, with nothing walked, where the place holds no session or its
    /// member table is gone.
    fn walk<C: ClockSource + 'static, X, H, E>(
        &mut self,
        (clock, now_ms): (GroupClock<'_, C>, u64),
        host: &mut H,
        chains: &mut X,
        run: RunRow<'_>,
        #[cfg(wz_reads_on)] kept: Option<super::parked::KeptDatagrams<'_>>,
        hand: &mut E,
    ) -> Option<usize>
    where
        X: GroupChains<MADE_MEMBERS, crate::PeerGrowth, MemberColumns, Resume = GroupResume>,
        H: for<'l> GroupHost<StepLink<'l, T>>,
        E: EventSink,
    {
        let (Some(transport), PlaceStep::Opened(step)) = (self.transport.as_mut(), &mut self.step)
        else {
            return None;
        };
        // SAFETY: every reader of the member table reads it under the session's lock, which the
        // hand the reads are walked into takes as it is asked to hold (`DirectSink::hold`).
        let mut dispatcher = unsafe { run.table.handle() }?;
        // The stage's counters are the group's: its sends are counted there by its walk, and what
        // the session receives and beacons is counted there too.
        #[cfg(feature = "transport-stats")]
        let stats = run.stats;
        #[cfg(not(feature = "transport-stats"))]
        let stats = &();
        // The low 32 bits of the microsecond clock: the meter reads spans modulo 2^32, which the
        // session's epoch, one offset for every reading, does not move.
        #[cfg(feature = "resource-snapshot")]
        let tapped = wz_session_core::multicast_stats::IntervalTap::new(
            stats,
            Some(run.cells.meter()),
            || wz_runtime_core::TimeSource::now_monotonic_us(clock.epoch) as u32,
        );
        #[cfg(feature = "resource-snapshot")]
        let stats = &tapped;
        let mut link = StepLink::of(transport);
        #[cfg(wz_reads_on)]
        {
            link.kept = kept;
        }
        let mut parts = StepParts {
            table: &mut dispatcher,
            link: &mut link,
            host,
            chains,
        };
        let mut read =
            FaceRead::over(step.reads(run.params, &mut parts, stats, Some(clock.step_clock())));
        read.walk(ReadInput::Due, now_ms, hand);
        Some(read.taken())
    }

    /// End the walk of the step [`Self::walk_begins`] began, its reads made: where the session
    /// ended at it, every chain it left ends in `chains`, which gives their buffers back to the
    /// session's chains at once, and its end is left in the join's cells for the face to read.
    /// Whether the session ended.
    fn walk_ends<X>(&mut self, chains: &mut X, run: RunRow<'_>) -> bool
    where
        X: GroupChains<MADE_MEMBERS, crate::PeerGrowth, MemberColumns, Resume = GroupResume>,
    {
        if self.step_of().and_then(SessionStep::ended).is_none() {
            return false;
        }
        chains.let_go_every();
        run.cells.end.write(run.slot);
        true
    }

    /// One step of the session the place holds, its reads walked into `hand` by one walk over
    /// one making of its reads, begun and ended as the row's read begins and ends it
    /// ([`Self::walk_begins`], [`Self::walk_ends`]): what the tests of the place step it by.
    /// Whether the session ended, and the datagrams the walk read.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    fn step<C: ClockSource + 'static, X, H, E>(
        &mut self,
        clock: GroupClock<'_, C>,
        most: Option<core::num::NonZeroUsize>,
        now_us: u64,
        deadline_us: u64,
        host: &mut H,
        chains: &mut X,
        hand: &mut E,
        run: RunRow<'_>,
    ) -> (bool, usize)
    where
        X: GroupChains<MADE_MEMBERS, crate::PeerGrowth, MemberColumns, Resume = GroupResume>,
        H: for<'l> GroupHost<StepLink<'l, T>>,
        E: EventSink,
    {
        let Some(now_ms) = self.walk_begins(clock, most, now_us, deadline_us, chains, run) else {
            return (true, 0);
        };
        let units = self
            .walk(
                (clock, now_ms),
                host,
                chains,
                run,
                #[cfg(wz_reads_on)]
                None,
                hand,
            )
            .unwrap_or(0);
        (self.walk_ends(chains, run), units)
    }
}

/// What a group's read notes each event of the group's session against before it is handed out,
/// as only a group's events ask: the asks of its members, and its members.
pub(super) struct GroupNotes<
    K: ?Sized + DynSink,
    C: ClockSource,
    G: SplitGroup,
    Abi: EngineCallbacks,
> {
    /// The group's row, whose cells hold the mark of input the socket may still hold, the JOIN
    /// ask, the stop and the answer owed a member, whose member table holds the members, whose
    /// send place a member's answer is written under, and whose join says how the group answers.
    slot: SlotRef<K, C, G, Abi>,
}

impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup, Abi: EngineCallbacks>
    GroupNotes<K, C, G, Abi>
{
    /// The notes of the group whose row `slot` is a handle on.
    pub(super) fn of(slot: SlotRef<K, C, G, Abi>) -> Self {
        Self { slot }
    }

    /// Keep `end`, the Final of a Request the group's read refused, among the ends the group owes, with
    /// no lock and no wait: whether there was a place for it. One there was none for is dropped and
    /// counted as the group's congestion drops a reply.
    #[cfg(wz_owes_answers)]
    pub(super) fn owes_end(&self, end: &wz_session_core::query_plane::UnsentFinal) -> bool {
        let row = self.slot.row();
        let kept = row.finals.keep(end);
        if !kept {
            row.cells().count_reply_drop();
        }
        kept
    }
}

impl<
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupNotes<K, C, G, Abi>
{
    /// The cells of the group's current join, which its row holds.
    fn cells(&self) -> &RowCells {
        self.slot.row().cells()
    }

    /// That the row's read slot is held while the notes are.
    fn read_slot(&self) -> ReadSlot<'_> {
        // SAFETY: the notes are the pump's, which the slot holds, and those of the records its step
        // hands, which lie beside it (`Self::of`).
        unsafe { ReadSlot::held() }
    }

    /// Note `event` against the group's members (`RowCells::note_members`).
    pub(super) fn note(&self, event: &IterationEvent<'_, '_>) {
        self.cells().note_members(event, self.read_slot());
    }

    /// Hold the change `event` makes of the group's members untold for the session's watchers of
    /// its faces, through `reports`, in the member's row of the member table of the group whose
    /// face is at place `at`: an
    /// arrival in the row the member was admitted to, found by the address it sends from, and a
    /// departure in the row of the address it left, whose told column the table keeps
    /// (`MulticastPeerLost::row`). Under the session's lock.
    #[cfg(feature = "connectivity")]
    pub(super) fn tell_member(
        &self,
        event: &IterationEvent<'_, '_>,
        reports: &impl FaceReports,
        at: usize,
    ) {
        // SAFETY: under the session's lock, which the read that steps the group's session holds
        // whenever it changes the table's rows; the hand-out of an event holds the table shared,
        // and this writes nothing but the cells of its rows' told columns.
        let Some(table) = (unsafe { self.slot.members().read() }) else {
            return;
        };
        match event {
            IterationEvent::MulticastPeerArrived(arrived) => {
                if let Some((row, changes)) = table
                    .row_of(arrived.addr)
                    .and_then(|row| Some((row, table.told_at(row)?)))
                {
                    changes.came(
                        *arrived,
                        reports,
                        super::told::RowAt::Member(at, row).seat(),
                    );
                }
            }
            IterationEvent::MulticastPeerLost(lost) => {
                let row = usize::from(lost.row);
                if let Some(changes) = table.told_at(row) {
                    changes.went(reports, super::told::RowAt::Member(at, row).seat());
                }
            }
            _ => {}
        }
    }

    /// How many nodes stand in the group and owe a get, `over` saying of a node, by its tag and its id,
    /// that it owes the get nothing there: each once however many addresses it stands at, as it says
    /// one Final (`SessionTables::end_left`). Under the session's lock.
    #[cfg(feature = "query")]
    #[cold]
    pub(super) fn nodes_owing(&self, over: &dyn Fn(u64, &[u8]) -> bool) -> usize {
        let Some(table) = self.member_table() else {
            return 0;
        };
        let owes = |row: usize| {
            let node = table.member_at(row)?;
            let tag = table.node_tag(row)?;
            let first = (0..row).all(|at| table.node_tag(at) != Some(tag));
            (first && !over(tag, node.zid.as_slice_apart())).then_some(())
        };
        (0..table.rows()).filter_map(owes).count()
    }

    /// The tag of the node `event` tells of that owes no Final asked of it before: it left, standing at
    /// no other address, or is in another life, which was asked nothing. One that may have gone on
    /// instead owes them. Under the session's lock.
    #[cfg(feature = "query")]
    pub(super) fn owes_no_more(&self, event: &IterationEvent<'_, '_>) -> Option<u64> {
        match event {
            IterationEvent::MulticastPeerLost(lost) => {
                (lost.node != 0).then_some(u64::from(lost.node))
            }
            IterationEvent::MulticastNodeDuties(of) => {
                let ends = of.duties.has(wz_session_core::member_duty::Duty::EndLife);
                self.node_tagged(of.sender).filter(|_| ends)
            }
            _ => None,
        }
    }

    /// The node `event` tells of that came to be a member, or whose life is, or may be, another from here on:
    /// what it declares from then on was asked of it by nothing asked before. Under the session's lock.
    #[cfg(wz_members_told)]
    pub(super) fn node_anew(&self, event: &IterationEvent<'_, '_>) -> Option<u64> {
        match event {
            IterationEvent::MulticastPeerArrived(arrived) => self.tag_at(arrived.addr),
            IterationEvent::MulticastNodeDuties(of) => {
                super::direct::another_life(of).map(|_| of.sender)
            }
            _ => None,
        }
    }

    /// That node came as the last of the `nodes` the session came to reach. Under the session's lock.
    #[cfg(wz_members_told)]
    pub(super) fn meets(&self, sender: u64, nodes: u32) {
        if let Some(table) = self.member_table() {
            table.meets(sender, nodes);
        }
    }

    /// The tag of the node `event` tells of that comes again, and whether it may have gone on in the life
    /// it had: one met at an address, where it opened its transport anew if it stood at another, and one
    /// whose life is, or may be, another. Such a node drops what it is sent until it hears a JOIN, so what
    /// it still owes is asked of it once more where it may be. Under the session's lock.
    #[cfg(feature = "query")]
    pub(super) fn came_anew(&self, event: &IterationEvent<'_, '_>) -> Option<(u64, bool)> {
        match event {
            IterationEvent::MulticastPeerArrived(arrived) => {
                let table = self.member_table()?;
                Some((table.node_tag(table.row_of(arrived.addr)?)?, true))
            }
            IterationEvent::MulticastNodeDuties(of) => {
                let may_go_on = super::direct::another_life(of)?;
                Some((self.node_tagged(of.sender)?, may_go_on))
            }
            _ => None,
        }
    }

    /// The tag a get's debt is kept by of the node whose records are handed under the tag `sender`, where it
    /// stands (`MulticastDispatcher::node_tag`). Under the session's lock.
    #[cfg(feature = "query")]
    pub(super) fn node_tagged(&self, sender: u64) -> Option<u64> {
        self.member_table()?.node_tagged(sender)
    }

    /// The tag of the member that sends from `addr`. Under the session's lock.
    #[cfg(any(feature = "interest-answer", wz_members_told))]
    pub(super) fn tag_at(&self, addr: core::net::SocketAddr) -> Option<u64> {
        let table = self.member_table()?;
        Some(table.sender_at(table.row_of(addr)?))
    }

    /// Whether the group is owed a JOIN for a member met at once, which the caller sends
    /// (`MulticastDispatcher::take_owed_join`). One owed later is marked, so what the session says
    /// before it takes it ahead (`GroupTx::join_if_awaited`). Under the session's lock.
    pub(super) fn take_owed_join(&self) -> bool {
        let Some(table) = self.member_table() else {
            return false;
        };
        let _ = self.awaits_join();
        table.take_owed_join()
    }

    /// Whether a member met is still to hear a JOIN of this session, and drops all else it sends.
    /// Under the session's lock.
    pub(super) fn awaits_join(&self) -> bool {
        if self
            .member_table()
            .is_some_and(MemberTable::tells_owed_join)
        {
            self.cells().member_awaits_join();
        }
        self.cells().awaits(JOIN_AWAITED)
    }

    /// Owe `what` behind that JOIN ([`AWAITS_ASKS`], [`AWAITS_OWN_ASK`], [`AWAITS_TELLING`]).
    #[cfg(any(wz_read_leaves, feature = "interest-answer", feature = "liveliness"))]
    pub(super) fn await_join(&self, what: u8) {
        self.cells().await_join(what);
    }

    /// A member that owes a liveliness get its answer came again: it is asked for it once more behind the
    /// JOIN it is owed, or at once where it is owed none. Under the session's lock.
    #[cfg(feature = "liveliness-get")]
    #[cold]
    pub(super) fn ask_gets_again(&self) {
        let _ = self.awaits_join();
        self.keep_gets_again();
        // As in `Self::owe_newcomer`, another thread's send may have taken that JOIN ahead meanwhile.
        if !self.cells().awaits(JOIN_AWAITED) && self.cells().gets_fall_due() {
            self.await_join(JOIN_LEFT);
        }
    }

    /// Ask the gets once more behind the next JOIN, whichever it is.
    #[cfg(feature = "liveliness-get")]
    pub(super) fn keep_gets_again(&self) {
        (self.cells().heeds).fetch_or(GETS_AGAIN, Ordering::SeqCst);
    }

    /// Whether gets are to be asked once more now, taken. Under the row's send place.
    #[cfg(feature = "liveliness-get")]
    pub(super) fn takes_gets_due(&self) -> bool {
        let marks = &self.cells().heeds;
        marks.load(Ordering::SeqCst) & GETS_DUE != 0
            && marks.fetch_and(!GETS_DUE, Ordering::SeqCst) & GETS_DUE != 0
    }

    /// Whether what waited for a JOIN may go, one having left ([`Self::take_awaited`]).
    pub(super) fn joined(&self) -> bool {
        self.cells().awaits(JOIN_LEFT)
    }

    /// What waited for a JOIN that left, taken, but for Interests that wait for others yet
    /// ([`Self::keep_asked`]) or for the end of the round under way: 0 where none left. Under the row's
    /// send place.
    #[cfg(any(wz_read_leaves, feature = "interest-answer", feature = "liveliness"))]
    pub(super) fn take_awaited(&self, tx: &GroupTx<K, C>) -> u8 {
        if !self.joined() {
            return 0;
        }
        #[cfg(feature = "interest-answer")]
        let waits = self.answering() || !tx.answers_due(self.answers_apart_ms(tx));
        // A build that answers no Interest keeps none for others to join.
        #[cfg(not(feature = "interest-answer"))]
        let waits = {
            let _ = tx;
            false
        };
        let kept = if waits { AWAITS_ASKS } else { 0 };
        self.cells().take_awaits(JOIN_LEFT | BEHIND_JOIN & !kept)
    }

    /// The member met, or in a life of its own again, tagged `sender`, hears this session from the JOIN it is owed on, and so none of what
    /// the session declared before: what stands of it is told behind that JOIN, but for what the member
    /// asks for meanwhile (`Self::note_asked`). A member owed no JOIN heard the one this session
    /// opened with, ahead of all it said.
    ///
    /// The tokens are told a member that names its group's keys by the session's list alone, as one
    /// that holds it asks for none: any other asks for those its liveliness subscribers want, and a
    /// subscriber without history is to hear of no token that stood before it. Nothing on a group no
    /// Interest is answered on (`Self::answers_interests`). Under the session's lock.
    // Out of line: an arrival is never a record's path.
    #[cfg(feature = "interest-answer")]
    #[cold]
    #[inline(never)]
    pub(super) fn owe_newcomer(&self, sender: u64) {
        if !self.answers_interests() || !self.awaits_join() {
            return;
        }
        let Some((table, row)) = self
            .member_table()
            .and_then(|table| Some((table, table.row_tagged(sender)?)))
        else {
            return;
        };
        let told = self.slot.row().facts().answering.told;
        let mut kinds = InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES;
        if told.declares_keyexprs() {
            kinds = kinds | InterestKinds::KEYEXPRS;
        }
        #[cfg(feature = "group-key-form")]
        if table.shares_list(row) {
            kinds = kinds | InterestKinds::TOKENS;
        }
        table.owe_kinds(row, kinds.bits());
        self.await_join(AWAITS_TELLING);
        // Another thread's send may have taken that JOIN ahead meanwhile, with nothing behind it.
        if !self.cells().awaits(JOIN_AWAITED) {
            self.await_join(JOIN_LEFT);
        }
    }

    /// No row could keep the Interest of the member tagged `sender` in `kinds` until the JOIN the member
    /// is owed: what stands of them is told it behind that JOIN instead, answering no Interest, so a get
    /// of it, which hears its own answer alone, ends at its deadline. Under the row's send place and the
    /// session's lock.
    #[cfg(feature = "interest-answer")]
    pub(super) fn owe_unkept(&self, sender: u64, kinds: u8) {
        if let Some((row, table)) = self.member_met(sender) {
            table.owe_kinds(row, kinds);
            self.await_join(AWAITS_TELLING);
        }
    }

    /// The member whose records are handed under the tag `sender` asks for `kinds` of the session's
    /// declarations on every key (`InterestKinds::bits`): its answer tells it those, so they are told
    /// it no other way (`Self::owe_newcomer`). Under the session's lock.
    #[cfg(feature = "interest-answer")]
    pub(super) fn note_asked(&self, sender: u64, kinds: u8) {
        let Some((row, table)) = self.member_met(sender) else {
            return;
        };
        table.another_asks(row);
        table.owe_kinds_no_more(row, kinds);
        let owed = self.cells().untold.load(Ordering::Relaxed);
        if owed & (NEWCOMERS | WALK_PLACE) == NEWCOMERS {
            self.owe_newcomers();
        }
    }

    /// Owe the members met since the last such walk what stands of the declarations each did not ask
    /// for, by one walk behind the one under way: begun by the row's walk once they had time to ask
    /// (`MulticastDispatcher::take_owed_kinds`), on whose tick the row is due. Until it begins, it is
    /// marked where the members know the ids of the keys ([`KEYS_KNOWN`]). Under the session's lock.
    #[cfg(feature = "interest-answer")]
    pub(super) fn owe_newcomers(&self) {
        let kinds = self.member_table().map_or(0, MemberTable::owed_kinds);
        let known = if kinds & InterestKinds::KEYEXPRS.bits() == 0 {
            KEYS_KNOWN
        } else {
            0
        };
        let untold = &self.cells().untold;
        let owed = untold.load(Ordering::Relaxed);
        let owes = if owed & WALK_PLACE == 0 {
            NEWCOMERS | known | (owed & (HELD | ANSWERED | TOKENS_BEHIND))
        } else {
            owed | NEWCOMERS
        };
        untold.store(owes, Ordering::Release);
    }

    /// The members heard nothing of this session for a while, and may hear it from another address
    /// from its next JOIN on: its tokens are said behind that one and the one after
    /// (`RowCells::say_tokens`). Nothing on a group whose dialect answers no Interest. Under the session's
    /// lock.
    #[cfg(feature = "liveliness")]
    pub(super) fn owe_tokens(&self) {
        if self.answers_interests() {
            self.cells().owe_tokens_behind(2);
        }
    }

    /// A JOIN left: the tokens owed behind it are said, those the session holds now
    /// ([`TOKENS_BEHIND`]). The last time waits for one some time after the time before: one that
    /// answers a member leaves within a moment of the last, and one stretch of lost datagrams would
    /// take both. Under the row's send place and the session's lock.
    #[cfg(feature = "liveliness")]
    pub(super) fn say_tokens_owed(&self, tx: &GroupTx<K, C>) {
        let owed = self.cells().untold.load(Ordering::Relaxed);
        let walks = owed & WALK_PLACE != 0;
        match ((owed & TOKENS_BEHIND) >> TOKENS_BEHIND_AT).checked_sub(1) {
            Some(0) if walks || tx.told_lately() => self.await_join(AWAITS_TELLING),
            // Behind the beacon that is due, and not a JOIN that answers a member met ahead of it.
            Some(_) if self.cells().beacons_near() >= JOINS_BEGUN => {
                self.await_join(AWAITS_TELLING)
            }
            Some(left) => self.cells().say_tokens(left),
            None => {}
        }
    }

    /// The JOIN of [`Self::take_owed_join`] did not leave: the group's next step sends it, due at
    /// once. Under the session's lock.
    pub(super) fn owe_join(&self) {
        if let Some(table) = self.member_table() {
            table.owe_join();
        }
    }

    /// Which ask of the last this session made its group the Interest `id` is. `None` of any other. Under
    /// the session's lock, which `held` proves.
    fn own_ask(&self, held: Hold<'_>, id: u64) -> Option<OwnAsk> {
        let last = self.cells().asked_returned.at(held).get();
        if last == 0 {
            return None;
        }
        let tokens = last & ASKED_TOKENS != 0;
        if u64::from(last) == id {
            return Some(OwnAsk::Rest { alone: !tokens });
        }
        #[cfg(feature = "liveliness")]
        if tokens {
            let row = self.slot.row();
            let again = row.tokens_ask(last);
            if u64::from(again) == id {
                return Some(OwnAsk::Again);
            }
            if u64::from(row.tokens_ask(again)) == id {
                return Some(OwnAsk::EveryToken);
            }
        }
        let apart = self.cells().asked_apart.at(held).get();
        apart.nth(id).map(OwnAsk::Apart)
    }

    /// Whether that is one of them: what is said in the answer to it is said to this session.
    #[cfg(feature = "liveliness")]
    pub(super) fn answers_ask(&self, held: Hold<'_>, id: u64) -> bool {
        self.own_ask(held, id).is_some()
    }

    /// The node of the tag `sender` ended an answer to the Interest `id`: what the member table reads of it
    /// (`AnswerEnd`), `None` where it was no ask of the last, or is no end of a part of it. The asks for the
    /// tokens on a key apart and the one on every other are one part, and so are those for the rest: each
    /// ends with the last of its own where the node ended its answer to each of them
    /// (`MulticastDispatcher::rest_ended`, `MulticastDispatcher::tokens_ended`). Under the session's lock,
    /// which `held` proves.
    pub(super) fn answer_ended(&self, held: Hold<'_>, sender: u64, id: u64) -> Option<AnswerEnd> {
        let end = AnswerEnd {
            ours: true,
            again: false,
            rest: false,
            alone: false,
            held: false,
        };
        let apart = self.cells().asked_apart.at(held).get();
        let table = self.member_table()?;
        let (whole, end) = match self.own_ask(held, id)? {
            OwnAsk::Rest { alone } => {
                let end = AnswerEnd {
                    rest: true,
                    alone,
                    ..end
                };
                (table.rest_ended(sender, apart.tokens..apart.many), end)
            }
            #[cfg(feature = "liveliness")]
            OwnAsk::Again => (
                table.tokens_ended(sender, None),
                AnswerEnd { again: true, ..end },
            ),
            #[cfg(feature = "liveliness")]
            OwnAsk::EveryToken => (table.tokens_ended(sender, Some(apart.tokens)), end),
            OwnAsk::Apart(nth) => {
                table.apart_ended(sender, nth, nth == apart.tokens);
                return None;
            }
        };
        whole.then_some(end)
    }

    /// The node of the tag `sender` ended an answer to the Interest `id`: where the last ask was for the keys
    /// the members number too, it said each by the end of the one for those or of the one in its frame, as
    /// a node may end one of the two alone (`MulticastDispatcher::keys_told`). Under the session's lock, which `held` proves.
    #[cfg(feature = "group-key-form")]
    pub(super) fn keys_told(&self, held: Hold<'_>, sender: u64, id: u64) {
        let last = self.cells().asked_returned.at(held).get();
        if last & ASKED_KEYS == 0 {
            return;
        }
        let row = self.slot.row();
        #[cfg(feature = "liveliness")]
        let beside = if last & ASKED_TOKENS != 0 {
            row.tokens_ask(row.tokens_ask(last))
        } else {
            last
        };
        // A build without tokens asks for none, so no ask for them went ahead.
        #[cfg(not(feature = "liveliness"))]
        let beside = last;
        if [row.keys_ask(last), beside].map(u64::from).contains(&id) {
            if let Some(table) = self.member_table() {
                table.keys_told(sender);
            }
        }
    }

    /// What the member table has the session do as the node of the tag `sender` ended an answer
    /// (`MulticastDispatcher::answer_end`). Under the session's lock.
    pub(super) fn answer_end(&self, sender: u64, end: AnswerEnd) -> NodeDuties {
        self.asks_table(|table| table.answer_end(sender, end, table.heard_ms(sender)))
    }

    /// The same as it said a token, in answer to the Interest `id` or unasked
    /// (`MulticastDispatcher::word_token`).
    #[cfg(feature = "liveliness")]
    pub(super) fn word_token(
        &self,
        held: Hold<'_>,
        (sender, id): (u64, Option<u64>),
    ) -> NodeDuties {
        let said = TokenSaid {
            ours: id.is_some_and(|id| self.answers_ask(held, id)),
            asked: id.is_some(),
        };
        self.asks_table(|table| table.word_token(sender, said, table.heard_ms(sender)))
    }

    /// The same as it took back something it declared (`MulticastDispatcher::word_end`).
    pub(super) fn word_end(&self, sender: u64) -> NodeDuties {
        self.asks_table(|table| table.word_end(sender, table.heard_ms(sender)))
    }

    /// The same as it declared something by the number of a key it was not heard to say, which is no loss
    /// of a member known to name keys by another list (`MulticastDispatcher::word_unread`).
    #[cold]
    pub(super) fn word_unread(&self, sender: u64) -> NodeDuties {
        self.asks_table(|table| {
            #[cfg(feature = "group-key-form")]
            if (table.row_tagged(sender)).is_some_and(|row| table.holds_another_list(row)) {
                return NodeDuties::NONE;
            }
            table.word_unread(sender, table.heard_ms(sender))
        })
    }

    /// The node of the tag `sender` said by a word that names no Interest that something it declares changed
    /// (`MulticastDispatcher::change_heard`). Under the session's lock.
    pub(super) fn change_heard(&self, sender: u64) {
        if let Some(table) = self.member_table() {
            table.change_heard(sender);
        }
    }

    /// The same node asked its group by a number of its own (`MulticastDispatcher::ask_heard`). Under the
    /// session's lock.
    pub(super) fn ask_heard(&self, sender: u64) {
        if let Some(table) = self.member_table() {
            table.ask_heard(sender);
        }
    }

    fn asks_table(&self, ask: impl FnOnce(&MemberTable) -> NodeDuties) -> NodeDuties {
        self.member_table().map_or(NodeDuties::NONE, ask)
    }

    /// Name the group every key in full from here on: a member has not shown that it holds the list the
    /// session names keys by. Under the session's lock.
    #[cfg(feature = "group-key-form")]
    pub(super) fn name_in_full(&self) {
        self.cells().name_by_number(false);
    }

    /// What a member declares names its key by a number: a zenoh-pico that was not told it opens its
    /// transport anew there, and drops all said before it heard a JOIN of this session again. None stands
    /// among members that each showed they hold the session's list.
    #[cfg(feature = "group-key-form")]
    pub(super) fn hear_numbered(
        &self,
        declare: wz_session_core::driver_loop::LentDeclare<'_, '_, '_>,
    ) {
        let numbered = declare.declared_parts().is_some_and(|parts| parts.id != 0);
        if numbered && !self.cells().names_by_number() {
            self.cells().note_number_heard();
        }
    }

    /// Read `record`, a declaration of the member whose records are handed under its tag, for what it
    /// shows of the list the session names the group's keys by: one that shows that the member
    /// lacks it has the group named every key in full. Under the session's lock.
    #[cfg(feature = "group-key-form")]
    pub(super) fn hear_shown(&self, record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>) {
        let Some((row, table)) = self
            .member_met(record.sender())
            .filter(|_| self.slot.row().facts().list.is_some())
        else {
            return;
        };
        if table.hear_shown(row, record) {
            self.name_in_full();
        }
    }

    /// The row of the address the node of the tag `sender` was met at last, and the table it is of. Under
    /// the session's lock.
    #[cfg(any(feature = "interest-answer", feature = "group-key-form"))]
    fn member_met(&self, sender: u64) -> Option<(usize, &MemberTable)> {
        let table = self.member_table()?;
        Some((table.row_tagged(sender)?, table))
    }

    /// The group's member table, where a join seated one.
    fn member_table(&self) -> Option<&MemberTable> {
        // SAFETY: as `Self::tell_member`'s: under the session's lock, and nothing but words shared
        // for writes is written through it.
        unsafe { self.slot.members().read() }
    }

    /// The member the record being handed came from, by the id its JOIN gave, as the read named it
    /// ahead of the record's datagram; `None` before the group's read named one.
    #[cfg(wz_group_senders)]
    pub(super) fn sender(&self) -> Option<SessionZid> {
        self.cells().sender.at(self.read_slot()).get()
    }

    /// Whether the session's rules judge the group's records: where it governs its groups
    /// (`govern-multicast`), as the current join was made.
    #[cfg(feature = "interceptors")]
    pub(super) fn governed(&self) -> bool {
        #[cfg(feature = "access-acl-multicast")]
        {
            self.cells().governs()
        }
        #[cfg(not(feature = "access-acl-multicast"))]
        {
            false
        }
    }

    /// Whether the group answers its members' Interests (`GroupDeclarations::answers_interests`):
    /// one it does not answer is read no further, its row's place not taken.
    pub(super) fn answers_interests(&self) -> bool {
        self.slot.row().facts().answering.told.answers_interests()
    }

    /// Lend `f` the group's send part as the group's read takes it ([`PlaceTake::Read`]), which is not
    /// lent before the group's first join was seated: `false` where another holder has the place.
    pub(super) fn read_row(&self, key: PlaceKey<'_>, f: LendTx<'_, K, C>) -> bool {
        self.lend_row(PlaceTake::Read, key, f)
    }

    /// Lend `f` the group's send part as an answer to a member's Interest takes it in a build that
    /// keeps none: waited for while another holder has the place ([`PlaceTake::Answer`]).
    #[cfg(not(feature = "interest-answer"))]
    pub(super) fn answer_row(&self, key: PlaceKey<'_>, f: LendTx<'_, K, C>) -> bool {
        self.lend_row(PlaceTake::Answer, key, f)
    }

    /// Lend `f` the group's send part, the row's send place taken as `take` says: `false` where
    /// another holder had it.
    pub(super) fn lend_row(&self, take: PlaceTake, key: PlaceKey<'_>, f: LendTx<'_, K, C>) -> bool {
        self.slot
            .row_place()
            .is_none_or(|row| !matches!(row.call(take, key, f), Lend::Held))
    }

    /// The read leaves what it owes the group to whoever holds the row's send place next, which says
    /// it ahead of its own (`Session::pay_group`): marked once it is kept.
    #[cfg(wz_read_leaves)]
    pub(super) fn leave(&self) {
        self.cells().left.store(true, Ordering::Release);
    }

    /// Whether the read left something so ([`Self::leave`]).
    #[cfg(wz_read_leaves)]
    pub(super) fn is_left(&self) -> bool {
        self.cells().left.load(Ordering::Acquire)
    }

    /// Take the mark of it, to say what was left.
    #[cfg(wz_read_leaves)]
    pub(super) fn take_left(&self) -> bool {
        self.cells().left.swap(false, Ordering::AcqRel)
    }

    /// Leave this session's own ask of its members ([`AWAITS_OWN_ASK`]), which waits for no JOIN.
    #[cfg(wz_read_leaves)]
    pub(super) fn leave_own_ask(&self) {
        self.await_join(AWAITS_OWN_ASK | JOIN_LEFT);
        self.leave();
    }

    /// Count the answer of a member's Interest no row could keep.
    #[cfg(all(wz_read_leaves, feature = "interest-answer"))]
    pub(super) fn count_reply_drop(&self) {
        self.cells().count_reply_drop();
    }

    /// Answer `ask`, a member's Interest the group's read hands out, from `tables` through `tx`,
    /// the group's send part as a hold of its row's send place lends it, under the session's lock
    /// taken after that place, as every send on the row takes them: behind the JOIN the read pushed
    /// ahead of it (`GroupTx::join_ahead`), the rest of the answer owed before, then this one, which is owed whole in the row's cells
    /// (`RowCells::owed`) and written from there (`Self::answer_owed`). Each answer is written
    /// whole, its `DeclareFinal` last, or stops at the reply the socket refused with no Final sent,
    /// as a member told the Final of an answer that misses a row believes it holds the whole set.
    /// What is left stays owed, and is gone on with from the refused reply by the row's next walk,
    /// as a link's is, which waits for the place too: a read waits behind a sender held on a full
    /// socket, as a link's does. One answer is owed at most: a new ask that finds the owed one
    /// still refused is answered with nothing, no Final, and counted as a dropped reply, so its
    /// member's Interest ends unanswered rather than wrong; a group's read, which serves every
    /// member, does not stop for it as a link's does. A row that keeps no answer
    /// ([`KEEPS_ANSWERS`]) writes it here and nowhere else, up to the reply the socket refused.
    /// What an answer that is not gone on with leaves out is declared to the group again
    /// (`GroupTx::owe_declarations`).
    #[cfg(not(feature = "interest-answer"))]
    pub(super) fn answer_member(
        &self,
        tx: &GroupTx<K, C>,
        tables: &super::CoopTables<Abi>,
        ask: &MemberAsk<'_>,
    ) {
        // Nothing of an answer outlives this call where the row keeps none: it is written from
        // its first row and stops at the reply the socket refused, with no Final.
        if !KEEPS_ANSWERS {
            self.answer_unkept(tx, tables, ask);
            return;
        }
        if self.keep_member_ask(tx, tables, ask, true) {
            let _ = self.answer_owed(tx, tables);
        }
    }

    /// Keep `ask` owed whole in the row's cells (`RowCells::owed`), the answer owed before gone
    /// on with first where `go_on` says so: whether it was kept. One an answer still owed left no
    /// place is counted as a dropped reply, and one whose key is longer than the cells keep is
    /// answered here (`Self::answer_unkept`). The one body of [`Self::answer_member`] and
    /// [`Self::put_off_member`], inline in each.
    #[cfg(not(feature = "interest-answer"))]
    #[inline(always)]
    fn keep_member_ask(
        &self,
        tx: &GroupTx<K, C>,
        tables: &super::CoopTables<Abi>,
        ask: &MemberAsk<'_>,
        go_on: bool,
    ) -> bool {
        if go_on && !self.answer_owed(tx, tables) {
            tx.count_reply_drop();
            tx.owe_declarations(0);
            return false;
        }
        // SAFETY: as `Self::owed`'s; the reach `Self::answer_owed` made of it has ended, and this
        // one ends before the next.
        let owed = unsafe { self.owed() };
        if !OwedAnswer::keep_member(owed, ask, AnswerProgress::start(tables)) {
            core::hint::cold_path();
            self.answer_unkept(tx, tables, ask);
            return false;
        }
        true
    }

    /// Answer `ask` from its first row as it is read, nothing of it kept: up to the reply the socket
    /// refused, with no Final sent then and the rest owed as declarations
    /// (`GroupTx::owe_declarations`).
    #[cfg(not(feature = "interest-answer"))]
    fn answer_unkept(
        &self,
        tx: &GroupTx<K, C>,
        tables: &super::CoopTables<Abi>,
        ask: &MemberAsk<'_>,
    ) {
        if let Some(from) = self.answer_part(tx, tables, ask) {
            tx.owe_declarations(from);
        }
    }

    /// Answer `ask` among what is said together (`GroupTx::together`), nothing owed of what is left
    /// out: the place it stopped at, `None` where it was written whole.
    #[cfg(not(feature = "interest-answer"))]
    pub(super) fn answer_part(
        &self,
        tx: &GroupTx<K, C>,
        tables: &super::CoopTables<Abi>,
        ask: &MemberAsk<'_>,
    ) -> Option<usize> {
        answer_at_once(tx, tables, ask, self.slot.row().facts().answering)
    }

    /// Whether what the group owes waits for its room (`RowCells::for_room`).
    pub(super) fn waits_for_room(&self) -> bool {
        self.cells().waits_for_room()
    }

    /// The group's socket takes datagrams again: what waited for that goes at the step that found it.
    pub(super) fn room_came(&self) {
        self.cells().mark_waits_for_room(false);
    }

    /// The group's socket took nothing of what the session's close wrote: what is owed waits for the
    /// notice of its room.
    pub(super) fn room_lacks(&self) {
        self.cells().mark_waits_for_room(true);
    }

    /// Whether the members are owed an answer that waits for no JOIN (`RowCells::owes_answers`).
    #[cfg(feature = "interest-answer")]
    pub(super) fn owes_answers(&self) -> bool {
        self.cells().owes_answers()
    }

    /// Keep the Interest of a member just owed (`Dispatch::owe_member_ask`) for the answer to all
    /// that wait, which are told what stands together: behind the JOIN a member met waits for, and
    /// [`Self::answers_apart_ms`] from the last answer. So one that asks alone is answered at the end of
    /// its frame (`DirectSink::end_records`), with all that frame asks.
    #[cfg(feature = "interest-answer")]
    pub(super) fn keep_asked(&self) {
        self.await_join(AWAITS_ASKS);
    }

    /// [`Self::keep_asked`] of the Interest `id`, through `tx`: an ask a session makes again waits a turn
    /// drawn for it (`GroupTx::asked_again`), unless others wait already or are answered. A program's waits
    /// for no such turn.
    #[cfg(feature = "interest-answer")]
    pub(super) fn keep_ask(&self, tx: &GroupTx<K, C>, id: u64) {
        if !wz_session_core::multicast_dispatch::asks_again(id) {
            tx.asked_besides();
        } else if !self.cells().awaits(AWAITS_ASKS) && !self.answering() {
            tx.asked_again();
        }
        self.keep_asked();
    }

    /// How far from the last answer the next lies: the further the more members there are to ask, and not
    /// at all where they are few ([`FEW_MEMBERS`]). One longer than a datagram goes a datagram at a time,
    /// so a member reads each before the next comes: a step apart, and one of several steps apart where
    /// others may answer what it does (`multicast_dispatch::answer_slot`) or a member asked again for what
    /// it did not hear (`GroupTx::asked_again`).
    #[cfg(feature = "interest-answer")]
    fn answers_apart_ms(&self, tx: &GroupTx<K, C>) -> u16 {
        let members = self.member_table().map_or(0, MemberTable::members_met);
        if let Some(since) = tx.last_part() {
            let slots = members.clamp(1, usize::from(PART_SLOTS)) as u16;
            let slots = (slots << tx.steps.answers_wide.get()).min(PART_SLOTS);
            let own = &self.slot.row().params().zid;
            let slot = wz_session_core::multicast_dispatch::answer_slot(own, since, slots);
            return slot
                .saturating_add(1)
                .saturating_mul(ANSWERS_TICK_MS.into());
        }
        members
            .saturating_sub(FEW_MEMBERS.into())
            .min(ANSWERS_APART_MS.into()) as u16
    }

    /// Answer all that wait from here on, where their time came or `now`, unless a round of answers goes
    /// on, which the next waits for.
    #[cfg(feature = "interest-answer")]
    pub(super) fn answers_kept(&self, tx: &GroupTx<K, C>, now: bool) {
        if self.answering() || !self.cells().keeps_asks() {
            return;
        }
        if now {
            tx.answered(ANSWERS_APART_MS.into(), AnswerWait::Members);
        }
        if tx.answers_due(self.answers_apart_ms(tx)) {
            self.await_join(JOIN_LEFT);
        }
    }

    /// A round of answers to all the members asked by now begins (`Dispatch::begin_members_round`).
    #[cfg(feature = "interest-answer")]
    pub(super) fn answers_begin(&self, tx: &GroupTx<K, C>) {
        tx.steps.answers_wait.set(AnswerWait::Members);
        // In one order with the mark of the room, as what waits for a JOIN (`RowCells::await_join`).
        self.cells().answering.store(true, Ordering::SeqCst);
    }

    /// Whether a round of answers goes on.
    #[cfg(feature = "interest-answer")]
    fn answering(&self) -> bool {
        self.cells().answering.load(Ordering::Acquire)
    }

    /// Whether the next datagram of the round under way goes now.
    #[cfg(feature = "interest-answer")]
    pub(super) fn answers_go_on(&self, tx: &GroupTx<K, C>) -> bool {
        self.answering() && tx.answers_due(self.answers_apart_ms(tx))
    }

    /// A datagram of the round left, with `more` of it to go or its end: whether the round is longer than
    /// one.
    #[cfg(feature = "interest-answer")]
    pub(super) fn answers_told(&self, tx: &GroupTx<K, C>, more: bool) -> bool {
        let long = more || tx.steps.answers_wait.get() == AnswerWait::Part;
        let wait = if long {
            AnswerWait::Part
        } else {
            AnswerWait::Members
        };
        tx.answered(0, wait);
        if !more {
            self.cells().answering.store(false, Ordering::SeqCst);
        }
        long
    }

    /// Go on from `progress` with the answer to `ask`, a member's Interest, from `tables`, until the turn
    /// `begun` counts from is over (`GroupTx::in_turn`): whether it is whole, its `DeclareFinal` last.
    #[cfg(feature = "interest-answer")]
    pub(super) fn answer_on(
        &self,
        tx: &GroupTx<K, C>,
        tables: &super::CoopTables<Abi>,
        ask: &MemberAsk<'_>,
        progress: &mut AnswerProgress,
        begun: u32,
    ) -> bool {
        #[cfg(not(wz_told_at_once))]
        tx.answers_untold();
        super::replay::answer_member(
            tables,
            ask,
            progress,
            self.slot.row().facts().answering,
            MemberReplies::new(&|reply| {
                if tx.turn_is_over(begun) {
                    return ReplyOffer::Refused;
                }
                StageReplies::of(tx).offer(reply)
            }),
        )
    }

    /// Put off the answer to `ask`, an Interest of `member` the group's read hands out, to the end
    /// of the frame it came in, as a session that answers an id once while its answer is owed
    /// answers it (`repeated-current-interest`): owed whole in the row's cells (`RowCells::owed`)
    /// for that end to write (`Self::answer_owed`). One that asks what the answer owed to that
    /// member's Interest of its id asks, under its key, leaves that answer standing, and one that
    /// asks otherwise takes its place. An answer owed to another Interest is gone on with first,
    /// as [`Self::answer_member`] goes on with it, and one it leaves owed has this one answered
    /// with nothing and counted as a dropped reply.
    #[cfg(not(feature = "interest-answer"))]
    pub(super) fn put_off_member(
        &self,
        tx: &GroupTx<K, C>,
        tables: &super::CoopTables<Abi>,
        ask: &MemberAsk<'_>,
        member: u64,
    ) {
        // SAFETY: as `Self::owed`'s; this reach ends with the statement.
        let same = unsafe { self.owed() }
            .as_ref()
            .filter(|kept| kept.answers_member(member, ask.id))
            .map(|kept| kept.asks_as_member(ask));
        if same == Some(true) || !self.keep_member_ask(tx, tables, ask, same.is_none()) {
            return;
        }
        // SAFETY: as `Self::owed`'s; the reach `Self::keep_member_ask` made of it has ended.
        if let Some(kept) = unsafe { self.owed() }.as_mut() {
            kept.asked_by(member);
        }
        let note = self.cells().put_off.at(self.read_slot());
        let mut put_off = note.get();
        put_off.put_off();
        note.set(put_off);
    }

    /// Let go of the answer owed to the Interest `id` of `member`, whose place an Interest of that
    /// member's id that asks no CURRENT half takes where the session answers an id once while its
    /// answer is owed.
    #[cfg(not(feature = "interest-answer"))]
    pub(super) fn let_go_member_ask(&self, member: u64, id: u64) {
        // SAFETY: as `Self::owed`'s.
        let owed = unsafe { self.owed() };
        if owed
            .as_ref()
            .is_some_and(|kept| kept.answers_member(member, id))
        {
            *owed = None;
        }
    }

    /// Whether the frame the group's read read put off an answer (`Self::put_off_member`), the
    /// note let go of.
    #[cfg(not(feature = "interest-answer"))]
    pub(super) fn take_put_off(&self) -> bool {
        self.cells()
            .put_off
            .at(self.read_slot())
            .replace(super::replay::PutOff::default())
            .any()
    }

    /// Whether the group owes a member the rest of an answer (`RowCells::owed`), or every member
    /// what it had no room for (`RowCells::untold`), either of which makes the group's row due on its
    /// tick (`GroupPump::due_us`).
    pub(super) fn owes_members(&self) -> bool {
        #[cfg(not(feature = "interest-answer"))]
        // SAFETY: as `Self::owed`'s: no body of the notes that reaches it runs meanwhile.
        let owes_answer = KEEPS_ANSWERS && unsafe { &*self.owed_place() }.is_some();
        #[cfg(feature = "interest-answer")]
        let owes_answer = false;
        // So are the tokens its sends wait for.
        #[cfg(wz_group_tokens_first)]
        let owes_answer = owes_answer || self.cells().has_tokens_mark(TOKENS_OWED);
        // In one order with the mark of the room (`RowCells::for_room`).
        owes_answer || self.cells().untold.load(Ordering::SeqCst) & !TOKENS_BEHIND != 0
    }

    /// Tell the group what it is owed, from `tables` through `tx`, held as [`Self::answer_member`] holds
    /// them. With the row's place and the session held, what goes later is retracted behind this.
    ///
    /// What it was never told goes first and whole, as each of it was to go as it was made
    /// ([`tell_held_of`]), in no turns. Nothing is told again while one of it is left, nor where the
    /// session `leaves`: its Close ends what is told again with it.
    ///
    /// Then what it was told is told again: its declarations, where a member's answer was cut
    /// (`GroupTx::owe_declarations`), from where the walk before it stopped: at the first the group
    /// has no room for, which the row's next walk goes on from. A member told one twice holds it once.
    /// Where nothing says what a group was told (`wz_told_at_once`), so is what found no room
    /// (`GroupTx::owe_telling`), with all that stands. Nothing is told again in a step that `yields` to a
    /// datagram of an answer longer than one: the two together would be the burst that answer is not.
    ///
    /// The walk the members met since are owed (`GroupNotes::owe_newcomers`) begins as the one under way
    /// ends, of the kinds some of them did not ask for. A session that tells its declarations in turns
    /// (`declaration-sync-pacing`) tells a burst of them here and the next on the row's next walk.
    pub(super) fn tell_untold(
        &self,
        tx: &GroupTx<K, C>,
        tables: &mut super::CoopTables<Abi>,
        leaves: bool,
        yields: bool,
    ) {
        let untold = &self.cells().untold;
        let owed = untold.load(Ordering::Relaxed);
        // No part of a walk: what a JOIN yet to leave has said.
        let later = owed & TOKENS_BEHIND;
        let owed = owed & !TOKENS_BEHIND;
        if owed == 0 {
            return;
        }
        let Answering { group, told, .. } = self.slot.row().facts().answering;
        #[cfg(not(wz_told_at_once))]
        let owed = {
            if owed & HELD != 0 && !tell_held_of(tables, (self.at(), group), told, tx) {
                return;
            }
            let owed = owed & !(HELD | ANSWERED);
            untold.store(owed | later, Ordering::Release);
            if owed == 0 || leaves {
                return;
            }
            owed
        };
        #[cfg(wz_told_at_once)]
        let _ = leaves;
        if yields {
            return;
        }
        #[cfg(feature = "interest-answer")]
        let owed = if owed & WALK_PLACE == 0 {
            let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&tx.actions.clock);
            let table = self.member_table();
            match table.map_or(Some(0), |table| table.take_owed_kinds(now_ms)) {
                None => return,
                Some(0) => {
                    untold.store(later, Ordering::Release);
                    return;
                }
                Some(kinds) => {
                    let left_out = (u32::from(!kinds) << LEAVES_OUT_AT) & LEAVES_OUT;
                    1 | DECLARATIONS_ALONE | left_out
                }
            }
        } else {
            owed
        };
        let marks = owed & (DECLARATIONS_ALONE | LEAVES_OUT);
        let from = (owed & WALK_PLACE).saturating_sub(1) as usize;
        #[cfg(feature = "interest-answer")]
        let pace = self.slot.row().pace();
        // Each turn is marked where the tokens are said again too (`GroupTx::told_lately`), paced
        // where the build paces what it tells.
        #[cfg(any(feature = "interest-answer", feature = "liveliness"))]
        {
            let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&tx.actions.clock);
            #[cfg(feature = "interest-answer")]
            let apart_ms = pace.as_ref().map_or(0, ReplayPacing::interval_ms);
            #[cfg(not(feature = "interest-answer"))]
            let apart_ms = 0;
            if !tx.steps.turn_begins(now_ms, apart_ms) {
                untold.store(owed | later, Ordering::Release);
                return;
            }
        }
        let again = super::replay::ToldAgain {
            asks: cfg!(wz_told_at_once) && owed & DECLARATIONS_ALONE == 0,
            #[cfg(any(feature = "interest-answer", feature = "liveliness"))]
            kinds: !(((owed & LEAVES_OUT) >> LEAVES_OUT_AT) as u8),
            #[cfg(feature = "interest-answer")]
            most: pace.map_or(usize::MAX, |pace| pace.burst()),
        };
        let group = (self.at(), group);
        let stopped = super::replay::tell_group_again(tables, group, again, from, &mut |change| {
            tell_group(told, tx, change, &|said| tx.tells(said, Telling::Again))
        });
        let behind = owed & NEWCOMERS;
        untold.store(
            stopped.map_or(0, |at| walk_place_past(at) | marks) | behind | later,
            Ordering::Release,
        );
    }

    /// The group's face, as the session's tables hold it.
    #[cfg(feature = "interest-answer")]
    pub(super) fn face(&self) -> HeldFace {
        self.slot.row().facts().face
    }

    /// The place of the group's face in the session's tables.
    pub(super) fn at(&self) -> usize {
        self.slot.row().facts().face.at()
    }

    /// Where the row's cells keep the rest of the answer the group owes a member.
    #[cfg(not(feature = "interest-answer"))]
    fn owed_place(&self) -> *mut Option<OwedAnswer> {
        self.cells().owed.at(self.read_slot()).get()
    }

    /// The rest of the answer the group owes a member, where the row's cells keep it.
    ///
    /// # Safety
    ///
    /// No other reference to it is live: the row's read slot, held while the notes are, keeps every
    /// other thread from it, and one body of the notes reaches it at a time, none of which reaches it
    /// again while it holds it.
    #[cfg(not(feature = "interest-answer"))]
    #[allow(clippy::mut_from_ref)]
    unsafe fn owed(&self) -> &mut Option<OwedAnswer> {
        // SAFETY: by the caller.
        unsafe { &mut *self.owed_place() }
    }

    /// Go on with the rest of the answer owed, if one is owed, from `tables` through `tx`, held
    /// as [`Self::answer_member`] holds them, from where it stopped: whether none is owed after
    /// it. Out of line: the walk of the row and each new ask go on with it by this one body.
    #[cfg(not(feature = "interest-answer"))]
    #[inline(never)]
    pub(super) fn answer_owed(&self, tx: &GroupTx<K, C>, tables: &super::CoopTables<Abi>) -> bool {
        // SAFETY: as `Self::owed`'s; the answer's writer reaches nothing of the notes.
        let owed = unsafe { self.owed() };
        // Gone on with where it is kept: the key's buffer is its largest part.
        let Some(kept) = owed.as_mut() else {
            return true;
        };
        #[cfg(not(wz_told_at_once))]
        tx.answers_untold();
        let (ask, progress) = kept.member_answer();
        let whole = super::replay::answer_member(
            tables,
            &ask,
            progress,
            self.slot.row().facts().answering,
            MemberReplies::new(&|reply| StageReplies::of(tx).offer(reply)),
        );
        // Without `group-answer-resume` an answer put off to its frame's end is written there
        // once, and stops at the reply the socket refused as one written at once does.
        let gone = whole || !RESUMES_ANSWERS;
        if !RESUMES_ANSWERS && !whole {
            tx.owe_declarations(progress.stopped_at());
        }
        if gone {
            *owed = None;
        }
        gone
    }
}

/// The session's clock as the read of a group's step reads it between two of its datagrams
/// (`GroupStep::waits_until`): its source, read in microseconds, and the session's epoch, which
/// the step counts milliseconds from.
pub(super) struct GroupClock<'a, C: ClockSource + 'static> {
    source: &'a C,
    epoch: &'a CoopTime<C>,
}

impl<C: ClockSource + 'static> Clone for GroupClock<'_, C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C: ClockSource + 'static> Copy for GroupClock<'_, C> {}

impl<C: ClockSource + 'static> GroupClock<'_, C> {
    /// A reading of the source, in microseconds.
    pub(super) fn now_us(&self) -> u64 {
        self.source.now_us()
    }

    /// The reading `now_us` in the milliseconds of the session's epoch.
    fn ms_at(&self, now_us: u64) -> u64 {
        self.epoch.ms_at(now_us)
    }

    /// The clock as the step's reads ask it.
    fn step_clock(&self) -> StepClock<'_> {
        StepClock::over(self, |clock, ask| match ask {
            ClockAsk::NowUs => clock.now_us(),
            ClockAsk::MsAt(now_us) => clock.ms_at(now_us),
        })
    }
}

/// When the first frame a group's link keeps for its pacing, or for its socket's room, is due, as
/// the tail of a walk finds it (`Session::group_step`). What the link keeps is moved by every send
/// on the group, so it is read through the row's send place alone.
#[derive(Clone, Copy)]
#[cfg(any(feature = "fragment-pacing", feature = "multicast-send-hold"))]
pub(super) enum KeptDue {
    /// The link keeps none.
    Nothing,
    /// On the session's clock in microseconds, `NO_DUE` for one that waits for its link's room.
    At(u64),
    /// Another holder has the place: a send that leaves a frame kept has the row due itself
    /// (`GroupTx::arm_row`), and one that leaves it as it was, the lease's thread among them, does
    /// not, so the row is due again within its tick.
    Held,
}

/// The read slot of a group (`docs/c-abi-architecture.md` 8.8): the group's session, in the
/// place its read steps it, and what that read notes each event against before it is handed out.
/// It lies apart from the group's face, which the session's state holds, so that the read steps
/// it with the session let go of while each record it read is handed out, and takes the session's
/// lock for each record it dispatches. Its values are one thread's, shared with the group's face:
/// where other threads reach the session (`threads`) the rest of a step is made under the
/// session's lock (`Session::group_step`), and so is its making and its leave; its receive
/// half alone, which no face shares, is waited in with that lock let go of.
/// It lies in the row of the group's place in the read slots' table, held by the holder of that
/// row's slot, and never moves: the group's first join gives it the row (`GroupFaces::join_group`), its
/// session opened in the group's place once the stack said whether it joined (`Self::seat`), a
/// session that ended is let go of with the place kept (`Self::let_go`), and each join again
/// builds its session in the same place (`GroupFaces::join_group`). The place lies in the group's
/// row of the session's table of groups; the slot holds handles.
pub(super) struct GroupPump<
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: SplitGroup,
    Abi: EngineCallbacks,
> {
    /// What the row holds for the group's life, whatever join it is at.
    row: GroupRowPart<K, C, G, Abi>,
    /// What the group's session came to that the group's life was not told yet, read by the look
    /// after the step or the join that left it here, as a face's look reads the end its pump left
    /// in the read slot.
    came: Came,
    /// When what became of the interface of the join the slot holds is asked next.
    looks: Looks,
    /// Whether the join's link was laid again since the owner of the row last asked
    /// (`Self::take_laid_again`).
    #[cfg(wz_owners)]
    laid_again: bool,
}

/// When what became of a group's interface is asked, once the host refused the group a send or gave
/// notice of a change of its interfaces (`GroupPump::look_at_interface`): at the refusal or the
/// notice, and again for as long as the interface is away, soon at first, as one made again or set up
/// again is back within a moment, and then as far apart as the group's joins are tried, or at the
/// next notice. A question reads the host's own tables and sends nothing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Looks {
    /// The reading of the session's clock before which none is due, whatever the host tells.
    next_us: u64,
    /// How many found the interface away since it was last there.
    away: u16,
}

impl Looks {
    /// How far apart the first of them are.
    const APART_US: u64 = 50_000;
    /// How many are made so far apart: a second of them.
    const SOON: u16 = 20;

    /// Whether one is due at `now_us`, as `Self::due_us` answers.
    const fn are_due(self, now_us: u64, told: Told, later_us: u64) -> bool {
        now_us >= self.due_us(told, later_us)
    }

    /// When the next is due after what the host `told` since the last, the group's joins being tried
    /// `later_us` apart; `u64::MAX` where none is owed. A notice says that something changed since the
    /// interface was found away, and a refused send no more than that it is.
    const fn due_us(self, told: Told, later_us: u64) -> u64 {
        if !told.changed && self.away > Self::SOON {
            (self.next_us).saturating_add(later_us.saturating_sub(Self::APART_US))
        } else if told.changed || told.refused || self.away != 0 {
            self.next_us
        } else {
            u64::MAX
        }
    }

    /// One made at `now_us` found the interface `away` or not: whether it is back.
    fn found(&mut self, away: bool, now_us: u64) -> bool {
        let was_away = self.away != 0;
        self.away = if away { self.away.saturating_add(1) } else { 0 };
        self.next_us = now_us.saturating_add(Self::APART_US);
        was_away && !away
    }
}

/// What the host told of a group's interface since it was last asked for (`Looks`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Told {
    /// It refused the group a send.
    refused: bool,
    /// It gave notice of a change of its interfaces (`GroupReceive::interfaces_changed`).
    changed: bool,
}

/// What the session of a group's join came to, until the look that tells the group's life of it
/// (`GroupPump::told`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Came {
    /// Nothing the life is owed.
    Nothing,
    /// The join's session was opened and no JOIN of it left yet: its next step sends one, and the
    /// life waits for it as for a handshake.
    Opened,
    /// The first JOIN of the join's session left: the group is joined.
    Up,
    /// The join's session ended.
    Ended,
}

/// The part of a group's session its row of the read slots holds for the group's life, whatever
/// join the group is at: the runtime and the session's clock, the row's due word, the place of the
/// session and the row of the session's table of groups that place lies in, and the session's
/// query plane. Made from what the row and the group's row of the table of groups are, with no
/// join's part (`group-face.md` 5.3).
pub(super) struct GroupRowPart<
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: SplitGroup,
    Abi: EngineCallbacks,
> {
    runtime: CoopRuntime<C>,
    /// The epoch the session's cadences are kept on, the session's own, one for every join of the
    /// group, so the due the session holds in its row's word reads as a link's does.
    clock: CoopTime<C>,
    /// The word of the group's row of the read slots, which each join's session is lent for its
    /// due and the row takes back as the session is let go (`GroupPump::let_go`).
    row_due: core::ptr::NonNull<LinkWord>,
    /// The place of the group's session, in the group's row of the session's table of groups,
    /// which this slot alone reaches.
    place: core::ptr::NonNull<GroupPlace<SessionLink<K, C, G>>>,
    /// The group's row of the session's table of groups, which the session's, the notes' and the
    /// records' handles reach into, and which outlives the slot.
    slot: SlotRef<K, C, G, Abi>,
    /// How many datagrams a step of the group's session reads at most, the deploy's
    /// `group_reads_per_move`, read once as the row part is made.
    most: core::num::NonZeroUsize,
    /// How far apart the group's joins are tried, which its interface is asked for at once it was
    /// away for long (`Looks`).
    looks_apart_us: u64,
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup, Abi: EngineCallbacks>
    GroupRowPart<K, C, G, Abi>
{
    /// The row part of the group whose row of the session's table of groups is `slot`, its
    /// session's due held in `row_due`, the word of the group's row of the read slots, on
    /// `runtime` and the session's `clock`, each step reading at most `most` datagrams.
    fn new(
        runtime: CoopRuntime<C>,
        clock: CoopTime<C>,
        row_due: core::ptr::NonNull<LinkWord>,
        slot: SlotRef<K, C, G, Abi>,
        most: core::num::NonZeroUsize,
        looks_apart_us: u64,
    ) -> Self {
        Self {
            runtime,
            clock,
            row_due,
            place: slot.place(),
            slot,
            most,
            looks_apart_us,
        }
    }

    /// The records of the join the group's row holds now, made anew for it: its face and its
    /// generation as the join wrote them in the row, and none of a join before's caches.
    #[inline(always)]
    fn records(&self) -> GroupRecords<K, C, G, Abi> {
        let facts = self.slot.row().facts();
        // A group's Pushes are handed under its step's hold, which keeps nothing apart, and what
        // it owes its members' Interests is in its row's cells (`RowCells::owed`).
        FaceRecords::new(facts.face, self.slot)
    }
}

impl<
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupPump<K, C, G, Abi>
{
    /// The read slot of the group over the group's `row` part, given at the group's first join:
    /// each join's session lies in the row's place, the one place the group's joins take, and the
    /// slot opens it there (`Self::open_join`).
    fn new(row: GroupRowPart<K, C, G, Abi>) -> Self {
        Self {
            row,
            came: Came::Nothing,
            looks: Looks::default(),
            #[cfg(wz_owners)]
            laid_again: false,
        }
    }

    /// Where a program's answer stands for the join whose session the place holds unopened
    /// (`GroupReceive::opening`), read off its receive half where the join wrote it: `None` where
    /// the place holds none.
    #[cfg(feature = "app-transport")]
    pub(super) fn waiting(&self) -> Option<GroupOpen> {
        self.place()?.opening()
    }

    /// Open the session of the join the place holds unopened, whose group the stack joined, where
    /// the join wrote it, its due held in the row's due word: the read's records made anew for that
    /// join, which the row's read holds beside its receive.
    pub(super) fn open_join<'r>(
        &mut self,
        records: ValuePlace<'r, GroupRecords<K, C, G, Abi>>,
        #[cfg(feature = "routing-namespace")] namespace: Option<&Namespace>,
    ) -> ValueWritten<'r, GroupRecords<K, C, G, Abi>> {
        let due = Self::due_lend(self.row.row_due);
        if let Some(mut place) = self.place_at() {
            // SAFETY: as `Self::place_mut`; the run reads the slot's row, apart from the place.
            unsafe { place.as_mut() }.open(
                Some(due),
                self.row.slot.run(),
                #[cfg(feature = "routing-namespace")]
                namespace,
            );
        }
        self.came = Came::Opened;
        records.write(self.row.records())
    }

    /// The lend of the row's word to the session built next.
    fn due_lend(row_due: core::ptr::NonNull<LinkWord>) -> DueLend<LinkWord> {
        // SAFETY: the word lies in the group's row of the read slots, which outlives the slot and
        // every session it builds; the session is its one writer while it is lent, and the slot
        // takes it back as it lets the session go (`Self::let_go`, `Self::leave`), while a session
        // built anew is lent it again only through this. A cell word is reached under the
        // session's lock alone, as the session is stepped and the slot reads it. No bound is lent:
        // the group's due is read off its row's word at the walk's tail (`Self::due_us`).
        unsafe { DueLend::new(row_due) }
    }

    /// What a wait waits on for the group socket's input while the slot holds a session past its
    /// join: the receive half's own entry, which a thread of the read team holds in its set where
    /// the row is given to it. `None` where the stack gives none or the join is under way, and while
    /// the group waits for its room, which the seat's read waits for beside that input.
    #[cfg(wz_owners)]
    pub(super) fn input_on(&self) -> Option<WaitOn> {
        if !self.holds_session() || self.notes().waits_for_room() {
            return None;
        }
        self.place()?.receive().and_then(|rx| rx.input_wait())
    }

    /// Whether the group's receive half waits in its receive (`Self::await_input`).
    pub(super) fn awaits_input(&self) -> bool {
        (self.place().and_then(GroupPlace::receive)).is_some_and(|rx| rx.awaits_input())
    }

    /// Name the group's input to a wait over the session's links again, after a read waited in
    /// the group's receive (`GroupReceive::rest_input_wait`).
    pub(super) fn rest_input_wait(&mut self) {
        if let Some(rx) = self.place_mut().and_then(GroupPlace::receive_mut) {
            rx.rest_input_wait();
        }
    }

    /// How many datagrams a step of the group's session reads at most.
    pub(super) fn most(&self) -> core::num::NonZeroUsize {
        self.row.most
    }

    /// Note what a step of the session came to, `ended` whether the session ended at it, for the
    /// look after it (`Self::told`): under the session's lock, as the step's end is written.
    pub(super) fn note_step(&mut self, ended: bool) {
        if ended {
            self.came = Came::Ended;
        } else if self.came == Came::Opened && self.place().is_some_and(GroupPlace::carries) {
            self.came = Came::Up;
        }
    }

    /// Whether the group's life is to be looked at for what its session came to: its first JOIN
    /// left or it ended, or a program answered the join the place holds unopened.
    pub(super) fn brings(&self) -> bool {
        #[cfg(feature = "app-transport")]
        if self
            .waiting()
            .is_some_and(|waiting| waiting != GroupOpen::UnderWay)
        {
            return true;
        }
        matches!(self.came, Came::Up | Came::Ended)
    }

    /// Whether the session the place holds was opened and is yet to send its first JOIN.
    pub(super) fn opened(&self) -> bool {
        self.came == Came::Opened
    }

    /// What the session came to, told to the group's life by the look that asks: the session
    /// opened stays so until its JOIN leaves.
    pub(super) fn told(&mut self) -> Came {
        let came = self.came;
        if came != Came::Opened {
            self.came = Came::Nothing;
        }
        came
    }

    /// Whether the last step read as many datagrams as it was bound to, so the group may hold more:
    /// asked by a thread of the read team under the row's slot, where the mark the seat's wait reads
    /// (`GroupFace::took_input`) is the session's, under its lock.
    #[cfg(wz_owners)]
    pub(super) fn read_to_bound(&self) -> bool {
        self.place().is_some_and(GroupPlace::read_to_bound)
    }

    /// Whether the last step ended the session, whose end the look after it reads.
    pub(super) fn has_ended(&self) -> bool {
        self.came == Came::Ended
    }

    /// Whether the slot holds a session a read steps: from a join to the session's end.
    pub(super) fn holds_session(&self) -> bool {
        self.place().is_some_and(GroupPlace::holds)
    }

    /// Whether a step at the reading `now_us` of the session's clock makes a send of its own, the
    /// session's beacon (its first one or one an interval after the last) or the end of its
    /// keep-alive tick, or, where the step `stops` the session, the stop's (a batch window's open
    /// frames, then the Close): the step whose own sends the read holds the group's row's send place
    /// for (`Session::step_group`). A due a member's JOIN re-armed
    /// owes no send, so the read waits behind no holder of the place for each beacon of a member.
    /// Read off the session the slot alone reaches.
    pub(super) fn owes_sends(&self, now_us: u64, stops: bool) -> bool {
        let now_ms = self.row.clock.ms_at(now_us);
        (self.place().and_then(GroupPlace::step_of))
            .is_some_and(|step| stops || step.owes_sends(now_ms))
    }

    /// At the reading `now_us` of the session's clock, have the half that receives ask what became
    /// of the interface the group was joined by (`GroupReceive::look_at_interface`), where one of
    /// two owes it: the session's beacon came due and the group's endpoint names an interface, once until
    /// a JOIN leaves however many steps owe it (`RowCells::asks_iface`), or the
    /// host refused the group a send, gave notice of a change, or found the interface away, and the
    /// time to ask is come (`Looks`). Where another took its place the half lays the link again there, and the address it
    /// sends from now is answered: the session goes on as it is, its members, numbers and
    /// declarations its own still. Where the half laid none its carrier is down, which ends the
    /// session at the step made next, and the group's life joins again; as it does of a group whose
    /// rules judge it by the interface it was joined on. One that is away leaves the group as it is,
    /// and one that returned has the half join it again on its own sockets, the session going on.
    /// A link laid again and one whose interface is back are told the members by a JOIN at this
    /// step, which the first of the pair answered says was asked: they heard nothing of the session
    /// meanwhile, so its caller owes them its tokens too (`GroupNotes::owe_tokens`).
    pub(super) fn look_at_interface(&mut self, now_us: u64) -> (bool, Option<SocketAddr>) {
        let now_ms = self.row.clock.ms_at(now_us);
        let row = self.row.slot;
        let group = row.slot().udp();
        let refused = (self.looks).are_due(now_us, self.interface_told(), self.row.looks_apart_us);
        // A beacon that comes due while a JOIN refused before it waits is that JOIN, as is one due as a
        // JOIN left beside the steps.
        let beacon = group.is_some_and(|group| group.iface().is_some())
            && (self.place().and_then(GroupPlace::step_of))
                .is_some_and(|step| step.owes_beacon(now_ms))
            && !row.row().cells().join_untold()
            && row.row().cells().asks_iface();
        if !(beacon || refused) {
            return (false, None);
        }
        #[cfg(feature = "access-acl-multicast")]
        let lays_again = !row.row().cells().governs();
        #[cfg(not(feature = "access-acl-multicast"))]
        let lays_again = true;
        let Some(place) = self.place_mut() else {
            return (false, None);
        };
        // Taken ahead of the question, so a send refused after it has it asked again.
        if refused {
            if let Some(transport) = place.transport() {
                transport.actions.take_refused_send();
            }
        }
        let Some(receive) = place.receive_mut() else {
            return (false, None);
        };
        let looked = receive.look_at_interface(InterfaceLook {
            group,
            refused,
            lays_again,
        });
        let away = looked == LookedAt::Away;
        let back = self.looks.found(away, now_us) || looked == LookedAt::Returned;
        let laid = match looked {
            LookedAt::LaidAgain(from) => Some(from),
            LookedAt::Stands | LookedAt::Away | LookedAt::Returned => None,
        };
        #[cfg(wz_owners)]
        {
            self.laid_again |= laid.is_some();
        }
        let met_again = back || laid.is_some();
        if met_again {
            // Ahead of the ask, which a send beside this step may answer with the JOIN at once.
            #[cfg(wz_group_tokens_first)]
            row.row().cells().set_tokens_mark(TOKENS_FIRST, true);
            row.row().cells().ask_join();
        }
        (met_again, laid)
    }

    /// Say that the group is sent to from `from`, the address its link was laid again on
    /// (`Self::look_at_interface`). Under the session's lock, which `held` proves, as every reader of
    /// it is.
    #[cfg(feature = "connectivity")]
    pub(super) fn sent_from(&self, held: Hold<'_>, from: SocketAddr) {
        let named = Some(from).filter(|from| !from.ip().is_unspecified());
        self.row.slot.row().facts().sent_from.at(held).set(named);
    }

    /// Whether the link was laid again since this was last asked: a set that waits on the group's
    /// socket holds the one closed no more, whose number the new one has, and one that waits on the
    /// host's notices beside it holds them still.
    #[cfg(wz_owners)]
    pub(super) fn take_laid_again(&mut self) -> bool {
        core::mem::take(&mut self.laid_again)
    }

    /// What the host told of the group's interface that it was not asked for yet.
    fn interface_told(&self) -> Told {
        let Some(place) = self.place() else {
            return Told::default();
        };
        Told {
            refused: (place.transport())
                .is_some_and(|transport| transport.actions.has_refused_send()),
            changed: (place.receive()).is_some_and(|receive| receive.interfaces_changed()),
        }
    }

    /// Let go of the session, which ended or was never opened: its transport goes now, so the group's next join finds
    /// what it held of the stack's free, and the place stays for that join. The receive half goes
    /// with it: it holds the transport's socket and receive buffer (or, for a transport whose
    /// halves are one, the transport itself), which the next join claims again. While a wait names
    /// that socket the transport is the waits' until the last lets go of it, and no join is made
    /// (`GroupPlace::let_go`). A session that
    /// left no end to read, one not opened among them, is read as one whose end was read. As the
    /// session closes: no join of the group follows it.
    pub(super) fn let_go(&mut self) {
        self.let_go_before(NextNumbers::default());
    }

    /// [`Self::let_go`], the group's next join numbering its frames from `next` on.
    fn let_go_before(&mut self, next: NextNumbers) {
        self.row.slot.row().cells().end.let_go(self.read_slot());
        self.came = Came::Nothing;
        self.looks = Looks::default();
        #[cfg(wz_owners)]
        {
            self.laid_again = false;
        }
        // SAFETY: the pump lies in the group's read slot, borrowed alone, and no reference to the place
        // is live.
        unsafe { GroupPlace::let_go(self.row.place, next) };
        self.take_due_back();
    }

    /// Let go of the join the slot holds, its session ended, refused or not answered in time
    /// (`Self::let_go`): what a look does, which holds the row's send place and lets go of the
    /// group's link there after it, so what the transport holds of the stack's goes back before the
    /// group is joined again, by the numbers this one leaves off at. Nothing where the slot holds none.
    pub(super) fn drop_join(&mut self) {
        let next = (self.place().and_then(GroupPlace::transport))
            .map(|transport| transport.actions.next_numbers());
        if let Some(next) = next {
            self.let_go_before(next);
        }
    }

    /// Take the row's word back from the session let go of: it holds no due, and nothing the
    /// session left writes it.
    fn take_due_back(&self) {
        // SAFETY: the word lies in the group's row, which outlives the slot (`Self::due_lend`).
        wz_session_core::due_word::end_lend(unsafe { self.row.row_due.as_ref() });
    }

    /// What the group's events are noted against: what the read's turn goes on with the rest of a
    /// member's answer through once a step is made (`Session::group_step`).
    pub(super) fn notes(&self) -> GroupNotes<K, C, G, Abi> {
        GroupNotes::of(self.row.slot)
    }

    /// Whether the group's session, which a close had told all it had room for, waits for its link's
    /// room to be told the rest: a declaration it was never told ([`HELD`]), or a datagram its link
    /// keeps, offered again here (`GroupTx::keeps_refused`) under the row's send place, which `key`
    /// names and is waited for. None on a link that carries nothing any more.
    #[cfg(not(wz_close_hands_on))]
    pub(super) fn waits_for_room(&self, key: PlaceKey<'_>) -> bool {
        if let Some(waits) = self.waits_untold() {
            return waits;
        }
        #[cfg(feature = "multicast-send-hold")]
        {
            let mut keeps = false;
            let take = PlaceTake::Hold;
            let _lent = (self.notes()).lend_row(
                take,
                key,
                LendTx::new(&mut |tx| keeps = tx.keeps_refused()),
            );
            keeps
        }
        #[cfg(not(feature = "multicast-send-hold"))]
        {
            let _ = key;
            false
        }
    }

    /// Whether the group's session waits for its link's room to be told the rest, as it does by what its
    /// row keeps or by a datagram its link keeps, offered again through `tx`, the send part the caller
    /// holds the row's send place of.
    #[cfg(wz_close_hands_on)]
    pub(super) fn waits_for_room_of(&self, tx: &GroupTx<K, C>) -> bool {
        self.waits_untold().unwrap_or_else(|| {
            #[cfg(feature = "multicast-send-hold")]
            let keeps = tx.keeps_refused();
            #[cfg(not(feature = "multicast-send-hold"))]
            let keeps = {
                let _ = tx;
                false
            };
            keeps
        })
    }

    /// Whether the group waits for room by what its row keeps alone: never on a link that carries
    /// nothing any more, and for a declaration it was never told. `None` where its link says.
    fn waits_untold(&self) -> Option<bool> {
        if !(self.place()).is_some_and(|place| place.holds() && place.carries()) {
            return Some(false);
        }
        self.notes().cells().holds_declarations().then_some(true)
    }

    /// Whether the group's link lies on a transport of the program's, whose room comes of the
    /// program's own calls.
    pub(super) fn by_the_program(&self) -> bool {
        let input = self.place().and_then(GroupPlace::receive);
        matches!(
            input.and_then(|rx| rx.input_wait()),
            Some(WaitOn::AppLink(_))
        )
    }

    /// The link of the program's transport the group runs over ([`JoinFacts::program_link`]).
    pub(super) fn program_link(&self) -> Option<WaitOn> {
        self.row.slot.row().facts().program_link()
    }

    /// Whether the group owes its members anything (`GroupNotes::owes_members`), which
    /// makes the group's row due on its tick (`Self::due_us`).
    pub(super) fn owes_members(&self) -> bool {
        self.notes().owes_members()
    }

    /// Whether the group's link keeps a frame, whose due is then read through the row's send place
    /// (`Session::group_kept_due`) for [`Self::due_us`]: asked with nothing of the place held.
    #[cfg(any(feature = "fragment-pacing", feature = "multicast-send-hold"))]
    pub(super) fn keeps_frame(&self) -> bool {
        (self.place().and_then(GroupPlace::transport))
            .is_some_and(|transport| transport.actions.link_keeps_paced())
    }

    /// When the row is next due after a step of the session the slot holds, on the session's clock
    /// in microseconds, as a link's walk leaves its pump due (`Session::group_step`): at once where
    /// the step ended the session, whose end the look after it reads; else the session's own due,
    /// held in the row's word, no later than the group's interface is to be asked for (`Looks`), nor
    /// than the first frame its link keeps is due (`kept`), nor than the group's tick (`GroupRow::tick_us`)
    /// while the group owes a member the rest of an answer (`RowCells::owed`) or its members what it had no room for
    /// (`RowCells::untold`), which the row's next walk goes on with, or while puts are `laid` for it, or while a
    /// frame a message left open is owed a step whose try of the row's place found it held
    /// (`RowCells::owes_drive`), or while another holder of that place keeps the due of what the link keeps
    /// from being read ([`KeptDue::Held`]), or while a JOIN the socket refused is asked of its next step.
    /// A frame the link keeps for its room asks for no time, nor does what waits behind that frame, nor
    /// what is owed, while the link has no room, as `has_room` answers of the program's
    /// link it is handed or else of the group's, asked as that begins and not again: a wait ends at the
    /// room (`RowCells::for_room`), so no look of the row's before it finds any. A stack that names no room
    /// to wait for, or answers that it has some as it refuses, is offered what is owed on the tick, and
    /// the frame its link keeps at the next look.
    pub(super) fn due_us(
        &self,
        #[cfg(any(feature = "fragment-pacing", feature = "multicast-send-hold"))] kept: KeptDue,
        #[cfg(wz_lays_on_groups)] laid: bool,
        has_room: impl FnOnce(Option<WaitOn>) -> bool,
    ) -> u64 {
        if self.came == Came::Ended {
            return 0;
        }
        // SAFETY: the word lies in the group's row, which outlives the slot (`Self::due_lend`);
        // it is atomic, so a send that lowers it meanwhile is no matter.
        let due_ms = wz_session_core::due_word::wait_due_ms(unsafe { self.row.row_due.as_ref() });
        let due_us = self
            .row
            .clock
            .us_at_ms(0)
            .saturating_add(due_ms.saturating_mul(1000))
            .min((self.looks).due_us(self.interface_told(), self.row.looks_apart_us));
        #[cfg(any(feature = "fragment-pacing", feature = "multicast-send-hold"))]
        let due_us = match kept {
            KeptDue::At(kept_us) => due_us.min(kept_us),
            KeptDue::Nothing | KeptDue::Held => due_us,
        };
        let row = self.row.slot.row();
        let cells = row.cells();
        let owed = || {
            #[cfg(feature = "interest-answer")]
            let keeps_asks = cells.owes_answers();
            #[cfg(not(feature = "interest-answer"))]
            let keeps_asks = false;
            let owes = self.owes_members() || cells.awaits(JOIN_ASKED);
            #[cfg(wz_lays_on_groups)]
            let owes = owes || laid;
            (owes, keeps_asks)
        };
        // What the group had no room for goes behind what its link keeps, so one room is what both
        // wait for.
        #[cfg(any(feature = "fragment-pacing", feature = "multicast-send-hold"))]
        let keeps = matches!(kept, KeptDue::At(wz_session_core::due_word::NO_DUE));
        #[cfg(not(any(feature = "fragment-pacing", feature = "multicast-send-hold")))]
        let keeps = false;
        let (mut owes, mut keeps_asks) = owed();
        // What waits for the room already waits for the notice of it, and asks for none.
        let mut for_room = cells.waits_for_room() && (keeps || owes || keeps_asks);
        if !for_room {
            // Ahead of the reads of what is owed (`RowCells::for_room`).
            cells.mark_waits_for_room(false);
            (owes, keeps_asks) = owed();
            for_room = (keeps || owes || keeps_asks) && !has_room(row.facts().program_link());
            if for_room {
                cells.mark_waits_for_room(true);
            }
        }
        #[cfg(wz_tx_coalesce)]
        let drive_owed = cells.owes_drive();
        #[cfg(not(wz_tx_coalesce))]
        let drive_owed = false;
        #[cfg(feature = "interest-answer")]
        let due_us = if keeps_asks && !for_room {
            due_us.min((self.clock().now_us()).saturating_add(u64::from(ANSWERS_TICK_MS) * 1000))
        } else {
            due_us
        };
        #[cfg(any(feature = "fragment-pacing", feature = "multicast-send-hold"))]
        let drive_owed = drive_owed || matches!(kept, KeptDue::Held);
        let due_us = if keeps && !for_room {
            due_us.min(
                (self.clock().now_us()).saturating_add(wz_runtime_coop::session_drive::LOOK_US),
            )
        } else {
            due_us
        };
        if !(owes && !for_room || drive_owed) {
            return due_us;
        }
        #[cfg(feature = "interest-answer")]
        let tick_us = row.tick_us();
        #[cfg(not(feature = "interest-answer"))]
        let tick_us = GROUP_TICK_US;
        due_us.min(self.clock().now_us().saturating_add(tick_us))
    }

    /// The session's clock and epoch, as a step of the group's session reads them.
    pub(super) fn clock(&self) -> GroupClock<'_, C> {
        GroupClock {
            source: self.row.runtime.clock(),
            epoch: &self.row.clock,
        }
    }

    /// Begin the walk of a step of the group's session at the read's reading `now_us` of the
    /// session's clock, its reads one run up to `deadline_us`, `most` datagrams after each wait, or,
    /// with no `most`, its stop (`GroupPlace::walk_begins`), its members' chains in `reasm`, the
    /// Router of the group's face (`reassembly-router`, its policy on), or else in the members' own
    /// buffers in the group's row. The step's reading in the session's milliseconds, which the row's receive is walked at;
    /// `None`, with nothing to walk, where the session ended before the walk. Under the session's
    /// lock.
    pub(super) fn walk_begins(
        &mut self,
        #[cfg(feature = "reassembly-router")] reasm: Option<&mut SessionReassembly>,
        most: Option<core::num::NonZeroUsize>,
        now_us: u64,
        deadline_us: u64,
    ) -> Option<u64> {
        let clock = self.clock();
        let mut place = self.place_at()?;
        // SAFETY: as `Self::place_mut`; the run reads the slot's row, apart from the place.
        let place = unsafe { place.as_mut() };
        let slot = &self.row.slot;
        with_chains(
            slot,
            #[cfg(feature = "reassembly-router")]
            reasm,
            |chains| place.walk_begins(clock, most, now_us, deadline_us, chains, slot.run()),
        )
    }

    /// Read what the group's socket holds, handed to nobody: each datagram behind the bytes of its
    /// source (`super::parked::source_bytes`), into `store` as input of the row and link `of`, for as
    /// long as the store has room for the longest, the bytes of the links `live` names no more taken
    /// back for it. Nothing is read of a group whose walk stopped inside a datagram, which its receive
    /// lends again first. Whether it read any. `next` is told what finds more of one read until its
    /// socket held no more, and nothing of one the store has no room for.
    #[cfg(wz_reads_on)]
    #[cold]
    #[inline(never)]
    pub(super) fn read_ahead(
        &mut self,
        store: &super::parked::KeptRecords,
        of: (usize, u16),
        live: &dyn Fn(usize, u16) -> bool,
        next: super::direct::NextReads<'_>,
    ) -> bool {
        use super::direct::NextRead;
        use super::parked::{source_bytes, SOURCE};
        let batch = usize::from(self.row.slot.run().params.batch_size);
        let least =
            SOURCE.saturating_add(batch.min(usize::from(wz_session_core::link::UDP_MAX_MTU)));
        let Some(place) = self.place_mut() else {
            return false;
        };
        if place.step_of().is_none_or(SessionStep::resumes) {
            return false;
        }
        let Some(receive) = place.receive_mut() else {
            return false;
        };
        receive.service();
        let mut any = false;
        loop {
            let mut took = false;
            let mut read = |room: &mut [u8]| {
                let mut wrote = 0;
                let _ = receive.recv_with(&mut |datagram, source| {
                    took = true;
                    let Some((head, body)) = room.split_first_chunk_mut::<SOURCE>() else {
                        return;
                    };
                    if let Some(body) = body.get_mut(..datagram.len()) {
                        *head = source_bytes(source);
                        body.copy_from_slice(datagram);
                        wrote = SOURCE.saturating_add(datagram.len());
                    }
                });
                wrote
            };
            let read = wz_runtime_coop::session_drive::OnRoom::new(&mut read);
            let asked = store.keep_input(of, least, true, live, read);
            if !took {
                if asked.is_some() {
                    // A half that failed, or that took a datagram off its socket already, is ready to
                    // no wait.
                    let quiet = !receive.failed() && !receive.holds_input();
                    next(NextRead::drained(receive.input_wait().filter(|_| quiet)));
                }
                return any;
            }
            any = true;
        }
    }

    /// Have the walk of the step [`Self::walk_begins`] began wait once at most, and end by
    /// `deadline_us` where it is of a read that has one
    /// (`wz_session_core::group_step::GroupStep::waits_once`,
    /// `wz_session_core::group_step::GroupStep::ends_by`).
    pub(super) fn reads_end_once(&mut self, deadline_us: Option<u64>) {
        let Some(deadline_us) = deadline_us else {
            return;
        };
        if let Some(step) = self.place_mut().and_then(GroupPlace::step_mut) {
            step.waits_once();
            step.ends_by(deadline_us);
        }
    }

    /// Have the walk of the step [`Self::walk_begins`] began read none of the group's datagrams
    /// (`wz_session_core::group_step::GroupStep::leaves_input`).
    #[cfg(not(feature = "threads"))]
    pub(super) fn leaves_input(&mut self) {
        if let Some(step) = self.place_mut().and_then(GroupPlace::step_mut) {
            step.leaves_input();
        }
    }

    /// The walk of the step [`Self::walk_begins`] began, at `now_ms`, into `hand`, its reads
    /// made once out of what the slot holds handles on (`GroupPlace::walk`), the members' chains in
    /// `reasm` as there. What the step sends of its own leaves through `held`, the hold of the
    /// group's row's send place its maker took, let go of once those sends are made, before
    /// anything the step reads is handed out; with none, the step sends nothing. The datagrams it
    /// read; `None`, with nothing walked, where the place holds no session.
    pub(super) fn walk<H: HeldRow, E: EventSink>(
        &mut self,
        #[cfg(feature = "reassembly-router")] reasm: Option<&mut SessionReassembly>,
        held: Option<H>,
        #[cfg(wz_reads_on)] kept: Option<super::parked::KeptDatagrams<'_>>,
        now_ms: u64,
        hand: &mut E,
    ) -> Option<usize> {
        let clock = self.clock();
        let mut place = self.place_at()?;
        // SAFETY: as `Self::walk_begins`'.
        let place = unsafe { place.as_mut() };
        let slot = &self.row.slot;
        let run = slot.run();
        let mut host = RowSends {
            held,
            shared: run.cells,
        };
        with_chains(
            slot,
            #[cfg(feature = "reassembly-router")]
            reasm,
            |chains| {
                place.walk(
                    (clock, now_ms),
                    &mut host,
                    chains,
                    run,
                    #[cfg(wz_reads_on)]
                    kept,
                    hand,
                )
            },
        )
    }

    /// End the walk of the step [`Self::walk_begins`] began, its reads made, the members' chains
    /// in `reasm` as there (`GroupPlace::walk_ends`), under the session's lock, which `held` proves: a
    /// session that runs on leaves the group's mark of input (`GroupFace::took_input`) where its reads ended on
    /// their bound, the socket then maybe holding more, and cleared where they ended on a receive
    /// that found none. What the step came to, the session's end among it, left for the session to
    /// read, is noted for the look after it (`Self::note_step`).
    pub(super) fn walk_ends(
        &mut self,
        held: Hold<'_>,
        #[cfg(feature = "reassembly-router")] reasm: Option<&mut SessionReassembly>,
    ) -> bool {
        let Some(mut place) = self.place_at() else {
            return false;
        };
        // SAFETY: as `Self::walk_begins`'.
        let place = unsafe { place.as_mut() };
        let slot = &self.row.slot;
        let run = slot.run();
        let ended = with_chains(
            slot,
            #[cfg(feature = "reassembly-router")]
            reasm,
            |chains| place.walk_ends(chains, run),
        );
        if !ended {
            run.cells.took.at(held).set(place.read_to_bound());
        }
        self.note_step(ended);
        ended
    }
}

// Under the struct's own bounds, which its drop is held to: the place's leave lets its session go,
// naming none of the transport's own calls.
impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup, Abi: EngineCallbacks>
    GroupPump<K, C, G, Abi>
{
    /// That the row's read slot is held while the pump is borrowed.
    fn read_slot(&self) -> ReadSlot<'_> {
        // SAFETY: the pump lies in the row's read slot, whose holder alone reaches it.
        unsafe { ReadSlot::held() }
    }

    /// Where the session of the group's join lies, which this slot alone reaches from the join to its
    /// leave; `None` while the group is not joined, as what the last join left in the place may be the
    /// waits' that hold it still (`GroupPlace::let_go`).
    #[inline(always)]
    fn place_at(&self) -> Option<core::ptr::NonNull<GroupPlace<SessionLink<K, C, G>>>> {
        // SAFETY: the word lies in the group's row, which outlives the slot, and is an atomic, which
        // every holder reaches.
        #[cfg(wz_holds_reads)]
        if unsafe { &(*self.row.place.as_ptr()).held }.parts_went() {
            return None;
        }
        Some(self.row.place)
    }

    /// [`Self::place_at`], to read.
    fn place(&self) -> Option<&GroupPlace<SessionLink<K, C, G>>> {
        // SAFETY: the place lies in the group's row, which outlives the slot, and this slot is
        // its one user, so no exclusive reference to it is live while the slot is borrowed.
        self.place_at().map(|place| unsafe { place.as_ref() })
    }

    /// [`Self::place_at`], to step or change.
    fn place_mut(&mut self) -> Option<&mut GroupPlace<SessionLink<K, C, G>>> {
        // SAFETY: as `Self::place`, the slot borrowed alone.
        self.place_at().map(|mut place| unsafe { place.as_mut() })
    }
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup, Abi: EngineCallbacks> Drop
    for GroupPump<K, C, G, Abi>
{
    fn drop(&mut self) {
        // The session goes with the slot: what its transport holds of the stack's goes back before the
        // stack's own tables do.
        // SAFETY: the pump lies in the group's read slot, borrowed alone, and no reference to the place
        // is live.
        unsafe { GroupPlace::let_go(self.row.place, NextNumbers::default()) };
    }
}

/// What the session's transport reads of the group (`wz_runtime_coop::transport`): each a reading
/// of the group's own.
/// The members of the group now, by the id each one's JOIN gave, row by row off its table: none of
/// a group with no table yet, nor of one whose session ended. What a report reads of a group's
/// members (`super::link_report::ReportedLegs::note_members`).
#[cfg(feature = "link-report")]
impl<
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > super::link_report::MemberIds for GroupFace<K, C, G, Abi>
{
    fn id_at(&self, row: usize) -> Option<Option<&wz_session_core::session_zid::SessionZid>> {
        if self.has_ended() {
            return None;
        }
        self.table()?.member_zid_at(row)
    }
}

impl<
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupRecord for GroupFace<K, C, G, Abi>
{
    fn id(&self) -> FaceId {
        GroupFace::id(self)
    }

    fn took_input(&self) -> bool {
        GroupFace::took_input(self)
    }

    fn holds_input(&self) -> bool {
        GroupFace::holds_input(self)
    }

    fn input(&self) -> Option<LinkWait> {
        GroupFace::input(self)
    }

    fn unwaited(&self) -> bool {
        GroupFace::unwaited(self)
    }
}

/// Whether a member's answer that stopped at the reply the socket refused is kept in its row and
/// gone on with from there by the row's walks (`group-answer-resume`). Off, what was written stays
/// written, no Final follows, and what the answer left out is told as declarations that answer no
/// Interest (`GroupTx::owe_declarations`). A full socket cuts no answer of zenoh-pico's, whose
/// send waits for it (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
/// `return (size_t)sendto(sock._fd, ptr, len, 0, rep._iptcp->ai_addr, rep._iptcp->ai_addrlen);`) and
/// holds the read it is sent from with it, for good on an interface that takes nothing.
#[cfg(not(feature = "interest-answer"))]
const RESUMES_ANSWERS: bool = cfg!(feature = "group-answer-resume");

/// Whether a group's row keeps a member's answer past the call that began it: to go on with it
/// ([`RESUMES_ANSWERS`]), or to write it at the end of its frame where the build's domain of
/// `repeated-current-interest` holds `answer-once` (`GroupNotes::put_off_member`).
#[cfg(not(feature = "interest-answer"))]
const KEEPS_ANSWERS: bool = RESUMES_ANSWERS || super::replay::ANSWER_ONCE_ALLOWED;

wz_session_core::thin_fn_mut! {
    /// What a lend of a group's row's send place hands the group's send part to
    /// ([`GroupRowPlace`]): a thin callback, so each lend's closure is one body in the image and
    /// not a second copy behind a vtable's `call_once`.
    pub(super) struct LendTx<K, C>: FnMut(tx: &GroupTx<K, C>)
    where [K: ?Sized + DynSink, C: ClockSource];
}

/// What came of a get asked of a group ([`GroupFace::ask`], [`GroupFace::ask_tokens`]). One it was
/// not asked owes the get nothing; why it was not is told apart, since a rule's denial is no fault
/// of the group's.
#[cfg(feature = "query")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GroupAsked {
    /// Handed to the group.
    Written,
    /// The egress rules of a governed group deny it.
    #[cfg(feature = "access-acl-multicast")]
    Denied,
    /// Nothing was queued: its key names none, or it cannot be written.
    Unwritten,
    /// The group had no room for it: its asker waits for that with nothing held where its ask only
    /// tried (`RoomAsk::Tries`), and else the group is not asked it.
    NoRoom,
}

#[cfg(feature = "query")]
impl GroupAsked {
    /// What came of a get whose send came to `sent`.
    fn of(sent: PushOutcome) -> Self {
        if !found_room(sent) {
            Self::NoRoom
        } else if unwritable(sent) {
            Self::Unwritten
        } else {
            Self::Written
        }
    }
}

/// The key an ask for all of a kind that a group's members declared names: what lies on a key with a chunk
/// that begins with `@` is no answer to it, and is asked for apart.
pub(super) const EVERY_KEY: &str = "**";

/// How the send place of a group's row is taken ([`GroupRowPlace`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlaceTake {
    /// By a try of it (`RowSends`): nothing is lent while another holder has it.
    Try,
    /// Waiting for whatever holds it now.
    Hold,
    /// For the group's read, whose socket loses what its members send while it waits: by a try, what
    /// it came for left where another holder has the place (`GroupNotes::leave`). Waited for in a
    /// build that keeps nothing of it (`wz_read_leaves`).
    Read,
    /// For the group's read answering a member's Interest in a build that keeps none: waiting, as the
    /// member is told the end of what it asked by this answer alone.
    #[cfg(not(feature = "interest-answer"))]
    Answer,
}

wz_session_core::thin_fn! {
    /// The send place of a group's row in the face table, as the group's step and a member's
    /// answer reach it where the read steps each group's session itself (`direct::group_send_place`):
    /// `f` lent the group's send part, and whether it was, which it is not while the place holds no
    /// group's.
    pub(super) struct GroupRowPlace<K, C>: Fn(
        take: PlaceTake,
        key: PlaceKey<'_>,
        f: LendTx<'_, K, C>,
    ) -> Lend<()>
    where [K: ?Sized + DynSink, C: ClockSource];
}

/// A group as a member's Interest is answered on it (`replay::answer_member`): which of the
/// session's groups it is, which a declaration's links are tested against, and what the session
/// tells it of its declarations, whose dialect the answer is in.
#[derive(Clone, Copy)]
pub(super) struct Answering {
    pub(super) group: NthGroup,
    pub(super) told: GroupDeclarations,
    /// The form the group's session writes its Declares in, which each declaration of the answer
    /// is written in: no byte in a build of one form.
    pub(super) form: DeclareForm,
}

/// The key a group's send names as its egress rules read it: the literal, which the group names
/// by whatever id it was told, so a rule reads the same key a link's send of it would.
#[cfg(feature = "access-acl-multicast")]
fn sent_literal(key: &str) -> JudgedKey<'_> {
    JudgedKey::Wire {
        id: 0,
        suffix: Some(key),
        senders: true,
    }
}

/// Whether the egress rules of a governed group refuse a message of `kind` on `key` that the
/// group is told of the session's declarations, read as a link reads its own
/// (`SessionLinkActions`'s `declaration_refused`, `interest_refused`): a refused one is told
/// nowhere, as a link's is not sent.
#[cfg(feature = "access-acl-multicast")]
fn told_refused<K: ?Sized + DynSink, C: ClockSource + 'static>(
    push: &GroupTx<K, C>,
    kind: JudgedKind,
    key: Option<&str>,
) -> bool {
    push.egress(&JudgedFacts::of_sent(kind, key.map(sent_literal), true)) == EgressVerdict::Refuse
}

/// The mark of a group owed what it was never told (`RowCells::untold`): the ends of rows that went
/// (`GroupFace::owe_ends`) and the declarations it had no room for as they were made
/// (`GroupTx::owe_telling`), which its row's told set names none of (`tell_held_of`).
#[cfg(not(wz_told_at_once))]
const HELD: u32 = 1 << (u32::BITS - 7);
#[cfg(wz_told_at_once)]
const HELD: u32 = 0;

/// Beside it: an answer to a member's Interest may have named a declaration the group was never told
/// (`GroupTx::answers_untold`), so the end of an entity that goes meanwhile is owed though the row was
/// told to no group (`Replays::hold_answered`), until nothing is owed ahead of the walk. One no
/// answer named is owed it too: its declaration goes ahead of its end (`tell_group`).
#[cfg(not(wz_told_at_once))]
const ANSWERED: u32 = 1 << (u32::BITS - 8);
#[cfg(wz_told_at_once)]
const ANSWERED: u32 = 0;

/// The mark on the place the walk of what stands goes on from (`RowCells::untold`) of a group owed
/// the declarations alone, and nothing the session asks (`GroupTx::owe_declarations`): a bit past
/// every place of that walk.
const DECLARATIONS_ALONE: u32 = 1 << (u32::BITS - 1);

/// Beside it: the members met since the walk under way began are owed one of their own behind it
/// (`GroupNotes::owe_newcomers`), which goes on from no place yet.
#[cfg(feature = "interest-answer")]
const NEWCOMERS: u32 = 1 << (u32::BITS - 2);
#[cfg(not(feature = "interest-answer"))]
const NEWCOMERS: u32 = 0;

/// Beside those: the kinds that walk leaves out, the bits of `InterestKinds`, as each member it is
/// for asked for them itself.
#[cfg(any(feature = "interest-answer", feature = "liveliness"))]
const LEAVES_OUT: u32 = 0xf << LEAVES_OUT_AT;
#[cfg(not(any(feature = "interest-answer", feature = "liveliness")))]
const LEAVES_OUT: u32 = 0;
#[cfg(any(feature = "interest-answer", feature = "liveliness"))]
const LEAVES_OUT_AT: u32 = u32::BITS - 6;

/// The bit of those that says the key expressions are none of what the walk tells, so the members
/// know the id of each key the group is told.
#[cfg(feature = "interest-answer")]
const KEYS_KNOWN: u32 = (InterestKinds::KEYEXPRS.bits() as u32) << LEAVES_OUT_AT;

/// Beside them: how many of the group's next JOINs its tokens are said behind
/// (`GroupNotes::say_tokens_owed`). No walk goes on for it, so it makes no row due.
#[cfg(feature = "liveliness")]
const TOKENS_BEHIND: u32 = 0b11 << TOKENS_BEHIND_AT;
#[cfg(not(feature = "liveliness"))]
const TOKENS_BEHIND: u32 = 0;
#[cfg(feature = "liveliness")]
const TOKENS_BEHIND_AT: u32 = u32::BITS - 10;

/// The bits of the place such a walk goes on from, past one.
const WALK_PLACE: u32 =
    !(DECLARATIONS_ALONE | NEWCOMERS | LEAVES_OUT | HELD | ANSWERED | TOKENS_BEHIND);

/// The place `at` past one, as the walk's word holds it beside its marks.
fn walk_place_past(at: usize) -> u32 {
    u32::try_from(at).map_or(WALK_PLACE, |at| at.saturating_add(1).min(WALK_PLACE))
}

/// Tell a group `change` as it is made ([`tell_group`], `GroupTx::tells`): `false` where the group
/// had no room for it and is to be owed it (`GroupTx::owe_telling`). An end is
/// told so where no row is kept past its going (`wz_told_at_once`), so none told again would be it.
fn tell_group_as_made<K: ?Sized + DynSink, C: ClockSource + 'static>(
    told: GroupDeclarations,
    push: &GroupTx<K, C>,
    change: &Delta<'_>,
) -> bool {
    let ends = matches!(
        change,
        Delta::KeyexprGone(_) | Delta::EntityGone { .. } | Delta::InterestEnds { .. }
    );
    let found = tell_group(told, push, change, &|said| {
        push.tells(said, Telling::AsMade)
    });
    if ends && !found {
        push.cells().count_told_drop();
        push.cells().count_unsaid();
    }
    found || ends
}

/// Tell a group whose declarations are `told`, through `push`, `change`, a change of the session's declarations as the links are told it
/// ([`Delta`]), in the group's own words, as the group's declarations say (the port's rules:
/// `GroupDeclarations`, the tokio engine's groups' too): the one body of what a group is told
/// of the session's declarations. A key expression's declaration is announced, and its
/// retraction told, when the group is told the session's keyexprs (`declares_keyexprs`). An
/// entity's declaration is announced by the id the declarations say (`announced_id`) and the
/// key a link is told, as the group names it (`names`), the `Declare` built by the session
/// core's builder (`DeclaredKind::declared`). A liveliness subscriber that asked for the
/// tokens alive as it was declared asks for them where the declarations ask liveliness
/// (`asks_for_liveliness`, `GroupTx::ask_on`); one that did not asks nothing, as every member
/// tells the group each token it declares, and so no end of either is told. A write
/// filter's ask of the members' declarations where they ask filters (`asks_for_filters`), as
/// a zenoh-pico peer puts its filter's Interest on its multicast transport
/// (`vendor/zenoh-pico/src/net/filtering.c` @
/// `uint8_t flags = interest_flag | _Z_INTEREST_FLAG_RESTRICTED | _Z_INTEREST_FLAG_CURRENT;`);
/// its end is its `Interest(Final)`. An entity's
/// retraction is told where the group's declarations retract (`retracts`), from the facts its
/// row handed as it went (`GroupGone`), by the id it was announced under and the key a link's
/// retraction names (`0` and the whole key for a literal), or, where a link is told its id
/// alone, the key it was announced on; the rest of a change is the links' alone. Best effort,
/// as a put on the group is: a key past the codec's bound is told nowhere. The group keeps no list of what it was asked: a member told
/// the end of an Interest it was not asked (one asked before this join of the group) has
/// nothing to end.
///
/// Whether the group had room for it, or is told nothing of it, as `send` offers it
/// (`GroupTx::tells`).
// Out of line: a change told now, one a plan's leg writes and one told again run this one body.
#[inline(never)]
fn tell_group<K: ?Sized + DynSink, C: ClockSource + 'static>(
    told: GroupDeclarations,
    push: &GroupTx<K, C>,
    change: &Delta<'_>,
    send: &dyn Fn(&OutboundMessage<'_>) -> PushOutcome,
) -> bool {
    // The declaration a member must hold to be told `declaration`, and the bytes of both's texts.
    let mut ahead = None;
    let declaration = match *change {
        #[cfg(feature = "group-key-form")]
        Delta::Keyexpr(..) | Delta::KeyexprGone(_) if push.naming().is_some() => return true,
        Delta::Keyexpr(id, keyexpr) if told.declares_keyexprs() => {
            let Some(mapping_id) = core::num::NonZero::new(id) else {
                return true;
            };
            LentDeclaration::Keyexpr {
                mapping_id,
                suffix: keyexpr,
            }
        }
        Delta::KeyexprGone(id) if told.declares_keyexprs() => {
            LentDeclaration::UndeclareKeyexpr { mapping_id: id }
        }
        Delta::Entity {
            kind,
            id,
            key,
            complete,
            origin,
        } => {
            let what = kind.on_group(complete);
            let Some(announced) = told.announced_id(what, id, origin) else {
                return true;
            };
            #[cfg(feature = "access-acl-multicast")]
            if told_refused(
                push,
                JudgedKind::Declare {
                    arm: kind.judged_arm(),
                    undeclare: false,
                },
                Some(key.text()),
            ) {
                return true;
            }
            let wire = key.wire();
            let key = push.names(told, key.text(), (wire.id(), wire.suffix()));
            kind.declared(announced, key.mapping_id, key.suffix, complete)
        }
        #[cfg(feature = "liveliness")]
        Delta::Ask { history: false, .. } if told.asks_for_liveliness() => {
            push.note_heeds(false);
            return true;
        }
        #[cfg(feature = "liveliness")]
        Delta::Ask {
            id,
            key,
            history: true,
            ..
        } if told.asks_for_liveliness() => {
            // Judged as the subscriber it is, whose tokens to come each member says unasked.
            #[cfg(feature = "access-acl-multicast")]
            if told_refused(
                push,
                JudgedKind::Interest {
                    current: true,
                    future: true,
                    tokens: true,
                },
                Some(key),
            ) {
                return true;
            }
            let sent = push.ask_on(
                InterestKinds::TOKENS,
                (u64::from(id), key),
                AsksBeside::NONE,
                send,
            );
            let sent = sent.map(found_room);
            // One that found no room is told again, and is none till then.
            if sent == Some(true) {
                push.note_heeds(true);
            }
            return sent.unwrap_or(true);
        }
        Delta::Filter {
            groups: Some(filter),
            ..
        } if told.asks_for_filters() => {
            #[cfg(feature = "access-acl-multicast")]
            if told_refused(
                push,
                JudgedKind::Interest {
                    current: true,
                    future: false,
                    tokens: false,
                },
                Some(filter.keyexpr),
            ) {
                return true;
            }
            let ask = GroupAsk::Filter {
                id: filter.id,
                queryables: matches!(filter.plane, Plane::Queryables { .. }),
                key: push.names(told, filter.keyexpr, filter.names),
            };
            return found_room(multicast_tx_ask(&ask, send));
        }
        Delta::InterestEnds {
            id, groups: true, ..
        } if told.asks_for_filters() => {
            #[cfg(feature = "access-acl-multicast")]
            if told_refused(
                push,
                JudgedKind::Interest {
                    current: false,
                    future: false,
                    tokens: false,
                },
                None,
            ) {
                return true;
            }
            return found_room(multicast_tx_ask(&GroupAsk::End { id }, send));
        }
        // The group keeps no list of what each member heard, and one may not have been announced the
        // entity (declared before that member joined, or while the group had no room). The end of an
        // id it does not hold ends zenoh-pico's transport
        // (`vendor/zenoh-pico/src/session/interest.c` @ `if (prev_decl == NULL) {`), so the
        // declaration goes ahead of it, which a member that holds the entity takes as the one it
        // holds. It names the key whole: such a member may not know the session's declaration of it
        // either. It answers an Interest nobody asked, so it is no news of an entity come alive
        // (`UNASKED_INTEREST_ID`).
        Delta::EntityGone {
            kind,
            id,
            names,
            groups: Some(gone),
            ..
        } if told.retracts() => {
            // A retraction carries no `complete` (`DeclaredKind::retracted`).
            let what = kind.on_group(false);
            let Some(announced) = told.announced_id(what, id, gone.origin) else {
                return true;
            };
            // Judged by the whole key it was announced on, which the group was told it by, and with it
            // the declaration ahead of it: a rule names one action for the two.
            #[cfg(feature = "access-acl-multicast")]
            if told_refused(
                push,
                JudgedKind::Declare {
                    arm: kind.judged_arm(),
                    undeclare: true,
                },
                Some(gone.key),
            ) {
                return true;
            }
            // The key a link's retraction names, and the key as it was announced where a link
            // is told the id alone: a group's retraction always names one.
            let names = match names {
                Some((mapping, rest)) => (mapping, Some(rest)),
                None => (
                    gone.wire.mapping,
                    Some(gone.wire.suffix).filter(|rest| !rest.is_empty()),
                ),
            };
            let key = push.names(told, gone.key, names);
            // A group holds no limits snapshot of its own: its key is bounded by the build's longest.
            let bound = wz_session_core::limits::MaxKeyexprBytesHeld::default();
            let suffix = key.suffix.unwrap_or("");
            let Some(named) = KeyexprExt::held(key.mapping_id, suffix, bound) else {
                return true;
            };
            #[cfg(feature = "group-key-form")]
            let known = push.names(GroupDeclarations::Entities, gone.key, (0, Some(gone.key)));
            #[cfg(not(feature = "group-key-form"))]
            let known = wz_session_core::declare_form::GroupKey::literal(gone.key);
            let whole = kind.declared(announced, known.mapping_id, known.suffix, gone.complete);
            ahead = Some((whole, gone.key.len().saturating_add(suffix.len())));
            kind.retracted(announced, Some(named))
        }
        _ => return true,
    };
    // One the wire cannot carry is not sent.
    let tell = |ahead: Option<WrittenDeclaration<'_, '_>>, written: WrittenDeclaration<'_, '_>| {
        found_room(multicast_tx_declaration_behind(ahead, written, send))
    };
    let form = push.declare_form();
    let mut said = ahead.as_ref().map(|(whole, text)| {
        let unasked = wz_session_core::extbound::UNASKED_INTEREST_ID;
        (whole.written_as(form).in_interest(Some(unasked)), *text)
    });
    // Two that share no frame go one behind the other, the end once the declaration found room.
    if let Some((whole, _)) = said.filter(|(_, text)| !push.holds_together(*text)) {
        if !tell(None, whole) {
            return false;
        }
        said = None;
    }
    tell(said.map(|(whole, _)| whole), declaration.written_as(form))
}

/// Tell the group whose face lies at `at` of `tables` and whose declarations are `told`, through
/// `tx`, offered at once, the end of each row it was told that went, in the order they went
/// (`replay::tell_group_ends`): whether it is owed none after it.
#[cfg(not(wz_told_at_once))]
fn tell_ends_of<K: ?Sized + DynSink, C: ClockSource + 'static, Abi: EngineCallbacks>(
    tables: &mut super::CoopTables<Abi>,
    at: usize,
    told: GroupDeclarations,
    tx: &GroupTx<K, C>,
) -> bool {
    super::replay::tell_group_ends(tables, at, &mut |end| {
        tell_group(told, tx, end, &|said| tx.tells(said, Telling::Again))
    })
}

/// Tell the group `group`, its face's place in `tables` and which of the session's groups it is, whose
/// declarations are `told`, through `tx`, offered at once, what it was never told: the ends of the rows
/// it was told that went ([`tell_ends_of`]), so an id is retracted before a declaration takes it, then
/// each declaration that stands and it is not held as told, in the order a peer is told them
/// (`replay::tell_group_held`). Whether none is left.
#[cfg(not(wz_told_at_once))]
fn tell_held_of<K: ?Sized + DynSink, C: ClockSource + 'static, Abi: EngineCallbacks>(
    tables: &mut super::CoopTables<Abi>,
    group: (usize, NthGroup),
    told: GroupDeclarations,
    tx: &GroupTx<K, C>,
) -> bool {
    tell_ends_of(tables, group.0, told, tx)
        && super::replay::tell_group_held(tables, group, &mut |change| {
            tell_group(told, tx, change, &|said| tx.tells(said, Telling::Again))
        })
}

/// A write filter's ask of each group's members' declarations, its texts borrowed from the
/// filter's row, which keeps the id and the name the groups are asked by ([`Delta::Filter`]).
#[cfg(test)]
pub(super) type FilterAsk<'a> = wz_session_control::FilterAsk<&'a str>;

/// What a group is told of an entity retracted, its texts borrowed from the facts its row handed
/// as it went, so it is told after the row and the declarations it held went. Its kind is the
/// retraction's own (`Delta::EntityGone`).
#[cfg(any(wz_told_at_once, test))]
pub(super) type Gone<'t> = wz_session_control::GroupGone<&'t str>;

/// What a group is told of the entity `facts` hands ([`Retracting`]): the traffic it took, its
/// key whole, the form the peers were told that key by, which the row's declaration may have
/// gone with, and whether a queryable answered for the whole of its key.
#[cfg(any(wz_told_at_once, test))]
pub(super) fn gone_of<K: KeyBacking>(facts: &Retracting<K>) -> Gone<'_> {
    Gone {
        origin: facts.origin(),
        key: facts.key(),
        wire: facts.wire_form().into(),
        complete: facts.complete(),
    }
}

/// One publication the session puts on its groups.
#[derive(Clone, Copy)]
pub(super) struct GroupPut<'a> {
    pub(super) keyexpr: &'a str,
    /// How the session's peers were told the key, which a group told the session's keyexprs is
    /// told it by too.
    pub(super) wire: &'a WireKey,
    pub(super) payload: &'a [u8],
    pub(super) kind: SampleKind,
    pub(super) meta: &'a PushMetadata<'a>,
    pub(super) reliable: bool,
    pub(super) priority: Priority,
    /// The buffer the payload lies in, which a group of shared memory is sent the descriptor of
    /// (`GroupTx::publish`).
    pub(super) shm: super::InShm<'a>,
    /// The caller's report of the put's sends, link by link, which each group's leg notes; `None`
    /// for a put that states none.
    #[cfg(wz_write_reports)]
    pub(super) report: Option<&'a super::link_report::ReportedLegs<'a>>,
}

/// The longest a read waits in a group's receive with the session's wake left out of its wait, in
/// milliseconds: what the wake would have ended at once (a get another
/// thread asks, a stop of the read task, the session's close) is served no later, as zenoh-pico's
/// read task serves it once its socket's default timeout ends a receive
/// (`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(Z_CONFIG_SOCKET_TIMEOUT 100`).
pub(super) const WAKE_LEFT_MOST_MS: u32 = 100;

/// How long a read's wait `on`, bounded at `us` microseconds, waits in a group's receive
/// (`GroupStep::waits_until`), or `None` where it is made on its entries: its one link input is a group's
/// whose receive `awaits` it, and nothing lies beside it but the session's wake `wake`, which then
/// leaves the wait, whose bound is then at most [`WAKE_LEFT_MOST_MS`]. A read that waited on both
/// would make two system calls a datagram, the wait and the receive, and turn the whole session
/// after each, where zenoh-pico's read task makes one receive a datagram. `wake` is `None` where
/// the wake must stay (a clock the program moves, whose word only the wake carries) or the
/// session has none.
#[cfg(feature = "multicast-beside-unicast")]
pub(super) fn awaited_alone(
    on: &mut wz_runtime_coop::faces::WaitRows,
    us: u64,
    wake: Option<LinkWait>,
    awaits: impl Fn(&LinkWait) -> bool,
) -> Option<u64> {
    match &on[..] {
        [only] => awaits(only).then_some(us),
        [only, beside] if wake.is_some_and(|wake| wake == *beside) && awaits(only) => {
            on.truncate(1);
            Some(us.min(u64::from(WAKE_LEFT_MOST_MS).saturating_mul(1_000)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod steps_tests {
    use core::cell::Cell;

    use super::{is_near, LetGo};

    /// The time the members may let go of a node at is kept early by less than a turn of the word and
    /// never late, and a time past the word is none. Turned red by a time cut to the word's low bits, or
    /// rounded up (`LetGo::set`).
    #[test]
    fn a_let_go_time_is_kept_no_later_than_it_was_told() {
        let mark = LetGo(Cell::new(LetGo::NEVER));
        assert!(!mark.by(u64::MAX), "none told yet");
        for told in [0, 15, 16, 4_999, 1 << 33] {
            mark.set(told);
            let kept = mark.at_ms().expect("a time told");
            assert!(kept <= told && told - kept < LetGo::GRAIN_MS, "{told}");
            assert!(mark.by(told) && mark.by(kept));
            assert!(kept == 0 || !mark.by(kept - 1), "{told}");
        }
        mark.set(u64::MAX);
        assert_eq!(mark.at_ms(), None, "never");
    }

    /// A JOIN is near for its time apart, across the turn of the word it is kept in too. Turned red by
    /// a time compared whole with the word (`is_near`).
    #[test]
    fn a_join_is_near_until_its_time_apart_is_over() {
        use wz_session_core::multicast_dispatch::JOIN_APART_MS;
        for at in [0, 7_000, u64::from(u32::MAX) - 3, (1 << 32) + 9] {
            assert!(is_near(at as u32, at) && is_near(at as u32, at + JOIN_APART_MS - 1));
            assert!(!is_near(at as u32, at + JOIN_APART_MS));
        }
    }
}

#[cfg(test)]
mod looks_tests {
    use super::{Looks, Told};

    /// A group's interface is asked for at once where a send was refused, a twentieth of a second
    /// apart for a second while it is away, and then as far apart as the joins are tried; one found
    /// back is told so once, and asked for again no sooner than a twentieth of a second after.
    /// CONTROL: with nothing refused and nothing away none is due. Turned red by a pace that does
    /// not slow, by one that asks at each step, or by a return told of an interface that never left.
    #[test]
    fn an_interface_away_is_asked_for_soon_for_a_second_and_then_as_joins_are_tried() {
        const LATER_US: u64 = 1_000_000;
        let told = |refused, changed| Told { refused, changed };
        let (nothing, refused, changed) =
            (told(false, false), told(true, false), told(false, true));
        let mut looks = Looks::default();
        assert!(
            !looks.are_due(5, nothing, LATER_US),
            "CONTROL: nothing was told"
        );
        assert!(looks.are_due(5, refused, LATER_US) && looks.are_due(5, changed, LATER_US));
        assert!(!looks.found(false, 5), "it never left");
        let due = |looks: Looks, told| looks.due_us(told, LATER_US);
        assert_eq!(due(looks, nothing), u64::MAX, "CONTROL: it stands");
        assert_eq!(due(looks, refused), 5 + Looks::APART_US, "not at each send");
        assert_eq!(
            due(looks, changed),
            5 + Looks::APART_US,
            "nor at each notice"
        );
        let mut now_us = 5 + Looks::APART_US;
        for _ in 0..Looks::SOON {
            assert!(looks.are_due(now_us, nothing, LATER_US) || looks.away == 0);
            assert!(!looks.found(true, now_us), "away");
            assert_eq!(due(looks, nothing), now_us + Looks::APART_US);
            now_us += Looks::APART_US;
        }
        assert!(!looks.found(true, now_us), "away");
        assert_eq!(due(looks, refused), now_us + LATER_US, "away for long");
        assert_eq!(
            due(looks, changed),
            now_us + Looks::APART_US,
            "a notice is news"
        );
        now_us += LATER_US;
        assert!(looks.found(false, now_us), "it is back");
        assert!(!looks.found(false, now_us), "told once");
    }
}

#[cfg(test)]
mod row_cells_tests {
    use super::*;

    /// A join renews the row's cells where they lie as a join not begun: an input marked,
    /// an end, a JOIN asked and a frame owed the next step, each left by the join before, read as
    /// none, and an end read once is a join to come's no more. The CONTROL is each read before the
    /// renewal. Turned red by a renewal that leaves one of them (`RowCells::renew`), or an end
    /// read that is not marked so (`JoinEnd::take`).
    #[test]
    fn a_join_renews_the_rows_cells_as_a_join_not_begun() {
        let mut row = RowCells::new(TEST_LIFE);
        let (held, slot) = held_alone();
        row.took.at(held).set(true);
        row.end.write(slot);
        row.ask_join();
        #[cfg(wz_tx_coalesce)]
        assert!(row.owe_drive() && row.owes_drive(), "CONTROL: a frame owed");
        assert!(
            row.took.at(held).get() && row.end.written(),
            "CONTROL: the join before left its marks"
        );
        assert!(row.end.came() && !row.end.is_over(), "its end unread");
        assert!(row.end.take(held), "its end read");
        assert!(row.end.is_over(), "CONTROL: an end read once");
        row.renew();
        assert!(!row.end.came(), "a join that runs");
        #[cfg(wz_tx_coalesce)]
        assert!(!row.owes_drive(), "no frame owed");
        assert!(!row.took.at(held).get(), "no input marked");
        assert!(!row.end.written(), "no end");
        assert!(!row.awaits(JOIN_ASKED), "no JOIN asked");
    }

    /// A join renews what the rules govern the join before by: its subject, its egress chain and
    /// its rate chain, so a join the session no longer governs is judged by no rule. The CONTROL
    /// is each read before the renewal. Turned red by a renewal that leaves the subject
    /// (`governs`) or the egress chain (`egress`) of the join before, or the rate chain made
    /// on its first ask.
    #[cfg(feature = "access-acl-multicast")]
    #[test]
    fn a_join_renews_what_the_rules_governed_the_join_before_by() {
        let mut row = RowCells::new(TEST_LIFE);
        assert!(
            !row.governs() && row.egress().is_none(),
            "a row no join governed"
        );
        let _ = row.governed.set(LinkSubject::UNKNOWN);
        let _ = row.egress.set(InterceptorChain::new());
        #[cfg(feature = "access-downsampling")]
        let _ = row.rate.set(InterceptorChain::new());
        assert!(row.governs() && row.egress().is_some(), "CONTROL: governed");
        #[cfg(feature = "access-downsampling")]
        assert!(row.rate.get().is_some(), "CONTROL: a rate chain made");
        row.renew();
        assert!(!row.governs(), "no subject");
        assert!(row.egress().is_none(), "no egress chain");
        #[cfg(feature = "access-downsampling")]
        assert!(row.rate.get().is_none(), "no rate chain");
    }

    /// A governed group as its rules read each member: no zid and no name, its link's subject,
    /// and the one rate chain of the row. Turned red by a peer that answers a zid or a name, or
    /// lends a subject that is not the one `RowCells::govern` wrote.
    #[cfg(feature = "access-acl-multicast")]
    #[test]
    fn a_governed_groups_member_is_read_as_the_group() {
        use super::super::ingress::FacePeer;
        let row = RowCells::new(TEST_LIFE);
        let _ = row.governed.set(LinkSubject::UNKNOWN);
        assert!(row.peer_zid_routing().is_none(), "no zid");
        assert!(row.peer_username().is_none(), "no name");
        let mut lent = None;
        row.lend_link_subject(&mut |subject| lent = Some(subject.cloned()));
        assert_eq!(lent, Some(Some(LinkSubject::UNKNOWN)));
        #[cfg(feature = "access-downsampling")]
        assert!(
            core::ptr::eq(row.ingress_rate().expect("the group's chain"), &row.rate),
            "the row's one rate chain"
        );
    }

    /// What a holder of another guard than the writer's reads of a row's cells are words: the end,
    /// which the send part reads under the send place alone, and the mark of the program's room,
    /// which the read writes with the session's lock let go of. Turned red by one of them held as a
    /// cell, which the test does not compile with.
    #[test]
    fn what_two_guards_reach_of_a_rows_cells_are_words() {
        fn shared<T: Sync>(_: &T) {}
        let row = RowCells::new(TEST_LIFE);
        shared(&row.end);
        shared(&row.for_room);
    }

    /// What a join dropped is counted a message told apart from a reply, and a join that begins
    /// counts its own from none. Turned red by a reply counted as a message or the reverse
    /// (`RowCells::count_told_drop`, `RowCells::count_reply_drop`), or a renewal that leaves them
    /// (`RowCells::renew`).
    #[cfg(feature = "link-facts")]
    #[test]
    fn a_groups_drops_are_counted_apart_from_its_replies() {
        let mut row = RowCells::new(TEST_LIFE);
        row.count_told_drop();
        row.count_told_drop();
        row.count_reply_drop();
        let counted = |row: &RowCells| {
            (
                row.drops.told.load(Ordering::Relaxed),
                row.drops.replies.load(Ordering::Relaxed),
            )
        };
        assert_eq!(counted(&row), (2, 1));
        row.renew();
        assert_eq!(counted(&row), (0, 0), "a join's own");
    }

    /// The frame a message left open is owed the session's next step once however many messages
    /// ride it, so the row is armed for the first alone, and a step that reached the stage owes
    /// none. Turned red by an owe that answers fresh twice (`RowCells::owe_drive`), or a reach that
    /// leaves the owe (`RowCells::drove`).
    #[cfg(wz_tx_coalesce)]
    #[test]
    fn a_frame_left_open_is_owed_the_next_step_once() {
        let row = RowCells::new(TEST_LIFE);
        assert!(!row.owes_drive(), "none owed before a message");
        assert!(row.owe_drive(), "the first message asks for the step");
        assert!(!row.owe_drive(), "the messages riding it do not");
        assert!(row.owes_drive());
        row.drove();
        assert!(!row.owes_drive(), "the step sent it");
        assert!(row.owe_drive(), "the next frame asks again");
    }
}

#[cfg(test)]
mod side_tests {
    use super::*;

    /// A receive half on socket 7, whose receive waits or not.
    struct Waiting(bool);

    impl GroupReceive for Waiting {
        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }

        fn input_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(7))
        }

        fn awaits_input(&self) -> bool {
            self.0
        }

        fn close(&mut self) {}
    }

    /// A read waits in a group's receive only for the half's own input, on a half whose receive
    /// waits; it waits on any other input, or on a half whose receive returns at once, as it did.
    /// Turned red by a read that waits in a receive that returns at once (`awaits_own_input` without
    /// `GroupReceive::awaits_input`), which would turn the read with no wait at all, or in the
    /// receive of a group for another socket's input.
    #[test]
    fn a_read_waits_in_a_groups_receive_only_for_its_own_input() {
        let own = LinkWait::input(WaitOn::Socket(7));
        let awaits = |rx: &Waiting, wait: &LinkWait| {
            awaits_own_input(rx) && rx.input_wait().map(LinkWait::input) == Some(*wait)
        };
        assert!(awaits(&Waiting(true), &own));
        assert!(
            !awaits(&Waiting(false), &own),
            "a receive that returns at once"
        );
        assert!(
            !awaits(&Waiting(true), &LinkWait::input(WaitOn::Socket(8))),
            "another socket's input"
        );
    }
}

#[cfg(all(test, feature = "multicast-beside-unicast"))]
mod awaited_alone_tests {
    use super::*;
    use alloc::vec;

    /// The group's socket, which its receive waits on.
    const GROUP: LinkWait = LinkWait::input(WaitOn::Socket(7));
    /// The session's wake.
    const WAKE: LinkWait = LinkWait::input(WaitOn::Wake(3));

    fn rows(list: alloc::vec::Vec<LinkWait>) -> wz_runtime_coop::faces::WaitRows {
        list.into()
    }

    fn group_awaits(wait: &LinkWait) -> bool {
        *wait == GROUP
    }

    /// A wait on the group's input alone is answered in its receive, and one on the group's input
    /// with the session's wake beside it too, the wake left out of it and its bound held to
    /// `WAKE_LEFT_MOST_MS`. Turned red by a wait that keeps the wake beside a group it answers in
    /// the receive (`awaited_alone` without its truncate), by one that still waits on both, or by
    /// one that waits its whole bound with no wake to end it (a close of a quiet session would
    /// wait it out).
    #[test]
    fn a_wait_on_a_group_and_the_wake_is_answered_in_the_groups_receive() {
        let mut alone = rows(vec![GROUP]);
        assert_eq!(
            awaited_alone(&mut alone, 5_000_000, Some(WAKE), group_awaits),
            Some(5_000_000),
            "a wait with no wake keeps its whole bound"
        );
        assert_eq!(alone, [GROUP]);
        let mut beside = rows(vec![GROUP, WAKE]);
        assert_eq!(
            awaited_alone(&mut beside, 5_000_000, Some(WAKE), group_awaits),
            Some(u64::from(WAKE_LEFT_MOST_MS) * 1_000),
            "what the wake ends is served within the bound"
        );
        assert_eq!(beside, [GROUP], "the wake left the wait");
        let mut short = rows(vec![GROUP, WAKE]);
        assert_eq!(
            awaited_alone(&mut short, 30_000, Some(WAKE), group_awaits),
            Some(30_000)
        );
    }

    /// The wake stays, and the wait is made on its entries, where the session must keep it (no
    /// wake given), where another link or port lies beside the group, where what lies beside the
    /// group is not the session's wake, and where the group's receive does not wait. Turned red by
    /// a wait that leaves out a wake the program's clock needs, or answers in one group's receive a
    /// wait that also has another link to read.
    #[test]
    fn the_wake_stays_where_the_wait_is_not_the_groups_alone() {
        let mut kept = rows(vec![GROUP, WAKE]);
        assert_eq!(
            awaited_alone(&mut kept, 5_000_000, None, group_awaits),
            None
        );
        assert_eq!(kept, [GROUP, WAKE], "a wake the session must keep");
        let other = LinkWait::input(WaitOn::Socket(9));
        let mut links = rows(vec![other, GROUP, WAKE]);
        assert_eq!(
            awaited_alone(&mut links, 5_000_000, Some(WAKE), group_awaits),
            None
        );
        assert_eq!(links, [other, GROUP, WAKE], "the wait is left as it was");
        let mut not_the_wake = rows(vec![GROUP, other]);
        assert_eq!(
            awaited_alone(&mut not_the_wake, 5_000_000, Some(WAKE), group_awaits),
            None
        );
        assert_eq!(not_the_wake, [GROUP, other]);
        let mut unwaited = rows(vec![GROUP, WAKE]);
        assert_eq!(
            awaited_alone(&mut unwaited, 5_000_000, Some(WAKE), |_| false),
            None
        );
        assert_eq!(unwaited, [GROUP, WAKE], "a receive that does not wait");
        let mut none = rows(vec![]);
        assert_eq!(
            awaited_alone(&mut none, 5_000_000, Some(WAKE), group_awaits),
            None
        );
    }
}

#[cfg(test)]
mod place_tests {
    use super::*;
    use alloc::rc::Rc;
    use core::cell::RefCell;
    use wz_runtime_coop::reassembly_rx::{CoopReassembly, Fragment, IngestOutcome};
    use wz_session_core::driver_loop::EventSink;
    use wz_session_core::extfragment::FragmentMarkers;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::link::LostCause;
    use wz_session_core::multicast_dispatch::multicast_chain_key;
    use wz_session_core::multicast_join::{encode_join_into_slice, JOIN_MAX_BYTES};
    use wz_session_core::multicast_params::MulticastOutcome;
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::reassembly_dispatch::ReassemblyConfig;
    use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
    use wz_session_core::sn::{mask_from_res, MulticastTxConduits};
    use wz_session_core::wire_const::{T_MID_CLOSE, T_MID_JOIN};

    /// A clock that never moves: the beacon's cadence and the steps are what move the tests.
    #[derive(Clone, Default)]
    struct Frozen;

    impl ClockSource for Frozen {
        fn now_us(&self) -> u64 {
            0
        }
    }

    /// What the group's socket took, in order, and what the link did.
    #[derive(Default)]
    struct Wire {
        seen: alloc::vec::Vec<alloc::vec::Vec<u8>>,
        /// The link does not open.
        refuses: bool,
        /// The carrier went away.
        carrier_down: bool,
        /// The session released the link.
        closed: bool,
        /// What the socket holds to be received, each with the address it came from.
        inbound: alloc::collections::VecDeque<(alloc::vec::Vec<u8>, SocketAddr)>,
    }

    struct Socket(Rc<RefCell<Wire>>);

    impl GroupTransport for Socket {
        fn open(&mut self) -> bool {
            !self.0.borrow().refuses
        }

        fn close(&mut self) {
            self.0.borrow_mut().closed = true;
        }

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            !self.0.borrow().carrier_down
        }

        fn send_to_group(&mut self, datagram: &[u8]) {
            self.0.borrow_mut().seen.push(datagram.to_vec());
        }

        fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            let Some((datagram, from)) = self.0.borrow_mut().inbound.pop_front() else {
                return false;
            };
            f(&datagram, from);
            true
        }
    }

    /// A sink that takes every event and keeps none.
    struct Quiet;

    impl EventSink for Quiet {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {}

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// The hand a step's reads are walked into over a sink of events: what the walk reads handed
    /// to the sink, which answers whether it takes another.
    struct SinkHand<'e>(&'e mut dyn EventSink);

    impl EventSink for SinkHand<'_> {
        fn record(&mut self, record: wz_session_core::driver_loop::InPlaceRecord<'_, '_>) {
            self.0.record(record);
        }

        fn event(&mut self, event: IterationEvent<'_, '_>) {
            self.0.event(event);
        }

        fn hold(&mut self) {
            self.0.hold();
        }

        fn fragment(&mut self, fragment: wz_session_core::driver_loop::InPlaceFragment<'_>) {
            self.0.fragment(fragment);
        }

        fn end_records(&mut self) {
            self.0.end_records();
        }

        fn takes_another(&mut self) -> bool {
            self.0.takes_another()
        }

        fn takes_units(&mut self, begun: bool) {
            self.0.takes_units(begun);
        }
    }

    /// A group whose beacon is due a second after the last.
    fn params() -> MulticastParams {
        MulticastParams {
            whatami: wz_session_core::WhatAmI::Peer,
            zid: wz_session_core::session_zid::SessionZid::from_array([0xAA, 0xBB, 0xCC, 0xDD]),
            lease_ms: 5_000,
            join_interval_ms: 1_000,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: TxQueueConf::of_snapshot(&SessionPolicy::defaults(), &SessionLimits::BUILD),
            link_rx: LinkRxConf::default(),
            max_sessions: None,
            policy: SessionPolicy::defaults(),
            limits: SessionLimits::BUILD,
        }
    }

    /// The host of a step in these tests: its beacon written from the session's own parameters, as
    /// a stage that sent nothing yet states it, and nothing else of its own.
    struct Beacon;

    impl<L: wz_session_core::group_step::GroupLink + ?Sized> GroupHost<L> for Beacon {
        fn offer_held<R: MulticastStatsRecorder + ?Sized>(&mut self, _: &mut L, _: &R) -> bool {
            false
        }

        // It keeps no mark of what it sent: its ticks end with no KeepAlive.
        fn write_own<R: MulticastStatsRecorder + ?Sized>(
            &mut self,
            link: &mut L,
            sends: OwnSends<'_>,
            stats: &R,
        ) -> bool {
            let Some(params) = sends.join else {
                return true;
            };
            let conduits = MulticastTxConduits::new(mask_from_res(params.seq_num_res));
            let mut beacon = [0u8; JOIN_MAX_BYTES];
            if let Some(join) = encode_join_into_slice(params, &conduits, &mut beacon)
                .ok()
                .and_then(|len| beacon.get(..len))
            {
                link.send_to_group(join);
                stats.datagram_sent(join.len(), 1);
            }
            true
        }
    }

    /// The counters of a group's transmit state, left to the heap for as long as the tests run, as
    /// a session's row holds them.
    #[cfg(feature = "transport-stats")]
    fn idle_stats() -> InRow<RunStats> {
        let held: &'static wz_session_core::stats::TransportStats =
            alloc::boxed::Box::leak(alloc::boxed::Box::default());
        InRow::of(held)
    }

    /// The cells of a join, left to the heap for as long as the tests run, as a session's row
    /// holds them.
    fn join_cells() -> JoinShared {
        InRow::of(alloc::boxed::Box::leak(alloc::boxed::Box::new(
            RowCells::new(TEST_LIFE),
        )))
    }

    /// `params` where a group's transmit state would hold them, for as long as the test runs.
    fn held_params(params: MulticastParams) -> InRow<MulticastParams> {
        InRow::of(alloc::boxed::Box::leak(alloc::boxed::Box::new(params)))
    }

    /// What a join writes of its session in the group's place (`GroupPlace::join`), what its
    /// session reads of the group's row (`RowSeed`), and the word its open is lent for its due
    /// (`GroupPlace::open`).
    struct Seed<T> {
        transport: T,
        params: InRow<MulticastParams>,
        shared: JoinShared,
        #[cfg(feature = "transport-stats")]
        stats: InRow<RunStats>,
        due: Option<DueLend<LinkWord>>,
        table: core::ptr::NonNull<MemberPlace>,
    }

    /// What a test's session reads of its group's row, as its last build seeded it.
    #[derive(Clone, Copy)]
    struct RowSeed {
        params: InRow<MulticastParams>,
        shared: JoinShared,
        #[cfg(feature = "transport-stats")]
        stats: InRow<RunStats>,
        table: core::ptr::NonNull<MemberPlace>,
    }

    impl RowSeed {
        /// A row of its own, which no build seeded.
        fn idle() -> Self {
            Self {
                params: held_params(params()),
                shared: join_cells(),
                #[cfg(feature = "transport-stats")]
                stats: idle_stats(),
                table: core::ptr::NonNull::from(member_place()),
            }
        }

        /// The row as the session reads it at each open, step and stop.
        fn run(&self) -> RunRow<'_> {
            RunRow {
                // SAFETY: the table is left to the heap for as long as the tests run.
                table: unsafe { self.table.as_ref() },
                params: &self.params,
                cells: &self.shared,
                slot: held_alone().1,
                #[cfg(feature = "transport-stats")]
                stats: &*self.stats,
                #[cfg(feature = "link-times")]
                keep_alives: None,
                #[cfg(feature = "group-key-form")]
                list: None,
            }
        }
    }

    /// A group's place as a test holds it: the place, and the row its session reads, which each
    /// open, step and stop is handed as the read slot hands the group's row.
    struct Placed<T> {
        place: GroupPlace<T>,
        row: RowSeed,
    }

    impl<T> Placed<T> {
        /// A place that holds no session, over a row of its own.
        fn empty() -> Self {
            Self {
                place: GroupPlace::empty(NextNumbers::default()),
                row: RowSeed::idle(),
            }
        }
    }

    impl<T> core::ops::Deref for Placed<T> {
        type Target = GroupPlace<T>;

        fn deref(&self) -> &GroupPlace<T> {
            &self.place
        }
    }

    impl<T> core::ops::DerefMut for Placed<T> {
        fn deref_mut(&mut self) -> &mut GroupPlace<T> {
            &mut self.place
        }
    }

    /// Write `seed`'s session in `placed`, which holds none, over the row it seeds, and open it, as
    /// a join and the seat after it do.
    fn build<T: GroupTransport>(placed: &mut Placed<T>, seed: Seed<T>) {
        let Seed {
            transport,
            params,
            shared,
            #[cfg(feature = "transport-stats")]
            stats,
            due,
            table,
        } = seed;
        assert!(placed.vacant(&shared), "a join finds the place empty");
        placed.row = RowSeed {
            params,
            shared,
            #[cfg(feature = "transport-stats")]
            stats,
            table,
        };
        let Placed { place, row } = placed;
        place.join(transport);
        place.open(
            due,
            row.run(),
            #[cfg(feature = "routing-namespace")]
            None,
        );
    }

    /// A join's session over `wire`, sharing the cells `shared` with its face.
    fn seed(wire: &Rc<RefCell<Wire>>, shared: &JoinShared) -> Seed<Socket> {
        Seed {
            transport: Socket(Rc::clone(wire)),
            params: held_params(params()),
            shared: *shared,
            #[cfg(feature = "transport-stats")]
            stats: idle_stats(),
            due: None,
            table: core::ptr::NonNull::from(member_place()),
        }
    }

    /// A place of a group's member table that holds none yet, left to the heap for as long as the
    /// tests run, as a row of the session's table of groups holds one.
    fn member_place() -> &'static MemberPlace {
        MemberPlace::init_in_keyed(
            alloc::boxed::Box::leak(alloc::boxed::Box::<MemberPlace>::new_uninit()),
            member_keys(),
        )
    }

    /// What a session draws for the groups the tests make.
    fn drawn() -> GroupsDrawn {
        GroupsDrawn {
            member_keys: member_keys(),
            life: TEST_LIFE,
        }
    }

    /// The keys of a member table's index the tests make: what a session draws for it, of a
    /// source of constant bytes.
    fn member_keys() -> MemberKeys {
        use wz_session_core::entropy::{EntropySource, EntropyUnavailable};
        struct Constant;
        impl EntropySource for Constant {
            fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                buf.fill(0x5e);
                Ok(())
            }
        }
        <crate::PeerGrowth as TableGrowth>::draw_index_keys(&mut Constant)
            .expect("a source of constant bytes gives")
    }

    /// The member table `members` holds, as the group's face reads it.
    fn table_of(members: &MemberPlace) -> &MemberTable {
        // SAFETY: read on this thread, while no step of the table is under way.
        unsafe { members.read() }.expect("a session built the table")
    }

    /// A sink that, at each member the walk admits, reads how many members the group's table
    /// holds, as the session's readers read it while a record is handed out.
    struct Reading {
        members: &'static MemberPlace,
        seen: alloc::vec::Vec<usize>,
    }

    impl EventSink for Reading {
        fn event(&mut self, event: IterationEvent<'_, '_>) {
            if matches!(event, IterationEvent::MulticastPeerArrived(_)) {
                self.seen.push(table_of(self.members).members().count());
            }
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// The first beacon of a member of the group, which another session in a place of its own
    /// sends.
    fn member_beacon(shell: &Shell) -> alloc::vec::Vec<u8> {
        member_beacon_of(shell, [0x11, 0x22, 0x33, 0x44])
    }

    /// The first beacon of the member `zid` names.
    fn member_beacon_of(shell: &Shell, zid: [u8; 4]) -> alloc::vec::Vec<u8> {
        let member_wire = Rc::new(RefCell::new(Wire::default()));
        let member_shared = join_cells();
        let mut member = Placed::empty();
        let member_params = MulticastParams {
            zid: wz_session_core::session_zid::SessionZid::from_array(zid),
            ..params()
        };
        // The JOIN states the session's own parameters, the member's zid: one of the receiving
        // session's would be read as the session's own JOIN and admit no member.
        build(
            &mut member,
            Seed {
                params: held_params(member_params),
                ..seed(&member_wire, &member_shared)
            },
        );
        assert!(shell.step(&mut member).is_none());
        let join = member_wire.borrow().seen[0].clone();
        join
    }

    /// A member's lease is judged at its due whatever the step reads, as a link's is: a member that
    /// fell silent goes once a whole lease passed since it was heard, on a step that reads another
    /// member's datagram. The CONTROL is the step before its lease passed, which keeps both.
    /// Turned red by a lease judged only on a step that read nothing
    /// (`group_step::GroupStep::step`).
    #[test]
    fn a_silent_members_lease_is_judged_at_its_due_on_a_step_that_reads_another() {
        let shell = Shell::new();
        let silent = member_beacon_of(&shell, [0x11, 0x22, 0x33, 0x44]);
        let talking = member_beacon_of(&shell, [0x55, 0x66, 0x77, 0x88]);
        let at_silent = SocketAddr::from(([127, 0, 0, 1], 7447));
        let at_talking = SocketAddr::from(([127, 0, 0, 1], 7448));
        let members = member_place();
        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut group = Placed::empty();
        build(
            &mut group,
            Seed {
                table: core::ptr::NonNull::from(members),
                ..seed(&wire, &shared)
            },
        );
        let mut arrive = |datagram: &alloc::vec::Vec<u8>, from: SocketAddr, at_ms: u64| {
            shell.now_us.set(at_ms * 1_000);
            wire.borrow_mut()
                .inbound
                .push_back((datagram.clone(), from));
            assert!(shell.step(&mut group).is_none());
        };
        arrive(&silent, at_silent, 0);
        arrive(&talking, at_talking, 0);
        assert_eq!(table_of(members).members().count(), 2);
        arrive(&talking, at_talking, 4_000);
        assert_eq!(
            table_of(members).members().count(),
            2,
            "CONTROL: no lease passed yet"
        );
        arrive(&talking, at_talking, 6_000);
        let left: alloc::vec::Vec<SocketAddr> =
            table_of(members).members().map(|m| m.addr).collect();
        assert_eq!(
            left,
            [at_talking],
            "the silent member's lease passed at 5,001"
        );
    }

    /// A group's read asks its sink before each datagram, as before each record of one: a sink
    /// that takes no other, as a session that closed takes none, leaves the socket's datagram
    /// unread, and the read did not end on its bound. The CONTROL is the same datagram read by a
    /// sink that takes it. Turned red by a read that receives before it asks
    /// (`group_step::GroupStep::step`).
    #[test]
    fn a_groups_read_leaves_a_datagram_unread_once_its_sink_takes_no_other() {
        struct Closed;

        impl EventSink for Closed {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn takes_another(&mut self) -> bool {
                false
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let shell = Shell::new();
        let beacon = member_beacon(&shell);
        let from = SocketAddr::from(([127, 0, 0, 1], 7447));
        let members = member_place();
        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = Placed::empty();
        build(
            &mut place,
            Seed {
                table: core::ptr::NonNull::from(members),
                ..seed(&wire, &shared)
            },
        );
        wire.borrow_mut().inbound.push_back((beacon, from));
        assert!(shell.step_into(&mut place, &mut Closed).is_none());
        assert_eq!(
            wire.borrow().inbound.len(),
            1,
            "the datagram stays in the socket"
        );
        assert!(!place.read_to_bound());
        assert_eq!(table_of(members).members().count(), 0);
        assert!(shell.step(&mut place).is_none());
        assert!(
            wire.borrow().inbound.is_empty(),
            "CONTROL: a sink that takes it reads it"
        );
        assert_eq!(table_of(members).members().count(), 1);
    }

    /// The sink a step hands a member's arrival to reads the group's member table, as the face
    /// reads it under the session's lock, and finds the member there: the step admits it before it
    /// hands the arrival out, and holds the table shared while it does. The CONTROL is the read
    /// before the step, which finds none. Turned red by an arrival handed out before the
    /// admission, or a step that walks a table other than the face's (`GroupPlace::step`).
    #[test]
    fn a_sink_reading_the_table_during_a_hand_out_sees_the_admitted_member() {
        let shell = Shell::new();
        let join = member_beacon(&shell);
        let members = member_place();
        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut group = Placed::empty();
        build(
            &mut group,
            Seed {
                table: core::ptr::NonNull::from(members),
                ..seed(&wire, &shared)
            },
        );
        assert_eq!(
            table_of(members).members().count(),
            0,
            "CONTROL: no member yet"
        );
        wire.borrow_mut()
            .inbound
            .push_back((join, SocketAddr::from(([127, 0, 0, 1], 7447))));
        let mut reading = Reading {
            members,
            seen: alloc::vec::Vec::new(),
        };
        assert!(shell.step_into(&mut group, &mut reading).is_none());
        assert_eq!(
            reading.seen,
            [1],
            "the arriving member is in the table the sink reads"
        );
    }

    /// A step's walk lets the hold of the row's send place its own sends leave through go once
    /// those sends are made, before the first datagram it reads is handed out: its reads are made
    /// once for the whole walk, the hold handed to them with it (`GroupPlace::walk`). The CONTROL is
    /// the beacon of the first step, written before the hold is let go. Turned red by a walk that
    /// hands a member's arrival out while the hold stands (`GroupHost::sent` after the first
    /// record), or one that lets the hold go before its own sends.
    #[test]
    fn a_steps_walk_lets_its_hold_go_before_it_hands_out_what_it_read() {
        type Order = Rc<RefCell<alloc::vec::Vec<&'static str>>>;
        struct Ordered(Order);

        impl<L: wz_session_core::group_step::GroupLink + ?Sized> GroupHost<L> for Ordered {
            fn offer_held<R: MulticastStatsRecorder + ?Sized>(&mut self, _: &mut L, _: &R) -> bool {
                false
            }

            fn write_own<R: MulticastStatsRecorder + ?Sized>(
                &mut self,
                link: &mut L,
                sends: OwnSends<'_>,
                stats: &R,
            ) -> bool {
                self.0.borrow_mut().push("own");
                Beacon.write_own(link, sends, stats)
            }

            fn sent(&mut self) {
                self.0.borrow_mut().push("sent");
            }
        }

        struct Seen(Order);

        impl EventSink for Seen {
            fn event(&mut self, event: IterationEvent<'_, '_>) {
                if matches!(event, IterationEvent::MulticastPeerArrived(_)) {
                    self.0.borrow_mut().push("arrived");
                }
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let shell = Shell::new();
        let join = member_beacon(&shell);
        let members = member_place();
        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut group = Placed::empty();
        build(
            &mut group,
            Seed {
                table: core::ptr::NonNull::from(members),
                ..seed(&wire, &shared)
            },
        );
        wire.borrow_mut()
            .inbound
            .push_back((join, SocketAddr::from(([127, 0, 0, 1], 7447))));
        let order = Order::default();
        let Placed { place, row } = &mut group;
        let (ended, units) = place.step(
            GroupClock {
                source: &Frozen,
                epoch: &shell.clock,
            },
            Some(core::num::NonZeroUsize::MIN),
            0,
            0,
            &mut Ordered(Rc::clone(&order)),
            &mut *shell.router.borrow_mut(),
            &mut SinkHand(&mut Seen(Rc::clone(&order))),
            row.run(),
        );
        assert!(!ended, "the session runs on");
        assert_eq!(units, 1, "the member's JOIN is read");
        assert_eq!(
            *order.borrow(),
            ["own", "sent", "arrived"],
            "the beacon, the hold let go, then the arrival"
        );
    }

    /// The due the session in `place` holds, in milliseconds on its clock: `None` while it is to
    /// be read anew, or the place holds no session.
    fn held_due(place: &GroupPlace<Socket>) -> Option<u64> {
        place.step_of().and_then(SessionStep::held_due_ms)
    }

    /// A session's due lies in the word its row lends it: the lend has it read at once, and the
    /// first step holds the next beacon there, which the row's wait reads. The CONTROL is a session
    /// built with no lend, which leaves the row's word holding no due. Turned red by a session
    /// that keeps its due in a word of its own whatever its row lends (`GroupPlace::open`).
    #[test]
    fn a_sessions_due_lies_in_the_word_its_row_lends() {
        use wz_session_core::due_word::{wait_due_ms, NO_DUE};
        use wz_session_core::runtime_cell::WordCell;
        let row = <LinkWord as WordCell>::new(NO_DUE);
        let shell = Shell::new();
        let first = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = Placed::empty();
        build(&mut place, seed(&first, &shared));
        assert!(shell.step(&mut place).is_none());
        assert_eq!(
            wait_due_ms(&row),
            NO_DUE,
            "CONTROL: no lend leaves the row's word"
        );

        let second = Rc::new(RefCell::new(Wire::default()));
        let again = join_cells();
        place.leave(NextNumbers::default());
        build(
            &mut place,
            Seed {
                // SAFETY: `row` outlives the place, and only the session it is lent to writes it.
                due: Some(unsafe { DueLend::new(core::ptr::NonNull::from(&row)) }),
                ..seed(&second, &again)
            },
        );
        assert_eq!(wait_due_ms(&row), 0, "lent to be read at once");
        assert!(shell.step(&mut place).is_none());
        assert_eq!(
            wait_due_ms(&row),
            1_000,
            "the next beacon, in the row's word"
        );
        assert_eq!(held_due(&place), Some(1_000));
    }

    /// What the socket took, each as `join`, `close` or `other`.
    fn taken(wire: &RefCell<Wire>) -> alloc::vec::Vec<&'static str> {
        wire.borrow()
            .seen
            .iter()
            .map(|datagram| match datagram.first().map(|head| head & 0x1f) {
                Some(T_MID_JOIN) => "join",
                Some(T_MID_CLOSE) => "close",
                _ => "other",
            })
            .collect()
    }

    /// What a step reads beside the place: the read's clock, and the Router of the group's face the
    /// step is lent, a Router of many peers as the face's is.
    struct Shell {
        clock: CoopTime<Frozen>,
        router: RefCell<CoopReassembly>,
        /// The read's reading of the clock each step is made at.
        now_us: Cell<u64>,
        /// Whether each step stops the session it steps, as a leave's does.
        stops: Cell<bool>,
    }

    impl Shell {
        fn new() -> Self {
            let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
            Self {
                clock: CoopTime::new(&runtime),
                // A window in every form: where chains grow the runtime's own config states none.
                router: RefCell::new(CoopReassembly::new(ReassemblyConfig::of_participant(
                    2,
                    500,
                    &SessionPolicy::defaults(),
                ))),
                now_us: Cell::new(0),
                stops: Cell::new(false),
            }
        }

        fn step(&self, place: &mut Placed<Socket>) -> Option<MulticastOutcome> {
            self.step_into(place, &mut Quiet)
        }

        /// A step of `place` whose events `events` is handed.
        fn step_into(
            &self,
            place: &mut Placed<Socket>,
            events: &mut dyn EventSink,
        ) -> Option<MulticastOutcome> {
            self.step_over(place, &mut *self.router.borrow_mut(), events)
        }

        /// A step of `place` whose members' chains are `chains`, its events handed `events`: how
        /// the session ended, as the step left it in the join's cells, once it did, and a stop for
        /// a place that held none.
        fn step_over<X>(
            &self,
            placed: &mut Placed<Socket>,
            chains: &mut X,
            events: &mut dyn EventSink,
        ) -> Option<MulticastOutcome>
        where
            X: GroupChains<MADE_MEMBERS, crate::PeerGrowth, MemberColumns, Resume = GroupResume>,
        {
            let Placed { place, row } = placed;
            // A step of these tests has no time to wait: its run reads no clock and waits for
            // nothing.
            let (ended, _) = place.step(
                GroupClock {
                    source: &Frozen,
                    epoch: &self.clock,
                },
                (!self.stops.get()).then_some(core::num::NonZeroUsize::MIN),
                self.now_us.get(),
                self.now_us.get(),
                &mut Beacon,
                chains,
                &mut SinkHand(events),
                row.run(),
            );
            ended.then(|| match place.transport() {
                Some(_) => {
                    assert!(row.shared.end.written(), "an ended session left its end");
                    (place.step_of())
                        .and_then(SessionStep::ended)
                        .unwrap_or(MulticastOutcome::Stopped)
                }
                None => MulticastOutcome::Stopped,
            })
        }

        /// A chain of the member at row `member` of the dispatcher begun in the face's Router, as
        /// its first fragment begins it: a `reliable` one no time ends, a best-effort one has a
        /// deadline.
        fn open_chain(&self, member: usize, reliable: bool) {
            let key = multicast_chain_key(member);
            let begun = self.router.borrow_mut().ingest(
                Fragment {
                    peer_key: &key,
                    reliable,
                    sn: 1,
                    more: 1,
                    payload: b"part",
                    priority: Priority::DEFAULT,
                    markers: FragmentMarkers::NONE,
                },
                mask_from_res(0x02),
                0,
                |_| {},
            );
            assert_eq!(begun, IngestOutcome::Begun);
        }
    }

    /// A session in the group's place sends its first beacon at its first step and a JOIN the
    /// face asks at the next, says after each step when it is next due, and a session joined
    /// again in the same place, the first let go of, beacons on its own transport. The CONTROL is
    /// the step between, which beacons nothing. Turned red by a step that takes no JOIN ask
    /// (`GroupPlace::step`), holds no due, or a leave that keeps the last session.
    #[test]
    fn a_session_in_its_place_beacons_at_its_first_step_and_an_asked_join_and_is_built_again_there()
    {
        let shell = Shell::new();
        let first = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = Placed::empty();
        build(&mut place, seed(&first, &shared));
        assert_eq!(held_due(&place), None, "due at once until it has stepped");

        assert!(shell.step(&mut place).is_none());
        assert_eq!(taken(&first), ["join"], "the first beacon");
        // The clock stands at zero, so the next beacon is one interval away.
        assert_eq!(held_due(&place), Some(1_000));

        assert!(shell.step(&mut place).is_none());
        assert_eq!(taken(&first), ["join"], "CONTROL: no beacon is due");

        shared.ask_join();
        assert!(shell.step(&mut place).is_none());
        assert_eq!(taken(&first), ["join", "join"], "the JOIN asked for");

        let second = Rc::new(RefCell::new(Wire::default()));
        let again = join_cells();
        place.leave(NextNumbers::default());
        build(&mut place, seed(&second, &again));
        assert_eq!(
            Rc::strong_count(&first),
            1,
            "the last session was let go of"
        );
        assert!(shell.step(&mut place).is_none());
        assert_eq!(taken(&second), ["join"], "the new session's first beacon");
        assert_eq!(
            taken(&first),
            ["join", "join"],
            "the first hears nothing more"
        );
        assert_eq!(held_due(&place), Some(1_000));
    }

    /// A session let go of lets its transport go at once and keeps the place: a step of the empty
    /// place steps nothing and answers `Stopped`, and the next session is built in it. Turned
    /// red by a leave that keeps the transport (`GroupPlace::leave`) or a step of an empty place
    /// that reaches a dispatcher.
    #[test]
    fn a_session_let_go_of_lets_its_transport_go_and_its_empty_place_steps_nothing() {
        let shell = Shell::new();
        let first = Rc::new(RefCell::new(Wire::default()));
        let second = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = Placed::empty();
        build(&mut place, seed(&first, &shared));
        assert!(shell.step(&mut place).is_none());

        place.leave(NextNumbers::default());
        assert!(!place.holds());
        assert_eq!(Rc::strong_count(&first), 1, "the transport was let go of");
        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::Stopped),
            "an empty place steps nothing"
        );

        build(&mut place, seed(&second, &shared));
        assert!(place.holds());
        assert!(shell.step(&mut place).is_none());
        assert_eq!(taken(&second), ["join"], "the next session beacons");
        assert_eq!(taken(&first), ["join"], "the first hears nothing more");
    }

    /// A join writes its session only in an empty place: a place that holds a session, opened or
    /// still unopened, hands no join the form it writes in, and its session stands, its transport
    /// held and stepped as before; the place let go of takes the next join. The CONTROL is the
    /// empty place, which takes one. An empty place whose row holds an end the face has not read
    /// takes no join either, which would renew the cells the end lies in. Turned red by a join that
    /// writes over a session the place holds or an end not read (`GroupPlace::vacant` answering
    /// while `run` is written or `end` says one is to be read).
    #[test]
    fn a_join_finds_only_an_empty_place_and_never_writes_over_a_session() {
        let shell = Shell::new();
        let first = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = Placed::empty();
        assert!(
            place.vacant(&shared),
            "CONTROL: an empty place takes a join"
        );
        build(&mut place, seed(&first, &shared));
        assert!(shell.step(&mut place).is_none());
        assert!(
            !place.vacant(&shared),
            "a place holding a session takes no join"
        );
        assert_eq!(
            Rc::strong_count(&first),
            2,
            "the session's transport stands"
        );
        shared.ask_join();
        assert!(shell.step(&mut place).is_none());
        assert_eq!(taken(&first), ["join", "join"], "the same session steps");

        place.leave(NextNumbers::default());
        let (held, slot) = held_alone();
        shared.end.write(slot);
        assert!(
            !place.vacant(&shared),
            "an empty place whose row holds an end not read yet takes no join"
        );
        assert!(shared.end.take(held));
        let second = Rc::new(RefCell::new(Wire::default()));
        let Seed { transport, .. } = seed(&second, &shared);
        assert!(
            place.vacant(&shared),
            "the place let go of takes the next join"
        );
        place.join(transport);
        assert!(!place.holds(), "a join not opened yet holds no session");
        assert!(
            !place.vacant(&shared),
            "a place holding a join not opened yet takes no other"
        );
        assert_eq!(
            Rc::strong_count(&second),
            2,
            "the unopened join's transport stands"
        );
    }

    /// The end a session's step reaches is left in the join's cells, kept there across the leave
    /// of the session's run, which a join comes after, and taken once; an empty place's step leaves
    /// none. The CONTROL is a step of a session that runs on, which leaves no end. Turned red by a
    /// step that leaves no end or another's (`GroupPlace::step`), a leave that
    /// clears it (`GroupPlace::leave`), or a join that lands on it (`GroupPlace::vacant`).
    #[test]
    fn a_sessions_end_is_kept_in_its_cells_across_its_leave_and_taken_once() {
        let shell = Shell::new();
        let shared = join_cells();
        let mut place = Placed::empty();
        let wire = Rc::new(RefCell::new(Wire::default()));
        build(&mut place, seed(&wire, &shared));
        assert!(shell.step(&mut place).is_none());
        assert!(
            !shared.end.came(),
            "CONTROL: a session that runs on left no end"
        );

        shell.stops.set(true);
        assert_eq!(shell.step(&mut place), Some(MulticastOutcome::Stopped));
        assert!(shared.end.written());
        place.leave(NextNumbers::default());
        assert!(
            shared.end.written(),
            "the leave of the session's run keeps its end"
        );
        assert!(!place.vacant(&shared), "no join lands on an end not read");
        let (held, _) = held_alone();
        assert!(shared.end.take(held));
        assert!(!shared.end.take(held), "the end is taken once");

        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::Stopped),
            "an empty place steps nothing"
        );
        assert!(!shared.end.written(), "and leaves no end");
        assert!(place.vacant(&shared), "the end read, a join lands");
    }

    /// A look at a session's end leaves it for the face to take, however often it looks, and the
    /// take reads it once. Turned red by a look that writes (`JoinEnd::written`), which loses the end
    /// and lets a join land on it, or a take that leaves it (`JoinEnd::take`).
    #[test]
    fn a_look_at_a_sessions_end_leaves_it_and_a_take_reads_it_once() {
        let cells = join_cells();
        let (held, slot) = held_alone();
        assert!(
            !cells.end.written(),
            "CONTROL: a session joined now has no end"
        );
        cells.end.write(slot);
        assert!(cells.end.written());
        assert!(cells.end.written(), "a look leaves the end");
        assert!(cells.end.take(held));
        assert!(!cells.end.written(), "the end is taken");
        assert!(!cells.end.take(held), "and taken once");
    }

    /// A stopped session tells the group it leaves with a Close after its beacon and releases its
    /// link; a link that did not open ends the session at its first step with nothing sent; a
    /// carrier that went away ends it with no Close. Turned red by a stop that sends no Close or
    /// releases nothing (`group_step::GroupStep::step`), a first step that does not report the
    /// open's loss, or a lost carrier that is not read.
    #[test]
    fn a_stopped_session_sends_its_close_and_a_link_not_opened_or_gone_ends_it() {
        let shell = Shell::new();
        let shared = join_cells();
        let mut place = Placed::empty();

        let wire = Rc::new(RefCell::new(Wire::default()));
        build(&mut place, seed(&wire, &shared));
        assert!(shell.step(&mut place).is_none());
        shell.stops.set(true);
        assert_eq!(shell.step(&mut place), Some(MulticastOutcome::Stopped));
        assert_eq!(taken(&wire), ["join", "close"]);
        assert!(wire.borrow().closed, "the stop released the link");
        shell.stops.set(false);
        let (held, _) = held_alone();
        assert!(
            shared.end.take(held),
            "the step left the session's end in its cells"
        );

        let refused = Rc::new(RefCell::new(Wire {
            refuses: true,
            ..Wire::default()
        }));
        place.leave(NextNumbers::default());
        build(&mut place, seed(&refused, &shared));
        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::LinkLost(LostCause::OsError(0)))
        );
        assert!(
            taken(&refused).is_empty(),
            "a link not opened is sent nothing"
        );
        assert!(shared.end.take(held));

        let gone = Rc::new(RefCell::new(Wire::default()));
        place.leave(NextNumbers::default());
        build(&mut place, seed(&gone, &shared));
        assert!(shell.step(&mut place).is_none());
        gone.borrow_mut().carrier_down = true;
        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::LinkLost(LostCause::OsError(0)))
        );
        assert_eq!(taken(&gone), ["join"], "no Close on a link that went away");
    }

    /// The stop of the session a place holds (`Session::leave_group_row`), a step given no read,
    /// sends the group its Close and no beacon, reads nothing, releases the link and
    /// leaves the end in the join's cells, and a place that holds no session stops nothing. Turned
    /// red by a stop that beacons or reads (`GroupStep::begin` making its sends beside the stop),
    /// that sends no Close, or that leaves no end (`GroupPlace::step`).
    #[test]
    fn a_places_stop_sends_its_close_alone_and_leaves_the_end() {
        let shell = Shell::new();
        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = Placed::empty();
        shell.stops.set(true);
        assert_eq!(shell.step(&mut place), Some(MulticastOutcome::Stopped));
        assert!(!shared.end.came(), "CONTROL: an empty place leaves no end");

        shell.stops.set(false);
        build(&mut place, seed(&wire, &shared));
        wire.borrow_mut().inbound.push_back((
            member_beacon(&shell),
            SocketAddr::from(([192, 0, 2, 7], 7447)),
        ));
        shell.stops.set(true);
        assert_eq!(shell.step(&mut place), Some(MulticastOutcome::Stopped));
        assert_eq!(taken(&wire), ["close"]);
        assert_eq!(wire.borrow().inbound.len(), 1, "nothing read");
        assert!(wire.borrow().closed, "the stop released the link");
        assert!(shared.end.written());
    }

    /// Each session's step bounds the members' messages in the Router it is lent, the group's
    /// face's, by the group's `max_message_size`, and a session built again in the place by its
    /// own; the place let go of holds no session. Turned red by a step that leaves the Router at
    /// another session's bound (`GroupPlace::step`), or a leave that keeps a session.
    #[test]
    fn each_session_steps_the_faces_router_under_the_groups_bound() {
        let shell = Shell::new();
        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = Placed::empty();

        let mut bound = params();
        bound.link_rx.max_message_size = 100;
        let first = Seed {
            params: held_params(bound),
            ..seed(&wire, &shared)
        };
        build(&mut place, first);
        assert!(shell.step(&mut place).is_none());
        assert_eq!(shell.router.borrow().max_message_bytes(), 100);

        let mut bound = params();
        bound.link_rx.max_message_size = 200;
        let second = Seed {
            params: held_params(bound),
            ..seed(&wire, &shared)
        };
        place.leave(NextNumbers::default());
        build(&mut place, second);
        assert!(shell.step(&mut place).is_none());
        assert_eq!(
            shell.router.borrow().max_message_bytes(),
            200,
            "the second session's own bound"
        );

        place.leave(NextNumbers::default());
        assert!(!place.holds());
    }

    /// A session's first step ends every chain a session before it left in the face's Router, and
    /// a session's end ends its own: their buffers go back to the session's chains at once, and
    /// the next session's member, given the same row of the dispatcher and so the same key,
    /// continues none. The CONTROL is a step of a session that runs on, which keeps a member's
    /// open chain. Turned red by a first step that keeps a former session's chains, or an end
    /// that keeps the session's own (`GroupPlace::step`).
    #[test]
    fn a_sessions_first_step_and_its_end_end_every_chain_in_the_faces_router() {
        let shell = Shell::new();
        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = Placed::empty();
        build(&mut place, seed(&wire, &shared));
        assert!(shell.step(&mut place).is_none());
        shell.open_chain(0, true);
        assert!(shell.step(&mut place).is_none());
        assert_eq!(
            shell.router.borrow().active_chains(),
            1,
            "CONTROL: a session that runs on keeps its member's chain"
        );

        place.leave(NextNumbers::default());
        build(&mut place, seed(&wire, &shared));
        assert_eq!(
            shell.router.borrow().active_chains(),
            1,
            "a build reaches no Router"
        );
        assert!(shell.step(&mut place).is_none());
        assert_eq!(
            shell.router.borrow().active_chains(),
            0,
            "the new session's first step ended the former session's chain"
        );

        shell.open_chain(0, true);
        shell.stops.set(true);
        assert!(shell.step(&mut place).is_some(), "the stopped session ends");
        assert_eq!(
            shell.router.borrow().active_chains(),
            0,
            "the session's end ended its own chain"
        );
    }

    /// A session's chain buffers, one of 16 bytes, left to the heap for as long as the tests run.
    fn one_chain() -> super::super::ChainSource {
        #[cfg(not(feature = "grow-with-peers"))]
        {
            use wz_session_core::bounded::{Arena, ARENA_ALIGN};
            #[repr(C, align(16))]
            #[derive(Clone)]
            struct Block([u8; ARENA_ALIGN]);
            const { assert!(core::mem::align_of::<Block>() >= ARENA_ALIGN) };
            let region: &'static mut [Block] =
                alloc::vec![Block([0; ARENA_ALIGN]); 256usize.div_ceil(ARENA_ALIGN)].leak();
            let bytes = core::mem::size_of_val(region);
            // SAFETY: the region is aligned to `ARENA_ALIGN`, holds `bytes` bytes, and is leaked,
            // so nothing else uses it and it outlives the table lent from it.
            let mut arena =
                unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
            wz_runtime_coop::reassembly_rx::LentChainTable::over(
                arena
                    .lend_byte_cells_of::<crate::arena::LinkCellFlag>(16, 1)
                    .expect("the arena holds the chain table"),
                1,
            )
        }
        #[cfg(feature = "grow-with-peers")]
        wz_runtime_coop::reassembly_rx::HeapChains::try_sized(16, 1, 1)
            .expect("the allocator has the chain table's count")
    }

    /// What `f` answers of the buffers the first row of `members` holds; `None` where no member took
    /// the row since the table was made or renewed, and it makes each as it is taken.
    fn first_row<R>(
        members: &MemberPlace,
        f: impl FnOnce(&mut <MemberColumns as wz_session_core::member_row::MemberRow>::Chains) -> R,
    ) -> Option<R> {
        // SAFETY: the table is reached on this thread alone, while no step of it is under way.
        let mut table = unsafe { members.handle() }.expect("a session built the table");
        // SAFETY: as above, so nothing of the table is handed out.
        let table = table.exclusive(unsafe { Hold::assume() });
        table.member_chains_mut(0).map(f)
    }

    /// Where the members' fragments rejoin in the buffers of their rows, a session built over the
    /// table of the one before it finds each row emptied, its first step gives back every buffer
    /// those rows held, and a session's end gives back its own, as the Router's chains are ended:
    /// the next session's member, given the same row, continues no message of the last. The
    /// CONTROL is a step of a session that runs on, which keeps its member's buffer. Turned red by
    /// a renewal that leaves a row's buffers (`PeerSlot::leave`), or by a first step or an end that
    /// leaves one claimed (`GroupChains::let_go_every` in `GroupPlace::step`).
    #[test]
    fn a_sessions_first_step_and_its_end_give_back_every_members_buffer() {
        use wz_runtime_coop::reassembly_rx::ChainStore;
        use wz_session_core::chain_staging::ChainStaging;
        use wz_session_core::face_rejoin::{FaceFragment, Rejoin};

        /// The first fragment of a message of the member in the first row, which claims the one
        /// buffer there is.
        fn open(members: &MemberPlace, chains: &mut MemberRejoin) {
            let first = FaceFragment {
                reliable: true,
                follows: true,
                sn: 1,
                after: 0,
                more: true,
                priority: Priority::DEFAULT,
                markers: None,
                first_after_gap: wz_session_core::reassembly_dispatch::FirstAfterGap::Drop,
                payload: b"part",
            };
            let staged = first_row(members, |row| chains.fragment(row, first, |_| {}))
                .expect("the member's row");
            assert_eq!(staged.rejoin, Rejoin::Staged);
            assert_eq!(chains.staging().available(), 0, "the one buffer is claimed");
        }
        let holds = |members: &MemberPlace| {
            first_row(members, |row| row.holds(true, Priority::DEFAULT)).unwrap_or(false)
        };

        let shell = Shell::new();
        let beacon = member_beacon(&shell);
        let from = SocketAddr::from(([127, 0, 0, 1], 7447));
        let members = member_place();
        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let over_members = || Seed {
            table: core::ptr::NonNull::from(members),
            ..seed(&wire, &shared)
        };
        let mut chains = MemberRejoin::new(<crate::ChainPolicy as ChainStore<
            crate::arena::LinkCellFlag,
        >>::own_chains(&one_chain()));
        let mut place = Placed::empty();

        build(&mut place, over_members());
        wire.borrow_mut().inbound.push_back((beacon.clone(), from));
        assert!(shell
            .step_over(&mut place, &mut chains, &mut Quiet)
            .is_none());
        assert_eq!(table_of(members).members().count(), 1);
        open(members, &mut chains);
        assert!(shell
            .step_over(&mut place, &mut chains, &mut Quiet)
            .is_none());
        assert!(
            holds(members),
            "CONTROL: a session that runs on keeps its member's buffer"
        );

        place.leave(NextNumbers::default());
        build(&mut place, over_members());
        assert!(!holds(members), "the renewed table's rows hold none");
        assert_eq!(
            chains.staging().available(),
            0,
            "CONTROL: a build reaches nothing of what they are claimed of"
        );
        wire.borrow_mut().inbound.push_back((beacon, from));
        assert!(shell
            .step_over(&mut place, &mut chains, &mut Quiet)
            .is_none());
        assert_eq!(
            chains.staging().available(),
            1,
            "the new session's first step gave back the former session's buffer"
        );

        open(members, &mut chains);
        shell.stops.set(true);
        assert!(
            shell
                .step_over(&mut place, &mut chains, &mut Quiet)
                .is_some(),
            "the stopped session ends"
        );
        assert!(!holds(members));
        assert_eq!(
            chains.staging().available(),
            1,
            "the session's end gave back its own"
        );
    }

    /// A chain a member began is in the session's due from the step that ends after it: one that
    /// comes before the held due (here the next beacon, one interval away) brings the due down to
    /// its deadline, with no step made only to read it, while nothing of the members is read
    /// before the held due comes. The CONTROL is the due before the chain: the beacon's. Turned
    /// red by a due that leaves the chains to a sweep on a tick of its own, that reads only the
    /// beacon, or that is left to be read anew (`GroupPlace::step`).
    #[test]
    fn a_chain_begun_between_two_steps_is_in_the_sessions_due() {
        let shell = Shell::new();
        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = Placed::empty();
        build(&mut place, seed(&wire, &shared));
        assert!(shell.step(&mut place).is_none());
        assert_eq!(held_due(&place), Some(1_000), "CONTROL: the next beacon");
        shell.open_chain(0, false);
        let chain_ms = shell.router.borrow().due_ms();
        assert_ne!(chain_ms, u64::MAX, "CONTROL: a chain begun has a deadline");
        assert!(shell.step(&mut place).is_none());
        assert_eq!(
            held_due(&place),
            Some(chain_ms.min(1_000)),
            "the first of the beacon and the chain's deadline"
        );
    }

    /// A group's endpoint, as a config writes it.
    const GROUP_READ: &str = "udp/239.7.7.7:7447#iface=lan7";

    /// The join of `endpoint` as the open is handed it.
    fn join_of(endpoint: &str) -> GroupJoin<&str> {
        GroupJoin {
            endpoint,
            profile: wz_capi_port::group::GroupProfile {
                lease_ms: 10_000,
                join_interval_ms: 2_500,
                max_sessions: None,
                seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                req_id_res: 0x02,
                batch_size: 2_048,
                is_qos: false,
                compression: false,
            },
            is_shm: true,
            declarations: wz_capi_port::group::GroupDeclarations::Entities,
            slot: None,
            loopback: None,
        }
    }

    /// `joins` to be read as an open that states no link apart reads them.
    fn to_read<'a>(joins: &'a [GroupJoin<&'a str>]) -> JoinsToRead<'a> {
        #[cfg(feature = "link-settings")]
        static NONE_STATED: wz_session_core::link_settings::RowStatements =
            wz_session_core::link_settings::RowStatements::new();
        JoinsToRead::of(
            joins,
            #[cfg(feature = "link-settings")]
            &NONE_STATED,
        )
    }

    /// `joins` read one by one as an open that states no link apart reads them.
    fn joins_read<'a>(joins: &'a [GroupJoin<&'a str>]) -> impl Iterator<Item = ReadJoin> + 'a {
        let read = to_read(joins);
        joins.iter().enumerate().map(move |join| read.read(join))
    }

    /// The open reads each group's endpoint once, in the order the groups are handed, and keeps
    /// beside it what the session states of the group; an endpoint that names no group is kept as
    /// its refusal, which the open judges where it joins the group, and the groups after it are
    /// read all the same. Turned red by a reading that drops a refused group, whose row then names
    /// the group after it, or one that leaves what is stated beside the endpoint out.
    #[test]
    fn each_group_is_read_once_and_a_refused_endpoint_is_kept_in_its_row() {
        let handed = [join_of("udp/192.0.2.9:7447"), join_of(GROUP_READ)];
        let read: alloc::vec::Vec<ReadJoin> = joins_read(&handed).collect();
        assert_eq!(read.len(), handed.len());
        assert!(
            matches!(
                read[0].endpoint,
                Err(super::super::Refusal::GroupEndpoint(_))
            ),
            "a unicast address names no group"
        );
        let plan = read[1]
            .endpoint
            .as_ref()
            .expect("CONTROL: a group's endpoint");
        assert_eq!(plan.locator().endpoint(), GROUP_READ);
        assert_eq!(read[1].profile.join_interval_ms, 2_500);
        assert!(read[1].is_shm, "what is stated beside the endpoint is kept");
    }

    /// The session's groups' rows hold a row for each group its config states, made at the open,
    /// holding no join until one is held in it, and the face table's groups' store over them
    /// reaches each row's group part inside its row: a handle on a row reaches the row's member
    /// table, which no session built yet, and the row's one place of its session, which holds
    /// none; a row past them is none; the key a group's place names of a row reads no group before
    /// a join is held in it, and none is let go of; a range over no row reaches none. Where the
    /// session's transport is its one group (no `multicast-beside-unicast`), that group's row
    /// alone is made, whatever the config names. Turned red by rows that make none, or one past the
    /// transport's one group (`GroupRows::filled`), by a range that reaches a group part outside
    /// its row or past the rows (`GroupRows::places`, `Groups::at`), by a handle or a key past the
    /// rows (`Groups::row`, `Groups::key`), or by a row holding no join read as a group
    /// (`Groups::joins`, `GroupsMut::let_go_next`).
    #[test]
    fn the_groups_rows_have_a_row_for_each_group_and_the_range_reaches_each_inside_it() {
        type Table = GroupRows<
            dyn wz_session_core::link::BoxedLinkDriver,
            Frozen,
            wz_runtime_coop::group_transport::NoGroup,
            wz_capi_port::PortCallbacks,
        >;
        let joins = [
            join_of(GROUP_READ),
            join_of("udp/239.7.7.8:7447#iface=lan7"),
        ];
        let table = {
            use wz_session_core::bounded::{Arena, ARENA_ALIGN};

            #[derive(Clone, Copy)]
            #[repr(C, align(16))]
            struct Block([u8; ARENA_ALIGN]);

            let bytes = Arena::stride_bytes(
                2,
                core::mem::size_of::<
                    GroupSlot<
                        dyn wz_session_core::link::BoxedLinkDriver,
                        Frozen,
                        wz_runtime_coop::group_transport::NoGroup,
                        wz_capi_port::PortCallbacks,
                    >,
                >(),
            )
            .expect("within the address space");
            // Room for a table of one chain buffer too, which the rows' members' buffers are
            // claimed of.
            let bytes = bytes.saturating_add(256);
            let region: &'static mut [Block] =
                alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
            // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` zero bytes, and
            // is leaked, so nothing else uses it and it outlives every table lent from it.
            let arena =
                unsafe { Arena::over_zeroed(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
            // Lent from only where the chain table is the arena's.
            #[cfg(not(feature = "grow-with-peers"))]
            let mut arena = arena;
            #[cfg(not(feature = "grow-with-peers"))]
            let chains = wz_runtime_coop::reassembly_rx::LentChainTable::over(
                arena
                    .lend_byte_cells_of::<crate::arena::LinkCellFlag>(16, 1)
                    .expect("the arena holds the chain table"),
                1,
            );
            #[cfg(feature = "grow-with-peers")]
            let chains = wz_runtime_coop::reassembly_rx::HeapChains::try_sized(16, 1, 1)
                .expect("the allocator has the chain table's count");
            let at = wz_session_core::bounded::At::laid(arena.high_water())
                .expect("CONTROL: the chain table's span ends on a span's alignment");
            // SAFETY: the rows lie past the chain table, the one span lent of the arena, and
            // inside it, as `bytes` counts them.
            let laid = unsafe { Laid::over(&arena, arena.bytes()) };
            let rows = Table::laid_rows(&laid, at, 2);
            Table::over(rows, to_read(&joins), &chains, drawn())
        };
        let places = table.places();
        let groups = Groups::of(&places);
        let first = groups.slot(0).expect("the first group's row");
        let row = places.made(0).expect("the store reaches the first row");
        assert_eq!(
            row.as_ptr().cast_const(),
            core::ptr::from_ref(first.slot()),
            "the group's handle reaches its row of the store"
        );
        assert_eq!(
            groups.plan(0).map(|plan| plan.locator().endpoint()),
            Some(GROUP_READ),
            "the first group's row holds the first group's endpoint, read"
        );
        #[cfg(feature = "multicast-beside-unicast")]
        assert!(groups.slot(1).is_some(), "the second group's row");
        #[cfg(not(feature = "multicast-beside-unicast"))]
        {
            assert!(
                groups.slot(1).is_none(),
                "the transport's one group's row alone"
            );
            assert!(
                groups.key(1).is_none(),
                "no key past the transport's one group"
            );
        }
        assert!(groups.slot(2).is_none(), "no row past the config's groups");
        // SAFETY: read on this thread, with no step of the table under way.
        assert!(
            unsafe { first.members().read() }.is_none(),
            "no session built the row's member table yet"
        );
        // SAFETY: read on this thread, which no read slot of the row steps.
        assert!(
            !unsafe { first.place().as_ref() }.holds(),
            "the row's place holds no session before a read slot builds one"
        );
        assert_eq!(
            groups.slot(0).map(|again| again.place()),
            Some(first.place()),
            "every handle on the row reaches its one place"
        );
        let first_key = groups.key(0).expect("the first group's key");
        assert_eq!(
            groups.key_at(FIRST_GROUP_PLACE),
            Some(first_key),
            "the first group's place names its row"
        );
        assert!(
            groups.key_at(0).is_none(),
            "CONTROL: the dial role's place names no group"
        );
        assert!(groups.group(first_key).is_none(), "no row holds a join yet");
        assert_eq!(groups.joins().count(), 0);
        // SAFETY: this test holds the range alone, as a face table borrowed unique would.
        let mut changed = unsafe { GroupsMut::of(&places) };
        assert_eq!(changed.let_go_next(), None, "no join to let go of");
        assert!(groups.key(2).is_none(), "no key past the config's groups");
        assert!(
            group_place(2).and_then(|at| groups.key_at(at)).is_none(),
            "no key at a place past the config's groups"
        );
        let none = Table::no_places();
        assert!(none.made(0).is_none(), "a store over no row reaches none");
        assert!(Groups::of(&none).slot(0).is_none());
    }

    /// What a test's join is: the group's first place, no waits, nothing its endpoint states.
    fn test_facts() -> JoinFacts {
        JoinFacts {
            face: HeldFace::new(FIRST_GROUP_PLACE, 0),
            answering: Answering {
                group: NthGroup::of_config(0),
                told: GroupDeclarations::Entities,
                form: DeclareForm::of(DeclareQosExt::Stamped),
            },
            #[cfg(feature = "queryable")]
            generation: 0,
            awaited: false,
            new_port: false,
            input: 0,
            #[cfg(any(
                feature = "host-locators",
                all(feature = "admin-space", feature = "listen")
            ))]
            listed_at: None,
            #[cfg(feature = "connectivity")]
            sent_from: UnderLock::new(Cell::new(None)),
            #[cfg(feature = "link-times")]
            keep_alives: None,
            #[cfg(feature = "transport-shm")]
            shm: false,
            #[cfg(feature = "group-key-form")]
            list: None,
            #[cfg(feature = "shared-key-ids")]
            asks_by: wz_session_core::group_ask::ask_number(|_| false),
        }
    }

    /// A handle on the cells `row` holds, which the test reads across the row's placements as a
    /// join's handles do.
    fn cells_of(row: &GroupRow) -> JoinShared {
        // SAFETY: the row lies on the test's frame past the handle, and the handle is the cells'
        // own place, the one a placing renews them through (`InRow::at`).
        unsafe { InRow::at(core::ptr::NonNull::new_unchecked(row.cells.get())) }
    }

    /// The parameters a group's joins run on are written once, where the row keeps them, by its
    /// first join, and every join after it reads them there, whether it was held or refused; a
    /// first join that writes none, refused by what it reads, leaves the next one to write them.
    /// Turned red by a row whose later join writes them again, or that keeps what a refused writing
    /// left (`GroupRow::params_or_write`).
    #[test]
    fn a_groups_row_writes_its_parameters_at_its_first_join_alone() {
        let row = GroupRow::vacant();
        // SAFETY: the row lies on this frame, reached by this thread alone, and no reference made
        // through it is live across a call that writes it.
        let refused = unsafe { row.params_or_write(|_| Err(())) };
        assert_eq!(refused, Err(()), "why the first join wrote none");

        // SAFETY: as above.
        let written = unsafe {
            row.params_or_write(|place| {
                *place = Some(params());
                Ok::<_, ()>(())
            })
        };
        let first = written.expect("written by the join after the refused one");
        assert_eq!(first, &params());
        let at = core::ptr::from_ref(first);

        // SAFETY: as above.
        unsafe {
            row.begin();
            row.hold(test_facts());
            row.begin();
        }
        row.refuse(held_alone().1);
        // SAFETY: as above.
        let again = unsafe {
            row.params_or_write::<()>(|_| unreachable!("a join writes them only where none are"))
        };
        assert!(
            core::ptr::eq(again.expect("held since the first join"), at),
            "read where the first join wrote them"
        );
    }

    /// The ask for the tokens a member may have left unsaid goes out by an id that says whose it is, by
    /// whatever id the ask behind it goes: one a session counts from one too, as it is where it met one
    /// member alone. A member names what it answers by that id and the group hears it, so one an entity
    /// or another member's ask has would be read as told that this node knows what stands. Turned red
    /// by an id counted down from the ask behind it as it is.
    #[cfg(all(feature = "liveliness", feature = "interest-answer"))]
    #[test]
    fn the_ask_for_what_was_left_unsaid_says_whose_it_is() {
        use wz_session_core::multicast_dispatch::{group_ask_id, group_asker};
        let row = GroupRow::vacant();
        // SAFETY: the row lies on this frame, reached by this thread alone, and no reference made
        // through it is live across the call.
        let written = unsafe {
            row.params_or_write(|place| {
                *place = Some(params());
                Ok::<_, ()>(())
            })
        };
        let own = written.expect("the join's parameters").zid;
        let ours = group_asker(group_ask_id(&own, 0).into());
        assert!(ours.is_some(), "CONTROL");
        for nth in [0, 1, 2, 5, 2_047, 2_048] {
            for behind in [nth, group_ask_id(&own, nth)] {
                let ahead = row.tokens_ask(behind);
                assert_eq!(group_asker(ahead.into()), ours, "ahead of {behind:#x}");
                assert_ne!(ahead, behind);
                assert_eq!(group_asker(row.tokens_ask(ahead).into()), ours);
            }
        }
    }

    /// Of one turn of asks each has an id no other has, and none that an entity of a session's own count
    /// has: the one for the keys that the members number, by a name none of them takes for an ask of its own,
    /// the two for their tokens, the one for the rest by either name, and those on keys apart, of counts
    /// taken behind its own. Of these each is told by its place and every other is none of them, over the
    /// end of the count too. Turned red by the keys asked for by the name of an ask for tokens
    /// (`GroupRow::keys_ask`), or an id read by its place past another session's (`AskedApart::nth`).
    #[test]
    fn the_asks_of_one_turn_are_told_apart() {
        use wz_session_core::multicast_dispatch::{group_ask_id, is_group_ask};
        let row = GroupRow::vacant();
        // SAFETY: the row lies on this frame, reached by this thread alone, and no reference made
        // through it is live across the call.
        let written = unsafe {
            row.params_or_write(|place| {
                *place = Some(params());
                Ok::<_, ()>(())
            })
        };
        let own = written.expect("the join's parameters").zid;
        for nth in [
            4,
            7,
            2_047,
            2_048,
            wz_session_core::wire_id::InterestId::MAX >> 1,
        ] {
            for rest in [group_ask_id(&own, nth), row.untaken_ask(nth)] {
                let mut apart = AskedApart::NONE;
                assert_eq!(apart.nth(row.untaken_ask(nth).into()), None);
                let on_keys = [1, 2, 3].map(|past| row.untaken_ask(nth + past));
                for (id, tokens) in on_keys.into_iter().zip([true, true, false]) {
                    apart.made(id, tokens);
                }
                assert_eq!((apart.tokens, apart.many), (2, 3));
                let again = row.tokens_ask(rest);
                let others = [row.keys_ask(rest), row.tokens_ask(again), again, rest];
                let turn = [&others[..], &on_keys].concat();
                let told: alloc::collections::BTreeSet<_> = turn.iter().collect();
                assert_eq!(told.len(), turn.len(), "{turn:#x?}");
                assert!(turn.iter().all(|id| is_group_ask((*id).into())));
                for (at, id) in on_keys.into_iter().enumerate() {
                    assert_eq!(apart.nth(id.into()).map(usize::from), Some(at));
                    assert_eq!(apart.nth(u64::from(id) ^ 1 << 16), None, "another's");
                }
                assert!(others.iter().all(|id| apart.nth((*id).into()).is_none()));
            }
        }
    }

    /// A group's row keeps what its join is until another join is held in it: a join that begins
    /// renews the cells where they lie, which a handle of the join before then reaches; one whose
    /// link was not placed is over with no end to read, and leaves the facts of the join before;
    /// one held writes its own. Turned red by a row that renews no cells for a join that begins or
    /// moves them (`GroupRow::begin`), reads a refused join as one that runs (`GroupRow::refuse`),
    /// or lets the facts go ahead of a join held (`GroupRow::hold`).
    #[test]
    fn a_groups_row_keeps_its_joins_facts_until_another_join_is_held() {
        let at = |generation| JoinFacts {
            face: HeldFace::new(FIRST_GROUP_PLACE, generation),
            ..test_facts()
        };
        let row = GroupRow::vacant();
        // SAFETY: the row lies on this frame past every handle the test makes of it, and no
        // reference made through one is live across a call that writes it.
        unsafe {
            row.begin();
            row.hold(at(1));
        }
        let first = cells_of(&row);
        first.ask_join();
        assert!(row.facts().face == at(1).face, "CONTROL: the join held");

        // SAFETY: as above.
        let begun = unsafe { row.begin() };
        assert!(
            core::ptr::eq(&*first, begun),
            "a handle of the join before reaches the join that replaced it"
        );
        assert!(
            !first.awaits(JOIN_ASKED),
            "the join that began renewed the cells"
        );
        assert!(!begun.end.came(), "CONTROL: a join under way");
        row.refuse(held_alone().1);
        assert!(row.cells().end.is_over(), "no end to read of it");
        assert!(
            row.facts().face == at(1).face,
            "the facts of the join before stay"
        );

        // SAFETY: as above.
        unsafe {
            row.begin();
            row.hold(at(2));
        }
        assert!(
            row.facts().face == at(2).face,
            "the join held wrote its own"
        );
        assert!(!row.cells().end.came(), "it runs");
    }
}

#[cfg(test)]
mod group_row_tests {
    use super::{group_place, NthGroup, FIRST_GROUP_PLACE};

    /// The row a group's place names is the row the place was given for, and a place before the
    /// groups' names none. Turned red by a row read off a place without the dial role's place
    /// taken off it, which names the open's refusal of a group by the wrong row.
    #[test]
    fn a_groups_place_names_the_row_it_was_placed_for() {
        for row in 0..3 {
            assert_eq!(
                group_place(row).and_then(NthGroup::at_place),
                Some(NthGroup::of_config(row))
            );
        }
        assert_eq!(
            NthGroup::at_place(FIRST_GROUP_PLACE).map(NthGroup::row),
            Some(0)
        );
        assert_eq!(
            NthGroup::at_place(0),
            None,
            "CONTROL: the dial role's place names no group"
        );
    }
}

/// A row of a member table of the released forms, whose members' chains lie in the group's Router.
#[cfg(all(
    test,
    target_pointer_width = "64",
    not(feature = "router"),
    not(feature = "routing-namespace")
))]
mod member_row_tests {
    use super::*;

    type Row = wz_session_core::member_row::RowWithChains<Cell<u64>, (), MemberToldColumn>;
    type Table<const ROWS: usize> = wz_session_core::multicast_dispatch::MulticastDispatcher<
        ROWS,
        wz_session_core::table_growth::FixedTable,
        Row,
    >;

    /// A member takes no more of a session than the row a group held before its node was one machine:
    /// every table holds as many as the build admits, members or none. Turned red by a field of the row's
    /// own beside what its id and role leave room for (`MemberNotes`), or by the machine itself kept in
    /// the row and not what it holds (`wz_session_core::member_node`).
    #[test]
    fn a_members_row_takes_no_more_than_it_did() {
        const HELD: usize = 328;
        let row = core::mem::size_of::<Table<2>>() - core::mem::size_of::<Table<1>>();
        assert!(row <= HELD, "a row takes {row} bytes");
    }
}
