// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The multicast groups a session joins, each a face of the session beside its links.
//!
//! A group's session is stepped as each link's session is: the read steps each face where it lies,
//! and the group's (`GroupPump`), the session core's dispatcher and the group's stage held in one
//! place made for the group. Its JOIN beacon, the members it admits, its lease sweep and the
//! per-member order of what they send follow the session core's rules (`multicast_dispatch`,
//! `multicast_rx`, `multicast_tx`). What the session sends on the group is sent by the thread
//! that sends it, as zenoh-pico's put writes a multicast message on its caller's thread: the
//! group's stage frames it through the transmit walk a link sends with, and its driver offers it
//! to the socket of the transport the face and the session share (`GroupLink`); the session
//! offers again only the frame the socket refused, beside its beacon and its Close. The
//! dispatcher keeps each member's declarations apart from the moment it is built
//! (`MulticastConfig::of_group`, the config the tokio engine's group face builds its dispatcher
//! from too), since two members number their entities alike.
//!
//! What this module adds is the hosting: the group's tables in the session's registry, where what
//! a member sends is dispatched as a peer's frames are; the stage the session's own messages and
//! its dispatch's replies are sent through, framed and numbered as a link's are, with its batch
//! window; the members the group's JOINs admitted; and the stop the session's close asks for,
//! after which the session tells the group it leaves.

use core::cell::Cell;
use core::net::SocketAddr;
use wz_capi_port::EngineCallbacks;

#[cfg(feature = "reassembly-router")]
use super::SessionReassembly;
use wz_capi_port::group::GroupDeclarations;
use wz_capi_port::{FanoutError, WireKey};
use wz_runtime_coop::group_transport::{
    GroupOpen, GroupReceive, GroupSend, GroupTransport, SplitGroup,
};
use wz_runtime_coop::session_drive::{DynSink, LinkWait, LinkWaits, WaitOn};
use wz_runtime_coop::transport::{GroupPlan, GroupRecord};
use wz_runtime_coop::ClockSource;
use wz_runtime_coop::CoopRuntime;
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::{At, Laid, Lent, UnmadeTable};
use wz_session_core::bounded::{BoundedVec, KeyBacking};
use wz_session_core::caps;
use wz_session_core::declare_ext_qos::DeclareForm;
use wz_session_core::driver_loop::{EventSink, IterationEvent};
use wz_session_core::face_read::{FaceRead, ReadInput};
use wz_session_core::face_table::PlaceStore;
use wz_session_core::group_hold::Hold;
#[cfg(feature = "reassembly-router")]
use wz_session_core::group_step::ChosenChains;
use wz_session_core::interest_build::InterestKinds;
use wz_session_core::lent_control::{interest_exact, interest_final};
#[cfg(any(feature = "group-join-retry", feature = "link-times"))]
use wz_session_core::link_life::PaceRule;
#[cfg(feature = "group-join-retry")]
use wz_session_core::link_life::{OpenRetry, RetryPace};
use wz_session_core::metadata::PushMetadata;
use wz_session_core::multicast_dispatch::MulticastConfig;
use wz_session_core::multicast_params::{MulticastOutcome, MulticastParams};
#[cfg(wz_group_senders)]
use wz_session_core::multicast_peer_lost::MulticastPeerId;
#[cfg(feature = "queryable")]
use wz_session_core::multicast_reply_sink::MulticastReplySink;
use wz_session_core::multicast_tx::{
    multicast_tx_declaration, multicast_tx_group_announcement, multicast_tx_group_retraction,
    multicast_tx_interest, multicast_tx_publication, GroupDeclare,
};
#[cfg(any(
    feature = "transport-shm",
    feature = "router",
    all(
        test,
        feature = "std",
        feature = "app-transport",
        feature = "transport-stats"
    )
))]
use wz_session_core::owned_send::with_send;
use wz_session_core::peer_row::{PeerParts, PeerRow, RowPlaces};
use wz_session_core::placed::PlacedRef;
use wz_session_core::policy::DeclareQosExt;
use wz_session_core::qos::Priority;
#[cfg(feature = "queryable")]
use wz_session_core::response_sink::ResponseSink;
use wz_session_core::sample::SampleKind;
use wz_session_core::session_tables::{Plane, Retracting};
use wz_session_core::table_growth::TableGrowth;
use wz_session_core::transport_tx::OutboundMessage;
use wz_session_core::tx_deadline::PushOutcome;
use {
    super::direct::LinkWord,
    crate::atomic::{AtomicBool, Ordering},
    wz_runtime_coop::CoopTime,
    wz_session_core::due_word::DueLend,
    wz_session_core::group_step::{GroupChains, GroupHost, OwnSends, StepClock, StepParts},
    wz_session_core::multicast_reply_sink::{Enqueued, MulticastReply, MulticastReplyEnqueue},
    wz_session_core::multicast_rx::GroupResume,
    wz_session_core::multicast_stats::MulticastStatsRecorder,
    wz_session_core::owned_send::OwnedSend,
};
#[cfg(wz_on_use)]
use {crate::arena::ArenaRefused, wz_session_core::bounded::OnUse};

use super::direct::FaceRecords;
use super::direct::PlaceKey;
#[cfg(feature = "connectivity")]
use wz_session_core::face::{member_link_kind, EndpointId, FaceLinkRow};
#[cfg(feature = "connectivity")]
use wz_session_core::face_plane::FaceReports;
use wz_session_mcu::group_drive::{
    GroupDriver, GroupLink, GroupLinkCell, GroupSender, GroupTxCore, GroupTxCounts, GroupTxPace,
    ReadyDriver, ReplyOffer,
};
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
use super::replay::{AnswerProgress, Delta, MemberAsk, MemberReplies, OwedAnswer};
use super::room_wait::GroupsSent;

/// The fixed rows of each group's member table (`MAX_GROUP_MEMBERS`). Where what the peers add is
/// held to the build's rows (`crate::PeerGrowth`) a member whose JOIN finds them all held is turned
/// away, as a group whose `max_sessions` is reached turns one away, so that what a group holds is
/// what it was given when it was joined, and zenoh-pico states no cap; where it grows, the table
/// adds rows past them up to the group's `max_sessions`, as upstream's multicast transport holds
/// its peers in a map.
pub(super) const GROUP_MEMBERS: usize = caps::MAX_GROUP_MEMBERS;

/// A group's member table: the session core's dispatcher of the group's session, its peer rows the
/// members it admitted. One table for both forms of the session, so a holder reads either alike,
/// and the one record of the members for every reader: the walk of them, the router, and what the
/// session's watchers of its faces are told, which each row keeps in its told column
/// (`wz_session_core::face_plane::MemberChanges`).
type MemberTable = wz_session_core::multicast_dispatch::MulticastDispatcher<
    GROUP_MEMBERS,
    crate::PeerGrowth,
    MemberColumns,
>;

/// What each row of a group's member table holds past the table's own columns: its member's gates
/// in a cell, and the buffers its member's fragments rejoin in where they do not rejoin in the
/// Router of the group's face (`reassembly-router` off, or its policy off): two for each member,
/// one for each reliability, claimed of the session's chain buffers at a message's first fragment
/// ([`MemberRejoin`]), as each of zenoh-pico's member entries holds its own.
type MemberColumns = wz_runtime_coop::reassembly_rx::SessionMemberRow<
    Cell<u64>,
    <crate::ChainPolicy as wz_runtime_coop::reassembly_rx::ChainStore<
        crate::arena::LinkCellFlag,
    >>::Chains,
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
type MemberPlace = wz_session_core::multicast_dispatch::TablePlace<
    GROUP_MEMBERS,
    crate::PeerGrowth,
    MemberColumns,
>;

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
    >>::Chains,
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

/// What a group alone has, the group part of its row of the face table's groups' range
/// ([`GroupRec`], the rows [`GroupRows`] owns), made at the open for a group the config states and kept where it lies for the session's life: the group's current join, held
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
    place: core::cell::UnsafeCell<GroupPlace<SessionLink<G>>>,
    row: GroupRow<K, C, G>,
    members: MemberPlace,
    /// What the members' buffers are claimed of, which the group's read slot alone reaches, as it
    /// does the place.
    rejoin: core::cell::UnsafeCell<MemberRejoin>,
    /// The send place of the group's row in the face table, which the read's turn that seats a
    /// join names (`Session::group_after`): what a step's own sends are tried through
    /// (`RowSends`), and a member's answer is written under, the place waited for
    /// (`GroupNotes::hold_row`). `None` before the group's first join is seated. Held as
    /// the trait's object: the face table's row is `direct::DirectFace<L, C>`, of the stack `L`,
    /// and a row of groups is of the stack's sink, clock and group transport alone (`K`, `C`,
    /// `G`), from which `L` is not found (`K` and `G` are its associated types), so the
    /// row's type cannot be named here without every type of this module taking `L`.
    row_place: Cell<Option<RowPlaceRef<K, C, G>>>,
    /// What each join of the group is opened from, read once at the session's open
    /// (`Groups::plan_group`): the endpoint as written, the session's one copy of its text, which a
    /// member's row is reported by too (`GroupEndpoints`). `None` before it is read, and for a
    /// group whose endpoint was refused.
    plan: core::cell::UnsafeCell<Option<GroupPlan>>,
    /// The life of the group's joins, kept across them, which the read's look at the group's row
    /// moves under the session's lock.
    life: Cell<JoinLife>,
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
    /// buffers are claimed of `chains`, and its member table's index hashes under `member_keys`,
    /// the session's.
    fn init_in(
        slot: &mut core::mem::MaybeUninit<Self>,
        chains: &super::ChainSource,
        member_keys: MemberKeys,
    ) {
        let at = slot.as_mut_ptr();
        // SAFETY: `at` is storage for one row, each field written once here; the member table's
        // place is made where it lies, as a `MaybeUninit` of its own type.
        unsafe {
            core::ptr::addr_of_mut!((*at).held).write(core::cell::UnsafeCell::new(None));
            core::ptr::addr_of_mut!((*at).place)
                .write(core::cell::UnsafeCell::new(GroupPlace::empty()));
            core::ptr::addr_of_mut!((*at).row).write(GroupRow::vacant());
            core::ptr::addr_of_mut!((*at).row_place).write(Cell::new(None));
            core::ptr::addr_of_mut!((*at).plan).write(core::cell::UnsafeCell::new(None));
            core::ptr::addr_of_mut!((*at).life).write(Cell::new(JoinLife::NEW));
            MemberPlace::init_in_keyed(
                &mut *core::ptr::addr_of_mut!((*at).members)
                    .cast::<core::mem::MaybeUninit<MemberPlace>>(),
                member_keys,
            );
            core::ptr::addr_of_mut!((*at).rejoin).write(core::cell::UnsafeCell::new(
                MemberRejoin::new(
                    <crate::ChainPolicy as wz_runtime_coop::reassembly_rx::ChainStore<
                        crate::arena::LinkCellFlag,
                    >>::chains(chains),
                ),
            ));
        }
    }
}

/// The key of a group's row of the face table's groups' range, found from the place of the group's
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

/// The row of the config's groups whose group lies at place `at` of the face table, as
/// `group_place` places it; `None` for a place before the groups'.
pub(super) const fn group_row(at: usize) -> Option<usize> {
    at.checked_sub(FIRST_GROUP_PLACE)
}

/// A handle on the send place of a group's row in the face table (`GroupSlot::row_place`).
type RowPlaceRef<K, C, G> = core::ptr::NonNull<dyn GroupRowPlace<K, C, G>>;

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

    /// The row's transport, transmit state and cells, which each join places its own in.
    fn row(&self) -> &GroupRow<K, C, G> {
        &self.slot().row
    }

    /// The row's member table.
    fn members(&self) -> &MemberPlace {
        &self.slot().members
    }

    /// The place of the group's session in the row, which the group's read slot alone reaches.
    fn place(&self) -> core::ptr::NonNull<GroupPlace<SessionLink<G>>> {
        // SAFETY: an `UnsafeCell`'s pointer is never null.
        unsafe { core::ptr::NonNull::new_unchecked(self.slot().place.get()) }
    }

    /// What the members' buffers are claimed of, which the group's read slot alone reaches.
    fn member_rejoin(&self) -> core::ptr::NonNull<MemberRejoin> {
        // SAFETY: an `UnsafeCell`'s pointer is never null.
        unsafe { core::ptr::NonNull::new_unchecked(self.slot().rejoin.get()) }
    }

    /// The send place of the group's row in the face table, once a join of the group was seated.
    fn row_place(&self) -> Option<&dyn GroupRowPlace<K, C, G>> {
        let place = self.slot().row_place.get()?;
        // SAFETY: the place lies in its row of the face table, which stays where it lies until the
        // engine's drop (`DirectFace::init_at`); a send is made through it only while the engine
        // stands, and none once its drop lets the rows go.
        Some(unsafe { place.as_ref() })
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
        let core = row.core();
        RunRow {
            table: self.members(),
            params: core.params(),
            cells: row.cells(),
            #[cfg(feature = "transport-stats")]
            stats: core.stats(),
            #[cfg(feature = "link-times")]
            keep_alives: row.facts().keep_alives,
        }
    }
}

/// The parts of a group's row of the face table's groups' range: what the group alone has, the
/// row's group part ([`GroupSlot`]), and nothing of a link, whose parts are a link's row's alone.
/// Named by type alone, never made.
pub(super) struct GroupRec<K: ?Sized, C, G, Abi>(
    core::convert::Infallible,
    core::marker::PhantomData<RecOf<K, C, G, Abi>>,
);

/// The types a [`GroupRec`] names, held by none of its values.
type RecOf<K, C, G, Abi> = fn() -> (*const K, C, G, Abi);

impl<
        K: ?Sized + DynSink + 'static,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > PeerParts for GroupRec<K, C, G, Abi>
{
    type Row = ();
    type Told = ();
    type Placed = ();
    type Made = core::convert::Infallible;
    type Dial = ();
    type Replay = ();
    type Facts = ();
    type Ingress = ();
    type Lost = ();
    type Slot = ();
    type Words = ();
    type Site = ();
    type Session = ();
    type Body = ();
    type Group = GroupSlot<K, C, G, Abi>;
    type Common = ();
    /// A group's joins keep their own life (`JoinLife`), and its row's place holds no link.
    type Life = ();
    type Up = ();
}

/// One group's row of the face table's groups' range.
pub(super) type GroupPeerRow<K, C, G, Abi> = PeerRow<GroupRec<K, C, G, Abi>>;

/// The places of the face table's groups' range: each the locked part of a group's row, of the
/// rows the session's groups' owner holds ([`GroupRows`]), whose whole row each place reaches
/// (`RowPlaces::row`).
pub(super) type GroupPlaces<K, C, G, Abi> = RowPlaces<GroupRec<K, C, G, Abi>>;

/// The groups' rows: lent by the arena at the open, or, where the tables take their memory on use,
/// taken of the allocator at the open, all at once, as a counted table's first push takes its
/// rows. A row never moves while the rows stand.
#[cfg(not(wz_on_use))]
type GroupRowStore<K, C, G, Abi> = BoundedVec<GroupPeerRow<K, C, G, Abi>, { usize::MAX }, Lent>;
#[cfg(wz_on_use)]
type GroupRowStore<K, C, G, Abi> = BoundedVec<GroupPeerRow<K, C, G, Abi>, { usize::MAX }, OnUse>;

/// The groups' rows as the open's lend lent them, none made: each is made where it lies once the
/// keys its member table hashes under are drawn (`GroupRows::over`).
#[cfg(not(wz_on_use))]
pub(super) struct LentGroupRows<
    K: ?Sized + DynSink + 'static,
    C: ClockSource + 'static,
    G: SplitGroup + 'static,
    Abi: EngineCallbacks,
>(UnmadeTable<GroupPeerRow<K, C, G, Abi>, { usize::MAX }>);

/// No rows: what the open's hold keeps once the rows are made over what it held.
#[cfg(not(wz_on_use))]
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

// The bytes the holders of a group's state that name no type of the stack take on the 32-bit MCU
// target, in the form `--no-default-features --features group` (`forms coop-group-image` of
// scripts/lib/lane_forms.toml, which Layer G checks): the line the group's state, held in one row,
// is held to. The holders that name the stack's types are read on the host
// (`Session::GROUP_HELD_BYTES`).
#[cfg(all(target_pointer_width = "32", target_os = "none"))]
const _: () = {
    use core::mem::size_of;
    assert!(size_of::<Option<JoinFacts>>() == 56, "a join's facts");
    assert!(size_of::<RowCells>() == 56, "a group row's cells");
    assert!(size_of::<MemberPlace>() == 5_736, "a group's member table");
    assert!(size_of::<MemberRejoin>() == 56, "a group's member buffers");
    assert!(size_of::<Option<GroupPlan>>() == 332, "a group's plan");
};

impl<L: super::CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    super::Session<L, C, Abi>
{
    /// The bytes of one group's row of the face table's groups' range, a row the open lays out
    /// where the arena holds it (`crate::arena::ArenaPlan::lay_group_rows`).
    #[cfg(not(wz_on_use))]
    pub(crate) const GROUP_ROW_BYTES: usize =
        core::mem::size_of::<GroupPeerRow<super::SinkOf<L>, C, super::GroupOf<L>, Abi>>();

    /// The bytes of each holder of a group's state in this session's form, by name: first the
    /// three held apart (the group's row of the table of groups, its row of the read slots and its
    /// send part), then the parts of the group's row.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group-host",
        feature = "connectivity",
        target_os = "linux",
        target_pointer_width = "64",
        not(feature = "threads")
    ))]
    pub(crate) const GROUP_HELD_BYTES: [(&'static str, usize); 14] = [
        (
            "group row",
            core::mem::size_of::<GroupPeerRow<super::SinkOf<L>, C, super::GroupOf<L>, Abi>>(),
        ),
        (
            "read slot",
            core::mem::size_of::<GroupPump<super::SinkOf<L>, C, super::GroupOf<L>, Abi>>(),
        ),
        (
            "send part",
            core::mem::size_of::<GroupTx<super::SinkOf<L>, C, super::GroupOf<L>>>(),
        ),
        (
            "join",
            core::mem::size_of::<Option<GroupFace<super::SinkOf<L>, C, super::GroupOf<L>, Abi>>>(),
        ),
        (
            "session place",
            core::mem::size_of::<GroupPlace<SessionLink<super::GroupOf<L>>>>(),
        ),
        (
            "join row",
            core::mem::size_of::<GroupRow<super::SinkOf<L>, C, super::GroupOf<L>>>(),
        ),
        (
            "transmit state",
            core::mem::size_of::<GroupCore<super::SinkOf<L>, C, super::GroupOf<L>>>(),
        ),
        (
            "link cell",
            core::mem::size_of::<FaceLinkCell<super::GroupOf<L>>>(),
        ),
        ("join facts", core::mem::size_of::<Option<JoinFacts>>()),
        ("row cells", core::mem::size_of::<RowCells>()),
        ("member table", core::mem::size_of::<MemberPlace>()),
        ("member buffers", core::mem::size_of::<MemberRejoin>()),
        ("plan", core::mem::size_of::<Option<GroupPlan>>()),
        ("join life", core::mem::size_of::<Cell<JoinLife>>()),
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
        place.transport.as_ref().map(|transport| {
            (
                core::ptr::from_ref(&transport.rx).cast::<()>() as usize,
                place.step.is_some(),
            )
        })
    }
}

/// The rows of the session's groups (`EngineHalf::groups`), a row for each group the config
/// states, in the config's order, made at the open (`crate::arena::ArenaPlan::lay_group_rows`)
/// and dropped before the session's transport, each row's group part holding what a group alone
/// has. What owns the rows, and nothing more: they are read through the face table's groups' range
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
/// name the face table's groups' range with no type of its stack. Read by the connectivity reader alone.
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
    #[cfg(not(wz_on_use))]
    pub(super) fn laid_rows(laid: &Laid, at: At, rows: usize) -> LentGroupRows<K, C, G, Abi> {
        LentGroupRows(laid.unmade(at, rows))
    }

    /// The rows `lent` holds, `rows` of them made where each lies.
    #[cfg(not(wz_on_use))]
    pub(super) fn over(
        lent: LentGroupRows<K, C, G, Abi>,
        rows: usize,
        chains: &super::ChainSource,
        member_keys: MemberKeys,
    ) -> Self {
        Self::filled(lent.0.table(), rows, chains, member_keys)
    }

    /// The rows of `rows` groups, taken of the allocator now, each made where it lies. Refused
    /// when the allocator has no room for them.
    #[cfg(wz_on_use)]
    pub(super) fn counted(
        rows: usize,
        chains: &super::ChainSource,
        member_keys: MemberKeys,
    ) -> Result<Self, ArenaRefused> {
        let made = Self::filled(BoundedVec::counted(rows), rows, chains, member_keys);
        if made.rows.len() < rows {
            return Err(ArenaRefused::NoMemory {
                bytes: rows.saturating_mul(core::mem::size_of::<GroupPeerRow<K, C, G, Abi>>()),
            });
        }
        Ok(made)
    }

    /// `rows` rows made in `table`, as many as it takes and the build's groups count
    /// (`GROUP_FACES`), its members' buffers claimed of `chains` and their tables hashing under
    /// `member_keys`.
    fn filled(
        mut table: GroupRowStore<K, C, G, Abi>,
        rows: usize,
        chains: &super::ChainSource,
        member_keys: MemberKeys,
    ) -> Self {
        for _ in 0..rows.min(crate::arena::GROUP_FACES) {
            let keys = member_keys.clone();
            let made = |row: &mut core::mem::MaybeUninit<GroupPeerRow<K, C, G, Abi>>| {
                let at = row.as_mut_ptr();
                // SAFETY: `at` is storage for one row: its locked part is left unwritten, as a
                // row's is until a face takes its place, and each other part is written once, the
                // group's where it lies (`GroupSlot::init_in`).
                unsafe {
                    core::ptr::addr_of_mut!((*at).slot).write(());
                    core::ptr::addr_of_mut!((*at).site).write(());
                    core::ptr::addr_of_mut!((*at).session).write(());
                    core::ptr::addr_of_mut!((*at).body).write(());
                    core::ptr::addr_of_mut!((*at).words).write(());
                    GroupSlot::init_in(
                        &mut *core::ptr::addr_of_mut!((*at).group)
                            .cast::<core::mem::MaybeUninit<GroupSlot<K, C, G, Abi>>>(),
                        chains,
                        keys,
                    );
                }
            };
            // SAFETY: `made` leaves a whole row in the place it is handed, and does not unwind.
            if unsafe { table.push_in_place(made) }.is_none() {
                break;
            }
        }
        Self { rows: table }
    }

    /// The places of the face table's groups' range over these rows: what an open lays the range
    /// over once the rows are made (`FaceTable::replace_group_store`).
    pub(super) fn places(&self) -> GroupPlaces<K, C, G, Abi> {
        let rows: &[GroupPeerRow<K, C, G, Abi>] = &self.rows;
        // SAFETY: the rows lie one after another in the table's buffer, a row apart, which stays
        // where it is while the rows stand; the face table that holds the store lets its places go
        // before the rows (`Session`'s drop), and only it reaches a row's locked part.
        unsafe {
            RowPlaces::over(
                core::ptr::NonNull::from(rows).cast(),
                core::mem::size_of::<GroupPeerRow<K, C, G, Abi>>(),
                rows.len(),
            )
        }
    }

    /// The places of no row: what the face table's groups' range is written over before the rows
    /// are made.
    pub(super) fn no_places() -> GroupPlaces<K, C, G, Abi> {
        // SAFETY: a store of no row hands out no place.
        unsafe {
            RowPlaces::over(
                core::ptr::NonNull::dangling(),
                core::mem::size_of::<GroupPeerRow<K, C, G, Abi>>(),
                0,
            )
        }
    }
}

/// The session's groups as the face table's groups' range reaches them ([`GroupPlaces`]): each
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
    /// The groups the face table's groups' range `places` reaches.
    pub(super) fn of(places: &'a GroupPlaces<K, C, G, Abi>) -> Self {
        Self(places)
    }

    /// The group part of the range's row `at`; `None` past the rows.
    fn at(self, at: usize) -> Option<&'a GroupSlot<K, C, G, Abi>> {
        let row = self.0.row(at)?;
        // SAFETY: a row the range names lies whole in the rows the open made (`GroupRows::filled`),
        // which stand while the face table that holds the range does; its group part is reached
        // through shared references alone.
        Some(unsafe { &(*row.as_ptr()).group })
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

    /// What the joins of the config's group `row` are opened from; `None` past the rows, or
    /// before it is read.
    pub(super) fn plan(self, row: usize) -> Option<&'a GroupPlan> {
        // SAFETY: the plan is written only with the face table borrowed unique
        // (`GroupsMut::set_plan`), so no unique borrow of it is live beside this shared one.
        self.row(row)
            .and_then(|slot| unsafe { &*slot.plan.get() }.as_ref())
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
        self.key(group_row(at)?)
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

    /// [`Self::joins`], each with the place of its face in the face table.
    pub(super) fn placed(self) -> impl Iterator<Item = (usize, &'a GroupFace<K, C, G, Abi>)> + 'a {
        self.joins().map(|group| (group.at(), group))
    }
}

/// [`Groups`], to change: made of the face table borrowed unique (`super::groups_of_mut`), so it
/// is the one borrow of every group's join and plan while it stands.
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
    /// The groups the face table's groups' range `places` reaches, to change.
    ///
    /// # Safety
    ///
    /// The face table whose groups' range `places` is stays borrowed unique for `'a`, this
    /// shared borrow of its range made of that one.
    pub(super) unsafe fn of(places: &'a GroupPlaces<K, C, G, Abi>) -> Self {
        Self(Groups(places))
    }

    /// The group the row `key` names holds, to change it, for as long as the face table is
    /// borrowed.
    pub(super) fn into_group_mut(self, key: GroupKey) -> Option<&'a mut GroupFace<K, C, G, Abi>> {
        // SAFETY: the face table is borrowed unique for `'a` (`Self::of`), so this is the one
        // borrow of the row's join.
        self.0
            .keyed(key)
            .and_then(|slot| unsafe { &mut *slot.held.get() }.as_mut())
    }

    /// Hold `group` in the row of the config's group `row`, the join it replaces let go of.
    pub(super) fn hold(&mut self, row: usize, group: GroupFace<K, C, G, Abi>) {
        if let Some(slot) = self.0.row(row) {
            // SAFETY: as in `Self::into_group_mut`.
            unsafe { *slot.held.get() = Some(group) };
        }
    }

    /// Keep `plan`, read at the session's open, as what the joins of the config's group `row`
    /// are opened from.
    pub(super) fn set_plan(&mut self, row: usize, plan: GroupPlan) {
        if let Some(slot) = self.0.row(row) {
            // SAFETY: as in `Self::into_group_mut`, for the row's plan.
            unsafe { *slot.plan.get() = Some(plan) };
        }
    }

    /// Let go of the first join the rows hold, answering the place of its face; `None` once no
    /// row holds one. The rows stay.
    pub(super) fn let_go_next(&mut self) -> Option<usize> {
        let groups = self.0;
        // SAFETY: as in `Self::into_group_mut`.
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
pub(super) const GROUP_TICK_MS: u32 = 50;
/// `GROUP_TICK_MS` on the session's clock, in microseconds: a product the build evaluates, so
/// one that did not fit a `u64` would not compile.
const GROUP_TICK_US: u64 = GROUP_TICK_MS as u64 * 1_000;

/// The driver a group's transmit state sends through: the face's link over the stack's own group
/// transport `G`, held weakly, waited on with the session's pace, which holds the stack's waits.
type FaceDriver<G> = GroupDriver<G, DriverPace<G>>;

/// A group's transmit state, in the runtime the engine's links run on, over the driver it owns:
/// its sends are written into the group's send place and leave by the driver, with no link of the
/// session's set between, as zenoh-pico's multicast send writes its buffer to the socket
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `static z_result_t _z_transport_tx_send_n_msg_inner(`). Placed in the group's row
/// ([`GroupRow`]).
pub(super) type GroupCore<K, C, G> = GroupTxCore<super::LinkRuntime<C, K>, FaceDriver<G>>;

/// What a group's session counts its receive into, as it reads them in the group's row: the
/// counters of the group's transmit state, whatever runtime their partitions are locked by
/// (`wz_session_core::multicast_stats::GroupStats`).
#[cfg(feature = "transport-stats")]
type RunStats = dyn MulticastStatsRecorder;

/// What the group's current join shares between its face, the read that steps its session and its
/// receive half, held in the group's row and renewed where it lies by each join made
/// (`GroupRow::place`): its members, the mark of input its socket may still hold, the stop the
/// session's close asks for, how its session ended, the JOIN the face asks of the session between
/// two beacons, and the spacing of what the session receives. The face, the read slot that steps
/// the session and the row's send part reach it through the row, none by a handle of its own.
pub(super) struct RowCells {
    /// Whether the group's socket may hold a datagram not yet read ([`GroupFace::took_input`]).
    took: Cell<bool>,
    /// Whether the group's session is to stop at its next step ([`GroupFace::stop`]).
    stop: Cell<bool>,
    /// How the group's session ended, written by the step that ended it (`GroupPlace::walk_ends`,
    /// or its begin where the member table is gone, `GroupPlace::walk_begins`) and
    /// taken once by the face (`GroupFace::take_outcome`): `None` while it
    /// runs, and once read. Kept across the leave of the session's run, which comes before the end
    /// is read, and holding a join of the group off until it is (`GroupPlace::vacant`).
    ended: Cell<Option<MulticastOutcome>>,
    /// The member the datagram being read came from, as the read names it ahead of each datagram's
    /// records (`IterationEvent::MulticastSource`): what a get addressed to one node, asked of the
    /// group, takes the replies and the Final of that member alone by ([`GroupNotes::sender`]).
    #[cfg(wz_group_senders)]
    sender: Cell<Option<MulticastPeerId>>,
    /// A JOIN asked of the session since its last step looked ([`Self::ask_join`]): by any holder
    /// of the row's send place, so a word another thread may write while the session steps.
    join_asked: AtomicBool,
    /// Whether a message left the group's frame open for the messages after it
    /// ([`GroupTx::push`]), which the session's next step sends where its try of the row's send
    /// place takes it (`RowSends::lend`): written by holders of that place, so a word another
    /// thread may write while the session steps.
    #[cfg(wz_tx_coalesce)]
    drive_owed: AtomicBool,
    /// The spacing of the transport messages the session receives (`resource-snapshot`), retired
    /// into the session's reading when the join's end is read or the session closes
    /// (`EngineHalf::retired_groups`). It takes only differences of the session's clock, read on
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
    /// lies. Reached only by the group's notes, which the pump in the row's read slot lends, with
    /// that slot held, and by one of their bodies at a time (`GroupNotes::owed`).
    owed: core::cell::UnsafeCell<Option<OwedAnswer>>,
    /// Whether the frame the group's read reads put off an answer its end writes
    /// (`GroupNotes::put_off_member`).
    put_off: Cell<super::replay::PutOff>,
    /// How many times an operation's send reached the group's send part through its row's send
    /// place (`GroupTx::count_told`), which the tests count across the row's joins.
    #[cfg(all(test, feature = "app-transport", feature = "threads"))]
    told: core::sync::atomic::AtomicUsize,
}

impl RowCells {
    /// The cells of a group joined now: no input marked, no stop, no end, no due lent, no JOIN
    /// asked, nothing received.
    fn new() -> Self {
        Self {
            took: Cell::new(false),
            stop: Cell::new(false),
            ended: Cell::new(None),
            #[cfg(wz_group_senders)]
            sender: Cell::new(None),
            join_asked: AtomicBool::new(false),
            #[cfg(wz_tx_coalesce)]
            drive_owed: AtomicBool::new(false),
            #[cfg(feature = "resource-snapshot")]
            meter: wz_session_core::interval_meter::BuildIntervalMeter::new(),
            #[cfg(feature = "access-acl-multicast")]
            governed: core::cell::OnceCell::new(),
            #[cfg(all(feature = "access-acl-multicast", feature = "access-downsampling"))]
            rate: core::cell::OnceCell::new(),
            #[cfg(feature = "access-acl-multicast")]
            egress: core::cell::OnceCell::new(),
            owed: core::cell::UnsafeCell::new(None),
            put_off: Cell::new(super::replay::PutOff::default()),
            #[cfg(all(test, feature = "app-transport", feature = "threads"))]
            told: core::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Renew the cells where they lie for a join, as [`Self::new`] makes them: what the join
    /// before left in them goes, and no value of the whole is built to be copied over them.
    fn renew(&mut self) {
        self.took.set(false);
        self.stop.set(false);
        self.ended.set(None);
        *self.join_asked.get_mut() = false;
        #[cfg(wz_tx_coalesce)]
        {
            *self.drive_owed.get_mut() = false;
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
        *self.owed.get_mut() = None;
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

    /// Ask the session for its JOIN at its next step, beside its cadence, as zenoh-pico's
    /// `zp_send_join` sends one asked of it; asks made before the session steps are one JOIN.
    fn ask_join(&self) {
        self.join_asked.store(true, Ordering::Release);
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

    /// Whether the group's session ended with an end not read yet. The end is moved out to be
    /// looked at and back, so the look holds no borrow another reader could find.
    fn end_written(&self) -> bool {
        let end = self.ended.take();
        let written = end.is_some();
        self.ended.set(end);
        written
    }

    /// Keep `outcome` as how the group's session ended, for the face to take once.
    fn write_end(&self, outcome: MulticastOutcome) {
        self.ended.set(Some(outcome));
    }

    /// How the group's session ended, taken: none is kept after it.
    fn take_end(&self) -> Option<MulticastOutcome> {
        self.ended.take()
    }

    /// How the group's session ended, left in place.
    #[cfg(test)]
    fn end(&self) -> Option<MulticastOutcome> {
        let end = self.ended.take();
        self.ended.set(end.clone());
        end
    }

    /// Whether a JOIN was asked since the last look; the look answers the ask. The step looks
    /// before each step of the session.
    fn take_join_ask(&self) -> bool {
        self.join_asked.swap(false, Ordering::AcqRel)
    }

    /// The meter the transport messages the session receives are spaced on.
    #[cfg(feature = "resource-snapshot")]
    fn meter(&self) -> &wz_session_core::interval_meter::BuildIntervalMeter {
        &self.meter
    }

    /// Note `event` against the join's members, before it is handed out: where a get may take one
    /// member's answers alone, the member each datagram came from is kept.
    fn note_members(&self, event: &IterationEvent<'_, '_>) {
        #[cfg(wz_group_senders)]
        if let IterationEvent::MulticastSource(member) = event {
            self.sender.set(Some(*member));
        }
        #[cfg(not(wz_group_senders))]
        let _ = event;
    }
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
/// ([`GroupRow::place`]), as what outlives any borrow it could name holds it: the join's face, the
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
    /// one, as the value is written through shared references alone.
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

// A group's replies leave through the transmit state the row keeps, at once.
impl<T: MulticastReplyEnqueue> MulticastReplyEnqueue for InRow<T> {
    fn enqueue(&self, send: OwnedSend) {
        T::enqueue(self, send);
    }

    #[inline(always)]
    fn enqueue_reply(&self, reply: MulticastReply<'_>) -> Enqueued {
        T::enqueue_reply(self, reply)
    }

    fn count_unwritable_reply(&self) {
        T::count_unwritable_reply(self);
    }
}

/// What a group's row of the session's table of groups ([`GroupSlot`]) holds of the group's current
/// join, kept in place across the group's joins: its transport and its transmit state, each placed
/// in the place of the join before's ([`Self::place`]), and the join's cells ([`RowCells`]),
/// renewed where they lie by each join made. What holds a join's handles (its face, the read that
/// steps its session, its receive half, its records) is let go of before the table of groups, so a
/// handle never outlives the row; one of a join before reaches the current join's, whole.
pub(super) struct GroupRow<K: ?Sized + DynSink, C: ClockSource, G> {
    core: core::cell::UnsafeCell<core::mem::MaybeUninit<GroupCore<K, C, G>>>,
    link: core::cell::UnsafeCell<core::mem::MaybeUninit<FaceLinkCell<G>>>,
    /// What the current join is, written with its transmit state, which holds nothing to drop:
    /// `None` before a join placed them. The one mark of what the row holds: the transport and the
    /// transmit state are whole values while it is `Some` (`Self::holds`), and neither is before.
    facts: core::cell::UnsafeCell<Option<JoinFacts>>,
    /// Dropped after the transmit state and the transport (`Drop`), which a step reads it beside.
    cells: core::cell::UnsafeCell<RowCells>,
}

/// What a join of the group is, written once in the group's row as the join places its transmit
/// state there (`GroupRow::place`): the face it serves, how it answers its members, what a read
/// waits on for its input, and what its endpoint states. The join's face, the read slot that
/// steps its session and the row's send part each read it where it lies, and none keeps a copy.
#[derive(Clone, Copy)]
struct JoinFacts {
    face: HeldFace,
    answering: Answering,
    /// The generation a member's query is held and answered under (`queryable`): each join of the
    /// group is a generation of its own.
    #[cfg(feature = "queryable")]
    generation: u64,
    /// What a read may wait for in the group's receive itself while the session runs
    /// (`awaited_input`), read off the receive half as the join split it.
    awaited: Option<WaitOn>,
    /// What a read waits on for the group socket's input, beside the session's links; `None` for
    /// a stack that gives none, whose group is looked at on its tick.
    input: Option<WaitOn>,
    /// The group's address and the port its socket was bound on, as the stack said at the join:
    /// what the node lists the group by among its locators. `None` from a stack that names none.
    #[cfg(any(
        feature = "host-locators",
        all(feature = "admin-space", feature = "listen")
    ))]
    listed_at: Option<SocketAddr>,
    /// How many keepalives the group sends in a lease where its endpoint states it
    /// (`link-times`), told the session's step as it is opened.
    #[cfg(feature = "link-times")]
    keep_alives: Option<u32>,
    /// Whether the group is one of shared memory (`EngineHalf::group_shm`), which a put of a
    /// buffer of shared memory is sent the descriptor of.
    #[cfg(feature = "transport-shm")]
    shm: bool,
}

impl<K, C, G> GroupRow<K, C, G>
where
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: GroupTransport + 'static,
{
    /// A row no join placed anything in yet, its cells those of a join that has not begun.
    pub(super) fn vacant() -> Self {
        Self {
            core: core::cell::UnsafeCell::new(core::mem::MaybeUninit::uninit()),
            link: core::cell::UnsafeCell::new(core::mem::MaybeUninit::uninit()),
            facts: core::cell::UnsafeCell::new(None),
            cells: core::cell::UnsafeCell::new(RowCells::new()),
        }
    }

    /// Place a join of the group: its `transport` first, in the place of the join before's, then
    /// the transmit state over it and the join's `facts`, each in the place of the join before's,
    /// which go then, and the row's cells renewed where they lie; and hand back the handle of the
    /// transport, which the join's session opens. The state is made in two halves: `hold` holds
    /// its driver over the transport, the one step that can refuse the join, and `make` makes the
    /// state of what `hold` held, written where the row keeps it once the state before is let go
    /// of, so it is built in its place and not copied there. `None` when `hold` held no driver:
    /// the transport is closed, which lets go of what it holds of the stack's, and the transmit
    /// state, the facts and the cells of the join before stay; with no join before, which nothing
    /// reaches the transport by, the transport goes then too.
    ///
    /// The transport of the join before goes first, while its transmit state stays: that join's
    /// session ended and its transport was closed (`GroupFace::take_outcome`), and a transmit state
    /// is made over the transport where it lies, so the join before's driver, until its transmit
    /// state goes, reaches this join's transport, closed or not yet opened, which it sends nothing on.
    ///
    /// # Safety
    ///
    /// The row does not move for as long as any handle it hands back, or handed back to a join
    /// before, is used, and no reference made through such a handle is live across this call.
    unsafe fn place<H>(
        &self,
        transport: G,
        facts: JoinFacts,
        hold: impl FnOnce(FaceLink<G>) -> Option<H>,
        make: impl FnOnce(H) -> GroupCore<K, C, G>,
    ) -> Option<FaceLink<G>> {
        let link_at = self.link.get().cast::<FaceLinkCell<G>>();
        let core_at = self.core.get().cast::<GroupCore<K, C, G>>();
        let facts_at = self.facts.get();
        let cells_at = self.cells.get();
        // SAFETY: the transport and the transmit state hold whole values while the facts are
        // `Some`, and the cells always, which no reference reaches now (the caller's contract):
        // each is dropped once and written whole, and the handles are made of places that hold
        // whole values and do not move while they are used.
        unsafe {
            let held_before = (*facts_at).is_some();
            if held_before {
                core::ptr::drop_in_place(link_at);
            }
            link_at.write(GroupLinkCell::new(transport));
            let mut link = GroupLink::at(core::ptr::NonNull::new_unchecked(link_at));
            let Some(held) = hold(link) else {
                link.close();
                if !held_before {
                    core::ptr::drop_in_place(link_at);
                }
                return None;
            };
            if (*facts_at).take().is_some() {
                core::ptr::drop_in_place(core_at);
            }
            core_at.write(make(held));
            *facts_at = Some(facts);
            (*cells_at).renew();
            Some(link)
        }
    }

    /// The handle of the transport of the row's current join, which its session opens and the
    /// row's send part sends on.
    fn link(&self) -> FaceLink<G> {
        debug_assert!(self.holds(), "read only once a join placed its transport");
        // SAFETY: the cell holds a whole transport from the first join's placing on, which comes
        // before every reader of it (`Self::core`), and lies in the row, which does not move.
        unsafe { GroupLink::at(core::ptr::NonNull::new_unchecked(self.link.get().cast())) }
    }

    /// The parameters the row's current join runs on, which a join again runs on too; `None`
    /// before the group's first join placed its transmit state, which holds them.
    fn params(&self) -> Option<&MulticastParams> {
        self.holds().then(|| self.core().params())
    }
}

// Under bounds a holder of the row's handle reads it by in its drop: the cells name no transport.
impl<K: ?Sized + DynSink, C: ClockSource, G> GroupRow<K, C, G> {
    /// Whether a join placed its transport, transmit state and facts, which the row holds from then.
    fn holds(&self) -> bool {
        // SAFETY: the facts are written only by a join's placing, which no reference made through
        // the row is live across (`Self::place`).
        unsafe { (*self.facts.get()).is_some() }
    }

    /// The cells of the row's current join, those of a join that has not begun before the first.
    fn cells(&self) -> &RowCells {
        // SAFETY: the cells lie whole in the row, written only by a join's placing, which no
        // reference made through the row is live across (`Self::place`).
        unsafe { &*self.cells.get() }
    }

    /// The transmit state of the row's current join. Read only by what a join of the group holds
    /// (its face, the read slot that steps its session, the row's send part), each made once the
    /// group's first join placed its transmit state, which no join after it takes out of the row.
    fn core(&self) -> &GroupCore<K, C, G> {
        debug_assert!(self.holds(), "read only once a join placed its state");
        // SAFETY: the place holds a whole value from the first join's placing on, which comes
        // before every reader of it, written only by a join's placing, which no reference made
        // through the row is live across (`Self::place`).
        unsafe { (*self.core.get()).assume_init_ref() }
    }

    /// What the row's current join is, read as [`Self::core`] is.
    fn facts(&self) -> &JoinFacts {
        debug_assert!(self.holds(), "read only once a join placed its facts");
        // SAFETY: as `Self::core`'s: the facts are written with the transmit state, `Some` from
        // the first join's placing on.
        unsafe { (*self.facts.get()).as_ref().unwrap_unchecked() }
    }
}

// The transmit state goes first, as its driver sends on the transport, which goes before the cells,
// a field dropped after this body.
impl<K: ?Sized + DynSink, C: ClockSource, G> Drop for GroupRow<K, C, G> {
    fn drop(&mut self) {
        // SAFETY: the transport and the transmit state hold whole values while the facts are
        // `Some` (`Self::place`), each dropped once.
        unsafe {
            if self.facts.get_mut().take().is_some() {
                self.core.get_mut().assume_init_drop();
                self.link.get_mut().assume_init_drop();
            }
        }
    }
}

/// A handle on the stack's group transport, its receive taken out at the join, which the group's
/// face closes and its session opens, beacons on and lets go of, and the group's driver sends
/// through (`GroupLink::sender`): one cell in the group's row, which no read holds.
type FaceLink<G> = GroupLink<G>;

/// The cell of the stack's group transport, placed in the group's row ([`GroupRow`]).
type FaceLinkCell<G> = GroupLinkCell<G>;

/// The group's transport as its session holds it, in either form: the half that sends in the cell
/// the group's face shares, which a publish on any thread writes through, and the half that
/// receives held apart from it, so a reply the session answers inside a read reaches the socket
/// as zenoh-pico's read task sends one without the receive's lock
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `static z_result_t _z_transport_tx_send_n_msg_inner(`). The receive half is of the type `R`
/// the session holds it as, held by value.
pub(super) struct GroupSide<G, R> {
    link: FaceLink<G>,
    rx: R,
}

/// The receive half of the stack's group transport `G` as its session reads it: the half the
/// transport hands out (`SplitGroup::Receive`), held by value.
type SessionReceive<G> = <G as SplitGroup>::Receive;

/// The group's transport as its session holds it.
type SessionLink<G> = GroupSide<G, SessionReceive<G>>;

impl<G, R: GroupReceive> GroupSide<G, R> {
    /// The session's side of `link`, receiving through `rx`, the half split out of the transport.
    fn new(link: FaceLink<G>, rx: R) -> Self {
        Self { link, rx }
    }
}

/// What a read may wait for in the receive of `rx` itself (`GroupReceive::await_input`): the
/// half's own input, on a half whose receive waits; `None` for a half whose receive returns at
/// once, which a read waits on beside the session's links instead.
fn awaited_input(rx: &impl GroupReceive) -> Option<WaitOn> {
    if rx.awaits_input() {
        rx.input_wait()
    } else {
        None
    }
}

impl<G: GroupTransport, R: GroupReceive> GroupTransport for GroupSide<G, R> {
    fn open(&mut self) -> bool {
        self.link.open()
    }

    // The read steps the group's session itself: the send half is the row's send place's, let go
    // of under that place, by the stop's own sends or as the read reads the session's end
    // (`GroupTx::close_link`); the end is marked on it at once, so whatever holds the place
    // meanwhile sends nothing more (`GroupLink::end`).
    fn close(&mut self) {
        self.link.end();
        self.rx.close();
    }

    // The input path and the carrier are the receive half's, which the session's reader holds:
    // nothing of the half the group's senders share is reached by a step to read them.
    fn service(&self) {
        self.rx.service();
    }

    fn carrier_up(&self) -> bool {
        self.rx.carrier_up()
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        self.link.send_to_group(datagram);
    }

    fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
        self.link.try_send_to_group(datagram)
    }

    fn wait_for_room(&self, timeout_us: u64) -> bool {
        self.link.wait_for_room(timeout_us)
    }

    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        self.link.hold_for(timeout_us)
    }

    fn room_wait(&self) -> Option<WaitOn> {
        self.link.room_wait()
    }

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

    fn frame_budget(&self) -> u16 {
        self.link.frame_budget()
    }

    fn group_addr(&self) -> Option<SocketAddr> {
        self.link.group_addr()
    }

    fn source_addr(&self) -> Option<SocketAddr> {
        self.link.source_addr()
    }

    fn interfaces_of(&self, address: core::net::IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        self.link.interfaces_of(address, each)
    }
}

/// What the group's driver waits with when the group's socket has no room for a frame: a pass of
/// the session's tasks, the session's clock, which the wait is spent on, and the stack's wait for
/// the socket's room.
pub(super) trait Pace {
    /// One pass of the session's tasks.
    fn pass(&self);
    /// The session's clock, in microseconds.
    fn now_us(&self) -> u64;
    /// Wait at most `wait_us` on `room`, the group's socket's room, with the stack's waits:
    /// whether the socket has room.
    fn wait_room(&self, room: WaitOn, wait_us: u64) -> bool;
}

/// A handle on the session's one pace, which lies in the session's state for the session's life
/// (`EngineHalf::group_pace`): every join, seat and driver of a group that holds it is let go of
/// before it, so a handle counts nothing.
pub(super) type PaceRef = PlacedRef<dyn Pace>;

/// The pace the session's groups wait with, of the form the build steps them in.
pub(super) type GroupPace<C, W> = ClockPace<C, W>;

/// The session's clock and its stack's waits `W`, as a group's waits use them where the read steps
/// the group's session itself: a wait for room runs no task, the socket's own drain being what
/// frees it.
pub(super) struct ClockPace<C: ClockSource, W> {
    pub(super) clock: C,
    pub(super) waits: W,
}

impl<C: ClockSource, W: LinkWaits> Pace for ClockPace<C, W> {
    fn pass(&self) {}

    fn now_us(&self) -> u64 {
        self.clock.now_us()
    }

    fn wait_room(&self, room: WaitOn, wait_us: u64) -> bool {
        self.waits.wait_room(room, wait_us)
    }
}

/// Where a join of a group stands in the group's life ([`JoinLife`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum JoinPhase {
    /// Not opened: the open's turn of the group's row opens it.
    Idle,
    /// A join asked of the engine at this look, the stack's answer to it not read yet.
    Asking,
    /// A join the stack has not answered, given up at `deadline_us`.
    Asked { deadline_us: u64 },
    /// A join the stack made, whose session is not past its first step: stopped at `deadline_us`.
    Joined { deadline_us: u64 },
    /// Joined: the join's session went past its first step.
    Up,
    /// Joined again at `until_us`.
    Waiting { until_us: u64 },
    /// Joined again no more: the session goes on without the group.
    Rested,
    /// The session ended with the group.
    Ended,
}

/// What a look at a group's row reads of the group for its life ([`GroupFace::join_read`]): where
/// the stack's answer stands for the join the row's column holds unbuilt (`waiting`), whether the
/// session of the join is past its end with that end unread (`finished`, `Some(false)` while it
/// runs, as `GroupFace::finished` reads it), and what the look brought before it read that end:
/// the end (`ended`), or a step that ran on past the join's first (`ran_on`).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct JoinRead {
    pub(super) waiting: Option<GroupOpen>,
    pub(super) finished: Option<bool>,
    pub(super) ended: bool,
    pub(super) ran_on: bool,
}

/// The times a group's life is counted in, as the session's config and the group's endpoint state
/// them (`Session::group_join_times`).
#[derive(Debug, Clone, Copy)]
pub(super) struct JoinTimes {
    /// How long a join and its session's first step may take, in microseconds.
    #[cfg(feature = "group-join-retry")]
    pub(super) open_us: u64,
    /// How long a join again after the group was up may take, in microseconds; `0` for
    /// `open_us`.
    #[cfg(feature = "group-join-retry")]
    pub(super) attempt_us: u64,
    /// The bound the group's endpoint states for a join and its first step, over both.
    #[cfg(all(feature = "group-join-retry", feature = "link-settings"))]
    pub(super) bound_us: Option<u64>,
    /// How long a group lost once joined waits to be joined again, in microseconds; `None` for a
    /// session that joins no group again.
    pub(super) redial_us: Option<u64>,
    /// How long a join refused before any join was up is tried again, counted from the open.
    #[cfg(feature = "group-join-retry")]
    pub(super) retry: OpenRetry,
    /// How the waits between those tries grow.
    #[cfg(feature = "group-join-retry")]
    pub(super) pace: PaceRule,
    /// How the waits after a round grow where the group's endpoint states its own.
    #[cfg(feature = "link-times")]
    pub(super) stated: Option<PaceRule>,
}

/// What a look at a group's life ([`JoinLife::look`]) asks of the engine next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum JoinStep {
    /// Join the group again, then look again: the life asks for a join and the row holds none.
    Join,
    /// Nothing more: look again at this time, or on an input alone where `None`.
    Wake(Option<u64>),
    /// The session goes on without the group.
    Rest,
    /// The session ends with the group.
    End,
}

/// What a look at a group's life ([`JoinLife::look`]) came to: its next step, and what the
/// engine does to the join the row holds on the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct JoinMove {
    pub(super) step: JoinStep,
    /// Let go of the join the stack did not answer in time (`GroupPump::give_up`).
    pub(super) give_up: bool,
    /// Stop the join whose session did not go past its first step in time.
    pub(super) stop: bool,
    /// The join's session went past its first step: the group is joined.
    pub(super) up: bool,
}

/// The look at a join's deadline `deadline_us` asks for: at the deadline itself.
#[cfg(feature = "group-join-retry")]
const fn wake_by(deadline_us: u64) -> JoinStep {
    JoinStep::Wake(Some(deadline_us))
}

/// The look at a join's deadline asks for: none, a join having none (`JoinLife::deadline_from`);
/// an input moves the life on.
#[cfg(not(feature = "group-join-retry"))]
const fn wake_by(_deadline_us: u64) -> JoinStep {
    JoinStep::Wake(None)
}

/// The life of a group's joins, kept in the group's row across them: zenoh-pico's multicast
/// transport in shape. The open joins the group; the join is up once its session went past its
/// first step, as zenoh-pico's open of a group is over once its JOIN left
/// (`vendor/zenoh-pico/src/transport/multicast/transport.c` @
/// `ret = _z_link_send_t_msg(zl, &jsm, NULL);`); a join that fails once up is joined again once
/// the reopen wait is over, as zenoh-pico's failed transport is reopened by its reopen task
/// (`vendor/zenoh-pico/src/transport/multicast/lease.c` @
/// `_z_fut_fn_result_t _zp_multicast_failed_result(`). A join that comes to nothing before any
/// was up goes to the session, which goes on without the group or ends with it as a listen locator
/// is judged, as zenoh-pico's open fails with its transport.
///
/// With `group-join-retry`, beyond zenoh-pico: a join the stack did not answer by the open's
/// timeout is given up and one whose session did not go past its first step by then is stopped,
/// and a join that came to nothing before any was up is tried again at the pace of the open's
/// listen retry while it lasts.
///
/// The one holder of the group's join state: the life across the joins and what the join held now
/// owes and has read (its stack's answer, its end, its asks), so a join's face is a handle on the
/// row alone (`GroupFace`). Its phase is held as its stand and the time it waits on apart.
#[derive(Debug, Clone, Copy)]
pub(super) struct JoinLife {
    /// The time the stand waits on: the deadline of `Asked` and `Joined`, the end of
    /// `Waiting`'s wait; `0` for the others.
    at_us: u64,
    stand: Stand,
    /// Where the stack's answer stands for the join the group row's pump column holds unbuilt, as
    /// the holder of that column last read it (`GroupPump::waiting`): `None` once its session is
    /// built there. Kept here because the face is read where the column is not.
    waiting: Option<GroupOpen>,
    /// The life's marks (`Self::JOINED_ONCE` and the rest), one bit each.
    marks: u8,
    /// The pace of the retry of a join refused before any was up, counted from the open.
    #[cfg(feature = "group-join-retry")]
    pace: RetryPace,
    /// How many rounds of joins ended with no join up since the open or since a join was last up.
    #[cfg(feature = "link-times")]
    rounds: u32,
}

/// Where a join stands in its group's life: the shape of [`JoinPhase`] with its time held apart
/// (`JoinLife::at_us`), so the life's marks lie beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stand {
    Idle,
    Asking,
    Asked,
    Joined,
    Up,
    Waiting,
    Rested,
    Ended,
}

impl JoinLife {
    /// A join of the group was up.
    const JOINED_ONCE: u8 = 1;
    /// The session goes on without the group where no join of it came up by the end of the retry
    /// (`Groups::judge_group`).
    const RESTS_UNREACHED: u8 = 1 << 1;
    /// The end of the join that is up warrants no join again (`Groups::read_group_end`).
    const RESTS_LOST: u8 = 1 << 2;
    /// The look at the group's row being made follows a step of the join's session that ran on, as
    /// the look noted it (`GroupFace::note_look`) before the life was brought anything.
    const RAN_ON: u8 = 1 << 3;
    /// The end the read that stepped the join's session left was read (`GroupFace::take_outcome`),
    /// or the join was given up before the stack answered it (`GroupFace::give_up`).
    const END_READ: u8 = 1 << 4;
    /// The join is still to ask the group for its members' keyexprs
    /// (`GroupFace::owes_keyexpr_ask`).
    const KEYEXPR_ASK_OWED: u8 = 1 << 5;
    /// The join, a join of the group again, is still to ask the group for the tokens of the
    /// session's liveliness subscribers (`GroupFace::take_liveliness_ask`).
    #[cfg(feature = "liveliness")]
    const LIVELINESS_ASK_OWED: u8 = 1 << 6;

    /// A group's life before its open.
    const NEW: Self = Self {
        at_us: 0,
        stand: Stand::Idle,
        waiting: None,
        marks: 0,
        #[cfg(feature = "group-join-retry")]
        pace: RetryPace::from(OpenRetry::Once, PaceRule::PICO, 0),
        #[cfg(feature = "link-times")]
        rounds: 0,
    };

    /// Where the group's join stands.
    pub(super) const fn phase(&self) -> JoinPhase {
        match self.stand {
            Stand::Idle => JoinPhase::Idle,
            Stand::Asking => JoinPhase::Asking,
            Stand::Asked => JoinPhase::Asked {
                deadline_us: self.at_us,
            },
            Stand::Joined => JoinPhase::Joined {
                deadline_us: self.at_us,
            },
            Stand::Up => JoinPhase::Up,
            Stand::Waiting => JoinPhase::Waiting {
                until_us: self.at_us,
            },
            Stand::Rested => JoinPhase::Rested,
            Stand::Ended => JoinPhase::Ended,
        }
    }

    /// The join moves to `phase`.
    fn set_phase(&mut self, phase: JoinPhase) {
        (self.stand, self.at_us) = match phase {
            JoinPhase::Idle => (Stand::Idle, 0),
            JoinPhase::Asking => (Stand::Asking, 0),
            JoinPhase::Asked { deadline_us } => (Stand::Asked, deadline_us),
            JoinPhase::Joined { deadline_us } => (Stand::Joined, deadline_us),
            JoinPhase::Up => (Stand::Up, 0),
            JoinPhase::Waiting { until_us } => (Stand::Waiting, until_us),
            JoinPhase::Rested => (Stand::Rested, 0),
            JoinPhase::Ended => (Stand::Ended, 0),
        };
    }

    /// Whether the life holds `mark`.
    const fn marked(&self, mark: u8) -> bool {
        self.marks & mark != 0
    }

    /// Set `mark` where `on`, and clear it otherwise.
    fn mark(&mut self, mark: u8, on: bool) {
        if on {
            self.marks |= mark;
        } else {
            self.marks &= !mark;
        }
    }

    /// Clear `mark`: whether the life held it.
    fn take_mark(&mut self, mark: u8) -> bool {
        let held = self.marked(mark);
        self.mark(mark, false);
        held
    }

    /// A join is held in the group's row now: nothing of it read yet, and what it owes the group
    /// to ask, its members' keyexprs where `keyexpr_ask` and the tokens of the session's liveliness
    /// subscribers where `liveliness_ask`.
    fn seat(&mut self, keyexpr_ask: bool, liveliness_ask: bool) {
        self.waiting = None;
        self.mark(Self::RAN_ON | Self::END_READ, false);
        self.mark(Self::KEYEXPR_ASK_OWED, keyexpr_ask);
        #[cfg(feature = "liveliness")]
        self.mark(Self::LIVELINESS_ASK_OWED, liveliness_ask);
        #[cfg(not(feature = "liveliness"))]
        let _ = liveliness_ask;
    }

    /// Whether `read` brings the life something to move it apart from its time: its open, an end
    /// to read, a late answer of the stack's, or a first step the join's session went past.
    fn brings(&self, read: &JoinRead) -> bool {
        match self.phase() {
            JoinPhase::Idle => true,
            _ if read.ended => true,
            JoinPhase::Joined { .. } if read.ran_on && read.waiting.is_none() => true,
            _ => matches!(read.waiting, Some(GroupOpen::Joined | GroupOpen::Refused)),
        }
    }

    /// Move the life on `read` at `now_us`, its times `times`: what the engine does next.
    pub(super) fn look(&mut self, read: JoinRead, times: &JoinTimes, now_us: u64) -> JoinMove {
        let mut moved = JoinMove {
            step: JoinStep::Wake(None),
            give_up: false,
            stop: false,
            up: false,
        };
        moved.step = match self.phase() {
            JoinPhase::Idle => {
                #[cfg(feature = "group-join-retry")]
                {
                    self.pace = RetryPace::from(times.retry, times.pace, now_us);
                }
                self.ask(read, times, now_us)
            }
            JoinPhase::Asking => self.ask(read, times, now_us),
            // An end read at this look is no answer: the join is held to its deadline.
            JoinPhase::Asked { deadline_us } => match read.waiting.filter(|_| !read.ended) {
                Some(GroupOpen::Joined) => self.joined(deadline_us),
                Some(GroupOpen::Refused) => self.walk_on(times, now_us),
                _ if now_us >= deadline_us => {
                    moved.give_up = true;
                    self.walk_on(times, now_us)
                }
                _ => wake_by(deadline_us),
            },
            JoinPhase::Joined { deadline_us } => {
                if read.ended {
                    self.walk_on(times, now_us)
                } else if read.ran_on && read.waiting.is_none() {
                    self.set_phase(JoinPhase::Up);
                    self.mark(Self::JOINED_ONCE, true);
                    #[cfg(feature = "link-times")]
                    {
                        self.rounds = 0;
                    }
                    moved.up = true;
                    JoinStep::Wake(None)
                } else if now_us >= deadline_us {
                    moved.stop = true;
                    self.walk_on(times, now_us)
                } else {
                    wake_by(deadline_us)
                }
            }
            JoinPhase::Up if read.ended => self.lost(times, now_us),
            JoinPhase::Waiting { until_us } if now_us >= until_us => self.ask(read, times, now_us),
            JoinPhase::Waiting { until_us } => JoinStep::Wake(Some(until_us)),
            JoinPhase::Up | JoinPhase::Rested | JoinPhase::Ended => JoinStep::Wake(None),
        };
        moved
    }

    /// The join the life asks for, read off where the stack's answer stands for the join the row
    /// holds unbuilt: made, under way or refused. Where the row holds none, it is refused while
    /// the session of the join before runs or its end is unread, which holds the group's place,
    /// and otherwise asked of the engine once, and refused where the row holds none after it.
    fn ask(&mut self, read: JoinRead, times: &JoinTimes, now_us: u64) -> JoinStep {
        match read.waiting.or(read.finished.map(|_| GroupOpen::Refused)) {
            Some(GroupOpen::Joined) => {
                let deadline_us = self.deadline_from(times, now_us);
                self.joined(deadline_us)
            }
            Some(GroupOpen::UnderWay) => {
                let deadline_us = self.deadline_from(times, now_us);
                self.set_phase(JoinPhase::Asked { deadline_us });
                wake_by(deadline_us)
            }
            Some(GroupOpen::Refused) => self.walk_on(times, now_us),
            None if self.stand == Stand::Asking => self.walk_on(times, now_us),
            None => {
                self.set_phase(JoinPhase::Asking);
                JoinStep::Join
            }
        }
    }

    /// The join is made: its session's first step is waited for until `deadline_us`.
    fn joined(&mut self, deadline_us: u64) -> JoinStep {
        self.set_phase(JoinPhase::Joined { deadline_us });
        wake_by(deadline_us)
    }

    /// When a join asked at `now_us` and its session's first step are given up: by the reconnect
    /// attempt's bound for a join again after the group was up, where the session states one,
    /// else by the open's timeout, and by the bound the group's endpoint states over both.
    #[cfg(feature = "group-join-retry")]
    fn deadline_from(&self, times: &JoinTimes, now_us: u64) -> u64 {
        let bound_us = if self.marked(Self::JOINED_ONCE) && times.attempt_us != 0 {
            times.attempt_us
        } else {
            times.open_us
        };
        #[cfg(feature = "link-settings")]
        let bound_us = times.bound_us.unwrap_or(bound_us);
        now_us.saturating_add(bound_us)
    }

    /// A join and its session's first step are waited for with no deadline, as zenoh-pico's open
    /// of a group waits on its socket's join.
    #[cfg(not(feature = "group-join-retry"))]
    fn deadline_from(&self, _times: &JoinTimes, _now_us: u64) -> u64 {
        u64::MAX
    }

    /// The join came to nothing at `now_us`: before any join was up, joined again past the next
    /// wait of the retry while it lasts (`group-join-retry`), else the session goes on without the
    /// group where it rests unreached; a group that was up is joined again past the reopen wait;
    /// and the session ends where it joins nothing again.
    fn walk_on(&mut self, times: &JoinTimes, now_us: u64) -> JoinStep {
        let round = self.end_round(times);
        let joined_once = self.marked(Self::JOINED_ONCE);
        if !joined_once {
            #[cfg(feature = "group-join-retry")]
            if let Some(wait_us) = self
                .pace
                .next_wait_as(now_us, |wait_us| round.unwrap_or(wait_us))
            {
                return self.wait(now_us, wait_us);
            }
            if self.marked(Self::RESTS_UNREACHED) {
                self.set_phase(JoinPhase::Rested);
                return JoinStep::Rest;
            }
        }
        match times.redial_us {
            Some(us) if joined_once => self.wait(now_us, round.unwrap_or(us)),
            _ => {
                self.set_phase(JoinPhase::Ended);
                JoinStep::End
            }
        }
    }

    /// The join that was up ended at `now_us`: joined again past the reopen wait, or the session
    /// goes on without the group where it joins nothing again or the end warrants no join again.
    fn lost(&mut self, times: &JoinTimes, now_us: u64) -> JoinStep {
        match times.redial_us {
            Some(us) if !self.marked(Self::RESTS_LOST) => {
                let round = self.end_round(times);
                self.wait(now_us, round.unwrap_or(us))
            }
            _ => {
                self.set_phase(JoinPhase::Rested);
                JoinStep::Rest
            }
        }
    }

    /// Joined again `wait_us` after `now_us`.
    fn wait(&mut self, now_us: u64, wait_us: u64) -> JoinStep {
        let until_us = now_us.saturating_add(wait_us);
        self.set_phase(JoinPhase::Waiting { until_us });
        JoinStep::Wake(Some(until_us))
    }

    /// A round of joins ended with no join up: the wait after it the group's endpoint states, in
    /// microseconds, `None` where it states none and the session's own is waited.
    #[cfg(feature = "link-times")]
    fn end_round(&mut self, times: &JoinTimes) -> Option<u64> {
        let wait_us = times.stated.map(|rule| rule.round_wait_us(self.rounds));
        self.rounds = self.rounds.saturating_add(1);
        wait_us
    }

    /// A round of joins ended with no join up: the session's own wait follows it.
    #[cfg(not(feature = "link-times"))]
    fn end_round(&mut self, _times: &JoinTimes) -> Option<u64> {
        None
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
    /// ([`JoinFacts`]), not kept here.
    /// What the join has read and owes is the row's too, in its life (`JoinLife`), the one holder
    /// of the group's join state.
    slot: SlotRef<K, C, G, Abi>,
}

/// What a join of a group runs on, as its caller has it (`GroupFaces::join_group`): the open's join
/// the parameters the open read beside the group's plan (`GroupFaces::group_params`), and a join
/// again the parameters the join before it ran on, which the group's row keeps.
pub(super) enum JoinOf<'p> {
    /// The open's join, on the parameters it read.
    Open(&'p MulticastParams),
    /// A join again.
    Again,
}

/// A group's face: made over the column of its join, and each of its members' rows.
pub(super) trait GroupFaces<
    L: super::CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
>
{
    /// `peer`, a member of the group in row `row` of the config's groups as the group's face holds
    /// it among its peers, as its row: the member's transport and its one link, labelled by the
    /// config's group read by its row. The group's endpoint is named by that row, its locator this
    /// node's end of the member's link (the address the program's stack sends from is the stack's to
    /// know, as on the tokio engine's group over a program's stack); the kind of link its members
    /// are reached on is read off the endpoint the group's joins are opened from, and whether its
    /// transports are shared-memory ones off the config's group.
    #[cfg(feature = "connectivity")]
    fn member_row(&self, row: usize, peer: &wz_session_core::face_table::PeerFacts) -> FaceLinkRow;

    /// Join the group the config states in row `row` as the face `face` names, whose tables the
    /// registry holds at its place, where the read steps the group's session itself, each part
    /// written once, where it lies, by this one body: the stack joins the group; its transport, the
    /// transmit state over it, what the join is ([`JoinFacts`]) and the join's cells are placed in
    /// the group's row of the session's table of groups; the session's transport is written in the
    /// session's place there, unopened, which the row's read slot opens where it lies once the stack
    /// said whether it joined (`GroupPump::seat`), the slot given the row's pump `column` at the
    /// group's first join by the holder of the row's read slot; and the join is held in the group's
    /// row, in the place of the join before it, its socket's wait for room held at its place. `of` names the
    /// open's join with the parameters it read, or a join again with whether one before it was
    /// joined, which the join carries, run on that join's parameters; a join again owes the group the asks of the session's liveliness subscribers, as a new link is
    /// asked. Its first step is the read's, whose look tells the row's life a link that did not
    /// open (`Session::look`).
    ///
    /// [`OpenError::Group`](super::OpenError::Group) when the stack joins no such group;
    /// `OpenError::NoTask` when the group has no row, or its place still holds a session, which a
    /// join never writes over, and the stack is asked for nothing then; `OpenError::HeapRefused`
    /// when the heap refused the group's batch. A refused join holds nothing in the row: the join
    /// before stays.
    fn join_group(
        &mut self,
        face: HeldFace,
        row: usize,
        column: &mut GroupColumn<'_, super::SinkOf<L>, C, super::GroupOf<L>, Abi>,
        of: JoinOf<'_>,
    ) -> Result<(), super::OpenError>
    where
        C: Clone;

    /// The parameters every join of the config's group `row` runs on, read once at the session's
    /// open beside the group's `plan` (`Groups::plan_group`): the group's profile over the
    /// session's, and what its endpoint states apart from them (`link-settings`), as
    /// zenoh-pico's `_z_multicast_transport_create` reads its config once. A join again takes them
    /// from the join before it (`JoinOf::Again`). [`OpenError::Group`](super::OpenError::Group)
    /// naming the row for a member cap the member table cannot hold, before the stack is asked to
    /// join; `OpenError::NoTask` past the config's groups.
    fn group_params(
        &self,
        row: usize,
        plan: &GroupPlan,
    ) -> Result<MulticastParams, super::OpenError>;
}

impl<L: super::CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    GroupFaces<L, C, Abi> for super::EngineState<L, C, Abi>
{
    #[cfg(feature = "connectivity")]
    fn member_row(&self, row: usize, peer: &wz_session_core::face_table::PeerFacts) -> FaceLinkRow {
        let endpoint = super::groups_of(&self.faces)
            .plan(row)
            .map_or("", |plan| plan.locator().endpoint());
        let is_shm = self
            .engine
            .config
            .groups
            .get(row)
            .is_some_and(|group| group.is_shm);
        // The list's rows are fewer than the build's task cells; a row past a handle names no
        // endpoint, and reads as none.
        let group = EndpointId::new(u16::try_from(row).unwrap_or(u16::MAX));
        FaceLinkRow::of_group_peer(peer, group, member_link_kind(endpoint), is_shm)
    }

    fn join_group(
        &mut self,
        face: HeldFace,
        row: usize,
        column: &mut GroupColumn<'_, super::SinkOf<L>, C, super::GroupOf<L>, Abi>,
        of: JoinOf<'_>,
    ) -> Result<(), super::OpenError>
    where
        C: Clone,
    {
        use super::{EndpointAt, EndpointRefusal, OpenError, Refusal};
        // The group's row of the session's table of groups, made at the open for each group the
        // config states up to the build's task cells, which a join of the group again finds as the
        // join before left it; the config's one copy of the group, which no join copies; and the
        // plan the group's joins are opened from, read once at the open (`Groups::plan_group`).
        let (Some(slot), Some(group), Some(plan)) = (
            super::groups_of(&self.faces).slot(row),
            self.engine.config.groups.get(row),
            super::groups_of(&self.faces).plan(row),
        ) else {
            return Err(OpenError::NoTask(
                wz_runtime_core::error::SpawnRefusal::NoTaskCell,
            ));
        };
        // SAFETY: the place lies in the group's row, which outlives every join; a join is made
        // under the session's lock, given the row's column by the holder of the row's read slot,
        // the place's one holder, so no other reference to the place is live.
        if !unsafe { slot.place().as_ref() }.vacant(slot.row().cells()) {
            return Err(OpenError::NoTask(
                wz_runtime_core::error::SpawnRefusal::NoTaskCell,
            ));
        }
        let limits = *super::resolve_limits(&self.engine.config);
        // A join again is run on the parameters the join before it ran on, which its row keeps:
        // they are read once, at the open, as the group's plan is.
        let kept;
        let (params, again) = match of {
            JoinOf::Open(params) => (params, false),
            JoinOf::Again => {
                kept = slot.row().params().cloned().ok_or(OpenError::NoTask(
                    wz_runtime_core::error::SpawnRefusal::NoTaskCell,
                ))?;
                (&kept, true)
            }
        };
        // The origin the group's conduits start at, where its endpoint states it (`link-settings`).
        #[cfg(feature = "link-settings")]
        let initial_sn = plan.stated().initial_sn();
        let halves = self.engine.transport.open_group(plan).map_err(|why| {
            OpenError::Group(EndpointRefusal::new(
                EndpointAt::Group(row),
                Refusal::Link(why),
            ))
        })?;
        #[cfg(all(test, feature = "std"))]
        super::seams::group_join_answered(row);
        let declarations = group.declarations;
        // A member's query is held, and answered, under the group's own generation, as a link's
        // is under its; each join of the group is a generation of its own.
        #[cfg(feature = "queryable")]
        let generation = self.plane.next_generation();
        // A message the session puts on the group waits for room by running the session's tasks,
        // the group's among them, on the session's clock; where the read steps the group's session
        // itself, by the group's own write of its stage, on the same clock: the session's one pace.
        let at: core::ptr::NonNull<dyn Pace> = core::ptr::NonNull::from(&self.engine.group_pace);
        // SAFETY: the pace lies in the session's state, which does not move while the engine
        // stands, and every join, seat and driver that holds the handle is let go of before it
        // (`EngineHalf::group_pace`).
        let pace: PaceRef = unsafe { PlacedRef::of_place(at) };
        let transport = halves.transport;
        let receive = halves.receive;
        #[cfg(all(feature = "transport-stats", feature = "admin-space"))]
        let counted_at = transport.source_addr().zip(transport.group_addr());
        #[cfg(any(
            feature = "host-locators",
            all(feature = "admin-space", feature = "listen")
        ))]
        let listed_at = transport.group_addr();
        let room = transport.room_wait();
        let input = receive.input_wait();
        let awaited = awaited_input(&receive);
        let facts = JoinFacts {
            face,
            answering: Answering {
                row,
                told: declarations,
                form: DeclareForm::of(params.policy.declare_qos_ext()),
            },
            #[cfg(feature = "queryable")]
            generation,
            awaited,
            input,
            #[cfg(any(
                feature = "host-locators",
                all(feature = "admin-space", feature = "listen")
            ))]
            listed_at,
            #[cfg(feature = "link-times")]
            keep_alives: plan.stated().group_keep_alive(),
            #[cfg(feature = "transport-shm")]
            shm: self.engine.group_shm(row).is_some(),
        };
        // The link lies in the group's row, opened by the session as its link and closed by the face
        // once the session's end was read, and the driver the group's sends leave by sends on it
        // while it is open. The stage's frames are cut to the transport's datagram, as the tokio
        // engine's group pipeline frames to its link's budget, and the replies it admits are
        // bounded by the session's limits. The receive half is the session's alone: a receive then
        // holds nothing a send, the session's own reply among them, reaches.
        // SAFETY: the row lies in the session's table of groups, where the open made it, until the
        // session's state goes, after every holder of a handle of the join (the read slot, the
        // task); a group is joined under the session's lock with no step of it under way, so no
        // reference made through a handle of the join before is live.
        let link = unsafe {
            slot.row().place(
                transport,
                facts,
                // A kept datagram is the session's to have only by its policy: off, as zenoh-pico's
                // group send, a send waits on the socket.
                |link| {
                    let ready = ReadyDriver::over(
                        link,
                        params,
                        params.policy.multicast_send_hold(),
                        |sender| DriverPace {
                            pace,
                            room,
                            link: sender,
                        },
                    );
                    // The group's fragments are paced as the session's are, by its limits.
                    #[cfg(feature = "fragment-pacing")]
                    let ready = ready.map(|ready| {
                        if params.policy.datagram_fragment_pacing() {
                            ready.paced(wz_session_core::fragment_pacing::FragmentPacer::of_limits(
                                &limits,
                            ))
                        } else {
                            ready
                        }
                    });
                    ready
                },
                |held| {
                    let core = held.placed(params, &limits);
                    // Its conduits start where its endpoint states, before its first Join
                    // (`link-settings`).
                    #[cfg(feature = "link-settings")]
                    if let Some(origin) = initial_sn {
                        core.start_at(origin);
                    }
                    core
                },
            )
        }
        .ok_or(OpenError::HeapRefused)?;
        // The group as the session's rules judge this join, where the session governs its groups:
        // its subject is read off the transport the row now holds, once for the join.
        #[cfg(feature = "access-acl-multicast")]
        if self.engine.policy.govern_multicast() {
            slot.row().cells().govern(
                &link,
                plan.locator(),
                wz_session_core::link::InterfaceBounds::of(&self.engine.config.process_rows),
                self.engine.config.link_traffic_policy(),
            );
        }
        // The group is a transport of the session's registry where its admin space reads one,
        // labelled by the addresses its datagrams go to and leave from.
        #[cfg(all(feature = "transport-stats", feature = "admin-space"))]
        if let (Some(_), Some((source, group))) = (&self.engine.face_stats, counted_at) {
            slot.row().core().stats().count_into(
                wz_session_core::multicast_stats::GroupPartitions::new(
                    &alloc::format!("udp/{source}"),
                    &alloc::format!("udp/{group}"),
                ),
            );
        }
        // A read that hands each record out as it is read needs no room for it: no input gate.
        // SAFETY: as the look at the place above, no other reference to it live.
        unsafe { slot.place().as_mut() }.join(GroupSide::new(link, receive));
        // The row's read slot is given the group at its first join and keeps it: a join again is
        // found in the group's row, and its session opened there once the stack said whether it
        // joined (`GroupPump::seat`).
        if !*column.written {
            // The deploy's domain of the bound starts at one.
            let most = core::num::NonZeroUsize::new(limits.group_reads_per_move())
                .unwrap_or(core::num::NonZeroUsize::MIN);
            // SAFETY: the plane is read by the group's session in its row of the read slots'
            // table, which the session's close leaves (`Session::leave_group_rows`), a read that
            // holds the row leaves once it finds the session closed, and the engine's drop lets go
            // of first (`DirectFace::let_go_owned`), before the session's state, which owns the
            // plane, is dropped.
            #[cfg(feature = "queryable")]
            let plane = unsafe { self.plane.share() };
            let part = GroupRowPart::new(
                self.engine.local.runtime().clone(),
                self.engine.session_time.clone(),
                column.row_due,
                slot,
                most,
                #[cfg(feature = "queryable")]
                plane,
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
        // The join's state is its row's life's: nothing of the join read yet, and the asks it owes,
        // the members' keyexprs where the group is told them and, a join again, the tokens of the
        // liveliness subscribers alone.
        let life = &slot.slot().life;
        let mut seated = life.get();
        seated.seat(declarations.declares_keyexprs(), again);
        life.set(seated);
        // Written in the row whole, with no copy of the join in a frame on its way there.
        super::groups_of_mut(&mut self.faces).hold(row, GroupFace { slot });
        Ok(())
    }

    fn group_params(
        &self,
        row: usize,
        plan: &GroupPlan,
    ) -> Result<MulticastParams, super::OpenError> {
        use super::{EndpointAt, EndpointRefusal, OpenError, Refusal};
        let Some(group) = self.engine.config.groups.get(row) else {
            return Err(OpenError::NoTask(
                wz_runtime_core::error::SpawnRefusal::NoTaskCell,
            ));
        };
        let params = group.profile.params(
            self.engine.config.whatami,
            self.engine.transport.wire_zid,
            self.engine.config.tx_queue,
            self.engine.config.link_rx,
            self.engine.policy,
            *super::resolve_limits(&self.engine.config),
        );
        // The width, batch, lease and beacon interval the group's Join states and the members the
        // session holds on it, where its endpoint states them apart from the group's profile
        // (`link-settings`). The open judged the batch and the member cap at most the profile's.
        #[cfg(feature = "link-settings")]
        let stated = plan.stated();
        #[cfg(not(feature = "link-settings"))]
        let _ = plan;
        #[cfg(feature = "link-settings")]
        let params = MulticastParams {
            seq_num_res: stated
                .sn_resolution()
                .map_or(params.seq_num_res, |width| width as u8),
            batch_size: stated.batch(params.batch_size),
            lease_ms: stated.lease(params.lease_ms),
            join_interval_ms: stated.join_interval_ms().unwrap_or(params.join_interval_ms),
            max_sessions: stated.max_members().or(params.max_sessions),
            #[cfg(feature = "link-times")]
            tx_queue: wz_session_core::session_init_params::TxQueueConf {
                // A group's link is ended by no lease of its own, which bounds no wait.
                wait_before_close_us: stated
                    .send_wait_us(u64::MAX)
                    .unwrap_or(params.tx_queue.wait_before_close_us),
                ..params.tx_queue
            },
            ..params
        };
        // A cap the member table cannot hold is refused by its name before the stack is asked to
        // join, as the table built from the same config would refuse to bring the group up.
        MulticastConfig::of_group(&params, true)
            .cap_fits::<crate::PeerGrowth>(GROUP_MEMBERS)
            .map_err(|_| {
                OpenError::Group(EndpointRefusal::new(
                    EndpointAt::Group(row),
                    Refusal::GroupCapBeyondTable,
                ))
            })?;
        Ok(params)
    }
}

impl<
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupFace<K, C, G, Abi>
{
    /// Whether this join waits with `pace`, the session's one pace: read where the engine's reader
    /// of it is compiled (`Session::groups_wait_with_the_sessions_pace`).
    #[cfg(all(test, feature = "std", feature = "app-transport", feature = "threads"))]
    pub(super) fn waits_with(&self, pace: &dyn Pace) -> bool {
        core::ptr::addr_eq(&*self.core().driver().pace().pace, pace)
    }

    /// The cells of this join, which the group's row holds: its session's and the face's own.
    fn cells(&self) -> &RowCells {
        self.slot.row().cells()
    }

    /// What this join is, where the group's row holds it.
    fn facts(&self) -> &JoinFacts {
        self.slot.row().facts()
    }

    /// The transmit state of this join, where the group's row holds it: what it counts and tells
    /// of itself is read with no hold of the row's send place, which is the one reach of its sends.
    fn core(&self) -> &GroupCore<K, C, G> {
        self.slot.row().core()
    }

    /// Hand `tell` the group's send part by a try of its row's send place under `key`, and end
    /// the send as every holder of the place ends one (`GroupTx::left`): what an operation that
    /// writes no plan tells the group through (`super::through_group`). Nothing while another
    /// holder has the place, or the place holds no group's.
    pub(super) fn tell_now(&self, key: PlaceKey<'_>, tell: impl FnOnce(&dyn GroupPush)) {
        let Some(row) = self.slot.row_place() else {
            return;
        };
        let mut tell = Some(tell);
        row.try_tx(
            key,
            LendTx::new(&mut |group| {
                if let Some(tell) = tell.take() {
                    #[cfg(all(test, feature = "app-transport", feature = "threads"))]
                    group.count_told();
                    tell(group);
                    group.left();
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

    /// How many messages of `priority` the session put on the group were dropped for want of room.
    /// Read only by `Session::group_congestion_drops`, and compiled where it is.
    #[cfg(all(test, feature = "std", feature = "app-transport"))]
    pub(super) fn congestion_drops(&self, priority: Priority) -> u32 {
        self.counts().drops(priority)
    }

    /// How many replies the group dropped, for want of a slot or of room, or of a place in its
    /// row. Read only by `Session::group_reply_drops`, and compiled where it is.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "threads",
        feature = "multicast-send-hold",
        feature = "tx-fragment-credit",
        feature = "query",
        feature = "queryable"
    ))]
    pub(super) fn reply_drops(&self) -> u32 {
        self.counts().dropped()
    }

    /// What the group's transmit state counts and tells of itself, read with no hold of the row's
    /// send place.
    fn counts(&self) -> &GroupTxCounts<super::LinkRuntime<C, K>> {
        self.core().counts()
    }

    /// The data messages the group's link lost in this join's life after a frame had taken them
    /// (`GroupTxCounts::framed_data_lost_this_life`).
    #[cfg(feature = "link-loss-detail")]
    pub(super) fn framed_data_lost_this_life(&self) -> u64 {
        u64::from(self.counts().framed_data_lost_this_life())
    }

    /// The messages the group's link lost in this join's life
    /// (`GroupTxCounts::messages_lost_this_life`), which each member of the group reports as its
    /// link's.
    #[cfg(feature = "link-facts")]
    pub(super) fn messages_lost_this_life(&self) -> u64 {
        u64::from(self.counts().messages_lost_this_life())
    }

    /// How many messages the group dropped before they reached its socket (`transport-stats`):
    /// the session's own, of every priority, that found no room within their wait, and the replies
    /// past the reply limit or the socket's room (`GroupTxCore::drops_total`), as the tokio
    /// engine's group counts every message it drops, a reply among them, as the transport's. A
    /// frame its driver dropped once numbered is in [`Self::stats_report`] already. A test reads it
    /// where its tests of a refused answer run, to tell an answer owed from one dropped.
    #[cfg(any(
        feature = "transport-stats",
        all(
            test,
            feature = "std",
            feature = "app-transport",
            feature = "threads",
            feature = "multicast-send-hold"
        )
    ))]
    pub(super) fn drops_total(&self) -> u32 {
        self.counts().drops_total()
    }

    /// The send part of the group's row (`GroupTx`), `wake` what it leaves the row due by: it
    /// reaches the group's transmit state, transport and cells where the row holds them, whichever
    /// join that is, so the part placed at the group's first seated join serves every join after it.
    pub(super) fn send_part(&self, wake: super::direct::RowWake) -> GroupTx<K, C, G> {
        GroupTx {
            // SAFETY: the row lies in the session's table of groups, where the open made it, and
            // does not move until the session's state goes, after the face table's rows, whose send
            // places hold the part; it is written through shared references alone
            // (`GroupRow::place`).
            row: unsafe { InRow::at(core::ptr::NonNull::from(self.slot.row())) },
            wake,
        }
    }

    /// Name the send place of the group's row in the face table, `row`, which the group's sends
    /// are written through: by the read's turn that seats a join of the group, under the session's
    /// lock (`Session::group_after`). The row stands until the engine's drop.
    pub(super) fn seat_row(&self, row: &(dyn GroupRowPlace<K, C, G> + 'static)) {
        self.slot
            .slot()
            .row_place
            .set(Some(core::ptr::NonNull::from(row)));
    }

    /// What the group's session counted (`transport-stats`): the bytes and transport messages of
    /// the datagrams it sent and received, and the network messages read out of those received.
    #[cfg(feature = "transport-stats")]
    pub(super) fn stats_report(&self) -> wz_session_core::stats::TransportStatsReport {
        self.core().stats().report()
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
        self.core().stats().partitions()
    }

    /// What this join of the group received, spaced (`resource-snapshot`): cumulative, and
    /// nothing once its end was read, when the session retired it (`Self::ended_reading`).
    #[cfg(feature = "resource-snapshot")]
    pub(super) fn message_reading(
        &self,
    ) -> wz_session_core::resource_snapshot::BuildMessageReading {
        if self.finished().is_none() {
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
        if self.finished().is_none() {
            return wz_runtime_coop::faces::LinkTotals::default();
        }
        self.ended_totals()
    }

    /// What this join of the group counted, whatever its state: its transport counters with the
    /// messages its queue dropped charged to the transport's dropped, as the session's transport
    /// counters charge them (`Session::transport_stats`), and the messages its link lost in the
    /// join's life. A group's link writes through no transmit half of the session's links, so it
    /// counts no frame lost. Read as its end is read, for the session to retire, before a join of
    /// the group again places fresh counters in the group's row.
    #[cfg(feature = "session-counts")]
    pub(super) fn ended_totals(&self) -> wz_runtime_coop::faces::LinkTotals {
        let mut stats = self.stats_report();
        stats.tx.n_dropped = stats
            .tx
            .n_dropped
            .saturating_add(usize::try_from(self.drops_total()).unwrap_or(usize::MAX));
        wz_runtime_coop::faces::LinkTotals {
            lost_frames: 0,
            lost_messages: u64::from(self.counts().messages_lost_this_life()),
            stats,
        }
    }

    /// Whether a Final left in its query's row is still this join's to send:
    /// its query came in under this join's generation, and the join's session has not ended
    /// (`Self::answers_as`).
    #[cfg(wz_owes_answers)]
    pub(super) fn answers_unsent(
        &self,
        unsent: &wz_session_core::query_plane::UnsentFinal,
    ) -> bool {
        unsent.is_of(self.facts().generation) && !self.has_ended()
    }

    /// Whether a query that came in under `generation` came on this group, whose session has
    /// not ended: where its answer goes (`queryable`).
    #[cfg(feature = "queryable")]
    pub(super) fn answers_as(&self, generation: u64) -> bool {
        self.facts().generation == generation && !self.has_ended()
    }

    /// How many members the group holds now, each of which owes a get asked of the group one
    /// Final, as the tokio engine's group counts them (`query`).
    #[cfg(feature = "query")]
    pub(super) fn member_count(&self) -> u32 {
        if self.has_ended() {
            return 0;
        }
        let members = self.table().map_or(0, MemberTable::active_peers);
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

    /// Whether a member of the group now is the node `node` names, by the id its JOIN gave: a get
    /// addressed to that node that no link reaches is asked of such a group alone, and a write so
    /// addressed is sent on one such group.
    // One body for its two callers, a get's Finals and a write's fallback to the groups.
    #[cfg(any(feature = "query", feature = "publish-fallback"))]
    #[inline(never)]
    pub(super) fn holds_member(&self, node: &wz_session_core::session_zid::SessionZid) -> bool {
        let Some(table) = self.table().filter(|_| !self.has_ended()) else {
            return false;
        };
        // By row, as a report walks the members: one loop, with no iterator of the table's shape.
        (0..)
            .map_while(|row| table.member_zid_at(row))
            .flatten()
            .any(|member| {
                wz_session_core::peer_target::names_node(node.as_slice(), member.as_slice())
            })
    }

    /// Ask the group the query `rid` on `keyexpr`, named to the peers as `wire`, asking what
    /// `query` states. The key is named as a put on the group names it: by the declaration the
    /// group was told when it is told the session's keyexprs, and in full otherwise
    /// (`GroupDeclarations::names`). Written straight into the group's stage by the writer a link's
    /// query is written by, and sent reliably on the group, as zenoh-pico sends one on its
    /// multicast transport, its timestamp stack included. One asked from inside another push's wait is kept by the
    /// stage and framed after it. `false` when nothing was queued: the key names none, or the
    /// query cannot be written. A query whose value lies in the buffer of shared memory `shm` is
    /// sent, on a group of shared memory, with the buffer's descriptor for its value
    /// (`Self::ask_shm`).
    #[cfg(feature = "query")]
    pub(super) fn ask<P: GroupPush + ?Sized>(
        &self,
        push: &P,
        rid: RequestId,
        keyexpr: &str,
        wire: &WireKey,
        query: QueryParts<'_>,
        #[cfg(feature = "transport-shm")] shm: super::InShm<'_>,
    ) -> bool {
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
                EgressVerdict::Refuse => return false,
                #[cfg(feature = "access-qos-overwrite")]
                EgressVerdict::AdmitWith(qos) => QueryParts { qos, ..query },
                _ => query,
            }
        };
        let key = self.declarations().names(keyexpr, wire.names_in(keyexpr));
        let Some(key) = wz_session_core::wire_key::WireKey::from_parts(key.mapping_id, key.suffix)
        else {
            return false;
        };
        let parts = GetParts { rid, key, query };
        #[cfg(feature = "transport-shm")]
        if let Some(buffer) = shm.filter(|_| push.is_shm()) {
            return Self::ask_shm(push, parts, self.core().query_form(), buffer);
        }
        let writer = RequestWriter::new(parts, self.core().query_form());
        multicast_tx_request(&writer, query.qos, |message| push.push(message)).is_some()
    }

    /// [`Self::ask`] of a query whose value lies in `buffer`, on a group of shared memory: its
    /// value is the buffer's descriptor, which reaches every member, as upstream's multicast
    /// transport maps a Query's value as it maps a Push's payload
    /// (`io/zenoh-transport/src/common/shm/interop.rs` @ `impl MapShm for Query {`;
    /// `GroupTx::publish_shm`). The reference the descriptor carries is the members' once the
    /// group took the request, and given back otherwise.
    #[cfg(all(feature = "query", feature = "transport-shm"))]
    fn ask_shm<P: GroupPush + ?Sized>(
        push: &P,
        parts: GetParts<'_>,
        form: wz_session_core::policy::QueryForm,
        buffer: &wz_session_core::extshm::ShmSendHandle,
    ) -> bool {
        let Ok((request, reservation)) = super::shm_request(parts, form, buffer) else {
            return false;
        };
        let send = OwnedSend::new(
            wz_session_core::network_message::NetworkMessage::Request(alloc::boxed::Box::new(
                request,
            )),
            true,
            parts.query.qos.priority(),
        );
        match with_send(&send, push.declare_form(), |message| push.push(&message)) {
            Some(PushOutcome::Pushed | PushOutcome::Lost) => {
                reservation.commit();
                true
            }
            Some(PushOutcome::Congested | PushOutcome::ChainExpired | PushOutcome::Held) => true,
            Some(PushOutcome::Refused(_)) | None => false,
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

    /// The config's row the group is stated in: a group is found by its face's place, and named
    /// by this row where it is refused.
    pub(super) fn row(&self) -> usize {
        self.facts().answering.row
    }

    /// What the session tells the group of its declarations, as the config's group states it.
    pub(super) fn declarations(&self) -> GroupDeclarations {
        self.facts().answering.told
    }

    /// Whether the group's session has ended: it left the group, lost its link, or could not
    /// open it.
    pub(super) fn has_ended(&self) -> bool {
        self.finished().unwrap_or(true)
    }

    /// Whether the group's session finished, while its end is still to be read: `None` once it
    /// was.
    fn finished(&self) -> Option<bool> {
        (!self.life().get().marked(JoinLife::END_READ)).then(|| self.cells().end_written())
    }

    /// How the group's session ended, read once: `None` while it runs, and after it was read.
    /// The members it held go with it, and its transport is closed: what the transport holds of
    /// the stack's goes back before the group is joined again, which takes the same again.
    pub(super) fn take_outcome(&mut self) -> Option<MulticastOutcome> {
        if !self.finished()? {
            return None;
        }
        self.with_life(|life| life.mark(JoinLife::END_READ, true));
        self.cells().take_end()
    }

    /// Where the join the group row's pump column holds unbuilt stands, as its receive said when
    /// last read; joined once its session was built.
    fn seat_opening(&self) -> GroupOpen {
        self.life().get().waiting.unwrap_or(GroupOpen::Joined)
    }

    /// Note where the join the group row's pump column holds unbuilt stands (`GroupPump::waiting`),
    /// read by the holder of that column: `None` where it holds none.
    pub(super) fn note_waiting(&mut self, waiting: Option<GroupOpen>) {
        self.with_life(|life| life.waiting = waiting);
    }

    /// Note what a look at the group's row read of its pump column before its life is brought
    /// anything: where the join the column holds unbuilt stands (`waiting`, as
    /// [`Self::note_waiting`]), and whether the look follows a step of the session that ran on
    /// (`ran_on`).
    pub(super) fn note_look(&mut self, waiting: Option<GroupOpen>, ran_on: bool) {
        self.with_life(|life| {
            life.waiting = waiting;
            life.mark(JoinLife::RAN_ON, ran_on);
        });
    }

    /// The life of the group's joins, kept in the group's row across them.
    fn life(&self) -> &Cell<JoinLife> {
        &self.slot.slot().life
    }

    /// `change` made to the group's life, and what it returns.
    fn with_life<R>(&self, change: impl FnOnce(&mut JoinLife) -> R) -> R {
        let mut life = self.life().get();
        let answer = change(&mut life);
        self.life().set(life);
        answer
    }

    /// What a look at the group's row reads of the group for its life: as the look noted it
    /// ([`Self::note_look`]) and as the join stands now. The end and the step that ran on are read
    /// by a look before it reads the end; a life not opened reads neither.
    pub(super) fn join_read(&self) -> JoinRead {
        let finished = self.finished();
        let life = self.life().get();
        let opened = life.phase() != JoinPhase::Idle;
        JoinRead {
            waiting: life.waiting,
            finished,
            ended: opened && finished == Some(true),
            ran_on: life.marked(JoinLife::RAN_ON) && finished == Some(false),
        }
    }

    /// Whether `read`, what the look read of the group ([`Self::join_read`]), brings its life
    /// something to move it apart from its time.
    pub(super) fn brings(&self, read: &JoinRead) -> bool {
        self.life().get().brings(read)
    }

    /// Move the group's life on `read` at `now_us`, its times `times` ([`JoinLife::look`]).
    pub(super) fn look_life(&self, read: JoinRead, times: &JoinTimes, now_us: u64) -> JoinMove {
        self.with_life(|life| life.look(read, times, now_us))
    }

    /// Where the group's join stands in the group's life.
    pub(super) fn join_phase(&self) -> JoinPhase {
        self.life().get().phase()
    }

    /// Have the session go on without the group where `rests`, or end with it otherwise, should
    /// no join of it come up by the end of the retry.
    pub(super) fn rest_when_unreached(&self, rests: bool) {
        self.with_life(|life| life.mark(JoinLife::RESTS_UNREACHED, rests));
    }

    /// The end of the join that is up warrants no join again: the session goes on without the
    /// group once the end is told to its life. Nothing for a join that was not up, which already
    /// ended as a refusal.
    pub(super) fn rest_when_lost(&self) {
        self.with_life(|life| {
            if life.stand == Stand::Up {
                life.mark(JoinLife::RESTS_LOST, true);
            }
        });
    }

    /// Give up the join the stack did not answer by the deadline of the group's life
    /// (`GroupPump::give_up`): no answer and no end of it is read.
    pub(super) fn give_up(&mut self) {
        self.with_life(|life| {
            life.waiting = None;
            life.mark(JoinLife::END_READ, true);
        });
    }

    /// Whether a join of the group was up.
    pub(super) fn was_joined(&self) -> bool {
        self.life().get().marked(JoinLife::JOINED_ONCE)
    }

    /// Whether the session passed the group over: its life at rest, it is joined again no more and
    /// holds no transport.
    pub(super) fn passed_over(&self) -> bool {
        self.join_phase() == JoinPhase::Rested
    }

    /// The group's address and the port its socket was bound on, where its stack named them.
    #[cfg(any(
        feature = "host-locators",
        all(feature = "admin-space", feature = "listen")
    ))]
    pub(super) fn listed_at(&self) -> Option<SocketAddr> {
        self.facts().listed_at
    }

    /// Whether the group is joined (`GroupRecord::joined`): its stack said it joined, and the
    /// session did not pass it over. A group whose session ended on its own counts until it is
    /// joined again, as the open holds its row from the open to the close.
    pub(super) fn joined(&self) -> bool {
        if !self.was_joined() || self.seat_opening() != GroupOpen::Joined {
            return false;
        }
        !self.passed_over()
    }

    /// Whether the group still stands for the session: joined, under way, or to be joined again,
    /// as long as the session did not pass it over, which it does once the group's life rests.
    pub(super) fn stands(&self) -> bool {
        !self.passed_over()
    }

    /// Whether the group's socket may hold a datagram not yet read, since this was last asked:
    /// the read's last step of it read to its bound.
    pub(super) fn took_input(&self) -> bool {
        self.cells().took.replace(false)
    }

    /// Whether the group's socket may hold a datagram not yet read, the mark `took_input` reads,
    /// left as it is.
    pub(super) fn holds_input(&self) -> bool {
        self.cells().took.get()
    }

    /// What a read waits on for the group socket's next datagram, while the group's session runs
    /// and its stack gives one.
    pub(super) fn input(&self) -> Option<LinkWait> {
        if self.has_ended() {
            return None;
        }
        self.facts().input.map(LinkWait::input)
    }

    /// Whether a read may wait in the group's receive itself for what it would wait on as `wait`
    /// (`GroupPump::await_input`): the session runs, and `wait` is its receive half's own input,
    /// on a half whose receive waits.
    #[cfg(feature = "multicast-beside-unicast")]
    pub(super) fn awaits(&self, wait: &LinkWait) -> bool {
        !self.has_ended()
            && self
                .facts()
                .awaited
                .is_some_and(|on| LinkWait::input(on) == *wait)
    }

    /// Whether a read of a session whose transport is this group may wait in the group's receive
    /// itself (`GroupPump::await_input`): the session runs, on a half whose receive waits.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    pub(super) fn awaits_receive(&self) -> bool {
        !self.has_ended() && self.facts().awaited.is_some()
    }

    /// Whether the group's session runs over a stack that gives no wait for its input, so that it
    /// is looked at on its tick.
    pub(super) fn unwaited(&self) -> bool {
        !self.has_ended() && self.facts().input.is_none()
    }

    /// Whether the group's session ended with its end not read yet: what a look at the group's row
    /// whose pump holds no session makes it due at once for (`Session::group_after`), the look
    /// reading that end.
    pub(super) fn end_unread(&self) -> bool {
        self.finished() == Some(true)
    }

    /// Ask the group's session to stop: at its next step it tells the group it leaves and lets
    /// the group's link go.
    pub(super) fn stop(&self) {
        self.cells().stop.set(true);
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

    /// How many rows the group's member table has, held or free; none before a session built it.
    pub(super) fn member_rows(&self) -> usize {
        self.table().map_or(0, MemberTable::rows)
    }

    /// The member that stands at row `row` of the group's member table.
    pub(super) fn member(&self, row: usize) -> Option<wz_session_core::face_table::PeerFacts> {
        let member = self.table()?.member_at(row)?;
        let zid = wz_session_core::session_zid::SessionZid::new(member.peer.as_slice()).ok()?;
        Some(wz_session_core::face_table::PeerFacts {
            zid,
            addr: member.locator,
            whatami: member.whatami,
        })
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

    /// Tell the group `change` in its own words ([`tell_group`]), through `push`, as its
    /// declarations say. A group whose session ended is told nothing.
    pub(super) fn tell(&self, push: &dyn GroupPush, change: &Delta<'_>) {
        if !self.has_ended() {
            tell_group(self.declarations(), push, change);
        }
    }

    /// Whether this join is still to ask the group for its members' keyexprs, which it is once,
    /// when it comes up, when the group is told the session's keyexprs; the look answers it. Owed
    /// until the join's first JOIN has left (`GroupTxCore::announced`): before it, the link may
    /// not be open yet, and every member drops a frame of a session whose JOIN it has not heard,
    /// so an ask made then would be spent and reach no one.
    pub(super) fn owes_keyexpr_ask(&self) -> bool {
        self.counts().announced()
            && self.with_life(|life| life.take_mark(JoinLife::KEYEXPR_ASK_OWED))
            && !self.has_ended()
    }

    /// Whether the join owed the group the asks of the session's liveliness subscribers, which
    /// the caller now asks: owed no more.
    #[cfg(feature = "liveliness")]
    pub(super) fn take_liveliness_ask(&self) -> bool {
        self.with_life(|life| life.take_mark(JoinLife::LIVELINESS_ASK_OWED))
    }

    /// Whether the join owes the group an ask the read's turn makes through the row's send place:
    /// its members' keyexprs once its first JOIN has left, or the tokens of the session's
    /// liveliness subscribers. Read under the session's lock, owing nothing it reads.
    pub(super) fn owes_asks(&self) -> bool {
        let life = self.life().get();
        #[cfg(feature = "liveliness")]
        if life.marked(JoinLife::LIVELINESS_ASK_OWED) {
            return true;
        }
        life.marked(JoinLife::KEYEXPR_ASK_OWED) && self.counts().announced() && !self.has_ended()
    }

    /// Ask the group for its members' keyexprs, the ones held now, by `interest_id`, as
    /// zenoh-pico asks when it opens its multicast transport
    /// (`vendor/zenoh-pico/src/session/interest.c` @
    /// `z_result_t _z_interest_pull_resource_from_peers(_z_session_t *zn) {`).
    pub(super) fn ask_keyexprs<P: GroupPush + ?Sized>(&self, push: &P, interest_id: u64) {
        if let Ok(interest) = interest_exact(
            interest_id,
            InterestKinds::KEYEXPRS,
            /*current=*/ true,
            /*future=*/ false,
            None,
        ) {
            multicast_tx_interest(&interest, |message| push.push(message));
        }
    }
}

/// The send part of a group's row (`direct::RowTx`): a handle on the group's row of the table of
/// groups, which lies there for the session's life, where the current join's transmit state, the
/// send half of its transport, its cells and what the session tells the group of its declarations
/// (which a put's key is named by) are reached where they lie ([`GroupRow`]). So the part placed
/// at the group's first seated join sends on every join after it, and no join makes another
/// (`GroupFace::send_part`). The read steps each group's session itself: the row's send place owns
/// the part and is the one reach of the transmit state, so one thread at a time reaches that
/// state, with no other lock.
pub(super) struct GroupTx<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    row: InRow<GroupRow<K, C, G>>,
    /// What the part holds of its row to leave the row due where a send through it leaves the
    /// group work (`Self::left`), as a link's parts are lent their row's due word, the rows' bound
    /// and the reader's waker as they are placed.
    wake: super::direct::RowWake,
}

impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> GroupTx<K, C, G> {
    /// The transmit state of the row's current join.
    fn stage(&self) -> &GroupCore<K, C, G> {
        self.row.core()
    }

    /// The cells of the row's current join, where a JOIN the socket had no room for is asked of
    /// the session's next step (`Self::join_or_owe`).
    fn cells(&self) -> &RowCells {
        self.row.cells()
    }

    /// What the row's current join is.
    fn facts(&self) -> &JoinFacts {
        self.row.facts()
    }

    /// What the session tells the group of its declarations.
    fn declarations(&self) -> GroupDeclarations {
        self.facts().answering.told
    }
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupTx<K, C, G> {
    /// The send half of the row's current transport, which the row's send place owns where the
    /// read steps each group's session itself: let go of under that place as the session's end is
    /// read (`Self::close_link`).
    fn link(&self) -> FaceLink<G> {
        self.row.link()
    }

    /// Whether the group's driver holds a frame its socket refused, which the group's next step
    /// offers again: what makes the group due on its tick (`GroupPump::due_us`).
    pub(super) fn holds_frame(&self) -> bool {
        self.stage().holds()
    }

    /// End a send through the part, made with the row's send place held: where the group's driver
    /// holds a frame its socket refused, the row is due at once and the session's reader woken
    /// (`direct::RowWake::arm`), so the read offers the frame again on the group's tick rather
    /// than at its next beacon. Every holder of the place that sends through the part ends its
    /// send with this, as a link's holder tells what its writes left (`FaceSite::tell_written`).
    #[inline]
    pub(super) fn left(&self) {
        if self.holds_frame() {
            self.arm_row();
        }
    }

    /// Send the group its JOIN now (`Self::join_or_owe`) where no step of the group is under
    /// way: one the socket had no room for leaves the row due at once, as a frame held does
    /// (`Self::left`), so the session's next step sends it.
    pub(super) fn join_now(&self) {
        if self.join_or_owe() {
            self.left();
        } else {
            self.arm_row();
        }
    }

    /// The row due at once and the session's reader woken, once the part was placed.
    fn arm_row(&self) {
        self.wake.arm();
    }

    /// Whether a message sent through the part leaves its frame open for the messages after it,
    /// as the group's `group-tx-coalesce` on asks: where the session's next step
    /// owes the group a frame left open already, or a read of the session waits on its wake, which
    /// the frame left open rings (`direct::RowWake`), so the frame leaves at that read's next
    /// step. With no such read (none runs, or it waits in the group's receive, which the wake does
    /// not end) each message leaves as it is sent, as with the policy off.
    #[cfg(wz_tx_coalesce)]
    fn coalesces(&self) -> bool {
        self.stage().params().policy.group_tx_coalesce()
            && (self.cells().owes_drive() || self.wake.reader_waits())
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
    /// number of its channel as it is pushed onto the group's stage, and written by this call.
    /// Where the read steps the group's session, a group whose link is not open (a join not yet
    /// seated, a session that ended) is sent nothing. A group whose link was lost, before the put
    /// or by its send, answers so (`FanoutError::LinkLost`), as zenoh-pico's put answers a send its
    /// link failed (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `static z_result_t _z_transport_tx_flush_buffer(`); one not seated yet lost nothing. The
    /// group took the put where its link was open, still is and the send did not fail. The send is
    /// then ended as every holder of the row's place ends one (`Self::left`).
    // Out of line: inlined in the walk of the faces, the put's bytes would be counted by a writer of
    // their own.
    #[inline(never)]
    pub(super) fn publish(&self, put: &GroupPut<'_>) -> GroupsSent {
        let link = self.link();
        let sent = if link.is_open() {
            let sent = self.write_put(put);
            GroupsSent::row(sent, sent.is_ok())
        } else {
            GroupsSent::NONE
        };
        self.left();
        // Read once behind the send, which answers for the loss before it and by it alike.
        if link.lost() {
            GroupsSent::row(Err(FanoutError::LinkLost), false)
        } else {
            sent
        }
    }

    /// Write `put` on the group's open link ([`Self::publish`]).
    #[inline]
    fn write_put(&self, put: &GroupPut<'_>) -> Result<usize, FanoutError> {
        // A put the egress rules of a governed group refuse is not written, and answers as one
        // that was, as a link's refused put does; one they give a QoS of its own leaves with it.
        #[cfg(feature = "access-acl-multicast")]
        let verdict = self.egress(
            &JudgedFacts::of_sent(
                JudgedKind::Push(match put.kind {
                    SampleKind::Put => wz_session_core::judged::DataArm::Put,
                    SampleKind::Del => wz_session_core::judged::DataArm::Delete,
                }),
                Some(sent_literal(put.keyexpr)),
                put.reliable,
            )
            .carrying(
                put.meta.qos.unwrap_or_default(),
                put.payload.len(),
                put.meta.attachment.unwrap_or_default(),
            ),
        );
        #[cfg(feature = "access-acl-multicast")]
        if verdict == EgressVerdict::Refuse {
            return Ok(0);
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
        // engine's group is; any other by its literal.
        let key = self
            .declarations()
            .names(put.keyexpr, put.wire.names_in(put.keyexpr));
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
            return self.publish_shm(put, key.mapping_id, suffix, buffer);
        }
        multicast_tx_publication(
            wz_session_core::declare_form::GroupKey {
                mapping_id: key.mapping_id,
                suffix,
            },
            put.kind,
            put.payload,
            put.meta,
            put.reliable,
            put.priority,
            |message| self.push(message),
        )
        .map_err(|_| FanoutError::ExceedsCapacity)?;
        Ok(0)
    }
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupTx<K, C, G> {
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
        mapping_id: wz_session_core::wire_id::ExprId,
        suffix: Option<&str>,
        buffer: &wz_session_core::extshm::ShmSendHandle,
    ) -> Result<usize, FanoutError> {
        let reservation = buffer.reserve_for_receiver();
        let descriptor = reservation.descriptor();
        let push = match (mapping_id, suffix) {
            (0, Some(keyexpr)) => {
                wz_session_core::push_build::build_push_shm_literal(keyexpr, &descriptor, put.meta)
            }
            (0, None) => return Err(FanoutError::ExceedsCapacity),
            (mapping_id, suffix) => wz_session_core::push_build::build_push_shm_aliased(
                mapping_id,
                suffix,
                &descriptor,
                put.meta,
            ),
        }
        .map_err(|_| FanoutError::ExceedsCapacity)?;
        let send = OwnedSend::publication(push, put.reliable, put.priority);
        // A Push the group dropped for want of room is answered as one of bytes is, the reference
        // given back with the reservation.
        match with_send(&send, self.stage().declare_form(), |message| {
            self.push(&message)
        }) {
            Some(PushOutcome::Pushed | PushOutcome::Lost) => {
                reservation.commit();
                Ok(0)
            }
            Some(PushOutcome::Congested | PushOutcome::ChainExpired | PushOutcome::Held) => Ok(0),
            Some(PushOutcome::Refused(_)) | None => Err(FanoutError::ExceedsCapacity),
        }
    }

    /// Whether the group's link is open: a join seated and its session not ended.
    pub(super) fn is_live(&self) -> bool {
        self.link().is_open()
    }

    /// Send `send`, what the session's router routes to the group (`CoopHost::group_push`),
    /// through the group's stage in the form the group writes its declarations in, as the
    /// session's own put is sent, by a holder of the row's send place, which ends its send as
    /// every holder does (`Self::left`): whether the group took it. A group whose link is not
    /// open takes nothing, and one with no room drops it as a congested put is dropped.
    #[cfg(feature = "router")]
    pub(super) fn relay(&self, send: &OwnedSend) -> bool {
        let pushed = self.is_live()
            && matches!(
                with_send(send, self.stage().declare_form(), |message| self
                    .push(&message)),
                Some(PushOutcome::Pushed)
            );
        self.left();
        pushed
    }

    /// Send the group its JOIN now, through the row's send place its caller holds, as zenoh-pico's
    /// `zp_send_join` sends one: whether it left. One the socket had no room for is asked of the
    /// session's next step, in the join's cells (`RowCells::ask_join`).
    pub(super) fn join_or_owe(&self) -> bool {
        if self.stage().join_at_once() {
            return true;
        }
        self.cells().ask_join();
        false
    }

    /// Send the group a JOIN ahead of what a member's Interest is answered with, at once, as
    /// zenoh-pico pushes one before it reads any Interest but its end, whatever it asks
    /// (`vendor/zenoh-pico/src/session/interest.c` @ `// Push a join in case it's a new node`):
    /// a member that has not admitted this session yet admits it from the JOIN, and so takes the
    /// answer behind it. One the socket has no room for is asked of the session's next step,
    /// which comes before the answer is written again.
    pub(super) fn join_ahead(&self) {
        let _ = self.join_or_owe();
    }

    /// One reply dropped: a member's answer not kept to be written again
    /// (`GroupNotes::answer_member`), or a reply the group refused that nothing owes, a query's
    /// answer among them (`StageReplies`), or a refused Request's Final the row's mark had no
    /// slot for (`owed::OwesMark::take_drops`).
    pub(super) fn count_reply_drop(&self) {
        self.stage().counts().count_reply_drop();
    }

    /// One reply not written for its own bytes, which its codec refused: answered by the Err in
    /// its place where that Err could be written (`MulticastReplySink`).
    pub(super) fn count_unwritable_reply(&self) {
        self.stage().counts().count_unwritable_reply();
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
        let _ = with_send(send, self.stage().declare_form(), |message| {
            self.stage().admit_reply(&message)
        });
    }

    /// Offer the Final of `rid`, of `qos`, at once: whether it left its query's row, taken by the
    /// group or refused by its codec, which an offer again would refuse the same. One the socket
    /// had no room for stays in that row, as a link's Final its link had no room for does
    /// (`Session::send_answers_owed`), and is counted nowhere.
    #[cfg(wz_owes_answers)]
    pub(super) fn offer_final(
        &self,
        rid: wz_session_core::wire_id::RequestId,
        qos: wz_session_core::sample::QosLevel,
    ) -> bool {
        StageReplies(self).offer(MulticastReply::ResponseFinal {
            request_id: rid,
            qos,
        }) != ReplyOffer::Refused
    }

    /// Tell the group `change` in its own words ([`tell_group`]), as its declarations say: what a
    /// plan's leg to the group's row writes, under the row's send place
    /// (`Session::write_group_leg`).
    #[cfg(wz_plans)]
    pub(super) fn tell(&self, change: &Delta<'_>) {
        tell_group(self.declarations(), self, change);
    }

    /// Let the group's link go, the send half of its transport, which the row's send place owns,
    /// its holder the caller: what the driver is handed after it is lost with the link. One the
    /// group's session never opened goes as well: its transport holds the stack's link from the
    /// join on, opened or not. A link let go of already stays so.
    // Out of line: each loss and leave of a group inlined the let go of its link.
    #[inline(never)]
    pub(super) fn close_link(&self) {
        let mut link = self.link();
        link.close();
    }

    /// `step` on the group's batch window, zenoh-pico's on its multicast transport: opened, what it
    /// holds written and it kept open, or closed and what it held written.
    pub(super) fn batch(&self, step: wz_capi_port::BatchStep) {
        match step {
            wz_capi_port::BatchStep::Start => self.stage().batch_start(),
            wz_capi_port::BatchStep::Flush => self.stage().batch_flush(),
            wz_capi_port::BatchStep::Stop => self.stage().batch_stop(),
        }
    }
}

/// What a send to a group writes its messages through: the group's send part (`GroupTx`), as a
/// hold of the group's row's send place reaches it where the read steps each face itself
/// (`direct::FaceTx::tell_group`), or as the group's join holds it where each face's session is a
/// task, which keeps no row's place.
pub(super) trait GroupPush {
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
    fn push(&self, message: &OutboundMessage<'_>) -> PushOutcome;

    /// The form the group's session writes its Declares in and reads an unstamped one by
    /// (`GroupTxCore::declare_form`).
    fn declare_form(&self) -> DeclareQosExt;

    /// What the session's egress rules answer of the message of `facts` the group is about to
    /// send, where the session governs its groups (`govern-multicast`): admitted where it does not,
    /// or where no rule judges what it sends (`egress::group_verdict`).
    #[cfg(feature = "access-acl-multicast")]
    fn egress(&self, facts: &JudgedFacts<'_>) -> EgressVerdict;

    /// Whether the group is one of shared memory, which a query whose value lies in a buffer of
    /// shared memory is sent the descriptor of (`GroupFace::ask_shm`); a put reads its group's own
    /// mark where it is sent (`GroupTx::publish_shm`).
    #[cfg(all(feature = "transport-shm", feature = "query"))]
    fn is_shm(&self) -> bool;

    /// Hand `f` the sink a member's query is answered through, which sends each answer at once.
    #[cfg(feature = "queryable")]
    fn answer(&self, f: &mut dyn FnMut(&dyn ResponseSink));

    /// Offer the Final of the query `rid`, of `qos`, at once: whether it left its query's row
    /// (`GroupTx::offer_final`).
    #[cfg(wz_owes_answers)]
    fn final_taken(
        &self,
        rid: wz_session_core::wire_id::RequestId,
        qos: wz_session_core::sample::QosLevel,
    ) -> bool;
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupPush
    for GroupTx<K, C, G>
{
    fn push(&self, message: &OutboundMessage<'_>) -> PushOutcome {
        #[cfg(wz_tx_coalesce)]
        if self.coalesces() {
            let (outcome, open) = self.stage().push_riding(message, true);
            if open && self.cells().owe_drive() {
                self.arm_row();
            }
            return outcome;
        }
        self.stage().push_encoded(message)
    }

    fn declare_form(&self) -> DeclareQosExt {
        self.stage().declare_form()
    }

    // Judged at the group's clock, the one its driver paces its waits with.
    #[cfg(feature = "access-acl-multicast")]
    fn egress(&self, facts: &JudgedFacts<'_>) -> EgressVerdict {
        let cells = self.cells();
        match cells.egress() {
            Some(chain) => super::egress::group_verdict(
                chain,
                cells,
                facts,
                self.stage().driver().pace().now_us(),
            ),
            None => EgressVerdict::Admit,
        }
    }

    #[cfg(all(feature = "transport-shm", feature = "query"))]
    fn is_shm(&self) -> bool {
        self.facts().shm
    }

    #[cfg(feature = "queryable")]
    fn answer(&self, f: &mut dyn FnMut(&dyn ResponseSink)) {
        f(&MulticastReplySink::new(
            StageReplies(self),
            self.stage().declare_form(),
            self.stage().err_form(),
        ));
    }

    #[cfg(wz_owes_answers)]
    fn final_taken(
        &self,
        rid: wz_session_core::wire_id::RequestId,
        qos: wz_session_core::sample::QosLevel,
    ) -> bool {
        self.offer_final(rid, qos)
    }
}

/// A group's stage as every reply is written to it through its send part: each reply offered at
/// once (`GroupTxCore::offer_reply`). A member's answer (`replay::answer_member`) counts a
/// refusal nowhere, as the answer it stops is owed whole; a query's answer and a reply of the
/// group's session count it as the replies' drop (`MulticastReplyEnqueue`). A query's reply the
/// wire cannot carry is counted, and answered by the Err in its place (`MulticastReplySink`).
struct StageReplies<'t, K: ?Sized + DynSink, C: ClockSource, G: SplitGroup>(&'t GroupTx<K, C, G>);

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> MemberReplies
    for StageReplies<'_, K, C, G>
{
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
                None => return ReplyOffer::Unwritten,
                Some(false) => return ReplyOffer::Denied,
                Some(true) => {}
            }
        }
        reply
            .encoded(|message| self.0.stage().offer_reply(message))
            .unwrap_or(ReplyOffer::Unwritten)
    }
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> MulticastReplyEnqueue
    for StageReplies<'_, K, C, G>
{
    fn enqueue(&self, send: OwnedSend) {
        #[cfg(feature = "access-acl-multicast")]
        if !self.0.admits_reply(&send) {
            return;
        }
        self.0.stage().enqueue(send);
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

    fn count_unwritable_reply(&self) {
        self.0.count_unwritable_reply();
    }
}

/// The records the group's read hands out, read beside its row, whose cells say how the
/// session's rules judge the current join: nothing of a record is answered through them, as a
/// member's query is answered by the program's replies and the Final left in its row, and a
/// member's Interest through the row's send place (`GroupNotes::answer_member`), each sent with
/// the session's lock let go of.
pub(super) type GroupRecords<K, C, G, Abi> = FaceRecords<SlotRef<K, C, G, Abi>, Abi>;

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
    /// What the session keeps between its steps, which the session core's one step body steps
    /// ([`wz_session_core::group_step::GroupStep`]): when its last JOIN left, its one due, held in
    /// the word of the group's row the read slot lends it, which the group's wait reads, where the
    /// walk of a datagram the transport keeps stopped, and whether its link did not open. `None`
    /// from the join that wrote the session to its open (`GroupPlace::open`), while the stack has
    /// not said whether it joined.
    step: Option<SessionStep>,
    /// Whether the session has not stepped yet: the chains its first step is lent may still hold
    /// the messages of the members of a session before it, whose rows are this one's members'
    /// again.
    fresh: bool,
}

/// What a group's session reads of the group's row as it is opened, stepped and stopped, read where
/// it lies at each call, so the session keeps none of it: the member table it is stepped over, and
/// what its join wrote in the row, the parameters the transmit state holds, the join's cells (the
/// JOIN its face asks, the stop, the end, the meter it spaces what it receives on), the transmit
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
    #[cfg(feature = "transport-stats")]
    stats: &'r RunStats,
    #[cfg(feature = "link-times")]
    keep_alives: Option<u32>,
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
struct StepLink<'a, T: ?Sized>(&'a mut T);

impl<T: GroupTransport + ?Sized> wz_session_core::group_step::GroupLink for StepLink<'_, T> {
    fn open(&mut self) -> bool {
        self.0.open()
    }

    fn close(&mut self) {
        self.0.close();
    }

    fn service(&self) {
        self.0.service();
    }

    fn carrier_up(&self) -> bool {
        self.0.carrier_up()
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        self.0.send_to_group(datagram);
    }

    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        self.0.recv_with(f)
    }

    fn keeps_input(&self) -> bool {
        self.0.keeps_input()
    }

    fn keep(&mut self) {
        self.0.keep();
    }

    fn await_input(
        &mut self,
        timeout_us: u64,
        since_us: u64,
        now_us: &mut dyn FnMut() -> u64,
    ) -> bool {
        self.0.await_input(timeout_us, since_us, now_us)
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
    type Clock: ClockSource;
    /// The group's transport.
    type Group: SplitGroup;

    /// The group's send part the held place holds.
    fn tx(&mut self) -> Option<&GroupTx<Self::Sink, Self::Clock, Self::Group>>;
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
    fn tx(&mut self) -> Option<&GroupTx<H::Sink, H::Clock, H::Group>> {
        let tx = self.held.as_mut()?.tx()?;
        // Each reach sends a frame left open first (`GroupTxCore::offer_held`, and what is sent
        // unframed behind the batch), with the place held: none is owed after it.
        #[cfg(wz_tx_coalesce)]
        self.shared.drove();
        Some(tx)
    }
}

impl<L, H> GroupHost<L> for RowSends<'_, H>
where
    L: wz_session_core::group_step::GroupLink + ?Sized,
    H: HeldRow,
{
    // A stage the step could not reach is another sender's, whose sends offer what the socket
    // refused ahead of their own: the beacon waits for a step that reaches it.
    fn offer_held<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        _link: &mut L,
        _stats: &R,
    ) -> bool {
        self.tx().is_none_or(|tx| tx.stage().offer_held())
    }

    // The beacon is the JOIN the stage sends ahead of an answer, offered by the same body: a batch
    // window's open frames are handed to the driver first, so it advertises their numbers as well.
    // It leaves through the stage's driver, the send half the row's place owns, not the step's
    // link; one the socket has no room for at this beacon waits for the next. The KeepAlive leaves
    // the same way, the stage judging the tick by what left through it. A stage the step could not
    // reach is another sender's: the beacon is asked again, and that sender's send is speech
    // in the tick, which ends at a step that reaches it.
    fn write_own<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        _link: &mut L,
        sends: OwnSends<'_>,
        _stats: &R,
    ) -> bool {
        let join = sends.join.is_some();
        if let Some(tx) = self.tx() {
            // The stage counts the datagram where the socket takes it.
            tx.stage().own_sends(join, sends.end_tick);
            return true;
        }
        if join {
            self.shared.ask_join();
        }
        false
    }

    // The Close leaves as the JOIN does, through the stage's driver, which counts it, and the send
    // half the stage sends on goes with it, as the stop's last send. The stage's place sends what it
    // holds, a batch window's open frames among them, ahead of it (`SendPlace::send_unframed`).
    fn end_link<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        _link: &mut L,
        close: Option<&[u8]>,
        _stats: &R,
    ) {
        if let Some(tx) = self.tx() {
            if let Some(close) = close {
                let _ = tx.stage().send_unframed(close);
            }
            tx.close_link();
        }
    }

    fn sent(&mut self) {
        self.held = None;
    }
}

impl<T> GroupPlace<T> {
    /// A place that holds no session yet.
    const fn empty() -> Self {
        Self {
            transport: None,
            step: None,
            fresh: false,
        }
    }

    /// Whether the place holds a session opened: from its open to the next leave.
    fn holds(&self) -> bool {
        self.step.is_some()
    }

    /// Whether the session's last step read to its bound; `false` while the place holds none.
    fn read_to_bound(&self) -> bool {
        self.step.as_ref().is_some_and(SessionStep::read_to_bound)
    }

    /// Whether a join may write its session in the place ([`Self::join`]): not while it holds a
    /// session, opened or not, which no join writes over (the session a join again takes the
    /// place of was let go of as its end was read, `GroupPump::let_go`), nor while `cells`, the
    /// group's row's, hold an end not read yet, which a join's renewed cells would write over
    /// (`GroupFace::take_outcome`).
    fn vacant(&self, cells: &RowCells) -> bool {
        self.transport.is_none() && !cells.end_written()
    }

    /// Write a join's session in the place, which holds none ([`Self::vacant`]): its `transport`,
    /// unopened. What else it runs with its join wrote in the group's row, where each open, step
    /// and stop reads it ([`RunRow`]). It is opened where it lies once the stack said whether it
    /// joined (`Self::open`).
    fn join(&mut self, transport: T) {
        self.transport = Some(transport);
        self.step = None;
        self.fresh = true;
    }

    /// Let go of the session the place holds, its transport with it, and keep the place.
    fn leave(&mut self) {
        self.transport = None;
        self.step = None;
    }
}

impl<G, R: GroupReceive + 'static> GroupPlace<GroupSide<G, R>> {
    /// The receive half of the transport of the session the place holds, which the group's read
    /// slot waits in before a step (`GroupPump::await_input`); `None` while it holds none.
    fn receive(&self) -> Option<&(dyn GroupReceive + 'static)> {
        self.step.as_ref()?;
        self.transport
            .as_ref()
            .map(|transport| &transport.rx as &(dyn GroupReceive + 'static))
    }

    /// [`Self::receive`], to wait in.
    fn receive_mut(&mut self) -> Option<&mut (dyn GroupReceive + 'static)> {
        self.step.as_ref()?;
        self.transport
            .as_mut()
            .map(|transport| &mut transport.rx as &mut (dyn GroupReceive + 'static))
    }

    /// Where the stack's join stands for the session the place holds unopened
    /// (`GroupReceive::opening`): `None` where it holds none, or one opened.
    fn opening(&self) -> Option<GroupOpen> {
        if self.step.is_some() {
            return None;
        }
        self.transport
            .as_ref()
            .map(|transport| transport.rx.opening())
    }
}

impl<T: GroupTransport> GroupPlace<T> {
    /// Open the session the last join wrote in the place, where it lies, its due held in the word
    /// `due` lends (`None` keeps a word of its own): the dispatcher, the member table of `run`,
    /// comes up where it lies, built at the group's first session and renewed for each after,
    /// under the config the parameters of `run` make, and opens the transport as its link, and its
    /// first JOIN is owed at once, at whatever reading of the clock its first step is made at. A
    /// transport that does not open is reported by the first step. Nothing where the place holds
    /// no session unopened.
    fn open(&mut self, due: Option<DueLend<LinkWord>>, run: RunRow<'_>) {
        let Self {
            transport, step, ..
        } = self;
        let Some(transport) = transport.as_mut() else {
            return;
        };
        if step.is_some() {
            return;
        }
        // SAFETY: a session is opened under the session's lock with no step of the group under
        // way, so no handle of the table and no reader's reference to it is live.
        let mut prepared = unsafe {
            run.table
                .prepare(MulticastConfig::of_group(run.params, true))
        };
        // SAFETY: as above, under the session's lock, and nothing is handed out while the session is
        // opened.
        let dispatcher = prepared.exclusive(unsafe { Hold::assume() });
        let step = step.insert(SessionStep::opened(
            dispatcher,
            &mut StepLink(transport),
            due,
        ));
        #[cfg(feature = "link-times")]
        step.state_keep_alives(run.keep_alives);
        #[cfg(not(feature = "link-times"))]
        let _ = step;
    }

    /// Begin the walk of a step of the session the place holds at `now_us`, the read's reading of
    /// `clock`, the session's clock and epoch, its reads one run up to `deadline_us`, `most`
    /// datagrams after each wait (`GroupStep::waits_until`), and its members' chains staged in
    /// `chains`, the Router of the group's face or the members' own buffers: a JOIN the face asked
    /// is made due, and a stop the session's close asked in the join's cells is the step's
    /// (`GroupStep::begin`). What the session reads of the group's row is `run`'s. The step's
    /// reading in the session's milliseconds, which its walk is made at; `None`, with nothing to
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
        most: core::num::NonZeroUsize,
        now_us: u64,
        deadline_us: u64,
        chains: &mut X,
        run: RunRow<'_>,
    ) -> Option<u64>
    where
        X: GroupChains<GROUP_MEMBERS, crate::PeerGrowth, MemberColumns, Resume = GroupResume>,
    {
        let Self {
            transport,
            step,
            fresh,
        } = self;
        let (Some(transport), Some(step)) = (transport.as_mut(), step.as_mut()) else {
            return None;
        };
        // SAFETY: the handle is let go of at once, and the walk is begun under the session's lock,
        // which every reader of the member table reads it under.
        if unsafe { run.table.handle() }.is_none() {
            run.cells.write_end(MulticastOutcome::Stopped);
            return None;
        }
        if core::mem::take(fresh) {
            chains.let_go_every();
        }
        chains.bound_messages(run.params.link_rx.max_message_size);
        if run.cells.take_join_ask() {
            step.ask_join();
        }
        let now_ms = clock.ms_at(now_us);
        step.reading(now_ms, most, &StepLink(transport), run.cells.stop.get());
        step.waits_until(now_us, deadline_us);
        Some(now_ms)
    }

    /// The walk of the reads of the step [`Self::walk_begins`] began at `now_ms`, into `hand`,
    /// made once for the walk (`wz_session_core::group_step::StepReads`): over the member table,
    /// the session's transport, `host`, which what the step sends of its own leaves through
    /// ([`RowSends`], told once those sends are made, before anything the step reads is handed
    /// out), the members' chains in `chains`, the group's counters and `clock`, which a run of
    /// waits reads, as a link's walk walks its receive (`FaceRead::walk`). The datagrams it read;
    /// `None`, with nothing walked, where the place holds no session or its member table is gone.
    fn walk<C: ClockSource + 'static, X, H, E>(
        &mut self,
        clock: GroupClock<'_, C>,
        host: &mut H,
        chains: &mut X,
        run: RunRow<'_>,
        now_ms: u64,
        hand: &mut E,
    ) -> Option<usize>
    where
        X: GroupChains<GROUP_MEMBERS, crate::PeerGrowth, MemberColumns, Resume = GroupResume>,
        H: for<'l> GroupHost<StepLink<'l, T>>,
        E: EventSink,
    {
        let (Some(transport), Some(step)) = (self.transport.as_mut(), self.step.as_mut()) else {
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
        let mut link = StepLink(transport);
        let mut parts = StepParts {
            table: &mut dispatcher,
            link: &mut link,
            host,
            chains,
        };
        let mut read = FaceRead::over(step.reads(run.params, &mut parts, stats, Some(&clock)));
        read.walk(ReadInput::Due, now_ms, hand);
        Some(read.taken())
    }

    /// End the walk of the step [`Self::walk_begins`] began, its reads made: where the session
    /// ended at it, every chain it left ends in `chains`, which gives their buffers back to the
    /// session's chains at once, and its end is left in the join's cells for the face to read.
    /// Whether the session ended.
    fn walk_ends<X>(&mut self, chains: &mut X, run: RunRow<'_>) -> bool
    where
        X: GroupChains<GROUP_MEMBERS, crate::PeerGrowth, MemberColumns, Resume = GroupResume>,
    {
        let Some(outcome) = self.step.as_ref().and_then(SessionStep::ended) else {
            return false;
        };
        chains.let_go_every();
        run.cells.write_end(outcome);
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
        most: core::num::NonZeroUsize,
        now_us: u64,
        deadline_us: u64,
        host: &mut H,
        chains: &mut X,
        hand: &mut E,
        run: RunRow<'_>,
    ) -> (bool, usize)
    where
        X: GroupChains<GROUP_MEMBERS, crate::PeerGrowth, MemberColumns, Resume = GroupResume>,
        H: for<'l> GroupHost<StepLink<'l, T>>,
        E: EventSink,
    {
        let Some(now_ms) = self.walk_begins(clock, most, now_us, deadline_us, chains, run) else {
            return (true, 0);
        };
        let units = self
            .walk(clock, host, chains, run, now_ms, hand)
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

    /// Note `event` against the group's members (`RowCells::note_members`).
    pub(super) fn note(&self, event: &IterationEvent<'_, '_>) {
        self.cells().note_members(event);
    }

    /// Hold the change `event` makes of the group's members untold for the session's watchers of
    /// its faces, through `reports`, in the member's row of the member table of the group whose
    /// face is at place `at`: an
    /// arrival in the row the member was admitted to, found by the address it sends from, and a
    /// departure in the row the table let go of and its told column keeps, named by the tag its
    /// records were handed under (`MulticastPeerLost::sender`, as the group keeps each member's
    /// apart). Under the session's lock.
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
                let Ok(zid) =
                    wz_session_core::session_zid::SessionZid::new(arrived.peer.as_slice())
                else {
                    return;
                };
                let facts = wz_session_core::face_table::PeerFacts {
                    zid,
                    addr: arrived.locator,
                    whatami: arrived.whatami,
                };
                if let Some((row, changes)) = table
                    .row_of(arrived.locator)
                    .and_then(|row| Some((row, table.told_at(row)?)))
                {
                    changes.came(facts, reports, super::told::RowAt::Member(at, row).seat());
                }
            }
            IterationEvent::MulticastPeerLost(lost) => {
                let row = usize::try_from(lost.sender)
                    .ok()
                    .and_then(|tag| tag.checked_sub(1));
                if let Some((row, changes)) = row.and_then(|row| Some((row, table.told_at(row)?))) {
                    changes.went(reports, super::told::RowAt::Member(at, row).seat());
                }
            }
            _ => {}
        }
    }

    /// The member the record being handed came from, by the id its JOIN gave, as the read named it
    /// ahead of the record's datagram; `None` before the group's read named one.
    #[cfg(wz_group_senders)]
    pub(super) fn sender(&self) -> Option<MulticastPeerId> {
        self.cells().sender.get()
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

    /// Lend `f` the group's send part, waiting for whatever holds its row's send place now:
    /// whether it was lent, which it is not before the group's first join was seated.
    pub(super) fn hold_row(&self, key: PlaceKey<'_>, f: LendTx<'_, K, C, G>) -> bool {
        self.slot.row_place().is_some_and(|row| row.hold_tx(key, f))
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
    /// member, does not stop for it as a link's does.
    pub(super) fn answer_member(
        &self,
        tx: &GroupTx<K, C, G>,
        tables: &super::CoopTables<Abi>,
        ask: &MemberAsk<'_>,
    ) {
        if self.keep_member_ask(tx, tables, ask, true) {
            let _ = self.answer_owed(tx, tables);
        }
    }

    /// Keep `ask` owed whole in the row's cells (`RowCells::owed`), the answer owed before gone
    /// on with first where `go_on` says so: whether it was kept, one that was not counted as a
    /// dropped reply. The one body of [`Self::answer_member`] and [`Self::put_off_member`],
    /// inline in each.
    #[inline(always)]
    fn keep_member_ask(
        &self,
        tx: &GroupTx<K, C, G>,
        tables: &super::CoopTables<Abi>,
        ask: &MemberAsk<'_>,
        go_on: bool,
    ) -> bool {
        if go_on && !self.answer_owed(tx, tables) {
            tx.count_reply_drop();
            return false;
        }
        // SAFETY: as `Self::owed`'s; the reach `Self::answer_owed` made of it has ended, and this
        // one ends before the next.
        let owed = unsafe { self.owed() };
        if !OwedAnswer::keep_member(owed, ask, AnswerProgress::start(tables)) {
            tx.count_reply_drop();
            return false;
        }
        true
    }

    /// Put off the answer to `ask`, an Interest of `member` the group's read hands out, to the end
    /// of the frame it came in, as a session that answers an id once while its answer is owed
    /// answers it (`repeated-current-interest`): owed whole in the row's cells (`RowCells::owed`)
    /// for that end to write (`Self::answer_owed`). One that asks what the answer owed to that
    /// member's Interest of its id asks, under its key, leaves that answer standing, and one that
    /// asks otherwise takes its place. An answer owed to another Interest is gone on with first,
    /// as [`Self::answer_member`] goes on with it, and one it leaves owed has this one answered
    /// with nothing and counted as a dropped reply.
    pub(super) fn put_off_member(
        &self,
        tx: &GroupTx<K, C, G>,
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
        let cells = self.cells();
        let mut put_off = cells.put_off.get();
        put_off.put_off();
        cells.put_off.set(put_off);
    }

    /// Let go of the answer owed to the Interest `id` of `member`, whose place an Interest of that
    /// member's id that asks no CURRENT half takes where the session answers an id once while its
    /// answer is owed.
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
    pub(super) fn take_put_off(&self) -> bool {
        self.cells()
            .put_off
            .replace(super::replay::PutOff::default())
            .any()
    }

    /// Whether the group owes a member the rest of an answer (`RowCells::owed`), which makes the
    /// group's row due on its tick (`GroupPump::due_us`).
    pub(super) fn owes_answer(&self) -> bool {
        // SAFETY: as `Self::owed`'s: no body of the notes that reaches it runs meanwhile.
        unsafe { &*self.cells().owed.get() }.is_some()
    }

    /// The rest of the answer the group owes a member, where the row's cells keep it.
    ///
    /// # Safety
    ///
    /// No other reference to it is live: it is reached only by the group's notes, which the pump
    /// lends with the row's read slot held, so by one thread at a time, and by one of their bodies
    /// at a time, none of which reaches it again while it holds it.
    #[allow(clippy::mut_from_ref)]
    unsafe fn owed(&self) -> &mut Option<OwedAnswer> {
        // SAFETY: by the caller.
        unsafe { &mut *self.cells().owed.get() }
    }

    /// Go on with the rest of the answer owed, if one is owed, from `tables` through `tx`, held
    /// as [`Self::answer_member`] holds them, from where it stopped: whether none is owed after
    /// it. Out of line: the walk of the row and each new ask go on with it by this one body.
    #[inline(never)]
    pub(super) fn answer_owed(
        &self,
        tx: &GroupTx<K, C, G>,
        tables: &super::CoopTables<Abi>,
    ) -> bool {
        // SAFETY: as `Self::owed`'s; the answer's writer reaches nothing of the notes.
        let owed = unsafe { self.owed() };
        // Gone on with where it is kept: the key's buffer is its largest part.
        let Some(kept) = owed.as_mut() else {
            return true;
        };
        let (ask, progress) = kept.member_answer();
        let whole = super::replay::answer_member(
            tables,
            &ask,
            progress,
            self.slot.row().facts().answering,
            &StageReplies(tx),
        );
        if whole {
            *owed = None;
        }
        whole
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

impl<C: ClockSource + 'static> StepClock for GroupClock<'_, C> {
    fn now_us(&self) -> u64 {
        self.source.now_us()
    }

    fn ms_at(&self, now_us: u64) -> u64 {
        self.epoch.ms_at(now_us)
    }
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
    /// What the last step of the session came to while no look at the row read it yet
    /// (`Self::stepped`): whether the session ended at it. The look after the step reads it, as a
    /// face's look reads the end its pump left in the read slot.
    stepped: Option<bool>,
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
    place: core::ptr::NonNull<GroupPlace<SessionLink<G>>>,
    /// The group's row of the session's table of groups, which the session's, the notes' and the
    /// records' handles reach into, and which outlives the slot.
    slot: SlotRef<K, C, G, Abi>,
    /// How many datagrams a step of the group's session reads at most, the deploy's
    /// `group_reads_per_move`, read once as the row part is made.
    most: core::num::NonZeroUsize,
    /// The session's query plane, which a member's query is dispatched to (`queryable`).
    #[cfg(feature = "queryable")]
    plane: PlacedRef<super::QueryPlane<Abi>>,
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup, Abi: EngineCallbacks>
    GroupRowPart<K, C, G, Abi>
{
    /// The row part of the group whose row of the session's table of groups is `slot`, its
    /// session's due held in `row_due`, the word of the group's row of the read slots, on
    /// `runtime` and the session's `clock`, each step reading at most `most` datagrams, its
    /// members' queries dispatched to `plane`.
    fn new(
        runtime: CoopRuntime<C>,
        clock: CoopTime<C>,
        row_due: core::ptr::NonNull<LinkWord>,
        slot: SlotRef<K, C, G, Abi>,
        most: core::num::NonZeroUsize,
        #[cfg(feature = "queryable")] plane: PlacedRef<super::QueryPlane<Abi>>,
    ) -> Self {
        Self {
            runtime,
            clock,
            row_due,
            place: slot.place(),
            slot,
            most,
            #[cfg(feature = "queryable")]
            plane,
        }
    }

    /// The records of the join the group's row holds now, made anew for it: its face and its
    /// generation as the join wrote them in the row, and none of a join before's caches.
    fn records(&self) -> GroupRecords<K, C, G, Abi> {
        let facts = self.slot.row().facts();
        FaceRecords {
            face: facts.face,
            actions: self.slot,
            #[cfg(feature = "queryable")]
            plane: self.plane,
            #[cfg(feature = "queryable")]
            generation: facts.generation,
            #[cfg(all(test, feature = "std", feature = "queryable"))]
            after_pushes: false,
            abi: core::marker::PhantomData,
            // A group's Pushes are handed under its step's hold, which keeps nothing apart.
            #[cfg(wz_pushes_apart)]
            apart: super::push::receive::PushApart::new(),
            #[cfg(wz_push_runs)]
            repeats: super::push::repeats::PushRepeats::new(),
            // A link's, which a group's records never owe: the group's is in its row's cells
            // (`RowCells::owed`).
            #[cfg(feature = "interest-answer")]
            owed_answer: Default::default(),
        }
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
    /// slot opens it there once the stack said whether it joined (`Self::seat`).
    fn new(row: GroupRowPart<K, C, G, Abi>) -> Self {
        Self { row, stepped: None }
    }

    /// Where the stack's join stands for the join whose session the place holds unopened
    /// (`GroupReceive::opening`), read off its receive half where the join wrote it: `None` where
    /// the place holds none.
    pub(super) fn waiting(&self) -> Option<GroupOpen> {
        self.place().opening()
    }

    /// Open the session of the join the place holds unopened, where the join wrote it, once the
    /// stack said whether it joined the group, its due held in the row's due word, and hand
    /// `beside` the read's records made anew for that join, which the row's read holds beside its
    /// receive: a join the stack refused is opened all the same, and its session ends at its open
    /// (`GroupStep::opened`). Whether it was opened: not while the stack has not answered, nor
    /// where the place holds no join unopened.
    // Out of line: the look at the group's row is its one caller, which would otherwise carry the
    // records made here in its frame on every turn.
    #[inline(never)]
    pub(super) fn seat(&mut self, beside: impl FnOnce(GroupRecords<K, C, G, Abi>)) -> bool {
        if self
            .waiting()
            .is_none_or(|waiting| waiting == GroupOpen::UnderWay)
        {
            return false;
        }
        let due = Self::due_lend(self.row.row_due);
        let mut place = self.row.place;
        // SAFETY: as `Self::place_mut`; the run reads the slot's row, apart from the place.
        unsafe { place.as_mut() }.open(Some(due), self.row.slot.run());
        beside(self.row.records());
        true
    }

    /// The lend of the row's word to the session built next.
    fn due_lend(row_due: core::ptr::NonNull<LinkWord>) -> DueLend<LinkWord> {
        // SAFETY: the word lies in the group's row of the read slots, which outlives the slot and
        // every session it builds; the session is its one writer while it is lent, and the slot
        // takes it back as it lets the session go (`Self::let_go`, `Self::leave`), while a session
        // built anew is lent it again only through this. A cell word is reached under the
        // session's lock alone, as the session is stepped and the slot reads it. No bound is lent:
        // the group's due is read off its row's word at the walk's tail (`Self::due_us`).
        unsafe { DueLend::new(row_due, None) }
    }

    /// What a wait waits on for the group socket's input while the slot holds a session past its
    /// join: the receive half's own entry, which a thread of the read team holds in its set where
    /// the row is given to it. `None` where the stack gives none or the join is under way.
    #[cfg(wz_owners)]
    pub(super) fn input_on(&self) -> Option<WaitOn> {
        if !self.holds_session() || self.waiting().is_some() {
            return None;
        }
        self.place().receive().and_then(|rx| rx.input_wait())
    }

    /// Whether the group's receive half waits in its receive (`Self::await_input`).
    pub(super) fn awaits_input(&self) -> bool {
        self.place().receive().is_some_and(|rx| rx.awaits_input())
    }

    /// Name the group's input to a wait over the session's links again, after a read waited in
    /// the group's receive (`GroupReceive::rest_input_wait`).
    pub(super) fn rest_input_wait(&mut self) {
        // SAFETY: as `Self::place_mut`.
        if let Some(rx) = unsafe { self.row.place.as_mut() }.receive_mut() {
            rx.rest_input_wait();
        }
    }

    /// How many datagrams a step of the group's session reads at most.
    pub(super) fn most(&self) -> core::num::NonZeroUsize {
        self.row.most
    }

    /// Note what a step of the session came to, `ended` whether the session ended at it, for the
    /// look after it (`Self::stepped`).
    pub(super) fn note_step(&mut self, ended: bool) {
        self.stepped = Some(ended);
    }

    /// What the last step came to while no look read it yet: `None` where no step was made since
    /// the row's last look, else whether the session ended at it.
    pub(super) fn stepped(&self) -> Option<bool> {
        self.stepped
    }

    /// A look read what the last step came to (`Self::stepped`).
    pub(super) fn looked(&mut self) {
        self.stepped = None;
    }

    /// Whether the last step read as many datagrams as it was bound to, so the group may hold more:
    /// asked by a thread of the read team under the row's slot, where the mark the seat's wait reads
    /// (`GroupFace::took_input`) is the session's, under its lock.
    #[cfg(wz_owners)]
    pub(super) fn read_to_bound(&self) -> bool {
        self.place().read_to_bound()
    }

    /// Whether the slot holds a session a read steps: from a join to the session's end.
    pub(super) fn holds_session(&self) -> bool {
        self.place().holds()
    }

    /// Whether a step at the reading `now_us` of the session's clock makes a send of its own, the
    /// session's beacon (its first one or one an interval after the last) or the end of its
    /// keep-alive tick, or, where its stop is asked, the stop's (a batch window's open frames, then
    /// the Close): the step whose own sends the read holds
    /// the group's row's send place for (`Session::step_group`). A due a member's JOIN re-armed
    /// owes no send, so the read waits behind no holder of the place for each beacon of a member.
    /// Read off the session the slot alone reaches.
    pub(super) fn owes_sends(&self, now_us: u64) -> bool {
        let now_ms = self.row.clock.ms_at(now_us);
        self.place()
            .step
            .as_ref()
            .is_some_and(|step| self.row.slot.row().cells().stop.get() || step.owes_sends(now_ms))
    }

    /// Ask the session the slot holds to stop at its next step, which tells the group it leaves
    /// (`GroupStep::begin`): what a leave asks before it walks the row. The reading of the
    /// session's clock the leave's step is made at.
    pub(super) fn ask_stop(&self) -> u64 {
        self.row.slot.row().cells().stop.set(true);
        self.clock().now_us()
    }

    /// Let go of the session, which ended: its transport goes now, so the group's next join finds
    /// what it held of the stack's free, and the place stays for that join. The receive half goes
    /// with it: it holds the transport's socket and receive buffer (or, for a transport whose
    /// halves are one, the transport itself), which the next join claims again.
    pub(super) fn let_go(&mut self) {
        self.place_mut().leave();
        self.take_due_back();
    }

    /// Give up the join the slot holds unopened, which the stack did not answer in time: its
    /// session, written in the place unopened and lent no due, goes with its transport, whose send
    /// half is let go of, so what the transport holds of the stack's goes back before the group is
    /// joined again, and the place stays for that join. Nothing where the slot holds no join
    /// unopened.
    pub(super) fn give_up(&mut self) {
        if self.waiting().is_some() {
            let mut link = self.row.slot.row().link();
            link.close();
            self.place_mut().leave();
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

    /// Whether the group owes a member the rest of an answer (`GroupNotes::owes_answer`), which
    /// makes the group's row due on its tick (`Self::due_us`).
    pub(super) fn owes_answer(&self) -> bool {
        self.notes().owes_answer()
    }

    /// When the row is next due after a step of the session the slot holds, on the session's clock
    /// in microseconds, as a link's walk leaves its pump due (`Session::group_step`): at once where
    /// the step ended the session, whose end the look after it reads; else the session's own due,
    /// held in the row's word, no later than the group's tick while its driver holds a frame the
    /// socket refused, as the task's own sweep tick offers it again, while the group owes a member
    /// the rest of an answer (`RowCells::owed`), which the row's next walk goes on with, or while a
    /// frame a message left open is owed a step whose try of the row's place found it held
    /// (`RowCells::owes_drive`).
    pub(super) fn due_us(&self) -> u64 {
        let row = self.row.slot.row();
        if row.cells().end_written() {
            return 0;
        }
        // SAFETY: the word lies in the group's row, which outlives the slot (`Self::due_lend`),
        // and is read under the session's lock, which the session writes it under.
        let due_ms = wz_session_core::due_word::wait_due_ms(unsafe { self.row.row_due.as_ref() });
        let due_us = self
            .row
            .clock
            .us_at_ms(0)
            .saturating_add(due_ms.saturating_mul(1000));
        #[cfg(wz_tx_coalesce)]
        let drive_owed = row.cells().owes_drive();
        #[cfg(not(wz_tx_coalesce))]
        let drive_owed = false;
        let core = row.core();
        if !(core.counts().holds() || self.owes_answer() || drive_owed) {
            return due_us;
        }
        let tick_us = core.driver().pace().now_us().saturating_add(GROUP_TICK_US);
        // A datagram kept for its gap is offered again when the gap has passed, which a tick would
        // overshoot.
        #[cfg(feature = "fragment-pacing")]
        let tick_us = core
            .counts()
            .paced_due_us()
            .map_or(tick_us, |paced_us| paced_us.min(tick_us));
        due_us.min(tick_us)
    }

    /// The session's clock and epoch, as a step of the group's session reads them.
    pub(super) fn clock(&self) -> GroupClock<'_, C> {
        GroupClock {
            source: self.row.runtime.clock(),
            epoch: &self.row.clock,
        }
    }

    /// Begin the walk of a step of the group's session at the read's reading `now_us` of the
    /// session's clock, its reads one run up to `deadline_us`, `most` datagrams after each wait
    /// (`GroupPlace::walk_begins`), its members' chains in `reasm`, the Router of the group's face
    /// (`reassembly-router`, its policy on), or else in the members' own buffers in the group's
    /// row. The step's reading in the session's milliseconds, which the row's receive is walked at;
    /// `None`, with nothing to walk, where the session ended before the walk. Under the session's
    /// lock.
    pub(super) fn walk_begins(
        &mut self,
        #[cfg(feature = "reassembly-router")] reasm: Option<&mut SessionReassembly>,
        most: core::num::NonZeroUsize,
        now_us: u64,
        deadline_us: u64,
    ) -> Option<u64> {
        let clock = self.clock();
        let mut place = self.row.place;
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
        now_ms: u64,
        hand: &mut E,
    ) -> Option<usize> {
        let clock = self.clock();
        let mut place = self.row.place;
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
            |chains| place.walk(clock, &mut host, chains, run, now_ms, hand),
        )
    }

    /// End the walk of the step [`Self::walk_begins`] began, its reads made, the members' chains
    /// in `reasm` as there (`GroupPlace::walk_ends`), under the session's lock: a session that
    /// runs on leaves the group's mark of input (`GroupFace::took_input`) where its reads ended on
    /// their bound, the socket then maybe holding more, and cleared where they ended on a receive
    /// that found none. Whether the session ended at the step, its end left for the session to
    /// read, is noted for the look after it (`Self::stepped`).
    pub(super) fn walk_ends(
        &mut self,
        #[cfg(feature = "reassembly-router")] reasm: Option<&mut SessionReassembly>,
    ) -> bool {
        let mut place = self.row.place;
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
            run.cells.took.set(place.read_to_bound());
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
    /// The place of the group's session, which this slot alone reaches.
    fn place(&self) -> &GroupPlace<SessionLink<G>> {
        // SAFETY: the place lies in the group's row, which outlives the slot, and this slot is
        // its one holder, so no exclusive reference to it is live while the slot is borrowed.
        unsafe { self.row.place.as_ref() }
    }

    /// [`Self::place`], to step or change.
    fn place_mut(&mut self) -> &mut GroupPlace<SessionLink<G>> {
        // SAFETY: as `Self::place`, the slot borrowed alone.
        unsafe { self.row.place.as_mut() }
    }
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup, Abi: EngineCallbacks> Drop
    for GroupPump<K, C, G, Abi>
{
    fn drop(&mut self) {
        // The session goes with the slot, as the place's one holder: what its transport holds of
        // the stack's goes back before the stack's own tables do.
        self.place_mut().leave();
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

    fn stop(&self) {
        GroupFace::stop(self);
    }

    fn joined(&self) -> bool {
        GroupFace::joined(self)
    }
}

/// What a group's driver waits with, held apart from the face so the driver, which the face's
/// stage holds, holds nothing of the face: the session's pace (its tasks, its clock and its
/// stack's waits), what the socket's room is waited on by, and the face's link, weakly, whose end
/// is the group's. Public as the type the stack's closed set holds names it
/// (`ComposedLinks::Closed`).
pub struct DriverPace<G> {
    pace: PaceRef,
    room: Option<WaitOn>,
    link: GroupSender<G>,
}

/// A frame that waits for room on the group's socket runs the session's tasks, waits on the
/// socket and spends the session's clock; a group whose session let its link go has nothing to
/// wait for.
impl<G: GroupTransport> GroupTxPace for DriverPace<G> {
    fn pass(&self) {
        self.pace.pass();
    }

    fn now_us(&self) -> u64 {
        self.pace.now_us()
    }

    fn wait_writable(&self, wait_us: u64) -> bool {
        match self.room {
            Some(room) => self.pace.wait_room(room, wait_us),
            None => true,
        }
    }

    fn ended(&self) -> bool {
        !self.link.is_open()
    }

    // The gap of a group that paces its fragments is the transport's hold to measure: the
    // session's clock reads it after.
    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, wait_us: u64) -> (bool, u64) {
        self.link.hold_for(wait_us)
    }
}

wz_session_core::thin_fn_mut! {
    /// What a lend of a group's row's send place hands the group's send part to
    /// ([`GroupRowPlace`]): a thin callback, so each lend's closure is one body in the image and
    /// not a second copy behind a vtable's `call_once`.
    pub(super) struct LendTx<K, C, G>: FnMut(tx: &GroupTx<K, C, G>)
    where [K: ?Sized + DynSink, C: ClockSource, G: SplitGroup];
}

/// The send place of a group's row in the face table, as the group's step and a member's answer
/// reach it where the read steps each group's session itself: the group's send part lent by a
/// try of the place (`RowSends`), or with the place waited for (`GroupNotes::hold_row`).
pub(super) trait GroupRowPlace<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    /// Lend `f` the group's send part by a try of the row's place: whether it was lent, which it
    /// is not while another holder has the place or the place holds no group's.
    fn try_tx(&self, key: PlaceKey<'_>, f: LendTx<'_, K, C, G>) -> bool;

    /// Lend `f` the group's send part, waiting for whatever holds the row's place now: whether it
    /// was lent, which it is not while the place holds no group's.
    fn hold_tx(&self, key: PlaceKey<'_>, f: LendTx<'_, K, C, G>) -> bool;
}

/// A group as a member's Interest is answered on it (`replay::answer_member`): its row of the
/// session's list of groups, which a declaration's links are tested against, and what the session
/// tells it of its declarations, whose dialect the answer is in.
#[derive(Clone, Copy)]
pub(super) struct Answering {
    pub(super) row: usize,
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
fn told_refused(push: &dyn GroupPush, kind: JudgedKind, key: Option<&str>) -> bool {
    push.egress(&JudgedFacts::of_sent(kind, key.map(sent_literal), true)) == EgressVerdict::Refuse
}

/// Ask the group by `interest_id` for its members' declarations of `kinds` on `key`: the ones
/// that stand now when `current`, the ones to come when `future`. Best effort: an Interest the
/// codec cannot write is asked nowhere.
fn ask(
    push: &dyn GroupPush,
    interest_id: u64,
    kinds: InterestKinds,
    current: bool,
    future: bool,
    key: wz_session_core::declare_form::GroupKey<'_>,
) {
    // The Interest lends the suffix where it is held here.
    if let Ok(interest) = interest_exact(
        interest_id,
        kinds,
        current,
        future,
        Some((key.mapping_id, key.suffix)),
    ) {
        multicast_tx_interest(&interest, |message| push.push(message));
    }
}

/// Tell a group whose declarations are `told`, through `push`, `change`, a change of the session's declarations as the links are told it
/// ([`Delta`]), in the group's own words, as the group's declarations say (the port's rules:
/// `GroupDeclarations`, the tokio engine's groups' too): the one body of what a group is told
/// of the session's declarations. A key expression's declaration is announced, and its
/// retraction told, when the group is told the session's keyexprs (`declares_keyexprs`). An
/// entity's declaration is announced by the id the declarations say (`announced_id`) and the
/// key a link is told, as the group names it (`names`), the `Declare` built by the session
/// core's builder (`multicast_tx_group_announcement`). A liveliness subscriber's Interest is
/// asked where the declarations ask liveliness (`asks_for_liveliness`), as zenoh-pico sends the
/// subscriber's `Interest` over whatever transport it holds (`liveliness`), and a write
/// filter's ask of the members' declarations where they ask filters (`asks_for_filters`), as
/// a zenoh-pico peer puts its filter's Interest on its multicast transport
/// (`vendor/zenoh-pico/src/net/filtering.c` @
/// `uint8_t flags = interest_flag | _Z_INTEREST_FLAG_RESTRICTED | _Z_INTEREST_FLAG_CURRENT;`);
/// the end of either is its `Interest(Final)` where the group was asked it. An entity's
/// retraction is told where the group's declarations retract (`retracts`), from the facts its
/// row handed as it went ([`Gone`]), by the id it was announced under and the key a link's
/// retraction names (`0` and the whole key for a literal), or, where a link is told its id
/// alone, the key it was announced on; the rest of a change is the links' alone. Best effort,
/// as a put on the group is: a key past the codec's bound is told nowhere. The group keeps no list of what it was asked: a member told
/// the end of an Interest it was not asked (one asked before this join of the group) has
/// nothing to end.
// Out of line and over the send part as a trait object: a change told now and one a plan's leg
// writes run this one body.
#[inline(never)]
fn tell_group(told: GroupDeclarations, push: &dyn GroupPush, change: &Delta<'_>) {
    let declare_form = push.declare_form();
    match *change {
        Delta::Keyexpr(id, keyexpr) => {
            let Some(declared) = core::num::NonZero::new(id) else {
                return;
            };
            if !told.declares_keyexprs() {
                return;
            }
            // One the wire cannot carry is not sent.
            multicast_tx_declaration(
                declare_form,
                GroupDeclare::Keyexpr {
                    mapping_id: declared,
                    keyexpr,
                },
                |message| push.push(message),
            );
        }
        Delta::KeyexprGone(id) if told.declares_keyexprs() => {
            multicast_tx_declaration(
                declare_form,
                GroupDeclare::UndeclareKeyexpr { mapping_id: id },
                |message| push.push(message),
            );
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
                return;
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
                return;
            }
            let wire = key.wire();
            let key = told.names(key.text(), (wire.id(), wire.suffix()));
            let _ =
                multicast_tx_group_announcement(declare_form, what, announced, key, |message| {
                    push.push(message)
                });
        }
        #[cfg(feature = "liveliness")]
        Delta::Ask {
            id,
            key,
            form,
            history,
        } if told.asks_for_liveliness() => {
            #[cfg(feature = "access-acl-multicast")]
            if told_refused(
                push,
                JudgedKind::Interest {
                    current: history,
                    future: true,
                    tokens: true,
                },
                Some(key),
            ) {
                return;
            }
            let key = told.names(key, (form.mapping, Some(form.suffix)));
            ask(
                push,
                u64::from(id),
                InterestKinds::TOKENS,
                history,
                true,
                key,
            );
        }
        Delta::Filter {
            groups: Some(filter),
            ..
        } if told.asks_for_filters() => {
            let kinds = match filter.plane {
                Plane::Subscribers => InterestKinds::SUBSCRIBERS,
                Plane::Queryables { .. } => InterestKinds::QUERYABLES,
            };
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
                return;
            }
            let key = told.names(filter.keyexpr, filter.names);
            ask(push, filter.id, kinds, true, false, key);
        }
        Delta::InterestEnds {
            id,
            groups: Some(asked),
            ..
        } if asked_on(asked, told) => {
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
                return;
            }
            multicast_tx_interest(&interest_final(id), |message| push.push(message));
        }
        // A member told the retraction of an entity it was not announced (one declared before
        // this join of the group) has nothing to retract, as a zenoh-pico peer that hears an
        // undeclaration of an id it never heard does not: the group keeps no list of what it
        // was told.
        Delta::EntityGone {
            kind,
            id,
            names,
            groups: Some(gone),
            ..
        } if told.retracts() => {
            // A retraction's writer reads no `complete` (`multicast_tx_group_retraction`).
            let what = kind.on_group(false);
            let Some(announced) = told.announced_id(what, id, gone.origin) else {
                return;
            };
            // Judged by the whole key it was announced on, which the group was told it by.
            #[cfg(feature = "access-acl-multicast")]
            if told_refused(
                push,
                JudgedKind::Declare {
                    arm: kind.judged_arm(),
                    undeclare: true,
                },
                Some(gone.key),
            ) {
                return;
            }
            // The key a link's retraction names, and the key as it was announced where a link
            // is told the id alone: a group's retraction always names one.
            let named = match names {
                Some((mapping, rest)) => (mapping, Some(rest)),
                None => (
                    gone.wire.mapping,
                    Some(gone.wire.suffix).filter(|rest| !rest.is_empty()),
                ),
            };
            let key = told.names(gone.key, named);
            let _ = multicast_tx_group_retraction(declare_form, what, announced, key, |message| {
                push.push(message)
            });
        }
        _ => {}
    }
}

/// A write filter's ask of each group's members' declarations, its texts borrowed from the
/// filter's row, which keeps the id and the name the groups are asked by ([`Delta::Filter`]).
#[cfg(test)]
pub(super) type FilterAsk<'a> = wz_session_control::FilterAsk<&'a str>;

pub(super) use wz_session_control::Asked;

/// Whether a group whose declarations are `told` was asked what `asked` names
/// (`GroupDeclarations::asks_for_filters`, `asks_for_liveliness`), and so is owed its end.
fn asked_on(asked: Asked, told: GroupDeclarations) -> bool {
    match asked {
        Asked::Filter => told.asks_for_filters(),
        Asked::Liveliness => told.asks_for_liveliness(),
    }
}

/// What a group is told of an entity retracted, its texts borrowed from the facts its row handed
/// as it went, so it is told after the row and the declarations it held went. Its kind is the
/// retraction's own (`Delta::EntityGone`).
pub(super) type Gone<'t> = wz_session_control::GroupGone<&'t str>;

/// What a group is told of the entity `facts` hands ([`Retracting`]): the traffic it took, its
/// key whole and the form the peers were told that key by, which the row's declaration may have
/// gone with.
pub(super) fn gone_of<K: KeyBacking>(facts: &Retracting<K>) -> Gone<'_> {
    Gone {
        origin: facts.origin(),
        key: facts.key(),
        wire: facts.wire_form().into(),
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
mod row_cells_tests {
    use super::*;

    /// A join renews the row's cells where they lie as a join not begun: an input marked, a stop,
    /// an end, a JOIN asked and a frame owed the next step, each left by the join before, read as
    /// none. The CONTROL is each read before the renewal. Turned
    /// red by a renewal that leaves one of them (`RowCells::renew`).
    #[test]
    fn a_join_renews_the_rows_cells_as_a_join_not_begun() {
        let mut row = RowCells::new();
        row.took.set(true);
        row.stop.set(true);
        row.write_end(MulticastOutcome::Stopped);
        row.ask_join();
        #[cfg(wz_tx_coalesce)]
        assert!(row.owe_drive() && row.owes_drive(), "CONTROL: a frame owed");
        assert!(
            row.took.get() && row.stop.get() && row.end_written(),
            "CONTROL: the join before left its marks"
        );
        row.renew();
        #[cfg(wz_tx_coalesce)]
        assert!(!row.owes_drive(), "no frame owed");
        assert!(!row.took.get() && !row.stop.get());
        assert!(!row.end_written(), "no end");
        assert!(!row.take_join_ask(), "no JOIN asked");
    }

    /// A join renews what the rules govern the join before by: its subject, its egress chain and
    /// its rate chain, so a join the session no longer governs is judged by no rule. The CONTROL
    /// is each read before the renewal. Turned red by a renewal that leaves the subject
    /// (`governs`) or the egress chain (`egress`) of the join before, or the rate chain made
    /// on its first ask.
    #[cfg(feature = "access-acl-multicast")]
    #[test]
    fn a_join_renews_what_the_rules_governed_the_join_before_by() {
        let mut row = RowCells::new();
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
        let row = RowCells::new();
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

    /// The frame a message left open is owed the session's next step once however many messages
    /// ride it, so the row is armed for the first alone, and a step that reached the stage owes
    /// none. Turned red by an owe that answers fresh twice (`RowCells::owe_drive`), or a reach that
    /// leaves the owe (`RowCells::drove`).
    #[cfg(wz_tx_coalesce)]
    #[test]
    fn a_frame_left_open_is_owed_the_next_step_once() {
        let row = RowCells::new();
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
mod split_tests {
    use super::*;
    use alloc::rc::Rc;
    use alloc::vec::Vec;
    use core::cell::RefCell;

    /// The address a member's datagrams come from.
    fn member() -> SocketAddr {
        SocketAddr::from(([192, 0, 2, 7], 7447))
    }

    /// What the half that sends was handed, in order.
    type Sent = Rc<RefCell<Vec<Vec<u8>>>>;

    /// The half that sends.
    struct Socket(Sent);

    impl GroupTransport for Socket {
        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {}

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            true
        }

        fn send_to_group(&mut self, datagram: &[u8]) {
            self.0.borrow_mut().push(datagram.to_vec());
        }

        fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
            self.0.borrow_mut().push(datagram.to_vec());
            GroupSend::Sent
        }

        // Its receive was taken out.
        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }
    }

    /// A receive half that lends a member's `b"ask"` at every receive, and says whether it failed.
    struct Half {
        failed: bool,
    }

    impl GroupReceive for Half {
        fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            f(b"ask", member());
            true
        }

        fn failed(&self) -> bool {
            self.failed
        }

        fn close(&mut self) {}
    }

    /// The face's link, opened, in a cell of its own, the session's side of it over a half that
    /// failed or not, and what the link sent.
    fn joined(
        failed: bool,
    ) -> (
        Box<FaceLinkCell<Socket>>,
        FaceLink<Socket>,
        GroupSide<Socket, Half>,
        Sent,
    ) {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let cell = Box::new(GroupLinkCell::new(Socket(Rc::clone(&sent))));
        // SAFETY: the cell is boxed, so it does not move, and the test holds it past every handle.
        let mut link = unsafe { GroupLink::at(core::ptr::NonNull::from(&*cell)) };
        assert!(link.open());
        let side = GroupSide::new(link, Half { failed });
        (cell, link, side, sent)
    }

    /// The session's side of a group reads on the half split out of its transport, apart from the
    /// cell the face sends through, in either form: a reply sent through the face's link inside
    /// the read leaves on the socket, and a receive half that failed ends the link as a lost
    /// carrier does. Turned red by a side that reads through the face's cell (the send would find
    /// it held), or a carrier that does not read the half (`GroupSide::carrier_up`).
    #[test]
    fn a_reply_sent_inside_the_sessions_read_leaves_on_the_socket() {
        let (_cell, link, mut side, sent) = joined(false);
        let mut face = link;
        let mut answered = None;
        assert!(side.recv_with(&mut |bytes, from| {
            assert_eq!((bytes, from), (&b"ask"[..], member()));
            answered = Some(face.try_send_to_group(b"reply"));
        }));
        assert_eq!(answered, Some(GroupSend::Sent));
        assert_eq!(sent.borrow().as_slice(), [b"reply".to_vec()]);
        assert!(side.carrier_up());
        let (_cell, _link, broken, _sent) = joined(true);
        assert!(!broken.carrier_up(), "a failed receive half ends the link");
    }

    /// The session's side of a group, closed as its session ends, ends the link the group's
    /// senders share at once: a send after it carries nothing, though the half that sends is let
    /// go of only by its holder. The CONTROL is the send before the close, which leaves. Turned
    /// red by a close that leaves the send half carrying until it is let go of
    /// (`GroupSide::close`, `GroupLink::end`).
    #[test]
    fn a_send_after_the_sessions_side_closed_carries_nothing() {
        use wz_session_mcu::group_drive::GroupPort;

        let (_cell, link, mut side, sent) = joined(false);
        assert_eq!(
            link.sender().send_now(b"before"),
            Some(GroupSend::Sent),
            "CONTROL: the open link carries it"
        );
        side.close();
        assert!(!link.is_open(), "the session's end is the link's");
        assert_eq!(link.sender().send_now(b"after"), None);
        assert_eq!(sent.borrow().as_slice(), [b"before".to_vec()]);
    }

    /// A receive half that holds the interface's carrier and counts the passes of its input path.
    struct Control {
        carrier: bool,
        passes: Cell<usize>,
    }

    impl GroupReceive for Control {
        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }

        fn carrier_up(&self) -> bool {
            self.carrier
        }

        fn service(&self) {
            self.passes.set(self.passes.get() + 1);
        }

        fn close(&mut self) {}
    }

    /// The session's side of a group reads its carrier and serves its input off the receive half
    /// its reader holds, and reaches nothing of the half the group's senders share for either: a
    /// half whose carrier went ends the link though the send half's is up. The CONTROL is the same
    /// side over a half whose carrier is up. Turned red by a side that reads either off the send
    /// half (`GroupSide::carrier_up`, `GroupSide::service`).
    #[test]
    fn a_sessions_side_reads_its_carrier_and_input_off_its_receive_half() {
        let (_cell, link, _side, _sent) = joined(false);
        let control = |carrier| Control {
            carrier,
            passes: Cell::new(0),
        };
        let up = GroupSide::new(link, control(true));
        assert!(up.carrier_up(), "CONTROL: the half's carrier is up");
        let down = GroupSide::new(link, control(false));
        assert!(
            !down.carrier_up(),
            "the half's carrier went, though the send half's is up"
        );
        down.service();
        assert_eq!(down.rx.passes.get(), 1, "the half served its input");
    }

    /// A send half that reaches its group at the address it holds, where it holds one.
    struct Addressed(Option<SocketAddr>);

    impl GroupTransport for Addressed {
        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {}

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            true
        }

        fn send_to_group(&mut self, _datagram: &[u8]) {}

        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }

        fn group_addr(&self) -> Option<SocketAddr> {
            self.0
        }
    }

    /// The session's side of a group names the group's address as the half the group's senders
    /// share names it, through the handle the face shares, and none where that half states none.
    /// Turned red by a side or a handle that leaves the call to the provided answer (`GroupSide`,
    /// `GroupLink`).
    #[test]
    fn a_sessions_side_names_the_groups_address_as_its_send_half_does() {
        let at = SocketAddr::from(([224, 0, 0, 1], 40_000));
        for stated in [Some(at), None] {
            let cell = Box::new(GroupLinkCell::new(Addressed(stated)));
            // SAFETY: the cell is boxed, so it does not move, and outlives the handle.
            let link = unsafe { GroupLink::at(core::ptr::NonNull::from(&*cell)) };
            let side = GroupSide::new(link, Half { failed: false });
            assert_eq!(side.group_addr(), stated);
        }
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
    /// Turned red by a read that waits in a receive that returns at once (`awaited_input` without
    /// `GroupReceive::awaits_input`), which would turn the read with no wait at all, or in the
    /// receive of a group for another socket's input.
    #[test]
    fn a_read_waits_in_a_groups_receive_only_for_its_own_input() {
        let own = LinkWait::input(WaitOn::Socket(7));
        let awaits = |rx: &Waiting, wait: &LinkWait| {
            awaited_input(rx).is_some_and(|on| LinkWait::input(on) == *wait)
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
    use wz_runtime_coop::reassembly_rx::{mcu_reassembly, CoopReassembly, Fragment, IngestOutcome};
    use wz_session_core::driver_loop::EventSink;
    use wz_session_core::extfragment::FragmentMarkers;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::link::LostCause;
    use wz_session_core::multicast_dispatch::multicast_chain_key;
    use wz_session_core::multicast_join::{encode_join_into_slice, JOIN_MAX_BYTES};
    use wz_session_core::policy::SessionPolicy;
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

        // A test hand: each unit is a take of its own.
        fn runs_on(&mut self) -> bool {
            false
        }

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

        fn runs_on(&mut self) -> bool {
            self.0.runs_on()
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

    /// What a group's transmit state counts is in words of the session's lock kind: where threads
    /// share the session under the face's locks, one thread counts a drop and another reads it with
    /// no hold of the group's send path. Turned red by counts kept in cells (`GroupTxCounts`),
    /// which no other thread may read. The one-lock form reads them under the session's lock, as
    /// one task's cells.
    #[cfg(all(feature = "std", feature = "threads", not(wz_one_lock)))]
    #[test]
    fn a_groups_counts_are_counted_on_one_thread_and_read_on_another() {
        use wz_session_mcu::group_drive::GroupTxCounts;
        type Runtime =
            super::super::LinkRuntime<Frozen, dyn wz_session_core::link::BoxedLinkDriver>;

        let counts = GroupTxCounts::<Runtime>::default();
        counts.count_drop(Priority::DEFAULT);
        counts.count_drop(Priority::DEFAULT);
        let read = std::thread::scope(|scope| {
            scope
                .spawn(|| (counts.drops(Priority::DEFAULT), counts.drops_total()))
                .join()
        });
        assert_eq!(read.ok(), Some((2, 2)), "the other thread reads both drops");
        assert!(!counts.announced(), "no JOIN left");
    }

    /// The cells of a join, left to the heap for as long as the tests run, as a session's row
    /// holds them.
    fn join_cells() -> JoinShared {
        InRow::of(alloc::boxed::Box::leak(alloc::boxed::Box::new(
            RowCells::new(),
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
                #[cfg(feature = "transport-stats")]
                stats: &*self.stats,
                #[cfg(feature = "link-times")]
                keep_alives: None,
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
                place: GroupPlace::empty(),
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
        place.open(due, row.run());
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

        // A test hand: each unit is a take of its own.
        fn runs_on(&mut self) -> bool {
            false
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
            table_of(members).members().map(|m| m.locator).collect();
        assert_eq!(
            left,
            [at_talking],
            "the silent member's lease passed at 5,001"
        );
    }

    /// The read slot waits in the receive half of the session its place holds, which goes with the
    /// session when the place lets it go, so no wait is made in a half the group no longer holds.
    /// The CONTROL is the place before a build, which holds none. Turned red by a place that hands
    /// no half, or keeps one its session let go of (`GroupPlace::receive`).
    #[test]
    fn a_places_receive_half_is_its_sessions_and_goes_with_it() {
        struct Waits;

        impl GroupReceive for Waits {
            fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
                false
            }

            fn awaits_input(&self) -> bool {
                true
            }

            fn close(&mut self) {}
        }

        let wire = Rc::new(RefCell::new(Wire::default()));
        let cell = alloc::boxed::Box::new(GroupLinkCell::new(Socket(Rc::clone(&wire))));
        // SAFETY: the cell is boxed, so it does not move, and it outlives the place, which is
        // dropped first.
        let link: FaceLink<Socket> = unsafe { GroupLink::at(core::ptr::NonNull::from(&*cell)) };
        let shared = join_cells();
        let mut place = Placed::<GroupSide<Socket, Waits>>::empty();
        assert!(place.receive().is_none(), "CONTROL: no session, no half");
        let plain = seed(&wire, &shared);
        build(
            &mut place,
            Seed {
                transport: GroupSide::new(link, Waits),
                params: plain.params,
                shared: plain.shared,
                #[cfg(feature = "transport-stats")]
                stats: plain.stats,
                due: None,
                table: plain.table,
            },
        );
        assert!(
            place.receive().is_some_and(|rx| rx.awaits_input()),
            "the session's half"
        );
        place.leave();
        assert!(place.receive().is_none(), "the half went with the session");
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

            // A test hand: each unit is a take of its own.
            fn runs_on(&mut self) -> bool {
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

            // A test hand: each unit is a take of its own.
            fn runs_on(&mut self) -> bool {
                false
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
            core::num::NonZeroUsize::MIN,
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
        place.step.as_ref().and_then(SessionStep::held_due_ms)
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
        place.leave();
        build(
            &mut place,
            Seed {
                // SAFETY: `row` outlives the place, and only the session it is lent to writes it.
                due: Some(unsafe { DueLend::new(core::ptr::NonNull::from(&row), None) }),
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
    /// step is lent, a Router of many peers as the face's is. The stop a step reads is the join's,
    /// in its cells.
    struct Shell {
        clock: CoopTime<Frozen>,
        router: RefCell<CoopReassembly>,
        /// The read's reading of the clock each step is made at.
        now_us: Cell<u64>,
    }

    impl Shell {
        fn new() -> Self {
            let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
            Self {
                clock: CoopTime::new(&runtime),
                router: RefCell::new(mcu_reassembly(&SessionPolicy::defaults())),
                now_us: Cell::new(0),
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
            X: GroupChains<GROUP_MEMBERS, crate::PeerGrowth, MemberColumns, Resume = GroupResume>,
        {
            let Placed { place, row } = placed;
            // A step of these tests has no time to wait: its run reads no clock and waits for
            // nothing.
            let (ended, _) = place.step(
                GroupClock {
                    source: &Frozen,
                    epoch: &self.clock,
                },
                core::num::NonZeroUsize::MIN,
                self.now_us.get(),
                self.now_us.get(),
                &mut Beacon,
                chains,
                &mut SinkHand(events),
                row.run(),
            );
            ended.then(|| match place.transport {
                Some(_) => row.shared.end().expect("an ended session left its end"),
                None => MulticastOutcome::Stopped,
            })
        }

        /// A chain of the member at row `member` of the dispatcher begun in the face's Router, as
        /// its first fragment begins it.
        fn open_chain(&self, member: usize) {
            let key = multicast_chain_key(member);
            let begun = self.router.borrow_mut().ingest(
                Fragment {
                    peer_key: &key,
                    reliable: true,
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
        place.leave();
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

        place.leave();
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
    /// while `run` is written or `ended` holds one).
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

        place.leave();
        shared.write_end(MulticastOutcome::Stopped);
        assert!(
            !place.vacant(&shared),
            "an empty place whose row holds an end not read yet takes no join"
        );
        assert_eq!(shared.ended.take(), Some(MulticastOutcome::Stopped));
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
        assert_eq!(
            shared.end(),
            None,
            "CONTROL: a session that runs on left no end"
        );

        shared.stop.set(true);
        assert_eq!(shell.step(&mut place), Some(MulticastOutcome::Stopped));
        assert_eq!(shared.end(), Some(MulticastOutcome::Stopped));
        place.leave();
        assert_eq!(
            shared.end(),
            Some(MulticastOutcome::Stopped),
            "the leave of the session's run keeps its end"
        );
        assert!(!place.vacant(&shared), "no join lands on an end not read");
        assert_eq!(shared.ended.take(), Some(MulticastOutcome::Stopped));
        assert_eq!(shared.ended.take(), None, "the end is taken once");

        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::Stopped),
            "an empty place steps nothing"
        );
        assert_eq!(shared.end(), None, "and leaves no end");
        assert!(place.vacant(&shared), "the end read, a join lands");
    }

    /// A look at a session's end leaves it for the face to take, however often it looks, and the
    /// take reads it once. Turned red by an `end_written` that moves the end out and does not put
    /// it back, which loses the end and lets a join land on it, or a `take_end` that leaves it.
    #[test]
    fn a_look_at_a_sessions_end_leaves_it_and_a_take_reads_it_once() {
        let cells = join_cells();
        assert!(
            !cells.end_written(),
            "CONTROL: a session joined now has no end"
        );
        cells.write_end(MulticastOutcome::Stopped);
        assert!(cells.end_written());
        assert!(cells.end_written(), "a look leaves the end");
        assert_eq!(cells.take_end(), Some(MulticastOutcome::Stopped));
        assert!(!cells.end_written(), "the end is taken");
        assert_eq!(cells.take_end(), None, "and taken once");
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
        shared.stop.set(true);
        assert_eq!(shell.step(&mut place), Some(MulticastOutcome::Stopped));
        assert_eq!(taken(&wire), ["join", "close"]);
        assert!(wire.borrow().closed, "the stop released the link");
        shared.stop.set(false);
        assert_eq!(
            shared.ended.take(),
            Some(MulticastOutcome::Stopped),
            "the step left the session's end in its cells"
        );

        let refused = Rc::new(RefCell::new(Wire {
            refuses: true,
            ..Wire::default()
        }));
        place.leave();
        build(&mut place, seed(&refused, &shared));
        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::LinkLost(LostCause::OsError(0)))
        );
        assert!(
            taken(&refused).is_empty(),
            "a link not opened is sent nothing"
        );
        assert_eq!(
            shared.ended.take(),
            Some(MulticastOutcome::LinkLost(LostCause::OsError(0)))
        );

        let gone = Rc::new(RefCell::new(Wire::default()));
        place.leave();
        build(&mut place, seed(&gone, &shared));
        assert!(shell.step(&mut place).is_none());
        gone.borrow_mut().carrier_down = true;
        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::LinkLost(LostCause::OsError(0)))
        );
        assert_eq!(taken(&gone), ["join"], "no Close on a link that went away");
    }

    /// The stop of the session a place holds (`Session::leave_group_row`), a step whose stop the join's
    /// cells ask, sends the group its Close and no beacon, reads nothing, releases the link and
    /// leaves the end in the join's cells, and a place that holds no session stops nothing. Turned
    /// red by a stop that beacons or reads (`GroupStep::begin` making its sends beside the stop),
    /// that sends no Close, or that leaves no end (`GroupPlace::step`).
    #[test]
    fn a_places_stop_sends_its_close_alone_and_leaves_the_end() {
        let shell = Shell::new();
        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = Placed::empty();
        shared.stop.set(true);
        assert_eq!(shell.step(&mut place), Some(MulticastOutcome::Stopped));
        assert_eq!(shared.end(), None, "CONTROL: an empty place leaves no end");

        build(&mut place, seed(&wire, &shared));
        wire.borrow_mut().inbound.push_back((
            member_beacon(&shell),
            SocketAddr::from(([192, 0, 2, 7], 7447)),
        ));
        shared.stop.set(true);
        assert_eq!(shell.step(&mut place), Some(MulticastOutcome::Stopped));
        assert_eq!(taken(&wire), ["close"]);
        assert_eq!(wire.borrow().inbound.len(), 1, "nothing read");
        assert!(wire.borrow().closed, "the stop released the link");
        assert_eq!(shared.end(), Some(MulticastOutcome::Stopped));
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
        place.leave();
        build(&mut place, second);
        assert!(shell.step(&mut place).is_none());
        assert_eq!(
            shell.router.borrow().max_message_bytes(),
            200,
            "the second session's own bound"
        );

        place.leave();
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
        shell.open_chain(0);
        assert!(shell.step(&mut place).is_none());
        assert_eq!(
            shell.router.borrow().active_chains(),
            1,
            "CONTROL: a session that runs on keeps its member's chain"
        );

        place.leave();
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

        shell.open_chain(0);
        shared.stop.set(true);
        assert!(shell.step(&mut place).is_some(), "the stopped session ends");
        assert_eq!(
            shell.router.borrow().active_chains(),
            0,
            "the session's end ended its own chain"
        );
    }

    /// A session's chain buffers, one of 16 bytes, left to the heap for as long as the tests run.
    fn one_chain() -> super::super::ChainSource {
        #[cfg(not(any(wz_on_use, feature = "grow-with-peers")))]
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
        #[cfg(any(wz_on_use, feature = "grow-with-peers"))]
        wz_runtime_coop::reassembly_rx::HeapChains::try_sized(16, 1, 1)
            .expect("the allocator has the chain table's count")
    }

    /// What `f` answers of the buffers the first row of `members` holds.
    fn first_row<R>(
        members: &MemberPlace,
        f: impl FnOnce(&mut <MemberColumns as wz_session_core::member_row::MemberRow>::Chains) -> R,
    ) -> R {
        // SAFETY: the table is reached on this thread alone, while no step of it is under way.
        let mut table = unsafe { members.handle() }.expect("a session built the table");
        // SAFETY: as above, so nothing of the table is handed out.
        let table = table.exclusive(unsafe { Hold::assume() });
        f(table.member_chains_mut(0).expect("the member's row"))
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
                more: true,
                priority: Priority::DEFAULT,
                markers: None,
                first_after_gap: wz_session_core::reassembly_dispatch::FirstAfterGap::Drop,
                payload: b"part",
            };
            let staged = first_row(members, |row| chains.fragment(row, first, |_| {}));
            assert_eq!(staged.rejoin, Rejoin::Staged);
            assert_eq!(chains.staging().available(), 0, "the one buffer is claimed");
        }
        let holds = |members: &MemberPlace| first_row(members, |row| row.holds(true));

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
        >>::chains(&one_chain()));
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

        place.leave();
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
        shared.stop.set(true);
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
        shell.open_chain(0);
        let chain_ms = shell.router.borrow().due_ms();
        assert_ne!(chain_ms, u64::MAX, "CONTROL: a chain begun has a deadline");
        assert!(shell.step(&mut place).is_none());
        assert_eq!(
            held_due(&place),
            Some(chain_ms.min(1_000)),
            "the first of the beacon and the chain's deadline"
        );
    }

    /// The stack's waits as the session's pace holds them: each wait for room is counted by the
    /// handle it names, with the time it asked for, and answered as `room` says.
    #[derive(Default)]
    struct Rooms {
        on_seven: core::sync::atomic::AtomicU32,
        other: core::sync::atomic::AtomicU32,
        wait_us: core::sync::atomic::AtomicU64,
        room: core::sync::atomic::AtomicBool,
    }

    /// A handle on [`Rooms`] the pace holds, so the test reads what the waits were asked.
    struct Waits(alloc::sync::Arc<Rooms>);

    impl LinkWaits for Waits {
        type Wake = wz_runtime_coop::session_drive::StackWake;

        fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}

        fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
            use core::sync::atomic::Ordering::Relaxed;
            let count = if on == WaitOn::Socket(7) {
                &self.0.on_seven
            } else {
                &self.0.other
            };
            count.fetch_add(1, Relaxed);
            self.0.wait_us.store(timeout_us, Relaxed);
            self.0.room.load(Relaxed)
        }
    }

    /// What a group's row lets go of, noted in `log` as it goes: a transport, which notes its
    /// close too, or the pace of a driver, which goes with its driver.
    struct Noted {
        log: Rc<RefCell<alloc::vec::Vec<&'static str>>>,
        gone: &'static str,
        closed: &'static str,
    }

    impl Drop for Noted {
        fn drop(&mut self) {
            self.log.borrow_mut().push(self.gone);
        }
    }

    impl GroupTransport for Noted {
        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {
            self.log.borrow_mut().push(self.closed);
        }

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            true
        }

        fn send_to_group(&mut self, _datagram: &[u8]) {}

        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }
    }

    impl Pace for Noted {
        fn pass(&self) {}

        fn now_us(&self) -> u64 {
            0
        }

        fn wait_room(&self, _room: WaitOn, _wait_us: u64) -> bool {
            true
        }
    }

    /// A transmit state of a test's group row.
    type RowCore = GroupCore<dyn wz_session_core::link::BoxedLinkDriver, Frozen, Noted>;

    /// A row's driver made, the first half of its join (`ReadyDriver::over`).
    type RowHeld = ReadyDriver<Noted, DriverPace<Noted>>;

    /// The transmit state of a made driver, the second half of its join (`ReadyDriver::placed`).
    fn made(held: RowHeld) -> RowCore {
        held.placed(&params(), &SessionLimits::BUILD)
    }

    /// What makes a transmit state over a row's transport, its driver waiting with `pace` and
    /// keeping what a full socket refuses where the build keeps it.
    fn joined_over(pace: Noted) -> impl FnOnce(FaceLink<Noted>) -> Option<RowHeld> {
        move |link| {
            ReadyDriver::over(link, &params(), true, move |sender| DriverPace {
                pace: PlacedRef::of_static(alloc::boxed::Box::leak(alloc::boxed::Box::new(pace))),
                room: None,
                link: sender,
            })
        }
    }

    /// A group's place in the face table's groups' range holds no life of a link and nothing a
    /// life left of one, as its joins keep their own (`JoinLife`). CONTROL: a link's life and
    /// what it left each take room. Turned red by a group's row whose `Life` or `Up` is a link's
    /// (`GroupRec`'s parts).
    #[test]
    fn a_groups_place_lays_no_life_and_nothing_its_life_left_of_a_link() {
        type Rec = GroupRec<
            dyn wz_session_core::link::BoxedLinkDriver,
            Frozen,
            wz_runtime_coop::group_transport::NoGroup,
            wz_capi_port::PortCallbacks,
        >;
        let place = core::mem::size_of::<wz_session_core::peer_row::PeerLocked<Rec>>();
        let life = core::mem::size_of::<wz_session_core::link_life::FaceLife>();
        let up = core::mem::size_of::<wz_session_core::face_table::FaceUp>();
        assert!(
            life > 0 && up > 0,
            "CONTROL: a link's life and what it left take room"
        );
        assert!(
            place < life && place < up,
            "a group's place ({place} B) holds neither a life ({life} B) nor what one left ({up} B)"
        );
    }

    /// The session's groups' rows hold a row for each group its config states, made at the open,
    /// holding no join until one is held in it, and the face table's groups' range over them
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
        #[cfg(not(wz_on_use))]
        let table = {
            use wz_session_core::bounded::{Arena, ARENA_ALIGN};

            #[derive(Clone, Copy)]
            #[repr(C, align(16))]
            struct Block([u8; ARENA_ALIGN]);

            let bytes = Arena::stride_bytes(
                2,
                core::mem::size_of::<
                    GroupPeerRow<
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
            let mut arena =
                unsafe { Arena::over_zeroed(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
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
            let laid = unsafe { Laid::over(&arena) };
            let rows = Table::laid_rows(&laid, at, 2);
            Table::over(rows, 2, &chains, member_keys())
        };
        #[cfg(wz_on_use)]
        let chains = wz_runtime_coop::reassembly_rx::HeapChains::try_sized(16, 1, 1)
            .expect("the allocator has the chain table's count");
        #[cfg(wz_on_use)]
        // Counted as the plan counts the groups a config names, the one way an open counts them.
        let table = Table::counted(crate::arena::group_rows(2), &chains, member_keys())
            .expect("the allocator holds the rows");
        let places = table.places();
        let groups = Groups::of(&places);
        let first = groups.slot(0).expect("the first group's row");
        let row = places.row(0).expect("the range reaches the first row");
        let (row_at, slot_at) = (row.as_ptr() as usize, first.slot() as *const _ as usize);
        assert!(
            slot_at >= row_at
                && slot_at
                    < row_at
                        + core::mem::size_of::<
                            GroupPeerRow<
                                dyn wz_session_core::link::BoxedLinkDriver,
                                Frozen,
                                wz_runtime_coop::group_transport::NoGroup,
                                wz_capi_port::PortCallbacks,
                            >,
                        >(),
            "the group's part lies inside its row of the range"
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
        assert!(changed.into_group_mut(first_key).is_none());
        assert!(groups.key(2).is_none(), "no key past the config's groups");
        assert!(
            group_place(2).and_then(|at| groups.key_at(at)).is_none(),
            "no key at a place past the config's groups"
        );
        let none = Table::no_places();
        assert!(none.row(0).is_none(), "a range over no row reaches none");
        assert!(Groups::of(&none).slot(0).is_none());
    }

    /// What a test's join is: the group's first place, no waits, nothing its endpoint states.
    fn test_facts() -> JoinFacts {
        JoinFacts {
            face: HeldFace::new(FIRST_GROUP_PLACE, 0),
            answering: Answering {
                row: 0,
                told: GroupDeclarations::Entities,
                form: DeclareForm::of(DeclareQosExt::Stamped),
            },
            #[cfg(feature = "queryable")]
            generation: 0,
            awaited: None,
            input: None,
            #[cfg(any(
                feature = "host-locators",
                all(feature = "admin-space", feature = "listen")
            ))]
            listed_at: None,
            #[cfg(feature = "link-times")]
            keep_alives: None,
            #[cfg(feature = "transport-shm")]
            shm: false,
        }
    }

    /// A handle on the cells `row` holds, which the test reads across the row's placements as a
    /// join's handles do.
    fn cells_of<K: ?Sized + DynSink, C: ClockSource, G>(row: &GroupRow<K, C, G>) -> JoinShared {
        // SAFETY: the row lies on the test's frame past the handle, and its cells are reached
        // through shared references alone.
        unsafe { InRow::at(core::ptr::NonNull::from(row.cells())) }
    }

    /// A group's row keeps a join in place until another replaces it: a join whose transmit state
    /// was not made closes its transport and leaves the join before's state and cells, a join
    /// made replaces the state and renews the cells where they lie, which a handle of the join
    /// before then reaches, and the row lets its transport go as it goes. The driver holds the
    /// session's pace by a handle that counts nothing, so its own drop leaves no mark here. Turned
    /// red by a row that lets the join before go ahead of the transmit state made, renews the cells
    /// for a refused join, keeps a made join's cells as the join before left them, or leaves a
    /// refused join's transport open (`GroupRow::place`).
    #[test]
    fn a_groups_row_replaces_a_join_in_place_and_closes_a_refused_joins_transport() {
        let log: Rc<RefCell<alloc::vec::Vec<&'static str>>> = Rc::default();
        let noted = |gone, closed| Noted {
            log: Rc::clone(&log),
            gone,
            closed,
        };
        let row = GroupRow::<dyn wz_session_core::link::BoxedLinkDriver, Frozen, Noted>::vacant();
        // SAFETY: the row lies on this frame past every handle the test makes of it, and no
        // reference made through one is live across a placement.
        unsafe {
            row.place(
                noted("first transport", "first closed"),
                test_facts(),
                joined_over(noted("first pace", "")),
                made,
            )
        }
        .expect("the heap takes the driver");
        let first = cells_of(&row);
        first.stop.set(true);
        assert!(log.borrow().is_empty(), "CONTROL: nothing went");

        // SAFETY: as above.
        let refused = unsafe {
            row.place(
                noted("second transport", "second closed"),
                test_facts(),
                |_link| None,
                made,
            )
        };
        assert!(refused.is_none());
        assert_eq!(*log.borrow(), ["first transport", "second closed"]);
        assert!(
            first.stop.get(),
            "the join before's cells stay as it left them"
        );

        // SAFETY: as above.
        unsafe {
            row.place(
                noted("third transport", ""),
                test_facts(),
                joined_over(noted("third pace", "")),
                made,
            )
        }
        .expect("the heap takes the driver");
        let third = cells_of(&row);
        assert_eq!(
            *log.borrow(),
            ["first transport", "second closed", "second transport"]
        );
        assert!(
            core::ptr::eq(&*first, &*third),
            "a handle of the join before reaches the join that replaced it"
        );
        assert!(!first.stop.get(), "the join made renewed the cells");
        log.borrow_mut().clear();
        drop(row);
        assert_eq!(*log.borrow(), ["third transport"]);
    }

    /// A join refused at its driver's hold makes no transmit state and leaves the state and the
    /// cells of the join before in place, read through that join's handles: the refusal comes
    /// before anything of the join before is let go of. The CONTROL is the join before's state and
    /// cells, read before the refusal. Turned red by a row that lets the state go or renews the
    /// cells ahead of the hold, or makes a state for a join whose hold refused it
    /// (`GroupRow::place`).
    #[test]
    fn a_refused_join_leaves_the_join_befores_state_in_place() {
        let log: Rc<RefCell<alloc::vec::Vec<&'static str>>> = Rc::default();
        let noted = |gone, closed| Noted {
            log: Rc::clone(&log),
            gone,
            closed,
        };
        let row = GroupRow::<dyn wz_session_core::link::BoxedLinkDriver, Frozen, Noted>::vacant();
        // SAFETY: the row lies on this frame past every handle the test makes of it, and no
        // reference made through one is live across a placement.
        unsafe {
            row.place(
                noted("first transport", ""),
                test_facts(),
                joined_over(noted("first pace", "")),
                made,
            )
        }
        .expect("the heap takes the driver");
        // SAFETY: the row lies on this frame past the handle, and its state is read through shared
        // references alone.
        let state = unsafe { InRow::at(core::ptr::NonNull::from(row.core())) };
        let cells = cells_of(&row);
        assert!(!state.announced(), "CONTROL: the state before is read");
        cells.ask_join();
        assert!(
            cells.join_asked.load(core::sync::atomic::Ordering::Relaxed),
            "CONTROL: the cells before are read"
        );
        let mut made_any = false;
        // SAFETY: as above.
        let refused = unsafe {
            row.place(
                noted("second transport", "second closed"),
                test_facts(),
                |_link| None,
                |held: RowHeld| {
                    made_any = true;
                    made(held)
                },
            )
        };
        assert!(refused.is_none(), "the hold refused the join");
        assert!(!made_any, "a refused join makes no transmit state");
        assert!(!state.announced(), "the state before is read where it lies");
        assert!(
            cells.join_asked.load(core::sync::atomic::Ordering::Relaxed),
            "the cells before stay"
        );
        assert_eq!(
            *log.borrow(),
            ["first transport", "second closed"],
            "only the transport went: the refused join's own closed"
        );
    }

    /// A first join refused at its driver's hold, with no join before it, closes its transport and
    /// lets it go at once, as nothing reaches it, and the row holds no join: nothing to run again
    /// on, and a join placed after it is the row's first, let go of with the row. Turned red by a
    /// row that keeps the refused transport with nothing marking it (`GroupRow::place` leaving it
    /// where no join was held before), which the row's drop then never lets go of, or one that
    /// reads the refused join as held (`GroupRow::holds`).
    #[test]
    fn a_first_join_refused_lets_its_transport_go_and_the_row_holds_nothing() {
        let log: Rc<RefCell<alloc::vec::Vec<&'static str>>> = Rc::default();
        let noted = |gone, closed| Noted {
            log: Rc::clone(&log),
            gone,
            closed,
        };
        let row = GroupRow::<dyn wz_session_core::link::BoxedLinkDriver, Frozen, Noted>::vacant();
        // SAFETY: the row lies on this frame past every handle the test makes of it, and no
        // reference made through one is live across a placement.
        let refused = unsafe {
            row.place(
                noted("first transport", "first closed"),
                test_facts(),
                |_link| None,
                made,
            )
        };
        assert!(refused.is_none(), "the hold refused the join");
        assert_eq!(
            *log.borrow(),
            ["first closed", "first transport"],
            "closed, then let go of"
        );
        assert!(row.params().is_none(), "the row holds no join");
        // SAFETY: as above.
        unsafe {
            row.place(
                noted("second transport", ""),
                test_facts(),
                joined_over(noted("second pace", "")),
                made,
            )
        }
        .expect("the heap takes the driver");
        assert!(row.params().is_some(), "CONTROL: the join placed is held");
        log.borrow_mut().clear();
        drop(row);
        assert_eq!(*log.borrow(), ["second transport"]);
    }

    /// A join again runs on the parameters the join before it ran on, which the row keeps with
    /// that join's transmit state (`JoinOf::Again`): none before the group's first join, the
    /// made join's after it, and still those after a join refused at its hold. The CONTROL is the
    /// first join's state, read where it lies. Turned red by a row that answers parameters before
    /// its first join, or loses them with a refused join (`GroupRow::params`).
    #[test]
    fn a_join_again_reads_the_parameters_the_join_before_ran_on() {
        let log: Rc<RefCell<alloc::vec::Vec<&'static str>>> = Rc::default();
        let noted = |gone, closed| Noted {
            log: Rc::clone(&log),
            gone,
            closed,
        };
        let row = GroupRow::<dyn wz_session_core::link::BoxedLinkDriver, Frozen, Noted>::vacant();
        assert!(
            row.params().is_none(),
            "no join placed: nothing to run again on"
        );
        // SAFETY: the row lies on this frame past every handle the test makes of it, and no
        // reference made through one is live across a placement.
        unsafe {
            row.place(
                noted("first transport", ""),
                test_facts(),
                joined_over(noted("first pace", "")),
                made,
            )
        }
        .expect("the heap takes the driver");
        assert_eq!(
            row.core().params(),
            &params(),
            "CONTROL: the first join's state"
        );
        assert_eq!(row.params(), Some(&params()), "the first join's");
        // SAFETY: as above.
        let refused = unsafe {
            row.place(
                noted("second transport", "second closed"),
                test_facts(),
                |_link| None,
                made,
            )
        };
        assert!(refused.is_none(), "the hold refused the join");
        assert_eq!(
            row.params(),
            Some(&params()),
            "a refused join leaves the parameters of the join before"
        );
    }

    /// A group's driver waits for its socket's room with the stack's waits, which the session's
    /// pace holds: the wait is the stack's on the handle the face named, for the time the driver
    /// asked, answered as the stack answers; a socket that names no room is written with no wait
    /// asked. Turned red by a pace that waits on another handle, for another time, or answers other
    /// than its stack (`ClockPace::wait_room`), or a driver that waits past the pace.
    #[test]
    fn a_drivers_wait_for_room_is_the_stacks_through_the_sessions_pace() {
        use core::sync::atomic::Ordering::Relaxed;

        let rooms = alloc::sync::Arc::new(Rooms::default());
        let cell = alloc::boxed::Box::new(GroupLinkCell::new(Socket(Rc::new(RefCell::new(
            Wire::default(),
        )))));
        // SAFETY: the cell is boxed, so it does not move, and the test holds it past every pace.
        let link: FaceLink<Socket> = unsafe { GroupLink::at(core::ptr::NonNull::from(&*cell)) };
        let pace = |room| DriverPace {
            pace: PlacedRef::of_static(alloc::boxed::Box::leak(alloc::boxed::Box::new(
                ClockPace {
                    clock: Frozen,
                    waits: Waits(alloc::sync::Arc::clone(&rooms)),
                },
            ))),
            room,
            link: link.sender(),
        };
        let named = pace(Some(WaitOn::Socket(7)));
        assert!(!named.wait_writable(1_500), "the stack's answer: no room");
        rooms.room.store(true, Relaxed);
        assert!(named.wait_writable(2_500));
        assert_eq!(rooms.on_seven.load(Relaxed), 2);
        assert_eq!(
            rooms.wait_us.load(Relaxed),
            2_500,
            "for the time the driver asked"
        );

        assert!(
            pace(None).wait_writable(1_000),
            "CONTROL: no room named, no wait"
        );
        assert_eq!(
            (rooms.on_seven.load(Relaxed), rooms.other.load(Relaxed)),
            (2, 0)
        );
    }
}

#[cfg(all(test, wz_on_use))]
mod on_use_row_tests {
    use super::*;

    /// Where the tables take their memory on use, a group's row holds none of its members' rows
    /// before a member comes: the member table, whose rows hold the members' rejoin buffers, takes
    /// a row at the member's first use, as every other on-use table does, so a group of one member
    /// holds one member's row and not the build's bound of them. Turned red by a member table that
    /// lays out every row of the bound inside the group's row.
    #[test]
    fn an_on_use_group_row_holds_no_member_row_before_a_member() {
        let table = core::mem::size_of::<MemberPlace>();
        let rejoin = core::mem::size_of::<MemberRejoin>();
        let cells = core::mem::size_of::<RowCells>();
        assert!(
            table.saturating_add(rejoin) <= 1024,
            "member table {table} B, rejoin {rejoin} B, row cells {cells} B, for {GROUP_MEMBERS} \
             members"
        );
    }
}

#[cfg(test)]
mod join_life_tests {
    use super::{wake_by, GroupOpen, JoinLife, JoinMove, JoinPhase, JoinRead, JoinStep, JoinTimes};
    #[cfg(feature = "group-join-retry")]
    use wz_session_core::link_life::OpenRetry;
    #[cfg(any(feature = "group-join-retry", feature = "link-times"))]
    use wz_session_core::link_life::PaceRule;

    /// A lost group joined again 5 ms after; with `group-join-retry`, a join and its first step
    /// by 1 ms and a join refused before any was up tried once.
    const TIMES: JoinTimes = JoinTimes {
        #[cfg(feature = "group-join-retry")]
        open_us: 1_000,
        #[cfg(feature = "group-join-retry")]
        attempt_us: 0,
        #[cfg(all(feature = "group-join-retry", feature = "link-settings"))]
        bound_us: None,
        redial_us: Some(5_000),
        #[cfg(feature = "group-join-retry")]
        retry: OpenRetry::Once,
        #[cfg(feature = "group-join-retry")]
        pace: PaceRule::PICO,
        #[cfg(feature = "link-times")]
        stated: None,
    };

    /// What a look reads where the stack answered `waiting` and the join's session runs.
    fn answered(waiting: Option<GroupOpen>) -> JoinRead {
        JoinRead {
            waiting,
            finished: Some(false),
            ..JoinRead::default()
        }
    }

    /// What a look reads after a step that ran on past the join's first.
    const RAN_ON: JoinRead = JoinRead {
        waiting: None,
        finished: Some(false),
        ended: false,
        ran_on: true,
    };

    /// What a look reads of a join whose session ended, before it reads the end.
    const ENDED: JoinRead = JoinRead {
        waiting: None,
        finished: Some(true),
        ended: true,
        ran_on: false,
    };

    /// What a look reads where the row holds no join and no end is unread.
    const NONE_HELD: JoinRead = JoinRead {
        waiting: None,
        finished: None,
        ended: false,
        ran_on: false,
    };

    fn step(step: JoinStep) -> JoinMove {
        JoinMove {
            step,
            give_up: false,
            stop: false,
            up: false,
        }
    }

    /// A life whose open's join the stack made at 0 and whose session went past its first step.
    fn up() -> JoinLife {
        let mut life = JoinLife::NEW;
        let _ = life.look(answered(Some(GroupOpen::Joined)), &TIMES, 0);
        let _ = life.look(RAN_ON, &TIMES, 10);
        life
    }

    /// The open's join made at once waits for its session's first step (by the open's timeout
    /// with `group-join-retry`) and is up once a step ran on past it; lost, it is joined again
    /// past the reopen wait, as zenoh-pico's failed group is reopened by its reopen task, a join
    /// asked of the engine where the row holds none, and that join waits for its first step
    /// again. Turned red by a join made read as up before its first step (`JoinPhase::Joined`
    /// skipped), a lost group not joined again (`JoinLife::lost` resting with a redial), or a
    /// join again asked before its wait is over.
    #[test]
    fn a_lost_group_is_joined_again_past_the_reopen_wait() {
        let mut life = JoinLife::NEW;
        assert_eq!(
            life.look(answered(Some(GroupOpen::Joined)), &TIMES, 0),
            step(wake_by(1_000)),
            "the join made, its first step waited for"
        );
        let mut moved = step(JoinStep::Wake(None));
        moved.up = true;
        assert_eq!(
            life.look(RAN_ON, &TIMES, 10),
            moved,
            "up once a step ran on"
        );
        assert!(life.marked(JoinLife::JOINED_ONCE), "CONTROL: a join was up");
        assert_eq!(
            life.look(ENDED, &TIMES, 100),
            step(JoinStep::Wake(Some(5_100))),
            "lost: joined again past the reopen wait"
        );
        assert_eq!(
            life.look(NONE_HELD, &TIMES, 5_099),
            step(JoinStep::Wake(Some(5_100))),
            "nothing before the wait is over"
        );
        assert_eq!(
            life.look(NONE_HELD, &TIMES, 5_100),
            step(JoinStep::Join),
            "the join again asked of the engine"
        );
        assert_eq!(
            life.look(answered(Some(GroupOpen::Joined)), &TIMES, 5_200),
            step(wake_by(6_200)),
            "the join again made, its first step waited for again"
        );
    }

    /// A join asked of the engine that leaves the row holding none is refused: the life walks on
    /// past it rather than asking again in the same look. Turned red by a second ask
    /// (`JoinPhase::Asking` read as `Waiting`).
    #[test]
    fn a_join_asked_once_and_not_held_is_refused() {
        let mut life = up();
        let _ = life.look(ENDED, &TIMES, 100);
        assert_eq!(life.look(NONE_HELD, &TIMES, 5_100), step(JoinStep::Join));
        assert_eq!(
            life.look(NONE_HELD, &TIMES, 5_100),
            step(JoinStep::Wake(Some(10_100))),
            "refused: joined again past the next reopen wait"
        );
    }

    /// A join refused where the session of the join before is still unread is refused at once,
    /// with no join asked of the engine, which would find the group's place held. Turned red by
    /// a join asked while the end is unread (`JoinLife::ask` reading the answer alone).
    #[test]
    fn a_join_is_refused_while_the_end_before_it_is_unread() {
        let mut life = up();
        let _ = life.look(ENDED, &TIMES, 100);
        let unread = JoinRead {
            finished: Some(true),
            ..NONE_HELD
        };
        assert_eq!(
            life.look(unread, &TIMES, 5_100),
            step(JoinStep::Wake(Some(10_100))),
            "refused, no join asked"
        );
    }

    /// A join the stack has not answered by the open's timeout is given up, and one made whose
    /// session did not go past its first step by then is stopped; before any join was up, with the
    /// retry over, the session goes on without the group where it rests unreached, and ends
    /// otherwise. Turned red by a deadline not kept (`JoinPhase::Asked` or `Joined` waiting on),
    /// or a refusal before any join was up joined again past the reopen wait.
    #[cfg(feature = "group-join-retry")]
    #[test]
    fn a_join_not_up_by_the_open_timeout_rests_or_ends_the_session() {
        for rests in [true, false] {
            let end = if rests { JoinStep::Rest } else { JoinStep::End };
            let mut life = JoinLife::NEW;
            life.mark(JoinLife::RESTS_UNREACHED, rests);
            assert_eq!(
                life.look(answered(Some(GroupOpen::UnderWay)), &TIMES, 0),
                step(JoinStep::Wake(Some(1_000))),
                "under way: given up at the open's timeout"
            );
            let mut moved = step(end);
            moved.give_up = true;
            assert_eq!(
                life.look(answered(Some(GroupOpen::UnderWay)), &TIMES, 1_000),
                moved,
                "rests {rests}: the join given up"
            );
            let mut life = JoinLife::NEW;
            life.mark(JoinLife::RESTS_UNREACHED, rests);
            let _ = life.look(answered(Some(GroupOpen::Joined)), &TIMES, 0);
            let mut moved = step(end);
            moved.stop = true;
            assert_eq!(
                life.look(answered(None), &TIMES, 1_000),
                moved,
                "rests {rests}: the join stopped"
            );
            assert_eq!(
                life.phase(),
                if rests {
                    JoinPhase::Rested
                } else {
                    JoinPhase::Ended
                }
            );
        }
    }

    /// A join refused before any was up is tried again at the pace of the open's retry while it
    /// lasts. Turned red by a retry that waits the reopen wait, or none.
    #[cfg(feature = "group-join-retry")]
    #[test]
    fn a_join_refused_before_any_was_up_is_tried_again_at_the_retry_pace() {
        let times = JoinTimes {
            retry: OpenRetry::For { ms: 10_000 },
            ..TIMES
        };
        let mut life = JoinLife::NEW;
        assert_eq!(
            life.look(answered(Some(GroupOpen::Refused)), &times, 0),
            step(JoinStep::Wake(Some(100_000))),
            "the retry's first wait"
        );
    }

    /// Without `group-join-retry`, as zenoh-pico's open of a group: a join under way and a join
    /// made whose session has not gone past its first step are waited for with no deadline, and a
    /// join that comes to nothing before any was up goes to the session at once, which goes on
    /// without the group where it rests unreached and ends otherwise, with no join tried again.
    /// Turned red by a deadline kept (`wake_by` naming a time, `JoinLife::deadline_from` a
    /// bound), or a join tried again before any was up (`JoinLife::walk_on` reading a retry).
    #[cfg(not(feature = "group-join-retry"))]
    #[test]
    fn a_join_not_up_waits_with_no_deadline_and_a_refusal_goes_to_the_session() {
        let mut life = JoinLife::NEW;
        assert_eq!(
            life.look(answered(Some(GroupOpen::UnderWay)), &TIMES, 0),
            step(JoinStep::Wake(None)),
            "under way: waited for an answer"
        );
        assert_eq!(
            life.look(answered(Some(GroupOpen::UnderWay)), &TIMES, u64::MAX - 1),
            step(JoinStep::Wake(None)),
            "under way: never given up"
        );
        assert_eq!(
            life.look(answered(Some(GroupOpen::Joined)), &TIMES, u64::MAX - 1),
            step(JoinStep::Wake(None)),
            "made: its first step waited for"
        );
        assert_eq!(
            life.look(answered(None), &TIMES, u64::MAX - 1),
            step(JoinStep::Wake(None)),
            "made: never stopped"
        );
        for rests in [true, false] {
            let mut life = JoinLife::NEW;
            life.mark(JoinLife::RESTS_UNREACHED, rests);
            assert_eq!(
                life.look(answered(Some(GroupOpen::Refused)), &TIMES, 0),
                step(if rests { JoinStep::Rest } else { JoinStep::End }),
                "rests {rests}: refused, gone to the session"
            );
        }
    }

    /// A lost group whose end warrants no join again, or whose session joins nothing again, rests.
    /// Turned red by a rest not read (`JoinLife::rests_lost`), or a loss with no redial that ends
    /// the session.
    #[test]
    fn a_lost_group_rests_where_it_joins_nothing_again() {
        let mut life = up();
        let mut life_no_redial = life;
        life.mark(JoinLife::RESTS_LOST, true);
        assert_eq!(life.look(ENDED, &TIMES, 100), step(JoinStep::Rest));
        let mut times = TIMES;
        times.redial_us = None;
        assert_eq!(
            life_no_redial.look(ENDED, &times, 100),
            step(JoinStep::Rest)
        );
        assert_eq!(life_no_redial.phase(), JoinPhase::Rested);
    }

    /// A join seated in the row clears what the join before it read and owed and takes its own
    /// asks, and keeps the life across it: the life's phase, and whether a join was up. Turned red
    /// by a seat that leaves the join before's end read (`JoinLife::seat` keeping `END_READ`),
    /// its answer or its step that ran on, or one that clears a mark of the life's.
    #[test]
    fn a_join_seated_reads_nothing_of_the_join_before_and_keeps_the_life() {
        let mut life = up();
        life.waiting = Some(GroupOpen::Refused);
        life.mark(
            JoinLife::RAN_ON | JoinLife::END_READ | JoinLife::RESTS_LOST,
            true,
        );
        let phase = life.phase();
        life.seat(true, false);
        assert_eq!(life.waiting, None, "no answer of the join before");
        assert!(!life.marked(JoinLife::RAN_ON), "no step of the join before");
        assert!(!life.marked(JoinLife::END_READ), "no end read");
        assert!(
            life.marked(JoinLife::KEYEXPR_ASK_OWED),
            "its own keyexpr ask"
        );
        assert!(life.marked(JoinLife::JOINED_ONCE), "CONTROL: a join was up");
        assert!(
            life.marked(JoinLife::RESTS_LOST),
            "CONTROL: the life's own mark"
        );
        assert_eq!(life.phase(), phase, "CONTROL: the phase kept");
        assert!(
            life.take_mark(JoinLife::KEYEXPR_ASK_OWED),
            "the ask taken once"
        );
        assert!(!life.marked(JoinLife::KEYEXPR_ASK_OWED), "and owed no more");
    }

    /// The life holds every phase with its time, its marks beside it, in 16 bytes on a 64-bit host
    /// where the build has no retry: its time, and its stand, answer, marks and rounds beside it. Turned red by a phase read back other than set
    /// (`JoinLife::set_phase`, `JoinLife::phase`), or a life that grows past them.
    #[test]
    fn a_life_holds_each_phase_and_its_time_in_its_bytes() {
        for phase in [
            JoinPhase::Idle,
            JoinPhase::Asking,
            JoinPhase::Asked { deadline_us: 7 },
            JoinPhase::Joined { deadline_us: 8 },
            JoinPhase::Up,
            JoinPhase::Waiting { until_us: 9 },
            JoinPhase::Rested,
            JoinPhase::Ended,
        ] {
            let mut life = JoinLife::NEW;
            life.mark(JoinLife::JOINED_ONCE, true);
            life.set_phase(phase);
            assert_eq!(life.phase(), phase);
            assert!(
                life.marked(JoinLife::JOINED_ONCE),
                "{phase:?}: the mark kept"
            );
        }
        #[cfg(all(not(feature = "group-join-retry"), target_pointer_width = "64"))]
        assert_eq!(core::mem::size_of::<JoinLife>(), 16);
    }

    /// What brings the life something apart from its time: its open, an end, a late answer, a
    /// first step run past. The CONTROL is a step that ran on with the join up, which brings
    /// nothing. Turned red by a first look not read as the open, or a step past the first read
    /// as a move of a join that is up.
    #[test]
    fn a_group_brings_its_life_the_open_its_end_its_answer_and_its_first_step() {
        assert!(JoinLife::NEW.brings(&NONE_HELD), "the open");
        let mut life = JoinLife::NEW;
        let _ = life.look(answered(Some(GroupOpen::UnderWay)), &TIMES, 0);
        assert!(
            life.brings(&answered(Some(GroupOpen::Joined))),
            "a late answer"
        );
        assert!(
            life.brings(&answered(Some(GroupOpen::Refused))),
            "a late refusal"
        );
        assert!(
            !life.brings(&answered(Some(GroupOpen::UnderWay))),
            "under way"
        );
        let _ = life.look(answered(Some(GroupOpen::Joined)), &TIMES, 10);
        assert!(life.brings(&RAN_ON), "a step past the join's first");
        let life = up();
        assert!(life.brings(&ENDED), "an end");
        assert!(!life.brings(&RAN_ON), "CONTROL: a step with the join up");
    }

    /// A group whose endpoint states the waits between its tries waits those after a round,
    /// counted from its open again once a join was up. Turned red by the session's wait read where
    /// the endpoint states one (`JoinLife::end_round`).
    #[cfg(feature = "link-times")]
    #[test]
    fn a_group_waits_what_its_endpoint_states_after_a_round() {
        let stated = PaceRule::PICO;
        let times = JoinTimes {
            stated: Some(stated),
            ..TIMES
        };
        let mut life = up();
        assert_eq!(
            life.look(ENDED, &times, 100),
            step(JoinStep::Wake(Some(100 + stated.round_wait_us(0))))
        );
    }
}

#[cfg(test)]
mod group_row_tests {
    use super::{group_place, group_row, FIRST_GROUP_PLACE};

    /// The row a group's place names is the row the place was given for, and a place before the
    /// groups' names none. Turned red by a row read off a place without the dial role's place
    /// taken off it, which names the open's refusal of a group by the wrong row.
    #[test]
    fn a_groups_place_names_the_row_it_was_placed_for() {
        for row in 0..3 {
            assert_eq!(group_place(row).and_then(group_row), Some(row));
        }
        assert_eq!(group_row(FIRST_GROUP_PLACE), Some(0));
        assert_eq!(
            group_row(0),
            None,
            "CONTROL: the dial role's place names no group"
        );
    }
}
