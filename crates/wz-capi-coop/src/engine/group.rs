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
use core::cell::RefCell;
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
use wz_session_core::bounded::{BoundedVec, KeyBacking};
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::{Lent, Placer, UnmadeTable};
use wz_session_core::caps;
use wz_session_core::declare_ext_qos::DeclareForm;
use wz_session_core::driver_loop::IterationEvent;
use wz_session_core::group_hold::Hold;
#[cfg(feature = "reassembly-router")]
use wz_session_core::group_step::ChosenChains;
use wz_session_core::interest_build::InterestKinds;
use wz_session_core::lent_control::{declare_kexpr, interest_exact, interest_final};
use wz_session_core::link::SessionRuntime;
use wz_session_core::link_life::{LinkInput, LinkPhase};
use wz_session_core::metadata::PushMetadata;
use wz_session_core::multicast_dispatch::MulticastConfig;
use wz_session_core::multicast_params::{MulticastOutcome, MulticastParams};
use wz_session_core::multicast_peer_lost::{MulticastPeerId, MulticastPeerLostReason};
#[cfg(feature = "queryable")]
use wz_session_core::multicast_reply_sink::MulticastReplySink;
#[cfg(feature = "transport-stats")]
use wz_session_core::multicast_stats::GroupStats;
use wz_session_core::multicast_tx::{
    multicast_tx_declaration, multicast_tx_group_announcement, multicast_tx_group_retraction,
    multicast_tx_interest, multicast_tx_publication, GroupDeclare,
};
#[cfg(any(
    feature = "transport-shm",
    feature = "access-acl-multicast",
    feature = "router",
    all(
        test,
        feature = "std",
        feature = "app-transport",
        feature = "transport-stats"
    )
))]
use wz_session_core::owned_send::with_send;
use wz_session_core::placed::PlacedRef;
use wz_session_core::policy::DeclareQosExt;
use wz_session_core::qos::Priority;
#[cfg(feature = "queryable")]
use wz_session_core::response_sink::ResponseSink;
use wz_session_core::sample::SampleKind;
use wz_session_core::send_place::PlaceWire;
use wz_session_core::session_tables::{Plane, Retracting, WireForm};
use wz_session_core::table_growth::{GrownRows, TableGrowth};
use wz_session_core::transport_tx::OutboundMessage;
use wz_session_core::tx_deadline::PushOutcome;
use {
    super::direct::LinkWord,
    crate::atomic::{AtomicBool, Ordering},
    wz_runtime_coop::CoopTime,
    wz_session_core::driver_loop::EventSink,
    wz_session_core::due_word::DueLend,
    wz_session_core::face_read::{FaceRead, FaceRx},
    wz_session_core::group_step::{
        GroupChains, GroupHost, GroupStepReads, OwnSends, StepInput, StepParts,
    },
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
/// members it admitted. One table for both forms of the session, so a holder reads either alike. What the session's watchers of its faces are told of the members is
/// the face table's: each member is a peer row of the group's face there.
#[cfg(any(feature = "query", feature = "publish-fallback", test))]
type MemberTable =
    wz_session_core::multicast_dispatch::MulticastDispatcher<GROUP_MEMBERS, crate::PeerGrowth>;

/// Where a group's member table lies for as long as the session does: in the group's row of the
/// session's table of groups ([`GroupSlot`]), built there once and renewed for each session after
/// (`TablePlace`), so no session of the group takes its kilobytes of the heap.
type MemberPlace =
    wz_session_core::multicast_dispatch::TablePlace<GROUP_MEMBERS, crate::PeerGrowth>;

/// What a group's index of its members hashes the addresses they send from under: the keys the
/// session draws once from its entropy source at its open (`crate::PeerGrowth`'s, nothing where
/// the table keeps no index), which every group's member table of the session is made with.
pub(super) type MemberKeys = <crate::PeerGrowth as TableGrowth>::IndexKeys;

/// The buffers a group's members' fragments rejoin in where they do not rejoin in the Router of
/// the group's face (`reassembly-router` off, or its policy off): two for each row of the member
/// table, one for each reliability, claimed of the session's chain buffers at a message's first
/// fragment, as each of zenoh-pico's member entries holds its own. They lie in the group's row of
/// the session's table of groups beside its member table, whose rows they follow, across the
/// group's joins.
type MemberRejoin = wz_runtime_coop::reassembly_rx::SessionMemberRejoin<
    GROUP_MEMBERS,
    <crate::ChainPolicy as wz_runtime_coop::reassembly_rx::ChainStore>::Chains,
    crate::PeerGrowth,
>;

/// The most chain buffers one group claims of the session's pool at once, `None` where that grows:
/// its member rows' buffers, or, where its face's Router may stage its members' chains instead
/// (`reassembly-router`), the larger of the two, as the session chooses one at its open.
#[cfg(not(feature = "reassembly-router"))]
pub(crate) const GROUP_CHAINS: Option<usize> =
    <MemberRejoin as wz_session_core::chain_staging::ChainClaims>::AT_ONCE;
/// See the claims of a build without the Router.
#[cfg(feature = "reassembly-router")]
pub(crate) const GROUP_CHAINS: Option<usize> = wz_session_core::chain_staging::larger_claims(
    <MemberRejoin as wz_session_core::chain_staging::ChainClaims>::AT_ONCE,
    <SessionReassembly as wz_session_core::chain_staging::ChainClaims>::AT_ONCE,
);

/// One group's row of the session's table of groups ([`GroupTable`]), made at the open for a group
/// the config states and kept where it lies for the session's life: the group's current join, held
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
    /// The buffers the members' fragments rejoin in, which the group's read slot alone reaches,
    /// as it does the place.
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
    /// buffers are claimed of `chains`, made where they lie too, and its member table's index
    /// hashes under `member_keys`, the session's.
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
            MemberPlace::init_in_keyed(
                &mut *core::ptr::addr_of_mut!((*at).members)
                    .cast::<core::mem::MaybeUninit<MemberPlace>>(),
                member_keys,
            );
            // An `UnsafeCell` lies as the value it holds.
            MemberRejoin::init_in(
                &mut *core::ptr::addr_of_mut!((*at).rejoin)
                    .cast::<core::mem::MaybeUninit<MemberRejoin>>(),
                <crate::ChainPolicy as wz_runtime_coop::reassembly_rx::ChainStore>::chains(chains),
            );
        }
    }
}

/// The key of a group's row of the session's table of groups, found from the place of the group's
/// face ([`GroupTable::key_at`]): how the face table, which holds what every face has, names what a
/// group alone has. The row's join is reached through the table by its key ([`GroupTable::group`]),
/// so a join is borrowed as the table is, apart from the face table.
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
        // SAFETY: the row lies where the open made it while a handle is used (`GroupTable::slot`),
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

    /// The buffers the members' fragments rejoin in, which the group's read slot alone reaches.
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
    pub(super) fn governed(&self) -> Option<&super::ingress::GroupPeer> {
        self.row().cells().governed.get()
    }
}

/// The rows of the session's table of groups: lent by the arena at the open, or, where the tables
/// take their memory on use, taken of the allocator at the open, all at once, as a counted table's
/// first push takes its rows. A row never moves while the table stands.
#[cfg(not(wz_on_use))]
type GroupSlots<K, C, G, Abi> = BoundedVec<GroupSlot<K, C, G, Abi>, { usize::MAX }, Lent>;

/// The rows of the session's table of groups as the open's lend lent them, none made: each is made
/// where it lies once the keys its member table hashes under are drawn (`GroupTable::over`).
#[cfg(not(wz_on_use))]
pub(super) struct LentGroupRows<
    K: ?Sized + DynSink,
    C: ClockSource,
    G: SplitGroup,
    Abi: EngineCallbacks,
>(UnmadeTable<GroupSlot<K, C, G, Abi>, { usize::MAX }>);

/// No rows: what the open's hold keeps once the table is made over the rows it held.
#[cfg(not(wz_on_use))]
impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup, Abi: EngineCallbacks> Default
    for LentGroupRows<K, C, G, Abi>
{
    fn default() -> Self {
        Self(UnmadeTable::default())
    }
}
#[cfg(wz_on_use)]
type GroupSlots<K, C, G, Abi> = BoundedVec<GroupSlot<K, C, G, Abi>, { usize::MAX }, OnUse>;

impl<L: super::CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    super::Session<L, C, Abi>
{
    /// The bytes of one group's row of the session's table of groups, a row of the table the open
    /// lays out where the arena holds it (`crate::arena::ArenaPlan::lay_group_rows`).
    #[cfg(not(wz_on_use))]
    pub(crate) const GROUP_ROW_BYTES: usize =
        core::mem::size_of::<GroupSlot<super::SinkOf<L>, C, super::GroupOf<L>, Abi>>();

    /// Where the session in the place of the group in row `row` of the config's groups holds its
    /// transport's receive half, by its address, and whether the session was opened: `None` where
    /// the place holds none. Read between two of a test's steps, with no read task, so no step of
    /// the group is under way.
    #[cfg(all(test, feature = "std", feature = "app-transport", feature = "listen"))]
    pub(crate) fn group_session_at(&self, row: usize) -> Option<(usize, bool)> {
        let held = self.lock();
        let slot = held.0.engine.groups.slot(row)?;
        // SAFETY: the place lies in the group's row while the session stands, and no step of the
        // group, its one writer, is under way while the session's lock is held between two steps.
        let place = unsafe { slot.place().as_ref() };
        place.run.as_ref().map(|run| {
            (
                core::ptr::from_ref(&run.transport.rx).cast::<()>() as usize,
                run.step.is_some(),
            )
        })
    }

    /// Whether the session in the place of the group in row `row` reads its parameters where the
    /// transmit state its join placed in the group's row holds them: `None` where the place holds
    /// no session or the row no transmit state. Read as [`Self::group_session_at`] is.
    #[cfg(all(test, feature = "std", feature = "app-transport", feature = "listen"))]
    pub(crate) fn group_params_held_once(&self, row: usize) -> Option<bool> {
        let held = self.lock();
        let slot = held.0.engine.groups.slot(row)?;
        // SAFETY: as `Self::group_session_at`.
        let place = unsafe { slot.place().as_ref() };
        let state = slot.row().core()?;
        place
            .run
            .as_ref()
            .map(|run| core::ptr::eq(&*run.params, state.params()))
    }
}

/// The session's table of groups (`EngineHalf::groups`), the face table's subtype table: a row for
/// each group the config states, in the config's order, made at the open
/// (`crate::arena::ArenaPlan::lay_group_rows`), holding what a group alone has. The place of a group's
/// face names its row (`GroupTable::key_at`), and the session keeps no index of its groups beside
/// the faces.
pub(super) struct GroupTable<
    K: ?Sized + DynSink,
    C: ClockSource,
    G: SplitGroup,
    Abi: EngineCallbacks,
> {
    rows: GroupSlots<K, C, G, Abi>,
}

/// The endpoints of the session's groups, as written, by the config's row of each: what a member's
/// row is reported by (`wz_session_core::face::RowTexts::endpoint`), read off the plan each
/// group's joins are opened from, the session's one copy of the text. A trait so the faces' texts
/// name the table of groups with no type of its stack. Read by the connectivity reader alone.
#[cfg(feature = "connectivity")]
pub(super) trait GroupEndpoints {
    /// The endpoint of the config's group `row`, as written; empty where none is read.
    fn endpoint(&self, row: usize) -> &str;
}

#[cfg(feature = "connectivity")]
impl<
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupEndpoints for GroupTable<K, C, G, Abi>
{
    fn endpoint(&self, row: usize) -> &str {
        self.plan(row).map_or("", |plan| plan.locator().endpoint())
    }
}

impl<
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupTable<K, C, G, Abi>
{
    /// The rows of `rows` groups, placed by `lend` in the open's one pass over the plan's rows,
    /// none made: a table short of the arena is the pass's, which hands a table of no row here and
    /// refuses the open once.
    #[cfg(not(wz_on_use))]
    pub(super) fn lent_rows(lend: &mut Placer<'_>, rows: usize) -> LentGroupRows<K, C, G, Abi> {
        LentGroupRows(lend.unmade(rows))
    }

    /// The table over the rows `lent` holds, `rows` of them made where each lies.
    #[cfg(not(wz_on_use))]
    pub(super) fn over(
        lent: LentGroupRows<K, C, G, Abi>,
        rows: usize,
        chains: &super::ChainSource,
        member_keys: MemberKeys,
    ) -> Self {
        Self::filled(lent.0.table(), rows, chains, member_keys)
    }

    /// The table of `rows` groups' rows, taken of the allocator now, each made where it lies.
    /// Refused when the allocator has no room for them.
    #[cfg(wz_on_use)]
    pub(super) fn counted(
        rows: usize,
        chains: &super::ChainSource,
        member_keys: MemberKeys,
    ) -> Result<Self, ArenaRefused> {
        let table = Self::filled(BoundedVec::counted(rows), rows, chains, member_keys);
        if table.rows.len() < rows {
            return Err(ArenaRefused::NoMemory {
                bytes: rows.saturating_mul(core::mem::size_of::<GroupSlot<K, C, G, Abi>>()),
            });
        }
        Ok(table)
    }

    /// `rows` rows made in `table`, as many as it takes and the build's groups count
    /// (`GROUP_FACES`), its members' buffers claimed of `chains` and their tables hashing under
    /// `member_keys`.
    fn filled(
        mut table: GroupSlots<K, C, G, Abi>,
        rows: usize,
        chains: &super::ChainSource,
        member_keys: MemberKeys,
    ) -> Self {
        for _ in 0..rows.min(crate::arena::GROUP_FACES) {
            let keys = member_keys.clone();
            let made = |slot: &mut core::mem::MaybeUninit<GroupSlot<K, C, G, Abi>>| {
                GroupSlot::init_in(slot, chains, keys);
            };
            // SAFETY: `init_in` leaves a whole row in the place it is handed, and does not unwind.
            if unsafe { table.push_in_place(made) }.is_none() {
                break;
            }
        }
        Self { rows: table }
    }

    /// The row of the config's group `row`; `None` past the table.
    #[cfg(feature = "multicast-beside-unicast")]
    fn row(&self, row: usize) -> Option<&GroupSlot<K, C, G, Abi>> {
        self.rows.get(row)
    }

    /// The row of the config's group `row`: the session's one group's, the first; `None` past
    /// it, or where the config names no group.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    fn row(&self, row: usize) -> Option<&GroupSlot<K, C, G, Abi>> {
        self.rows.first().filter(|_| row == 0)
    }

    /// The row `key` names.
    #[cfg(feature = "multicast-beside-unicast")]
    fn keyed(&self, key: GroupKey) -> Option<&GroupSlot<K, C, G, Abi>> {
        self.rows.get(key.0)
    }

    /// The row `key` names: the session's one group's.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    fn keyed(&self, GroupKey: GroupKey) -> Option<&GroupSlot<K, C, G, Abi>> {
        self.rows.first()
    }

    /// What the joins of the config's group `row` are opened from; `None` past the table, or
    /// before it is read.
    pub(super) fn plan(&self, row: usize) -> Option<&GroupPlan> {
        // SAFETY: the plan is written only with the table borrowed unique (`Self::set_plan`), so no
        // unique borrow of it is live beside this shared one.
        self.row(row)
            .and_then(|slot| unsafe { &*slot.plan.get() }.as_ref())
    }

    /// Keep `plan`, read at the session's open, as what the joins of the config's group `row` are
    /// opened from.
    pub(super) fn set_plan(&mut self, row: usize, plan: GroupPlan) {
        if let Some(slot) = self.row(row) {
            // SAFETY: as in `Self::plan`: the table is borrowed unique.
            unsafe { *slot.plan.get() = Some(plan) };
        }
    }

    /// The handle on the row of the config's group `row`; `None` past the table.
    pub(super) fn slot(&self, row: usize) -> Option<SlotRef<K, C, G, Abi>> {
        self.row(row)
            .map(|slot| SlotRef(core::ptr::NonNull::from(slot)))
    }

    /// The key of the row of the config's group `row`; `None` past the table.
    pub(super) fn key(&self, row: usize) -> Option<GroupKey> {
        #[cfg(feature = "multicast-beside-unicast")]
        let key = GroupKey(row);
        #[cfg(not(feature = "multicast-beside-unicast"))]
        let key = GroupKey;
        self.row(row).map(|_| key)
    }

    /// The key of the row of the group whose face lies at place `at` of the face table
    /// ([`group_place`]); `None` for a place before the groups' or past the table. Whether the
    /// place holds a group is its kind's to say, which the caller reads.
    pub(super) fn key_at(&self, at: usize) -> Option<GroupKey> {
        self.key(group_row(at)?)
    }

    /// The group the row `key` names holds, while it holds a join of it.
    pub(super) fn group(&self, key: GroupKey) -> Option<&GroupFace<K, C, G, Abi>> {
        // SAFETY: a join is changed only with the table borrowed unique (`Self::group_mut`,
        // `Self::hold`, `Self::let_go_next`), and the row's other handles (`SlotRef`) never reach it,
        // so no unique borrow of it is live beside this shared one.
        self.keyed(key)
            .and_then(|slot| unsafe { &*slot.held.get() }.as_ref())
    }

    /// The group the row `key` names holds, to change it.
    pub(super) fn group_mut(&mut self, key: GroupKey) -> Option<&mut GroupFace<K, C, G, Abi>> {
        // SAFETY: the table is borrowed unique, so this is the one borrow of the row's join.
        self.keyed(key)
            .and_then(|slot| unsafe { &mut *slot.held.get() }.as_mut())
    }

    /// Hold `group` in the row of the config's group `row`, the join it replaces let go of.
    pub(super) fn hold(&mut self, row: usize, group: GroupFace<K, C, G, Abi>) {
        if let Some(slot) = self.row(row) {
            // SAFETY: as in `Self::group_mut`.
            unsafe { *slot.held.get() = Some(group) };
        }
    }

    /// Let go of the first join the rows hold, answering the place of its face; `None` once no row
    /// holds one. The rows stay.
    pub(super) fn let_go_next(&mut self) -> Option<usize> {
        // SAFETY: as in `Self::group_mut`.
        let group = self
            .rows
            .iter()
            .find_map(|slot| unsafe { (*slot.held.get()).take() })?;
        Some(group.at())
    }

    /// The groups the rows hold, in the order of the rows: the session's walk of every group it
    /// joined, which needs no face.
    #[cfg(feature = "multicast-beside-unicast")]
    pub(super) fn joins(&self) -> impl Iterator<Item = &GroupFace<K, C, G, Abi>> {
        // SAFETY: as in `Self::group`.
        self.rows
            .iter()
            .filter_map(|slot| unsafe { &*slot.held.get() }.as_ref())
    }

    /// The group the session's transport is, while a join of it is held: no walk, as the table
    /// holds its one row.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    pub(super) fn joins(&self) -> impl Iterator<Item = &GroupFace<K, C, G, Abi>> {
        // SAFETY: as in `Self::group`.
        self.rows
            .first()
            .and_then(|slot| unsafe { &*slot.held.get() }.as_ref())
            .into_iter()
    }

    /// [`Self::joins`], each with the place of its face in the face table.
    pub(super) fn placed(&self) -> impl Iterator<Item = (usize, &GroupFace<K, C, G, Abi>)> {
        self.joins().map(|group| (group.at(), group))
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

/// What a group's session counts its receive into, as its run holds it: the counters of the
/// group's transmit state, whatever runtime their partitions are locked by (`GroupStats`).
#[cfg(feature = "transport-stats")]
type RunStats = dyn MulticastStatsRecorder;

/// A group's stage: a handle on the transmit state its row holds ([`GroupCore`]), which the row
/// keeps for the session's life.
pub(super) type GroupStage<K, C, G> = InRow<GroupCore<K, C, G>>;

/// What the group's current join shares between its face, the read that steps its session and its
/// receive half, held in the group's row and renewed where it lies by each join made
/// (`GroupRow::place`): its members, the mark of input its socket may still hold, the stop the
/// session's close asks for, how its session ended, the JOIN the face asks of the session between
/// two beacons, and the spacing of what the session receives. The face and the reads reach it
/// through the row; the session's run holds a handle on it ([`JoinShared`]).
pub(super) struct RowCells {
    /// Whether the group's socket may hold a datagram not yet read ([`GroupFace::took_input`]).
    took: Cell<bool>,
    /// Whether the group's session is to stop at its next step ([`GroupFace::stop`]).
    stop: Cell<bool>,
    /// How the group's session ended, written by the step that ended it (`GroupPlace::step`) and
    /// taken once by the face (`GroupFace::take_outcome`): `None` while it
    /// runs, and once read. Kept across the leave of the session's run, which comes before the end
    /// is read, and holding a join of the group off until it is (`GroupPlace::vacant`).
    ended: Cell<Option<MulticastOutcome>>,
    /// The word of the group's row the session holds its due in, as the read slot that steps it
    /// lends it to the join it seats (`GroupPump::lend_to_face`); `None` before the seat.
    row_due: Cell<Option<RowDue>>,
    /// The members the session let go of for a gap on their reliable channel, not yet arrived
    /// again ([`GapLost`]).
    gap_lost: RefCell<GapLost>,
    /// Whether a member let go for a gap arrived again, which owes the group the asks a join of
    /// it makes ([`GroupFace::renew_asks`]).
    asks_again: Cell<bool>,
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
    /// the session's epoch (`GroupPlace::step`), and so holds no absolute time.
    #[cfg(feature = "resource-snapshot")]
    meter: wz_session_core::interval_meter::BuildIntervalMeter,
    /// The group as the session's traffic policy judges it, where the session governs its groups
    /// (`govern-multicast`): written once by the join once its transport is placed
    /// (`GroupFaces::join_group`), and empty otherwise.
    #[cfg(feature = "access-acl-multicast")]
    governed: core::cell::OnceCell<super::ingress::GroupPeer>,
    /// The rest of the answer to a member's Interest the group had no room for, gone on with by
    /// the row's walk (`GroupNotes::answer_owed`): one at most, kept and gone on with where it
    /// lies. Reached only by the group's notes, which the pump in the row's read slot lends, with
    /// that slot held, and by one of their bodies at a time (`GroupNotes::owed`).
    owed: core::cell::UnsafeCell<Option<OwedAnswer>>,
    /// How many times an operation's send reached the group's send part through its row's send
    /// place (`GroupTx::count_told`), which the tests count across the row's joins.
    #[cfg(all(test, feature = "app-transport", feature = "threads"))]
    told: core::sync::atomic::AtomicUsize,
}

impl RowCells {
    /// The cells of a group joined now, whose member table holds `room` members at once: no input
    /// marked, no stop, no end, no due lent, no member let go of, no JOIN asked, nothing
    /// received.
    fn new(room: usize) -> Self {
        Self {
            took: Cell::new(false),
            stop: Cell::new(false),
            ended: Cell::new(None),
            row_due: Cell::new(None),
            gap_lost: RefCell::new(GapLost::new(room)),
            asks_again: Cell::new(false),
            #[cfg(wz_group_senders)]
            sender: Cell::new(None),
            join_asked: AtomicBool::new(false),
            #[cfg(wz_tx_coalesce)]
            drive_owed: AtomicBool::new(false),
            #[cfg(feature = "resource-snapshot")]
            meter: wz_session_core::interval_meter::BuildIntervalMeter::new(),
            #[cfg(feature = "access-acl-multicast")]
            governed: core::cell::OnceCell::new(),
            owed: core::cell::UnsafeCell::new(None),
            #[cfg(all(test, feature = "app-transport", feature = "threads"))]
            told: core::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Renew the cells where they lie for a join whose member table holds `room` members at once,
    /// as [`Self::new`] makes them: what the join before left in them goes, and no value of the
    /// whole is built to be copied over them.
    fn renew(&mut self, room: usize) {
        self.took.set(false);
        self.stop.set(false);
        self.ended.set(None);
        self.row_due.set(None);
        self.gap_lost.get_mut().renew(room);
        self.asks_again.set(false);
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
        }
        *self.owed.get_mut() = None;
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

    /// Note `event` against the join's members, before it is handed out: a member let go for a
    /// gap on its reliable channel is kept, and its arrival again owes the group the asks a join
    /// makes. A member let go of for a gap held declarations this node then retracted, and
    /// zenoh-pico asks nothing of a member that arrives, so nothing else tells it what that
    /// member declared. A member that left another way is owed nothing: its arrival is a JOIN
    /// as any first one, which the member answers by declaring as it does to every new peer. Where
    /// a get may take one member's answers alone, the member each datagram came from is kept.
    fn note_members(&self, event: &IterationEvent<'_, '_>) {
        match event {
            IterationEvent::MulticastPeerLost(lost)
                if lost.reason == MulticastPeerLostReason::ReliableGap =>
            {
                self.gap_lost.borrow_mut().lost(lost.peer);
            }
            IterationEvent::MulticastPeerArrived(arrived)
                if self.gap_lost.borrow_mut().arrived(&arrived.peer) =>
            {
                self.asks_again.set(true);
            }
            #[cfg(wz_group_senders)]
            IterationEvent::MulticastSource(member) => self.sender.set(Some(*member)),
            _ => {}
        }
    }
}

/// The members of one join of a group let go of for a gap on their reliable channel and not yet
/// arrived again, as many as the group's member table holds (`room`): its fixed rows, and past
/// them, where the table grows (`crate::PeerGrowth`), rows added up to the members its config
/// lets it hold. When every row holds one, the row noted first gives way, as a member that never
/// came back is the one least likely to.
struct GapLost {
    ids: [Option<MulticastPeerId>; GROUP_MEMBERS],
    grown: <crate::PeerGrowth as TableGrowth>::Rows<Option<MulticastPeerId>>,
    /// How many members the group's member table may hold at once
    /// (`MulticastConfig::member_cap`).
    room: usize,
}

impl GapLost {
    /// No member let go of, kept for a table of `room` members.
    fn new(room: usize) -> Self {
        Self {
            ids: [None; GROUP_MEMBERS],
            grown: GrownRows::empty(),
            room,
        }
    }

    /// Keep no member, for a table of `room` members: the rows a table that grows added go.
    fn renew(&mut self, room: usize) {
        self.ids = [None; GROUP_MEMBERS];
        self.grown = GrownRows::empty();
        self.room = room;
    }

    /// The row that holds `peer`, or for `None` the first free row.
    // One body for the three searches of the rows, each of which walked both halves of the chain
    // inline.
    #[inline(never)]
    fn row_of(&mut self, peer: Option<&MulticastPeerId>) -> Option<&mut Option<MulticastPeerId>> {
        self.ids
            .iter_mut()
            .chain(self.grown.rows_mut())
            .find(|id| id.as_ref() == peer)
    }

    /// Keep `peer`, let go of for a gap; one kept already is kept once.
    fn lost(&mut self, peer: MulticastPeerId) {
        if self.row_of(Some(&peer)).is_some() {
            return;
        }
        if let Some(free) = self.row_of(None) {
            *free = Some(peer);
            return;
        }
        if GROUP_MEMBERS.saturating_add(self.grown.rows().len()) < self.room {
            // SAFETY: the cell is written whole.
            let grew = unsafe {
                self.grown.grow_with(|cell| {
                    cell.write(Some(peer));
                })
            };
            if grew.is_some() {
                return;
            }
        }
        // Each row takes the member of the row after it, the last `peer`: the first's goes.
        let mut next = Some(peer);
        for id in self.ids.iter_mut().chain(self.grown.rows_mut()).rev() {
            next = core::mem::replace(id, next);
        }
    }

    /// Whether `peer`, arriving, was let go of for a gap: kept no more.
    fn arrived(&mut self, peer: &MulticastPeerId) -> bool {
        match self.row_of(Some(peer)) {
            Some(id) => {
                *id = None;
                true
            }
            None => false,
        }
    }
}

/// A handle on the cells of a group's current join, which the group's row holds for the session's
/// life and each join made renews where they lie.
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

    /// The handle of the part of the value `part` reaches, which lies where the value lies.
    fn part<U: ?Sized>(self, part: impl FnOnce(&T) -> &U) -> InRow<U> {
        InRow(core::ptr::NonNull::from(part(&*self)))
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
    /// Dropped after the transmit state and the transport (`Drop`), which a step reads it beside.
    cells: core::cell::UnsafeCell<RowCells>,
    /// Whether a join placed its transport.
    linked: Cell<bool>,
    /// Whether a join placed its transmit state.
    joined: Cell<bool>,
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
            cells: core::cell::UnsafeCell::new(RowCells::new(GROUP_MEMBERS)),
            linked: Cell::new(false),
            joined: Cell::new(false),
        }
    }

    /// Place a join of the group: its `transport` first, in the place of the join before's, then
    /// the transmit state over it, in the place of the join before's, which goes then, and the
    /// row's cells renewed where they lie; and hand back the handles the join holds them by. The
    /// state is made in two halves: `hold` holds its driver over the transport, the one step that
    /// can refuse the join, and `make` makes the state of what `hold` held, written where the row
    /// keeps it once the state before is let go of, so it is built in its place and not copied
    /// there. `None` when `hold` held no driver: the transport is closed, which lets go of what it
    /// holds of the stack's, and the transmit state and the cells of the join before stay.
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
        room: usize,
        hold: impl FnOnce(FaceLink<G>) -> Option<H>,
        make: impl FnOnce(H) -> GroupCore<K, C, G>,
    ) -> Option<JoinHandles<K, C, G>> {
        let link_at = self.link.get().cast::<FaceLinkCell<G>>();
        let core_at = self.core.get().cast::<GroupCore<K, C, G>>();
        let cells_at = self.cells.get();
        // SAFETY: each place holds a whole value while its flag says so, and the cells always,
        // which no reference reaches now (the caller's contract): each is dropped once and written
        // whole, and the handles are made of places that hold whole values and do not move while
        // they are used.
        unsafe {
            if self.linked.replace(true) {
                core::ptr::drop_in_place(link_at);
            }
            link_at.write(GroupLinkCell::new(transport));
            let mut link = GroupLink::at(core::ptr::NonNull::new_unchecked(link_at));
            let Some(held) = hold(link) else {
                link.close();
                return None;
            };
            if self.joined.replace(true) {
                core::ptr::drop_in_place(core_at);
            }
            core_at.write(make(held));
            (*cells_at).renew(room);
            Some((
                link,
                InRow::at(core::ptr::NonNull::new_unchecked(core_at)),
                InRow::at(core::ptr::NonNull::new_unchecked(cells_at)),
            ))
        }
    }
}

// Under bounds a holder of the row's handle reads it by in its drop: the cells name no transport.
impl<K: ?Sized + DynSink, C: ClockSource, G> GroupRow<K, C, G> {
    /// The cells of the row's current join, those of a join that has not begun before the first.
    fn cells(&self) -> &RowCells {
        // SAFETY: the cells lie whole in the row, written only by a join's placing, which no
        // reference made through the row is live across (`Self::place`).
        unsafe { &*self.cells.get() }
    }

    /// The transmit state of the row's current join; `None` before the first join placed one.
    #[cfg(all(test, feature = "std", feature = "app-transport", feature = "listen"))]
    fn core(&self) -> Option<&GroupCore<K, C, G>> {
        // SAFETY: the place holds a whole value while its flag says so, written only by a join's
        // placing, which no reference made through the row is live across (`Self::place`).
        self.joined
            .get()
            .then(|| unsafe { (*self.core.get()).assume_init_ref() })
    }
}

// The transmit state goes first, as its driver sends on the transport, which goes before the cells,
// a field dropped after this body.
impl<K: ?Sized + DynSink, C: ClockSource, G> Drop for GroupRow<K, C, G> {
    fn drop(&mut self) {
        // SAFETY: each place holds a whole value while its flag says so, dropped once.
        unsafe {
            if self.joined.replace(false) {
                self.core.get_mut().assume_init_drop();
            }
            if self.linked.replace(false) {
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

/// The handles a join holds what it placed in its group's row by (`GroupRow::place`): its
/// transport, its transmit state and the row's cells.
type JoinHandles<K, C, G> = (FaceLink<G>, GroupStage<K, C, G>, JoinShared);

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

    fn room_wait(&self) -> Option<WaitOn> {
        self.link.room_wait()
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.rx.input_wait()
    }

    // The session's step waits in the half's receive between two datagrams of one run
    // (`read_awaited`), as the read waited in it before the step.
    fn await_input(
        &mut self,
        timeout_us: u64,
        since_us: u64,
        now_us: &mut dyn FnMut() -> u64,
    ) -> bool {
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

    fn frame_budget(&self) -> Option<u16> {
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

/// What a group brings its row's life at a look (`UnicastLink::input`), read off where the life
/// stands (`life`), whether the session of the join the group is at ended (`end`, as
/// `GroupFace::finished` reads it), where the stack's answer stands for the join the row's column
/// holds unbuilt (`waiting`), and whether the look follows a step of the group's session that ran
/// on (`ran_on`). The row's first look opens the life, the open's join read as its dial's answer
/// ([`join_answer`]); an end to read is the end of the link; an answer the stack gave after the
/// call that asked for the join is the dial's answer; and a session that went past its first step
/// joined the group, as zenoh-pico's open of a group is over once its JOIN left
/// (`vendor/zenoh-pico/src/transport/multicast/transport.c` @
/// `ret = _z_link_send_t_msg(zl, &jsm, NULL);`).
pub(super) fn life_input(
    life: LinkPhase,
    end: Option<bool>,
    waiting: Option<GroupOpen>,
    ran_on: bool,
) -> LinkInput {
    match (life, end, waiting) {
        (LinkPhase::Idle, ..) => LinkInput::Open,
        (_, Some(true), _) => LinkInput::Ended,
        (_, _, Some(GroupOpen::Joined)) => LinkInput::DialMade,
        (_, _, Some(GroupOpen::Refused)) => LinkInput::DialRefused,
        (LinkPhase::Handshaking { .. }, Some(false), None) if ran_on => LinkInput::Established,
        _ => LinkInput::Tick,
    }
}

/// What a join of the group came to at once, as the row's life asks of its dial, by where the
/// stack's answer to it stands (`waiting`): under way while the stack has not said whether it
/// joined (a program that answers after the call that asked returned), made where it said it
/// joined, refused where it said it did not.
pub(super) fn join_answer(waiting: GroupOpen) -> LinkInput {
    match waiting {
        GroupOpen::UnderWay => LinkInput::DialPending,
        GroupOpen::Joined => LinkInput::DialMade,
        GroupOpen::Refused => LinkInput::DialRefused,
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
    face: HeldFace,
    /// What the session tells the group of its declarations, as the config's group states it.
    declarations: GroupDeclarations,
    /// The group's row of the session's table of groups: this join's transport, transmit state and
    /// cells, which the group's next join places its own in, and the member table this join's
    /// session is stepped over and its face reads under the session's lock.
    slot: SlotRef<K, C, G, Abi>,
    /// The config's row the group is stated in: a group is found by its face's place, and named
    /// by this row where it is refused.
    row: usize,
    /// Whether the end the read that stepped the group's session left was read
    /// ([`Self::take_outcome`]), or the join was given up before the stack answered it
    /// ([`Self::give_up`]).
    end_read: bool,
    /// Whether a join of the group was joined, its session past its first step (the row's life up
    /// once), carried from each join to the join again that takes its place.
    joined_once: bool,
    /// Whether the session passed the group over, its first join refused with nothing to try
    /// again: it is joined again no more, and holds no transport.
    passed_over: bool,
    /// Whether the look at the group's row being made follows a step of the join's session that
    /// ran on, as the look noted it ([`Self::note_look`]) before its life was brought anything.
    ran_on: bool,
    /// What the group's transmit state counts and tells of itself, read with no hold of the row's
    /// send place, where the read steps the group's session itself: the transmit state is reached
    /// only through that place, which owns the join's send part (`GroupPump::seat`).
    counts: InRow<GroupTxCounts<super::LinkRuntime<C, K>>>,
    /// The counters the group's sends and receives are counted into (`transport-stats`), atomics
    /// read with no hold of the row's send place, and the group's partitions of the session's
    /// registry where its admin space reads them.
    #[cfg(feature = "transport-stats")]
    stats: InRow<GroupStats<super::LinkRuntime<C, K>>>,
    /// Where the stack's join stands while the group row's pump column holds this join unbuilt, as
    /// the holder of that column last read it (`GroupPump::waiting`, `Self::note_waiting`):
    /// `None` once its session is built there. Kept here because the face is read where the
    /// column is not (`Self::joined`, `Self::due_us`).
    waiting: Option<GroupOpen>,
    /// What a read may wait for in the group's receive itself while the session runs
    /// (`awaited_input`), read off the receive half as the join split it.
    awaited: Option<WaitOn>,
    /// The session's pace (its tasks, its clock and its stack's waits), which the group's driver
    /// waits with too.
    pace: PaceRef,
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
    /// Whether this join is still to ask the group for its members' keyexprs
    /// ([`Self::owes_keyexpr_ask`]).
    keyexpr_ask_owed: Cell<bool>,
    /// Whether this join, a join of the group again, is still to ask the group for the tokens of
    /// the session's liveliness subscribers, which the read's turn asks once it holds the group's
    /// row's send place (`Groups::ask_group`).
    #[cfg(feature = "liveliness")]
    liveliness_ask_owed: Cell<bool>,
    /// The generation a member's query is held and answered under (`queryable`).
    #[cfg(feature = "queryable")]
    generation: u64,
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
    /// written where it lies by this one body: the stack joins the group; its transport, the
    /// transmit state over it and the join's cells are placed in the group's row of the session's
    /// table of groups; the session's parts are written in the session's place there, unopened;
    /// the join's own part and send part are given the row's pump `column`, lent by the holder
    /// of the row's read slot, which opens the session where it lies once the stack said whether it
    /// joined (`GroupPump::seat`); and the join is held in the group's row, in the place of the join
    /// before it, its socket's wait for room held at its place. `again` is `None` for the open's
    /// join, else whether a join of the group was joined before this one, which the join carries; a
    /// join again owes the group the asks of the session's liveliness subscribers, as a new link is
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
        again: Option<bool>,
    ) -> Result<(), super::OpenError>
    where
        C: Clone;
}

impl<L: super::CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    GroupFaces<L, C, Abi> for super::EngineState<L, C, Abi>
{
    #[cfg(feature = "connectivity")]
    fn member_row(&self, row: usize, peer: &wz_session_core::face_table::PeerFacts) -> FaceLinkRow {
        let endpoint = self
            .engine
            .groups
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
        again: Option<bool>,
    ) -> Result<(), super::OpenError>
    where
        C: Clone,
    {
        use super::{EndpointAt, EndpointRefusal, OpenError, Refusal};
        type Stage<L, C> = GroupCore<super::SinkOf<L>, C, super::GroupOf<L>>;
        #[cfg(all(
            test,
            feature = "std",
            feature = "app-transport",
            not(feature = "threads")
        ))]
        let first = !column.written();
        // The group's row of the session's table of groups, made at the open for each group the
        // config states up to the build's task cells, which a join of the group again finds as the
        // join before left it; the config's one copy of the group, which no join copies; and the
        // plan the group's joins are opened from, read once at the open (`Groups::plan_group`).
        let (Some(slot), Some(group), Some(plan)) = (
            self.engine.groups.slot(row),
            self.engine.config.groups.get(row),
            self.engine.groups.plan(row),
        ) else {
            return Err(OpenError::NoTask(
                wz_runtime_core::error::SpawnRefusal::NoTaskCell,
            ));
        };
        // SAFETY: the place lies in the group's row, which outlives every join; a join is made
        // under the session's lock, given the row's column by the holder of the row's read slot,
        // the place's one holder, so no other reference to the place is live.
        let Some(vacant) = unsafe { slot.place().as_mut() }.vacant(slot.row().cells()) else {
            return Err(OpenError::NoTask(
                wz_runtime_core::error::SpawnRefusal::NoTaskCell,
            ));
        };
        let limits = *super::resolve_limits(&self.engine.config);
        let params = group.profile.params(
            self.engine.config.whatami,
            self.engine.transport.wire_zid,
            self.engine.config.tx_queue,
            self.engine.config.link_rx,
            self.engine.policy,
            limits,
        );
        // The width, batch, lease and beacon interval the group's Join states, the members the
        // session holds on it and the origin its conduits start at, where its endpoint states them
        // apart from the group's profile (`link-settings`). The open judged the batch and the
        // member cap at most the profile's.
        #[cfg(feature = "link-settings")]
        let stated = plan.stated();
        #[cfg(feature = "link-settings")]
        let params = match stated {
            Some(stated) => MulticastParams {
                seq_num_res: stated
                    .sn_resolution
                    .map_or(params.seq_num_res, |width| width as u8),
                batch_size: stated.batch(params.batch_size),
                lease_ms: stated.lease(params.lease_ms),
                join_interval_ms: stated.join_interval_ms.unwrap_or(params.join_interval_ms),
                max_sessions: stated.max_members.or(params.max_sessions),
                ..params
            },
            None => params,
        };
        #[cfg(feature = "link-settings")]
        let initial_sn = stated.and_then(|stated| stated.initial_sn);
        // A cap the member table cannot hold is refused by its name before the stack is asked to
        // join, as the table built from the same config would refuse to bring the group up.
        let members_config = MulticastConfig::of_group(&params, true);
        members_config
            .cap_fits::<crate::PeerGrowth>(GROUP_MEMBERS)
            .map_err(|_| {
                OpenError::Group(EndpointRefusal::new(
                    EndpointAt::Group(row),
                    Refusal::GroupCapBeyondTable,
                ))
            })?;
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
        // SAFETY: the plane is read by the group's session in its row of the read slots' table,
        // which the session's close leaves (`Session::leave_group_rows`), a read that holds the
        // row leaves once it finds the session closed, and the engine's drop leaves first
        // (`DirectFace::let_go_owned`), before the session's state, which owns the plane, is
        // dropped.
        #[cfg(feature = "queryable")]
        let plane = unsafe { self.plane.share() };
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
        // The members the join's table may hold, which its cells keep as many of.
        let declare_form = params.policy.declare_qos_ext();
        let members = members_config.member_cap::<crate::PeerGrowth>(GROUP_MEMBERS);
        let (link, tx, shared) = unsafe {
            slot.row().place(
                transport,
                members,
                // A kept datagram is the session's to have only by its policy: off, as zenoh-pico's
                // group send, a send waits on the socket.
                |link| {
                    ReadyDriver::over(
                        link,
                        &params,
                        params.policy.multicast_send_hold(),
                        |sender| DriverPace {
                            pace,
                            room,
                            link: sender,
                        },
                    )
                },
                |held| {
                    let core = held.placed(&params, &limits);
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
            let _ = slot
                .row()
                .cells()
                .governed
                .set(super::ingress::GroupPeer::of(
                    &link,
                    plan.locator(),
                    wz_session_core::link::InterfaceBounds::of(&self.engine.config.process_rows),
                    self.engine.config.link_traffic_policy(),
                ));
        }
        #[cfg(feature = "transport-stats")]
        let stats = tx.part(Stage::<L, C>::stats);
        // The group is a transport of the session's registry where its admin space reads one,
        // labelled by the addresses its datagrams go to and leave from.
        #[cfg(all(feature = "transport-stats", feature = "admin-space"))]
        if let (Some(_), Some((source, group))) = (&self.engine.face_stats, counted_at) {
            stats.count_into(wz_session_core::multicast_stats::GroupPartitions::new(
                &alloc::format!("udp/{source}"),
                &alloc::format!("udp/{group}"),
            ));
        }
        // A read that hands each record out as it is read needs no room for it: no input gate.
        vacant.join(
            core::ptr::NonNull::from(slot.members()),
            tx.part(Stage::<L, C>::params),
            GroupSide::new(link, receive),
            shared,
            #[cfg(feature = "transport-stats")]
            InRow(stats.0),
        );
        let counts = tx.part(Stage::<L, C>::counts);
        let join = GroupJoinPart {
            reads: GroupReads {
                slot,
                answering: Answering {
                    row,
                    told: declarations,
                    form: DeclareForm::of(declare_form),
                },
            },
            records: FaceRecords {
                face,
                actions: slot,
                #[cfg(feature = "queryable")]
                plane,
                #[cfg(feature = "queryable")]
                generation,
                #[cfg(all(test, feature = "std", feature = "queryable"))]
                after_pushes: false,
                abi: core::marker::PhantomData,
                // A group's Pushes are handed under its step's hold, which keeps nothing apart.
                #[cfg(wz_pushes_apart)]
                apart: super::push::receive::PushApart::new(),
                #[cfg(wz_push_runs)]
                repeats: super::push::repeats::PushRepeats::new(),
                // A link's, which a group's records never owe: the group's is in its row's
                // cells (`RowCells::owed`).
                #[cfg(feature = "interest-answer")]
                owed_answer: None,
            },
        };
        let send = GroupTx {
            stage: tx,
            declarations,
            link: Some(link),
            cells: shared,
            wake: None,
            #[cfg(feature = "transport-shm")]
            shm: self.engine.group_shm(row).is_some(),
        };
        if *column.written {
            // SAFETY: the column's handles are written while its flag holds (`GroupColumn::over`).
            unsafe { column.place.assume_init_mut() }.rejoin(PendingJoin {
                join: Some(join),
                send,
            });
        } else {
            // The deploy's domain of the bound starts at one.
            let most = core::num::NonZeroUsize::new(limits.group_reads_per_move())
                .unwrap_or(core::num::NonZeroUsize::MIN);
            let part = GroupRowPart::new(
                self.engine.local.runtime().clone(),
                self.engine.session_time.clone(),
                column.row_due,
                slot,
                most,
            );
            column
                .place
                .write(GroupPump::new(part, join, PendingJoin { join: None, send }));
            *column.written = true;
        }
        #[cfg(all(
            test,
            feature = "std",
            feature = "app-transport",
            not(feature = "threads")
        ))]
        if first {
            self.engine.group_places_made += 1;
        }
        if let Some(on) = room {
            self.engine.rooms.hold(face.at(), on);
        }
        // Written in the row whole, with no copy of the join in a frame on its way there.
        self.engine.groups.hold(
            row,
            GroupFace {
                face,
                declarations,
                slot,
                row,
                end_read: false,
                joined_once: again.unwrap_or(false),
                passed_over: false,
                ran_on: false,
                #[cfg(feature = "queryable")]
                generation,
                counts,
                #[cfg(feature = "transport-stats")]
                stats,
                waiting: None,
                awaited,
                pace,
                input,
                #[cfg(any(
                    feature = "host-locators",
                    all(feature = "admin-space", feature = "listen")
                ))]
                listed_at,
                keyexpr_ask_owed: Cell::new(declarations.declares_keyexprs()),
                #[cfg(feature = "liveliness")]
                liveliness_ask_owed: Cell::new(again.is_some()),
            },
        );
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
    /// Whether this join waits with `pace`, the session's one pace: read where the engine's reader
    /// of it is compiled (`Session::groups_wait_with_the_sessions_pace`).
    #[cfg(all(test, feature = "std", feature = "app-transport", feature = "threads"))]
    pub(super) fn waits_with(&self, pace: &dyn Pace) -> bool {
        core::ptr::addr_eq(&*self.pace, pace)
    }

    /// The cells of this join, which the group's row holds: its session's and the face's own.
    fn cells(&self) -> &RowCells {
        self.slot.row().cells()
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
        &self.counts
    }

    /// The messages the group's link lost in this join's life
    /// (`GroupTxCounts::messages_lost_this_life`), which each member of the group reports as its
    /// link's: `None` in a build that keeps no such count (`link-facts`).
    #[cfg(feature = "connectivity")]
    pub(super) fn messages_lost_this_life(&self) -> Option<u64> {
        #[cfg(feature = "link-facts")]
        {
            Some(u64::from(self.counts().messages_lost_this_life()))
        }
        #[cfg(not(feature = "link-facts"))]
        {
            None
        }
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
        self.counts.drops_total()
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
        {
            self.stats.report()
        }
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
        self.stats.partitions()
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

    /// Whether a Final left in its query's row is still this join's to send:
    /// its query came in under this join's generation, and the join's session has not ended
    /// (`Self::answers_as`).
    #[cfg(feature = "queryable")]
    pub(super) fn answers_unsent(
        &self,
        unsent: &wz_session_core::query_plane::UnsentFinal,
    ) -> bool {
        unsent.is_of(self.generation) && !self.has_ended()
    }

    /// Whether a query that came in under `generation` came on this group, whose session has
    /// not ended: where its answer goes (`queryable`).
    #[cfg(feature = "queryable")]
    pub(super) fn answers_as(&self, generation: u64) -> bool {
        self.generation == generation && !self.has_ended()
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
    /// groups holding the node `fallback` names, that node's one where the group holds it; else
    /// one of each member the query's target counts.
    #[cfg(feature = "query")]
    pub(super) fn finals_of(
        &self,
        query: &wz_session_core::query_parts::QueryAsk<'_>,
        remote: bool,
        fallback: Option<wz_session_core::session_zid::SessionZid>,
    ) -> u16 {
        if !remote || !self.declarations().asks_queries() {
            return 0;
        }
        match fallback {
            Some(node) => u16::from(self.holds_member(&node)),
            None => u16::try_from(query.remote_finals(self.member_count())).unwrap_or(u16::MAX),
        }
    }

    /// Whether a member of the group now is the node `node` names, by the id its JOIN gave: a get
    /// addressed to that node that no link reaches is asked of such a group alone, and a write so
    /// addressed is sent on one such group.
    #[cfg(any(feature = "query", feature = "publish-fallback"))]
    pub(super) fn holds_member(&self, node: &wz_session_core::session_zid::SessionZid) -> bool {
        !self.has_ended()
            && self.table().is_some_and(|table| {
                table.members().any(|member| {
                    wz_session_core::peer_target::names_node(
                        node.as_slice(),
                        member.peer.as_slice(),
                    )
                })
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
        let key = self.declarations.names(keyexpr, wire.names_in(keyexpr));
        let Some(key) = wz_session_core::wire_key::WireKey::from_parts(key.mapping_id, key.suffix)
        else {
            return false;
        };
        let parts = GetParts { rid, key, query };
        #[cfg(feature = "transport-shm")]
        if let Some(buffer) = shm.filter(|_| push.is_shm()) {
            return Self::ask_shm(push, parts, buffer);
        }
        let writer = RequestWriter::new(parts);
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
        buffer: &wz_session_core::extshm::ShmSendHandle,
    ) -> bool {
        let Ok((request, reservation)) = super::shm_request(parts, buffer) else {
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
            Some(PushOutcome::Pushed) => {
                reservation.commit();
                true
            }
            Some(PushOutcome::Congested | PushOutcome::ChainExpired | PushOutcome::Held) => true,
            Some(PushOutcome::Refused(_)) | None => false,
        }
    }

    /// The face the group's tables are in.
    pub(super) fn id(&self) -> FaceId {
        self.face.id()
    }

    /// The place of the group's face in the session's tables, its room's among them.
    pub(super) fn at(&self) -> usize {
        self.face.at()
    }

    /// The config's row the group is stated in.
    pub(super) fn row(&self) -> usize {
        self.row
    }

    /// What the session tells the group of its declarations.
    pub(super) fn declarations(&self) -> GroupDeclarations {
        self.declarations
    }

    /// Whether the group's session has ended: it left the group, lost its link, or could not
    /// open it.
    pub(super) fn has_ended(&self) -> bool {
        self.finished().unwrap_or(true)
    }

    /// Whether the group's session finished, while its end is still to be read: `None` once it
    /// was.
    fn finished(&self) -> Option<bool> {
        (!self.end_read).then(|| self.cells().end_written())
    }

    /// How the group's session ended, read once: `None` while it runs, and after it was read.
    /// The members it held go with it, and its transport is closed: what the transport holds of
    /// the stack's goes back before the group is joined again, which takes the same again.
    pub(super) fn take_outcome(&mut self) -> Option<MulticastOutcome> {
        if !self.finished()? {
            return None;
        }
        self.end_read = true;
        self.cells().take_end()
    }

    /// Whether the stack has not said yet whether it joined the group for the join the group
    /// row's pump column holds unbuilt (`GroupReceive::opening`): a program that answers the join
    /// after the call that asked for it returned. No session is built on the group until it says,
    /// so none sends the group a JOIN it never joined; one it refused is built all the same, and
    /// its session ends at its open as a group whose link was lost (`GroupStep::opened`), once the
    /// row's life was told the refusal ([`life_input`]).
    fn join_under_way(&self) -> bool {
        self.seat_opening() == GroupOpen::UnderWay
    }

    /// Where the join the group row's pump column holds unbuilt stands, as its receive said when
    /// last read; joined once its session was built.
    fn seat_opening(&self) -> GroupOpen {
        self.waiting.unwrap_or(GroupOpen::Joined)
    }

    /// Note where the join the group row's pump column holds unbuilt stands (`GroupPump::waiting`),
    /// read by the holder of that column: `None` where it holds none.
    pub(super) fn note_waiting(&mut self, waiting: Option<GroupOpen>) {
        self.waiting = waiting;
    }

    /// Note what a look at the group's row read of its pump column before its life is brought
    /// anything: where the join the column holds unbuilt stands (`waiting`, as
    /// [`Self::note_waiting`]), and whether the look follows a step of the session that ran on
    /// (`ran_on`).
    pub(super) fn note_look(&mut self, waiting: Option<GroupOpen>, ran_on: bool) {
        self.waiting = waiting;
        self.ran_on = ran_on;
    }

    /// What the group brings its row's life at a look, the life standing at `life`, after a step
    /// of its session that ran on where the look noted one ([`Self::note_look`],
    /// [`life_input`]).
    pub(super) fn life_input(&self, life: LinkPhase) -> LinkInput {
        life_input(life, self.finished(), self.waiting, self.ran_on)
    }

    /// What the join the row's pump column holds unbuilt came to at once, as the row's life asks of
    /// its dial ([`join_answer`]): refused while the session of the join before runs or its end
    /// is unread, which holds the group's place, so the join is tried again at the life's pace;
    /// `None` where neither holds, a join to be made.
    pub(super) fn join_answer(&self) -> Option<LinkInput> {
        match self.waiting {
            Some(waiting) => Some(join_answer(waiting)),
            None if self.finished().is_some() => Some(LinkInput::DialRefused),
            None => None,
        }
    }

    /// Give up the join the stack did not answer by the deadline of the row's life
    /// (`GroupPump::give_up`): no answer and no end of it is read.
    pub(super) fn give_up(&mut self) {
        self.waiting = None;
        self.end_read = true;
    }

    /// The join's session went past its first step, the row's life up: the group is joined.
    pub(super) fn went_up(&mut self) {
        self.joined_once = true;
    }

    /// Whether a join of the group was joined: the row's life was up once.
    pub(super) fn was_joined(&self) -> bool {
        self.joined_once
    }

    /// Whether the session passed the group over ([`Self::pass_over`]).
    pub(super) fn passed_over(&self) -> bool {
        self.passed_over
    }

    /// Pass the group over: the row's life at rest, it is joined again no more and holds no
    /// transport. A session seated on a refused join all the same ends at its open. Whether it
    /// was not passed over before.
    pub(super) fn pass_over(&mut self) -> bool {
        !core::mem::replace(&mut self.passed_over, true)
    }

    /// The group's address and the port its socket was bound on, where its stack named them.
    #[cfg(any(
        feature = "host-locators",
        all(feature = "admin-space", feature = "listen")
    ))]
    pub(super) fn listed_at(&self) -> Option<SocketAddr> {
        self.listed_at
    }

    /// Whether the group is joined (`GroupRecord::joined`): its stack said it joined, and the
    /// session did not pass it over. A group whose session ended on its own counts until it is
    /// joined again, as the open holds its row from the open to the close.
    pub(super) fn joined(&self) -> bool {
        if !self.joined_once || self.seat_opening() != GroupOpen::Joined {
            return false;
        }
        !self.passed_over
    }

    /// Whether the group still stands for the session: joined, under way, or to be joined again,
    /// as long as the session did not pass it over, which it does once the row's life rests
    /// (`Groups::group_rested`).
    pub(super) fn stands(&self) -> bool {
        !self.passed_over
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
        self.input.map(LinkWait::input)
    }

    /// Whether a read may wait in the group's receive itself for what it would wait on as `wait`
    /// (`GroupPump::await_input`): the session runs, and `wait` is its receive half's own input,
    /// on a half whose receive waits.
    #[cfg(feature = "multicast-beside-unicast")]
    pub(super) fn awaits(&self, wait: &LinkWait) -> bool {
        !self.has_ended() && self.awaited.is_some_and(|on| LinkWait::input(on) == *wait)
    }

    /// Whether a read of a session whose transport is this group may wait in the group's receive
    /// itself (`GroupPump::await_input`): the session runs, on a half whose receive waits.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    pub(super) fn awaits_receive(&self) -> bool {
        !self.has_ended() && self.awaited.is_some()
    }

    /// Whether the group's session runs over a stack that gives no wait for its input, so that it
    /// is looked at on its tick.
    pub(super) fn unwaited(&self) -> bool {
        !self.has_ended() && self.input.is_none()
    }

    /// When the group must next be looked at, on the session's clock in microseconds, with nothing
    /// arriving on it: its session's next beacon or sweep, as its last step said, or at once when
    /// it has not stepped yet, or when it ended and its end is still to be read; no later than its
    /// tick while its driver holds a frame the socket refused, as the task's own sweep tick offers
    /// it again, or, where `owes_answer`, while the group owes a member the rest of an answer
    /// (`RowCells::owed`), which the row's next walk goes on with, or while a frame a message left
    /// open is owed a step whose try of the row's place found it held (`Self::drive_owed`).
    /// `None`: nothing is due, as once its end was read, when the row's life says when it is
    /// joined again, and while the stack has not said whether it joined (`Self::join_under_way`):
    /// what it says reaches the session with the step that follows it.
    // Out of line: the read's wait and the turn of the group's row read it alike.
    #[inline(never)]
    pub(super) fn due_us(&self, owes_answer: bool) -> Option<u64> {
        if self.join_under_way() {
            return None;
        }
        match self.finished() {
            Some(true) => Some(0),
            Some(false) if self.counts().holds() || owes_answer || self.drive_owed() => {
                let tick_us = self.pace.now_us().saturating_add(GROUP_TICK_US);
                Some(
                    self.session_due_us()
                        .map_or(0, |due_us| due_us.min(tick_us)),
                )
            }
            Some(false) => Some(self.session_due_us().unwrap_or(0)),
            None => None,
        }
    }

    /// Whether the session's next step owes the socket a frame a message left open
    /// (`GroupTx::push`): a step that tried the row's place and found a sender's hold left it,
    /// so the group is due again within its tick, as while it holds a datagram.
    fn drive_owed(&self) -> bool {
        #[cfg(wz_tx_coalesce)]
        {
            self.cells().owes_drive()
        }
        #[cfg(not(wz_tx_coalesce))]
        {
            false
        }
    }

    /// When the group's session is next due with nothing arriving on it, on the session's clock in
    /// microseconds, as its last step held it: the word of the group's row of the read slots,
    /// which the session holds its due in (`GroupRun::due`). `None` until the session has a word,
    /// or stepped: due at once.
    fn session_due_us(&self) -> Option<u64> {
        self.cells().row_due.get().map(|row| row.due_us())
    }

    /// Ask the group's session to stop: at its next step it tells the group it leaves and lets
    /// the group's link go.
    pub(super) fn stop(&self) {
        self.cells().stop.set(true);
    }

    /// The group's member table, which this face holds and the group's session is stepped over by
    /// the read; `None` before a session built it.
    #[cfg(any(feature = "query", feature = "publish-fallback"))]
    fn table(&self) -> Option<&MemberTable> {
        // SAFETY: a face of the group is read under the session's lock. The read that steps the
        // group's session holds that lock whenever it changes the table's rows, and one that hands
        // a record out holds the table shared, so the reference made here is a shared one beside
        // another (`TableRef`). The reference is let go of before this face's caller lets the lock
        // go.
        unsafe { self.slot.members().read() }
    }

    /// Tell the group `change` in its own words ([`tell_group`]), through `push`, as its
    /// declarations say. A group whose session ended is told nothing.
    pub(super) fn tell(&self, push: &dyn GroupPush, change: &Delta<'_>) {
        if !self.has_ended() {
            tell_group(self.declarations, push, change);
        }
    }

    /// Whether this join is still to ask the group for its members' keyexprs, which it is once,
    /// when it comes up, when the group is told the session's keyexprs; the look answers it. Owed
    /// until the join's first JOIN has left (`GroupTxCore::announced`): before it, the link may
    /// not be open yet, and every member drops a frame of a session whose JOIN it has not heard,
    /// so an ask made then would be spent and reach no one.
    pub(super) fn owes_keyexpr_ask(&self) -> bool {
        self.counts().announced() && self.keyexpr_ask_owed.replace(false) && !self.has_ended()
    }

    /// Whether the join owed the group the asks of the session's liveliness subscribers, which
    /// the caller now asks: owed no more.
    #[cfg(feature = "liveliness")]
    pub(super) fn take_liveliness_ask(&self) -> bool {
        self.liveliness_ask_owed.replace(false)
    }

    /// Whether the join owes the group an ask the read's turn makes through the row's send place:
    /// its members' keyexprs once its first JOIN has left, the tokens of the session's liveliness
    /// subscribers, or both again for a member let go of for a gap that arrived again
    /// ([`Self::renew_asks`]). Read under the session's lock, owing nothing it reads.
    pub(super) fn owes_asks(&self) -> bool {
        if self.cells().asks_again.get() {
            return true;
        }
        #[cfg(feature = "liveliness")]
        if self.liveliness_ask_owed.get() {
            return true;
        }
        self.keyexpr_ask_owed.get() && self.counts().announced() && !self.has_ended()
    }

    /// Whether a member let go of for a gap on its reliable channel arrived again since this was
    /// last asked (`RowCells::note_members`), which owes the group again what a join of it asks:
    /// its members' keyexprs, owed again here where the group is told keyexprs, and what the
    /// caller asks once this answers `true`, the tokens of the session's liveliness subscribers
    /// and the declarations its write filters ask for. Asked ahead of the asks, by the read's
    /// turn (`Groups::ask_group`).
    pub(super) fn renew_asks(&self) -> bool {
        if !self.cells().asks_again.replace(false) {
            return false;
        }
        if self.declarations.declares_keyexprs() {
            self.keyexpr_ask_owed.set(true);
        }
        true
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

/// The send part of a group's row (`direct::RowTx`): a handle on the group's transmit state,
/// which lies in the group's row of the table of groups for the session's life, and what the
/// session tells the group of its declarations, which a put's key is named by. The read steps
/// each group's session itself: the row's send place owns it and is the one reach of the transmit
/// state, so one thread at a time reaches that state, with no other lock.
pub(super) struct GroupTx<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    stage: GroupStage<K, C, G>,
    declarations: GroupDeclarations,
    /// The send half of the group's transport, which the row's send place owns where the read
    /// steps each group's session itself: let go of under that place as the session's end is read
    /// (`Self::close_link`). `None` for a join whose link went before it was seated.
    link: Option<FaceLink<G>>,
    /// The cells of the join, where a JOIN the socket had no room for is asked of the session's
    /// next step (`Self::join_or_owe`).
    cells: JoinShared,
    /// What the part holds of its row to leave the row due where a send through it leaves the
    /// group work (`Self::left`), given as the part is placed in the row's send place
    /// (`Self::wake_row`), as a link's parts are lent their row's due word, the rows' bound and
    /// the reader's waker as they are placed; `None` before.
    wake: Option<super::direct::RowWake>,
    /// Whether the group is one of shared memory (`EngineHalf::group_shm`), which a put of a
    /// buffer of shared memory is sent the descriptor of.
    #[cfg(feature = "transport-shm")]
    shm: bool,
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupTx<K, C, G> {
    /// Whether the group's driver holds a frame its socket refused, which the group's next step
    /// offers again: what makes the group due on its tick (`GroupFace::due_us`).
    pub(super) fn holds_frame(&self) -> bool {
        self.stage.holds()
    }

    /// Give the part what it holds of its row (`direct::RowWake`), as it is placed in the row's
    /// send place.
    pub(super) fn wake_row(&mut self, wake: super::direct::RowWake) {
        self.wake = Some(wake);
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
        if let Some(wake) = &self.wake {
            wake.arm();
        }
    }

    /// Whether a message sent through the part leaves its frame open for the messages after it,
    /// as the group's `group-tx-coalesce` on asks: where the session's next step
    /// owes the group a frame left open already, or a read of the session waits on its wake, which
    /// the frame left open rings (`direct::RowWake`), so the frame leaves at that read's next
    /// step. With no such read (none runs, or it waits in the group's receive, which the wake does
    /// not end) each message leaves as it is sent, as with the policy off.
    #[cfg(wz_tx_coalesce)]
    fn coalesces(&self) -> bool {
        self.stage.params().policy.group_tx_coalesce()
            && (self.cells.owes_drive()
                || self
                    .wake
                    .as_ref()
                    .is_some_and(super::direct::RowWake::reader_waits))
    }

    /// Count one send of an operation that reached the part through the row's send place.
    #[cfg(all(test, feature = "app-transport", feature = "threads"))]
    pub(super) fn count_told(&self) {
        self.cells
            .told
            .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    }

    /// Whether the session governs the group and some egress rule judges what it sends, so a
    /// reply is held whole for the rules to read before it is written (`StageReplies`).
    #[cfg(feature = "access-acl-multicast")]
    fn judges_egress(&self) -> bool {
        self.cells
            .governed
            .get()
            .is_some_and(|peer| peer.egress().is_some())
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
    pub(super) fn publish(&self, put: GroupPut<'_>) -> GroupsSent {
        let Some(link) = self.link else {
            return GroupsSent::NONE;
        };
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
    fn write_put(&self, put: GroupPut<'_>) -> Result<usize, FanoutError> {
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
        let put = match verdict {
            EgressVerdict::AdmitWith(qos) => {
                overwritten = PushMetadata {
                    qos: Some(qos),
                    ..put.meta.clone()
                };
                GroupPut {
                    meta: &overwritten,
                    priority: qos.priority(),
                    ..put
                }
            }
            _ => put,
        };
        // A group told the session's keyexprs is sent the key by its declaration, as the tokio
        // engine's group is; any other by its literal.
        let key = self
            .declarations
            .names(put.keyexpr, put.wire.names_in(put.keyexpr));
        // Written from its parts, the bytes of the owned Push the builders would make; a key, a
        // payload or a field past its bound is refused as the builders refuse it.
        let suffix = match key.mapping_id {
            0 => Some(put.keyexpr),
            _ => key.suffix,
        };
        #[cfg(feature = "transport-shm")]
        if let Some(buffer) = put.shm.filter(|_| self.shm && put.kind == SampleKind::Put) {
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
        put: GroupPut<'_>,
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
        match with_send(&send, self.stage.declare_form(), |message| {
            self.push(&message)
        }) {
            Some(PushOutcome::Pushed) => {
                reservation.commit();
                Ok(0)
            }
            Some(PushOutcome::Congested | PushOutcome::ChainExpired | PushOutcome::Held) => Ok(0),
            Some(PushOutcome::Refused(_)) | None => Err(FanoutError::ExceedsCapacity),
        }
    }

    /// Whether the group's link is open: a join seated and its session not ended.
    pub(super) fn is_live(&self) -> bool {
        self.link.is_some_and(|link| link.is_open())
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
                with_send(send, self.stage.declare_form(), |message| self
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
        if self.stage.join_at_once() {
            return true;
        }
        self.cells.ask_join();
        false
    }

    /// Send the group a JOIN ahead of the answer to come, at once, as zenoh-pico pushes one before
    /// it answers a member's interest (`vendor/zenoh-pico/src/session/interest.c` @
    /// `// Push a join in case it's a new node`): a member that has not admitted this session yet
    /// admits it from the JOIN, and so takes the answer behind it. One the socket has no room for
    /// is asked of the session's next step, which comes before the answer is written again.
    fn join_ahead(&self) {
        let _ = self.join_or_owe();
    }

    /// One reply dropped: a member's answer not kept to be written again
    /// (`GroupNotes::answer_member`), or a reply the group refused that nothing owes, a query's
    /// answer among them (`StageReplies`), or a refused Request's Final the row's send place had
    /// no room for (`Session::keep_refused_final`).
    pub(super) fn count_reply_drop(&self) {
        self.stage.counts().count_reply_drop();
    }

    /// One reply not written for its own bytes, which its codec refused: answered by the Err in
    /// its place where that Err could be written (`MulticastReplySink`).
    pub(super) fn count_unwritable_reply(&self) {
        self.stage.counts().count_unwritable_reply();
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
        let _ = with_send(send, self.stage.declare_form(), |message| {
            self.stage.admit_reply(&message)
        });
    }

    /// Offer the Final of `rid`, of `qos`, at once: whether it left its query's row, taken by the
    /// group or refused by its codec, which an offer again would refuse the same. One the socket
    /// had no room for stays in that row, as a link's Final its link had no room for does
    /// (`Session::send_answers_owed`), and is counted nowhere.
    #[cfg(feature = "queryable")]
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
        tell_group(self.declarations, self, change);
    }

    /// Let the group's link go, the send half of its transport, which the row's send place owns,
    /// its holder the caller: what the driver is handed after it is lost with the link. A link let
    /// go of already stays so.
    // Out of line: each loss and leave of a group inlined the let go of its link.
    #[inline(never)]
    pub(super) fn close_link(&self) {
        if let Some(mut link) = self.link {
            link.let_go();
        }
    }

    /// Open the group's batch window (zenoh-pico `zp_batch_start` on its multicast transport).
    pub(super) fn batch_start(&self) {
        self.stage.batch_start();
    }

    /// Write what the group's batch window holds and keep it open (zenoh-pico `zp_batch_flush`).
    pub(super) fn batch_flush(&self) {
        self.stage.batch_flush();
    }

    /// Close the group's batch window and write what it held (zenoh-pico `zp_batch_stop`).
    pub(super) fn batch_stop(&self) {
        self.stage.batch_stop();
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
    #[cfg(feature = "queryable")]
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
            let (outcome, open) = self.stage.push_riding(message, true);
            if open && self.cells.owe_drive() {
                self.arm_row();
            }
            return outcome;
        }
        self.stage.push_encoded(message)
    }

    fn declare_form(&self) -> DeclareQosExt {
        self.stage.declare_form()
    }

    // Judged at the group's clock, the one its driver paces its waits with.
    #[cfg(feature = "access-acl-multicast")]
    fn egress(&self, facts: &JudgedFacts<'_>) -> EgressVerdict {
        match self.cells.governed.get() {
            Some(peer) => {
                super::egress::group_verdict(peer, facts, self.stage.driver().pace().now_us())
            }
            None => EgressVerdict::Admit,
        }
    }

    #[cfg(all(feature = "transport-shm", feature = "query"))]
    fn is_shm(&self) -> bool {
        self.shm
    }

    #[cfg(feature = "queryable")]
    fn answer(&self, f: &mut dyn FnMut(&dyn ResponseSink)) {
        f(&MulticastReplySink::new(
            StageReplies(self),
            self.stage.declare_form(),
            self.stage.reply_err_key(),
        ));
    }

    #[cfg(feature = "queryable")]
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
        // A governed group's egress rules read a reply held whole, as a link's gate of replies
        // does (`SessionLinkActions::reply_egress_verdict`): one they refuse is written nowhere,
        // and an offer of it again is refused the same.
        #[cfg(feature = "access-acl-multicast")]
        if self.0.judges_egress() {
            let Some(send) = reply.owned() else {
                return ReplyOffer::Unwritten;
            };
            if !self.0.admits_reply(&send) {
                return ReplyOffer::Denied;
            }
            return with_send(&send, self.0.declare_form(), |message| {
                self.0.stage.offer_reply(&message)
            })
            .unwrap_or(ReplyOffer::Unwritten);
        }
        reply
            .encoded(|message| self.0.stage.offer_reply(message))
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
        self.0.stage.enqueue(send);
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

/// What the read of a group shares with the group's face: the group's row, whose cells hold the
/// mark of input the socket may still hold, the members, the JOIN ask, the stop and the answer
/// owed a member, whose send place its answers to its members' asks are written under, and how
/// the group answers one.
struct GroupReads<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup, Abi: EngineCallbacks> {
    slot: SlotRef<K, C, G, Abi>,
    answering: Answering,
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

    /// Whether the group's handles are written in the column: a join after the group's first.
    #[cfg(all(
        test,
        feature = "std",
        feature = "app-transport",
        not(feature = "threads")
    ))]
    pub(super) fn written(&self) -> bool {
        *self.written
    }
}

/// What the group row's pump column holds of a join until the stack said whether it joined the
/// group (`GroupPump::seat`), the join's session lying unopened in the group's place till then: its
/// own part and its send part, which the column hands the holder of the row's send place then, so
/// no send reaches a group the stack has not joined. Held in the row, never by the join's face.
struct PendingJoin<
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: SplitGroup,
    Abi: EngineCallbacks,
> {
    /// The join's own part where it is a join again, which takes the place of the join before's
    /// as the session is built, so a session of the join before that still runs is read with its
    /// own until then; `None` for the group's first join, whose part the slot holds from the start.
    join: Option<GroupJoinPart<K, C, G, Abi>>,
    send: GroupTx<K, C, G>,
}

/// The place of a group's session, made once for the group and kept across its joins: the
/// session core's dispatcher, built where it lies (a slot machine for each peer, kilobytes in
/// all), and the rest of the session beside it. The read steps the dispatcher and the stage
/// itself, as it steps a link's session; the MCU image's loop over the same parts
/// (`wz_session_mcu::group_drive::MulticastPump`) is that image's. The dispatcher is the group's
/// member table: built at the group's first session and renewed for each one after
/// (`MulticastDispatcher::renew`). The members' fragment chains are not the place's: a
/// member is a peer of the group's face, and its chains lie in the face's Router, keyed by the
/// member, staged in the session's chain buffers under the session's one bound
/// (`reassembly-router`), or in the member's own buffers in the group's row (`MemberRejoin`),
/// whichever each step is lent (`Self::step`).
struct GroupPlace<T> {
    /// The group's member table, a dispatcher whose members' gates are the type a link's are
    /// (`RxConduitWords`) in the dispatcher's own word, a cell: each member's frame is judged
    /// under the session's lock, so no two judges meet at a gate, and the links' word, an atomic
    /// where threads share the session, would add a compare-and-swap to each frame for an order
    /// nothing needs. It lies in the group's row of the session's table of groups, which outlives
    /// the place (the read slots go before the session's state). `None` before the group's first
    /// session.
    table: Option<core::ptr::NonNull<MemberPlace>>,
    run: Option<GroupRun<T>>,
}

/// One session of a group, beside its dispatcher in the group's place: its parameters, read where
/// the group's transmit state holds them in the group's row, its transport, the cells of its join as the session holds them (the JOIN its face asks, the meter it
/// spaces what it receives on), the counters of the group's transmit state (`transport-stats`),
/// and what the session core's one step body keeps between its steps.
struct GroupRun<T> {
    params: InRow<MulticastParams>,
    transport: T,
    shared: JoinShared,
    #[cfg(feature = "transport-stats")]
    stats: InRow<RunStats>,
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

/// What a step of a group's session sends of its own (what the socket refused, the beacon, a batch
/// window's open frames ahead of the Close) goes through: the group's stage, as the holder of the
/// step reaches it. Everything else the group sends leaves through the stage on the thread that
/// sends it, so the step sends nothing of its own but these, and reads no pull seam.
trait StepSends {
    /// The runtime the stage's transmit state is made in.
    type Runtime: SessionRuntime + 'static;
    /// The driver the stage sends through.
    type Driver: PlaceWire + 'static;

    /// Lend `f` the group's stage, as the holder reaches it now: whether it was lent.
    fn lend(&mut self, f: LendStage<'_, Self::Runtime, Self::Driver>) -> bool;

    /// The step's beacon found no stage to leave through: owe it again at the next step.
    fn owe_join(&mut self);

    /// Let the group's link go, the send half the stage sends on, as the stop's last send.
    fn close_link(&mut self);

    /// The step's own sends are made: let go of what was held for them.
    fn let_go(&mut self);
}

wz_session_core::thin_fn_mut! {
    /// What [`StepSends::lend`] hands the group's stage to: a thin callback, as [`LendTx`] is.
    struct LendStage<Rt, D>: FnMut(stage: &GroupTxCore<Rt, D>) where [Rt: SessionRuntime];
}

/// The host of the one step body over the step's own sends, `S`.
struct SendsHost<S>(S);

impl<L, S> GroupHost<L> for SendsHost<S>
where
    L: wz_session_core::group_step::GroupLink + ?Sized,
    S: StepSends,
{
    // A stage the step cannot reach now is another sender's, whose sends offer what the socket
    // refused ahead of their own: the beacon waits for a step that reaches it.
    fn offer_held<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        _link: &mut L,
        _stats: &R,
    ) -> bool {
        let mut full = true;
        self.0
            .lend(LendStage::new(&mut |stage| full = stage.offer_held()));
        full
    }

    // The beacon is the JOIN the stage sends ahead of an answer, offered by the same body: a batch
    // window's open frames are handed to the driver first, so it advertises their numbers as well.
    // It leaves through the stage's driver, the send half the row's place owns, not the step's
    // link; one the socket has no room for at this beacon waits for the next. The KeepAlive leaves
    // the same way, the stage judging the tick by what left through it. A stage the step cannot
    // reach now is another sender's: the beacon is asked again, and that sender's send is speech
    // in the tick, which ends at a step that reaches it.
    fn write_own<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        _link: &mut L,
        sends: OwnSends<'_>,
        _stats: &R,
    ) -> bool {
        let join = sends.join.is_some();
        // The stage counts the datagram where the socket takes it.
        let lent = self.0.lend(LendStage::new(&mut |stage| {
            stage.own_sends(join, sends.end_tick)
        }));
        if !lent && join {
            self.0.owe_join();
        }
        lent
    }

    // The Close leaves as the JOIN does, through the stage's driver, which counts it.
    fn write_close<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        _link: &mut L,
        close: &[u8],
        _stats: &R,
    ) {
        self.0.lend(LendStage::new(&mut |stage| {
            let _ = stage.send_unframed(close);
        }));
        self.0.close_link();
    }

    // What the stage holds, a batch window's open frames among them, leaves ahead of the Close.
    fn flush_before_close<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        _link: &mut L,
        _stats: &R,
    ) {
        self.0.lend(LendStage::new(&mut |stage| {
            stage.batch_flush();
            let _ = stage.offer_held();
        }));
    }

    fn sent(&mut self) {
        self.0.let_go();
    }
}

/// A hold of a group's row's send place, as the read takes it for a step's own sends
/// (`direct::GroupRowHold`): the group's send part, held until the hold drops.
pub(super) trait HeldRow<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    /// The group's send part the held place holds.
    fn tx(&mut self) -> Option<&GroupTx<K, C, G>>;
}

/// A step's own sends as the read reaches the group's stage: through the hold of the group's row's
/// send place it took for the step before the session's lock, let go of once those sends are made,
/// or, where it took none, by a try of that place, which waits for nothing under the lock.
struct RowSends<'r, K: ?Sized + DynSink, C: ClockSource, G: SplitGroup, H> {
    held: Option<H>,
    row: Option<&'r dyn GroupRowPlace<K, C, G>>,
    /// What the row's place is tried with.
    key: PlaceKey<'r>,
    /// The cells of the join, which a beacon that found the place held is asked of again.
    shared: &'r RowCells,
}

impl<K, C, G, H> StepSends for RowSends<'_, K, C, G, H>
where
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: SplitGroup + 'static,
    H: HeldRow<K, C, G>,
{
    type Runtime = super::LinkRuntime<C, K>;
    type Driver = FaceDriver<G>;

    // One body for the step's four reaches of the stage (the offer, its own sends, the flush and
    // the Close), each of which inlined the hold's and the try's paths.
    #[inline(never)]
    fn lend(&mut self, mut f: LendStage<'_, Self::Runtime, Self::Driver>) -> bool {
        // Each reach sends a frame left open first (`GroupTxCore::offer_held`, and what is sent
        // unframed behind the batch), with the place held: none is owed after it.
        #[cfg(wz_tx_coalesce)]
        let shared = self.shared;
        let mut lent = |stage: &GroupCore<K, C, G>| {
            f.call(stage);
            #[cfg(wz_tx_coalesce)]
            shared.drove();
        };
        if let Some(held) = self.held.as_mut() {
            let Some(tx) = held.tx() else {
                return false;
            };
            lent(&tx.stage);
            return true;
        }
        self.row
            .is_some_and(|row| row.try_tx(self.key, LendTx::new(&mut |tx| lent(&tx.stage))))
    }

    fn owe_join(&mut self) {
        self.shared.ask_join();
    }

    fn close_link(&mut self) {
        if let Some(held) = self.held.as_mut() {
            if let Some(tx) = held.tx() {
                tx.close_link();
            }
            return;
        }
        if let Some(row) = self.row {
            let _ = row.try_tx(self.key, LendTx::new(&mut |tx| tx.close_link()));
        }
    }

    fn let_go(&mut self) {
        self.held = None;
    }
}

impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup, Abi: EngineCallbacks>
    GroupReads<K, C, G, Abi>
{
    /// The cells of the group's current join, which its row holds.
    fn cells(&self) -> &RowCells {
        self.slot.row().cells()
    }
}

/// A group's place that holds no session, as a join finds it (`GroupPlace::vacant`): what a join
/// writes its session in, unopened.
struct Vacant<'p, T>(&'p mut GroupPlace<T>);

impl<T> Vacant<'_, T> {
    /// Write a join's session in the place: the member table `table` it is stepped over, the
    /// parameters it runs with where the group's transmit state holds them, its `transport`, the cells of the join it shares with the face, and
    /// the counters of the group's transmit state (`transport-stats`). It is opened where it lies
    /// once the stack said whether it joined (`GroupPlace::open`).
    fn join(
        self,
        table: core::ptr::NonNull<MemberPlace>,
        params: InRow<MulticastParams>,
        transport: T,
        shared: JoinShared,
        #[cfg(feature = "transport-stats")] stats: InRow<RunStats>,
    ) {
        let Self(place) = self;
        place.table = Some(table);
        place.run = Some(GroupRun {
            params,
            transport,
            shared,
            #[cfg(feature = "transport-stats")]
            stats,
            step: None,
            fresh: true,
        });
    }
}

impl<T> GroupPlace<T> {
    /// A place that holds no session yet.
    const fn empty() -> Self {
        Self {
            table: None,
            run: None,
        }
    }

    /// Whether the place holds a session opened: from its open to the next leave.
    fn holds(&self) -> bool {
        self.opened().is_some()
    }

    /// The session the place holds, once it was opened.
    fn opened(&self) -> Option<&GroupRun<T>> {
        self.run.as_ref().filter(|run| run.step.is_some())
    }

    /// Whether the session's last step read to its bound; `false` while the place holds none.
    fn read_to_bound(&self) -> bool {
        self.run
            .as_ref()
            .and_then(|run| run.step.as_ref())
            .is_some_and(SessionStep::read_to_bound)
    }

    /// The place as a join finds it, empty: the one form a join writes its session in
    /// ([`Vacant::join`]). `None` while the place holds a session, opened or not, which no join
    /// writes over: the session a join again takes the place of was let go of as its end was read
    /// (`GroupPump::let_go`). `None` too while `cells`, the group's row's, hold an end not read
    /// yet, which a join's renewed cells would write over (`GroupFace::take_outcome`).
    fn vacant(&mut self, cells: &RowCells) -> Option<Vacant<'_, T>> {
        if self.run.is_some() || cells.end_written() {
            return None;
        }
        Some(Vacant(self))
    }

    /// Let go of the session the place holds, its transport with it, and keep the place and its
    /// member table.
    fn leave(&mut self) {
        self.run = None;
    }
}

impl<G, R: GroupReceive + 'static> GroupPlace<GroupSide<G, R>> {
    /// The receive half of the transport of the session the place holds, which the group's read
    /// slot waits in before a step (`GroupPump::await_input`); `None` while it holds none.
    fn receive(&self) -> Option<&(dyn GroupReceive + 'static)> {
        self.opened()
            .map(|run| &run.transport.rx as &(dyn GroupReceive + 'static))
    }

    /// [`Self::receive`], to wait in.
    fn receive_mut(&mut self) -> Option<&mut (dyn GroupReceive + 'static)> {
        self.run
            .as_mut()
            .filter(|run| run.step.is_some())
            .map(|run| &mut run.transport.rx as &mut (dyn GroupReceive + 'static))
    }

    /// Where the stack's join stands for the session the place holds unopened
    /// (`GroupReceive::opening`): `None` where it holds none, or one opened.
    fn opening(&self) -> Option<GroupOpen> {
        self.run
            .as_ref()
            .filter(|run| run.step.is_none())
            .map(|run| run.transport.rx.opening())
    }
}

impl<T: GroupTransport> GroupPlace<T> {
    /// Open the session the last join wrote in the place, where it lies, its due held in the word
    /// `due` lends (`None` keeps a word of its own): the dispatcher comes up where it lies, built
    /// at the group's first session and renewed for each after, under the config the session's
    /// parameters make, and opens the transport as its link, and its first JOIN is owed at once, at
    /// whatever reading of the clock its first step is made at. A transport that does not open is
    /// reported by the first step. Nothing where the place holds no session unopened.
    fn open(&mut self, due: Option<DueLend<LinkWord>>) {
        let Self { table, run } = self;
        let (Some(table), Some(run)) = (*table, run.as_mut()) else {
            return;
        };
        if run.step.is_some() {
            return;
        }
        // SAFETY: the member table lies in the group's row, which outlives the place.
        let table = unsafe { table.as_ref() };
        // SAFETY: a session is opened under the session's lock with no step of the group under
        // way, so no handle of the table and no reader's reference to it is live.
        let mut prepared = unsafe { table.prepare(MulticastConfig::of_group(&run.params, true)) };
        // SAFETY: as above, under the session's lock, and nothing is handed out while the session is
        // opened.
        let dispatcher = prepared.exclusive(unsafe { Hold::assume() });
        run.step = Some(SessionStep::opened(
            dispatcher,
            &mut StepLink(&mut run.transport),
            due,
        ));
    }

    /// One step of the session the place holds, its members' chains staged in `chains`, the
    /// Router of the group's face or the members' own buffers: a JOIN the face asked is made due,
    /// the step taken, and a session that runs on says when it is next due. `Some(outcome)` once
    /// the session ended, left in the join's cells for the face to read; a place that holds none
    /// steps nothing and answers [`MulticastOutcome::Stopped`], which no join's cells take.
    ///
    /// The chains are the group's across its joins, and a member's chains are keyed by its
    /// row in the dispatcher, which the next session gives again: a session's first step ends
    /// every chain a session before it left, and a session's end ends its own, which gives their
    /// buffers back to the session's chains at once. Each step bounds a message by the group's
    /// `transport/link/rx/max_message_size`, as a link's receive bounds it at each fragment. What
    /// the step sends of its own leaves through `host` (`SendsHost`), which is told once those
    /// sends are made, before anything the step reads is handed out. The step's reads are handed
    /// to `reader` as a face's receive, which it walks as a face's reads are walked, then the step
    /// is ended with its departures told the sink `reader` hands. The step is made at `now_us`,
    /// the read's reading of the clock of `clock`, the session's epoch, and reads up to `most`
    /// datagrams; the stop it reads is the one the session's close asks in the join's cells.
    fn step<C: ClockSource + 'static, X, H, D>(
        &mut self,
        clock: &CoopTime<C>,
        most: core::num::NonZeroUsize,
        now_us: u64,
        host: &mut H,
        chains: &mut X,
        reader: &mut D,
    ) -> Option<MulticastOutcome>
    where
        X: GroupChains<
            GROUP_MEMBERS,
            crate::PeerGrowth,
            core::cell::Cell<u64>,
            Resume = GroupResume,
        >,
        H: for<'l> GroupHost<StepLink<'l, T>>,
        D: StepReader + ?Sized,
    {
        let Self { table, run } = self;
        let Some(run) = run.as_mut() else {
            return Some(MulticastOutcome::Stopped);
        };
        let Some(step) = run.step.as_mut() else {
            return Some(MulticastOutcome::Stopped);
        };
        // SAFETY: the member table lies in the group's row, which outlives the place; every reader
        // of the table reads it under the session's lock, which the sink `reader` hands its reads
        // to takes as it is asked to hold (`DirectSink::hold`).
        let Some(mut dispatcher) = (*table).and_then(|table| unsafe { table.as_ref().handle() })
        else {
            run.shared.write_end(MulticastOutcome::Stopped);
            return Some(MulticastOutcome::Stopped);
        };
        if core::mem::take(&mut run.fresh) {
            chains.let_go_every();
        }
        chains.bound_messages(run.params.link_rx.max_message_size);
        if run.shared.take_join_ask() {
            step.ask_join();
        }

        // The stage's counters are the group's: its sends are counted there by its walk, and what
        // the session receives and beacons is counted there too.
        #[cfg(feature = "transport-stats")]
        let counters = run.stats;
        #[cfg(feature = "transport-stats")]
        let stats = &*counters;
        #[cfg(not(feature = "transport-stats"))]
        let stats = &();
        // The low 32 bits of the microsecond clock: the meter reads spans modulo 2^32, which the
        // session's epoch, one offset for every reading, does not move.
        #[cfg(feature = "resource-snapshot")]
        let tapped = wz_session_core::multicast_stats::IntervalTap::new(
            stats,
            Some(run.shared.meter()),
            || wz_runtime_core::TimeSource::now_monotonic_us(clock) as u32,
        );
        #[cfg(feature = "resource-snapshot")]
        let stats = &tapped;
        let now_ms = clock.ms_at(now_us);
        let input = StepInput {
            params: &run.params,
            now_ms,
            most,
            stop: run.shared.stop.get(),
        };
        let mut link = StepLink(&mut run.transport);
        let mut parts = StepParts {
            table: &mut dispatcher,
            link: &mut link,
            host,
            chains: &mut *chains,
        };
        // SAFETY: the step is made with the session's lock held (`Session::step_group`,
        // `GroupPump::leave`), and nothing is handed out before its reads.
        let held = unsafe { Hold::assume() };
        let outcome = match step.begin(input, &mut parts, stats, held) {
            Ok(begun) if D::READS => {
                let mut reads = step.reads(begun, most, parts, stats);
                reader.walk(&mut reads, now_ms);
                reads.settle(reader.sink());
                None
            }
            // A reader that reads nothing is handed only the stop's step, which ends at its begin
            // (`StepReader::READS`): one begun for it is left unended, its due read anew at the
            // next step, as `begin` marked it.
            Ok(_) => None,
            Err(outcome) => Some(outcome),
        };
        if let Some(outcome) = &outcome {
            chains.let_go_every();
            run.shared.write_end(outcome.clone());
        }
        outcome
    }
}

/// What a begun step of a group's session hands its reads to (`GroupPlace::step`): the read's
/// hand, which walks them as a face's reads are walked, or nothing, for the stop of
/// `GroupPump::leave`, whose step reads nothing.
pub(super) trait StepReader {
    /// Whether the reader walks a begun step's reads and ends the step. One that does not, the
    /// stop's (`GroupPump::leave`), is handed only a step that ends at its begin, which a stop
    /// asked makes (`GroupStep::begin`), so the step made for it carries no reading.
    const READS: bool = true;

    /// Walk `reads`, the step's reads as a face's receive, at the step's reading `now_ms`: what
    /// the socket holds, or a run of datagrams waited for in its receive ([`GroupStepReads`]).
    fn walk<X: GroupStepReads>(&mut self, reads: &mut X, now_ms: u64);

    /// The sink the step's end tells the departures it judges, of the reader's own type, so a
    /// build's one reader hands it without an object.
    type Sink: EventSink + ?Sized;

    /// That sink.
    fn sink(&mut self) -> &mut Self::Sink;
}

/// Walk `reads`, a begun step's reads as a face's receive, at the step's reading `now_ms`, into
/// `hand` by the run every face's reads are walked by: the step's bookkeeping lies before and
/// after its reads, so they are walked on, not served (`FaceRead::walk_on`). The units the walk
/// took.
pub(super) fn walk_reads<X: FaceRx, H: EventSink>(
    reads: &mut X,
    now_ms: u64,
    hand: &mut H,
) -> usize {
    let mut read = FaceRead::over(reads);
    read.walk_on(now_ms, hand);
    read.taken()
}

// A stopped step reads nothing and judges nothing: it is begun alone.
impl StepReader for wz_session_core::driver_loop::Unread {
    const READS: bool = false;

    type Sink = Self;

    fn walk<X: GroupStepReads>(&mut self, _reads: &mut X, _now_ms: u64) {}

    fn sink(&mut self) -> &mut Self {
        self
    }
}

/// What a group's read notes each event of the group's session against before it is handed out,
/// as only a group's events ask: the asks of its members, and its members.
pub(super) struct GroupNotes<
    'a,
    K: ?Sized + DynSink,
    C: ClockSource,
    G: SplitGroup,
    Abi: EngineCallbacks,
> {
    reads: &'a GroupReads<K, C, G, Abi>,
}

impl<
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupNotes<'_, K, C, G, Abi>
{
    /// Note `event` against the group's members (`RowCells::note_members`).
    pub(super) fn note(&self, event: &IterationEvent<'_, '_>) {
        self.reads.cells().note_members(event);
    }

    /// The member the record being handed came from, by the id its JOIN gave, as the read named it
    /// ahead of the record's datagram; `None` before the group's read named one.
    #[cfg(wz_group_senders)]
    pub(super) fn sender(&self) -> Option<MulticastPeerId> {
        self.reads.cells().sender.get()
    }

    /// Whether the session's rules judge the group's records: where it governs its groups
    /// (`govern-multicast`), as the current join was made.
    #[cfg(feature = "interceptors")]
    pub(super) fn governed(&self) -> bool {
        #[cfg(feature = "access-acl-multicast")]
        {
            self.reads.cells().governed.get().is_some()
        }
        #[cfg(not(feature = "access-acl-multicast"))]
        {
            false
        }
    }

    /// Whether the group answers its members' Interests (`GroupDeclarations::answers_interests`):
    /// one it does not answer is read no further, its row's place not taken.
    pub(super) fn answers_interests(&self) -> bool {
        self.reads.answering.told.answers_interests()
    }

    /// Lend `f` the group's send part, waiting for whatever holds its row's send place now:
    /// whether it was lent, which it is not before the group's first join was seated.
    pub(super) fn hold_row(&self, key: PlaceKey<'_>, f: LendTx<'_, K, C, G>) -> bool {
        self.reads
            .slot
            .row_place()
            .is_some_and(|row| row.hold_tx(key, f))
    }

    /// Answer `ask`, a member's Interest the group's read hands out, from `tables` through `tx`,
    /// the group's send part as a hold of its row's send place lends it, under the session's lock
    /// taken after that place, as every send on the row takes them: the group's JOIN ahead of it,
    /// then the rest of the answer owed before, then this one. Each answer is written whole, its
    /// `DeclareFinal` last, or stops at the reply the socket refused with no Final sent, as a
    /// member told the Final of an answer that misses a row believes it holds the whole set. What
    /// is left is then owed in the row's cells (`RowCells::owed`), and gone on with from the refused reply by the row's next walk (`Self::answer_owed`), as a
    /// link's is, which waits for the place too: a read waits behind a sender held on a full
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
        tx.join_ahead();
        if !self.answer_owed(tx, tables) {
            tx.count_reply_drop();
            return;
        }
        let mut progress = AnswerProgress::start(tables);
        if self.write_answer(tx, tables, ask, &mut progress) {
            return;
        }
        // SAFETY: as `Self::owed`'s; the reach `Self::answer_owed` made of it has ended.
        let owed = unsafe { self.owed() };
        if !OwedAnswer::keep_member(owed, ask, progress) {
            tx.count_reply_drop();
        }
    }

    /// Whether the group owes a member the rest of an answer (`RowCells::owed`), which makes the
    /// group's row due on its tick (`GroupFace::due_us`).
    pub(super) fn owes_answer(&self) -> bool {
        // SAFETY: as `Self::owed`'s: no body of the notes that reaches it runs meanwhile.
        unsafe { &*self.reads.cells().owed.get() }.is_some()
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
        unsafe { &mut *self.reads.cells().owed.get() }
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
        // SAFETY: as `Self::owed`'s; `Self::write_answer` reaches nothing of the notes.
        let owed = unsafe { self.owed() };
        // Gone on with where it is kept: the key's buffer is its largest part.
        let Some(kept) = owed.as_mut() else {
            return true;
        };
        let (ask, progress) = kept.member_answer();
        if !self.write_answer(tx, tables, &ask, progress) {
            return false;
        }
        *owed = None;
        true
    }

    /// Write the answer to `ask` from `tables` through `tx` from where `progress` says, which it
    /// moves to where the answer stopped (`replay::answer_member`): whether it is written whole.
    /// Out of line: a new ask and an owed one are written by this one body.
    #[inline(never)]
    fn write_answer(
        &self,
        tx: &GroupTx<K, C, G>,
        tables: &super::CoopTables<Abi>,
        ask: &MemberAsk<'_>,
        progress: &mut AnswerProgress,
    ) -> bool {
        super::replay::answer_member(
            tables,
            ask,
            progress,
            self.reads.answering,
            &StageReplies(tx),
        )
    }
}

/// What a group's pump lends for one step ([`GroupPump::lend`]), each part apart: the step, and
/// what the read's sink holds while the step runs, the notes its events are noted against and the
/// records they are handed out with, and the session's clock, which a run of the step's reads in
/// the group's receive reads after each wait ([`read_awaited`]).
pub(super) struct GroupLent<
    'a,
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: SplitGroup,
    Abi: EngineCallbacks,
> {
    pub(super) step: GroupStep<'a, K, C, G, Abi>,
    pub(super) notes: GroupNotes<'a, K, C, G, Abi>,
    pub(super) records: &'a mut GroupRecords<K, C, G, Abi>,
    pub(super) clock: GroupClock<'a, C>,
}

/// The session's clock as the read of a group's step reads it between two of its datagrams: its
/// source, read in microseconds, and the session's epoch, which the step counts milliseconds from.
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
    /// A reading of the session's clock, in microseconds.
    pub(super) fn now_us(&self) -> u64 {
        self.source.now_us()
    }

    /// The reading `now_us` in the milliseconds of the session's epoch, which the step's reads are
    /// stamped with.
    pub(super) fn ms_at(&self, now_us: u64) -> u64 {
        self.epoch.ms_at(now_us)
    }
}

/// One step of a group's session, lent apart from what its read hands the step's records out
/// with ([`GroupPump::lend`]), so the read's sink holds those while the step runs.
pub(super) struct GroupStep<
    'a,
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: SplitGroup,
    Abi: EngineCallbacks,
> {
    clock: &'a CoopTime<C>,
    place: &'a mut GroupPlace<SessionLink<G>>,
    reads: &'a GroupReads<K, C, G, Abi>,
}

impl<
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupStep<'_, K, C, G, Abi>
{
    /// One step of the group's session at the read's reading `now_us` of the session's clock,
    /// reading up to `most` of the group's datagrams, walked by `reader` as a face's reads are
    /// walked (`StepReader`), so each datagram's records are handed out before the next is
    /// received. The
    /// group's mark of input (`GroupFace::took_input`) is left where the reads ended on `most`,
    /// the socket then maybe holding more, and cleared where they ended on a receive that found
    /// none. Whether the session ended at this step, its end left for the session to read. The
    /// members' chains are staged in `reasm`, the Router of the group's face
    /// (`reassembly-router`, its policy on), or else in the members' own buffers in the group's
    /// row. The step's own sends leave through `held`, the hold of the group's row's send place the read took for them,
    /// let go of once they are made; with none, through a try of that place.
    pub(super) fn run<H: HeldRow<K, C, G>, D: StepReader + ?Sized>(
        self,
        reader: &mut D,
        #[cfg(feature = "reassembly-router")] reasm: Option<&mut SessionReassembly>,
        most: core::num::NonZeroUsize,
        now_us: u64,
        key: PlaceKey<'_>,
        held: Option<H>,
    ) -> bool {
        let Self {
            clock,
            place,
            reads,
        } = self;
        let mut rejoin = reads.slot.member_rejoin();
        let mut host = SendsHost(RowSends {
            held,
            row: reads.slot.row_place(),
            key,
            shared: reads.cells(),
        });
        #[cfg(feature = "reassembly-router")]
        let ended = {
            let mut chains = match reasm {
                Some(reasm) => ChosenChains::Router(reasm),
                // SAFETY: the buffers lie in the group's row, which outlives the step, apart from
                // the place; the holder of the group's read slot alone reaches them, as it does
                // the place.
                None => ChosenChains::Own(unsafe { rejoin.as_mut() }),
            };
            place.step(clock, most, now_us, &mut host, &mut chains, reader)
        };
        #[cfg(not(feature = "reassembly-router"))]
        let ended = {
            // SAFETY: as above.
            let rejoin = unsafe { rejoin.as_mut() };
            place.step(clock, most, now_us, &mut host, rejoin, reader)
        };
        // An ended session's step left its end in the join's cells for the face to read.
        if ended.is_some() {
            return true;
        }
        reads.cells().took.set(place.read_to_bound());
        false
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
/// builds its session in the same place (`Self::rejoin`). The place lies in the group's
/// row of the session's table of groups; the slot holds handles.
pub(super) struct GroupPump<
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: SplitGroup,
    Abi: EngineCallbacks,
> {
    /// What the row holds for the group's life, whatever join it is at.
    row: GroupRowPart<K, C, G, Abi>,
    /// What the join the row is at gave it (`GroupFaces::join_group`).
    join: GroupJoinPart<K, C, G, Abi>,
    /// The join the row is at, until the stack said whether it joined the group: its session is
    /// built, and its send part handed out, then (`Self::seat`).
    pending: Option<PendingJoin<K, C, G, Abi>>,
    /// What the last step of the session came to while no look at the row read it yet
    /// (`Self::stepped`): whether the session ended at it. The look after the step reads it, as a
    /// face's look reads the end its pump left in the read slot.
    stepped: Option<bool>,
}

/// The part of a group's session its row of the read slots holds for the group's life, whatever
/// join the group is at: the runtime and the session's clock, the row's due word, the place of the
/// session and the row of the session's table of groups that place lies in. Made from what the row
/// and the group's row of the table of groups are, with no join's part (`group-face.md` 5.3).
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
    /// The group's row of the session's table of groups, which the session's, the reads' and the
    /// records' handles reach into, and which outlives the slot.
    slot: SlotRef<K, C, G, Abi>,
    /// How many datagrams a step of the group's session reads at most, the deploy's
    /// `group_reads_per_move`, read once as the row part is made.
    most: core::num::NonZeroUsize,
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
    ) -> Self {
        Self {
            runtime,
            clock,
            row_due,
            place: slot.place(),
            slot,
            most,
        }
    }
}

/// The part of a group's session one join gives its row (`GroupFaces::join_group`): what the read notes
/// each event against, and what each record is handed out with (the group's face, the sink of its
/// replies, and the generation a member's query is answered under).
struct GroupJoinPart<
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: SplitGroup,
    Abi: EngineCallbacks,
> {
    reads: GroupReads<K, C, G, Abi>,
    records: GroupRecords<K, C, G, Abi>,
}

impl<
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupPump<K, C, G, Abi>
{
    /// The read slot of the group's first join over the group's `row` part: the join's own
    /// part, `join`, and its session and send part, `pending`, which the slot builds in the row's
    /// place, the one place the group's joins take, once the stack said whether it joined
    /// (`Self::seat`).
    fn new(
        row: GroupRowPart<K, C, G, Abi>,
        join: GroupJoinPart<K, C, G, Abi>,
        pending: PendingJoin<K, C, G, Abi>,
    ) -> Self {
        Self {
            row,
            join,
            pending: Some(pending),
            stepped: None,
        }
    }

    /// Where the stack's join stands for the join whose session the place holds unopened
    /// (`GroupReceive::opening`), read off its receive half where the join wrote it: `None` where
    /// the place holds none.
    pub(super) fn waiting(&self) -> Option<GroupOpen> {
        self.place().opening()
    }

    /// Open the session of the join the place holds unopened, where the join wrote it, once the
    /// stack said whether it joined the group, its due held in the row's due word: a join the stack
    /// refused is opened all the same, and its session ends at its open (`GroupStep::opened`).
    /// The join's send part, which the caller places in the row's send place; `None` while the
    /// stack has not answered, or where the slot holds no join unopened.
    pub(super) fn seat(&mut self) -> Option<GroupTx<K, C, G>> {
        if self.waiting()? == GroupOpen::UnderWay {
            return None;
        }
        let PendingJoin { join, send } = self.pending.take()?;
        let due = Self::due_lend(self.row.row_due);
        self.place_mut().open(Some(due));
        if let Some(join) = join {
            self.withdraw_from_face();
            self.join = join;
        }
        self.lend_to_face();
        Some(send)
    }

    /// The lend of the row's word to the session built next.
    fn due_lend(row_due: core::ptr::NonNull<LinkWord>) -> DueLend<LinkWord> {
        // SAFETY: the word lies in the group's row of the read slots, which outlives the slot and
        // every session it builds; the session is its one writer while it is lent, and the slot
        // takes it back as it lets the session go (`Self::let_go`, `Self::leave`), while a session
        // built anew is lent it again only through this. A cell word is reached under the
        // session's lock alone, as the session is stepped and its face reads it. No bound is lent:
        // the group's due is read off its row's word by the group's own (`GroupFace::due_us`).
        unsafe { DueLend::new(row_due, None) }
    }

    /// Lend the row's due word to the group's current join, whose face reads it.
    fn lend_to_face(&self) {
        self.row.slot.row().cells().row_due.set(Some(RowDue {
            word: self.row.row_due,
            epoch_us: self.row.clock.us_at_ms(0),
        }));
    }

    /// Take the group's next join, `pending`, into the slot, its session written unopened in the
    /// place the last one lay in and let go of: its session opened there, and its own part taken
    /// in, once the stack said whether it joined (`Self::seat`).
    fn rejoin(&mut self, pending: PendingJoin<K, C, G, Abi>) {
        self.pending = Some(pending);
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
    /// keep-alive tick: the step whose own sends the read holds
    /// the group's row's send place for (`Session::step_group`). A due a member's JOIN re-armed
    /// owes no send, so the read waits behind no holder of the place for each beacon of a member.
    /// Read off the session the slot alone reaches.
    pub(super) fn owes_sends(&self, now_us: u64) -> bool {
        let now_ms = self.row.clock.ms_at(now_us);
        self.place().run.as_ref().is_some_and(|run| {
            run.step
                .as_ref()
                .is_some_and(|step| step.owes_sends(now_ms))
        })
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
    /// session, written in the place unopened and lent no due, goes with its transport and its
    /// send part, so what the transport holds of the stack's goes back before the group is joined
    /// again, and the place stays for that join. Nothing where the slot holds no join unopened.
    pub(super) fn give_up(&mut self) {
        if self.pending.take().is_some() {
            self.place_mut().leave();
        }
    }

    /// Take the row's word back from the session let go of: it holds no due, and nothing the
    /// session left writes it.
    fn take_due_back(&self) {
        // SAFETY: the word lies in the group's row, which outlives the slot (`Self::due_lend`).
        wz_session_core::due_word::end_lend(unsafe { self.row.row_due.as_ref() });
    }

    /// A reading of the session's clock, for a step with none at hand.
    pub(super) fn now_us(&self) -> u64 {
        self.row.runtime.clock().now_us()
    }

    /// What the group's events are noted against, borrowed apart from a step: what the read's turn
    /// goes on with the rest of a member's answer through once a step is made
    /// (`Session::group_step`).
    pub(super) fn notes(&self) -> GroupNotes<'_, K, C, G, Abi> {
        GroupNotes {
            reads: &self.join.reads,
        }
    }

    /// Whether the group owes a member the rest of an answer (`GroupNotes::owes_answer`), which
    /// makes the group's row due on its tick (`GroupFace::due_us`).
    pub(super) fn owes_answer(&self) -> bool {
        self.notes().owes_answer()
    }

    /// The step of the group's session, the notes its events are noted against, and the records
    /// they are handed out with, lent apart for one step: the read's sink holds the notes and the
    /// records while the step runs (`Session::step_group`).
    pub(super) fn lend(&mut self) -> GroupLent<'_, K, C, G, Abi> {
        let Self {
            row:
                GroupRowPart {
                    runtime,
                    clock,
                    place,
                    ..
                },
            join: GroupJoinPart { reads, records },
            pending: _,
            stepped: _,
        } = self;
        let reads = &*reads;
        let clock = &*clock;
        GroupLent {
            step: GroupStep {
                clock,
                // SAFETY: as `Self::place_mut`, the place's field borrowed alone for the lend.
                place: unsafe { place.as_mut() },
                reads,
            },
            notes: GroupNotes { reads },
            records,
            clock: GroupClock {
                source: runtime.clock(),
                epoch: clock,
            },
        }
    }

    /// End the group's session: its stop asked, and its last step taken, which tells the group it
    /// leaves and ends its members' chains in `reasm`, the Router of the group's face
    /// (`reassembly-router`, its policy on), or else in the members' own buffers in the group's
    /// row. A stopped session's step sends its Close and reads nothing, so it is handed no sink of records. A
    /// slot whose session ended already has nothing to tell. The stop's own sends (a batch
    /// window's open frames, then the Close) leave through `held`, the hold of the group's row's
    /// send place its caller took before the session's lock; with none, the place holds no
    /// group's send part, and a try of it finds none either.
    pub(super) fn leave<H: HeldRow<K, C, G>>(
        mut self,
        #[cfg(feature = "reassembly-router")] reasm: Option<&mut SessionReassembly>,
        key: PlaceKey<'_>,
        held: Option<H>,
    ) {
        if !self.holds_session() {
            return;
        }
        self.join.reads.cells().stop.set(true);
        let now_us = self.now_us();
        let mut host = SendsHost(RowSends {
            held,
            row: self.join.reads.slot.row_place(),
            key,
            shared: self.join.reads.cells(),
        });
        // A stopped step reads nothing: its sink adds no record walk to the sink table's.
        // SAFETY: as `Self::place_mut`; the turn borrows the slot's other fields alone.
        let place = unsafe { self.row.place.as_mut() };
        let mut rejoin = self.row.slot.member_rejoin();
        let clock = &self.row.clock;
        let most = core::num::NonZeroUsize::MIN;
        let unread = &mut wz_session_core::driver_loop::Unread;
        // The end the step answers is not read here: the step left it in the join's cells, where the
        // face takes it (`GroupFace::take_outcome`).
        #[cfg(feature = "reassembly-router")]
        let _ = {
            let mut chains = match reasm {
                Some(reasm) => ChosenChains::Router(reasm),
                // SAFETY: as `GroupStep::run`'s, the buffers apart from the place in the group's
                // row.
                None => ChosenChains::Own(unsafe { rejoin.as_mut() }),
            };
            place.step(clock, most, now_us, &mut host, &mut chains, unread)
        };
        #[cfg(not(feature = "reassembly-router"))]
        let _ = {
            // SAFETY: as `GroupStep::run`'s, the buffers apart from the place in the group's row.
            let rejoin = unsafe { rejoin.as_mut() };
            place.step(clock, most, now_us, &mut host, rejoin, unread)
        };
        self.take_due_back();
    }
}

// Under the struct's own bounds, which its drop is held to: the withdrawal reads only the join's
// cells, and the place's leave lets its session go, neither naming the transport's own calls.
impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup, Abi: EngineCallbacks>
    GroupPump<K, C, G, Abi>
{
    /// Withdraw from the group's current join what `Self::lend_to_face` lent it.
    fn withdraw_from_face(&self) {
        self.row.slot.row().cells().row_due.set(None);
    }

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
        self.withdraw_from_face();
        // The session goes with the slot, as the place's one holder: what its transport holds of
        // the stack's goes back before the stack's own tables do.
        self.place_mut().leave();
    }
}

/// The word of a group's row the group's session holds its due in, as the read slot lends it to
/// the join's face (`GroupFace::session_due_us`): the word, and the reading of the session's clock
/// its milliseconds count from.
#[derive(Clone, Copy)]
struct RowDue {
    word: core::ptr::NonNull<LinkWord>,
    epoch_us: u64,
}

impl RowDue {
    /// The due the word holds, in microseconds of the session's clock: at once where it is to be
    /// read anew, `u64::MAX` where it holds none.
    fn due_us(&self) -> u64 {
        // SAFETY: the word lies in the group's row, which outlives every join's face; a face reads
        // it under the session's lock, which a cell word is written under (`GroupPump::due_lend`).
        let due_ms = wz_session_core::due_word::wait_due_ms(unsafe { self.word.as_ref() });
        self.epoch_us.saturating_add(due_ms.saturating_mul(1000))
    }
}

/// What the session's transport reads of the group (`wz_runtime_coop::transport`): each a reading
/// of the group's own.
impl<
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: SplitGroup + 'static,
        Abi: EngineCallbacks,
    > GroupRecord for GroupFace<K, C, G, Abi>
{
    fn id(&self) -> FaceId {
        self.face.id()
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

    // The session's own due: the rest of an answer the face's records owe is the row's, which
    // the row's look adds (`Session::group_after`).
    fn due_us(&self) -> Option<u64> {
        GroupFace::due_us(self, false)
    }

    fn stop(&self) {
        GroupFace::stop(self);
    }

    fn joined(&self) -> bool {
        GroupFace::joined(self)
    }

    #[cfg(feature = "query")]
    fn asks_queries(&self) -> bool {
        self.declarations().asks_queries()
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
            // A keyexpr the wire cannot carry is not sent.
            if !told.declares_keyexprs() || declare_kexpr(declare_form, declared, keyexpr).is_err()
            {
                return;
            }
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

/// A write filter's ask of each group's members' declarations, its texts borrowed: its key's
/// declaration and rest are read off the key's wire form against the key
/// ([`WireKey::names_in`]). Its row keeps no part of it, so only the declaration tells it
/// ([`Delta::Filter`]).
pub(super) type FilterAsk<'a> = wz_session_control::FilterAsk<&'a str>;

/// The ABI's form of a key the session's tables name `form` on the wire, for a group asked again
/// for the declarations on a write filter's key (`Groups::ask_filters_of`): the declaration's id
/// and the rest of the key by its length, read against the key handed beside it
/// ([`WireKey::names_in`]), so the tables stay the one place the form lies and nothing of the key
/// is copied.
// Out of line: each entity a group is told of inlined the cut of its key's tail.
#[inline(never)]
pub(super) fn wire_key_of(form: WireForm<'_>) -> WireKey {
    WireKey::aliased_tail(form.mapping, form.suffix.len())
}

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

/// What a read does with a group between two turns of its own ([`read_awaited`]): one step of
/// the group's pump, stepped by the read's engine, whose reads are the run the read makes in the
/// group's receive.
pub(super) trait AwaitedReads {
    /// One step of the group at the reading `now_us`, begun once, whose reads are the run of
    /// [`run_awaited`] up to `deadline_us` ([`AwaitedRun`]), then ended once: whether its
    /// session ended.
    fn step(&mut self, now_us: u64, deadline_us: u64) -> bool;
}

/// The reads of one begun step of a group's session as a read that waits in the group's receive
/// makes them ([`read_awaited`]): a wait, then the datagram it kept, again and again.
pub(super) trait AwaitedRun {
    /// Wait in the group's receive for at most `timeout_us` past the reading `since_us`, with
    /// nothing of the session held, for a member's datagram, kept for the read after it
    /// (`GroupReceive::await_input`): whether one was kept.
    fn await_input(&mut self, timeout_us: u64, since_us: u64) -> bool;

    /// A reading of the session's clock.
    fn now_us(&mut self) -> u64;

    /// Go on at the reading `now_us`, and read where `kept`: after a wait, the datagram it kept;
    /// in a run with no time to wait, what the receive holds already, up to the step's bound. Its
    /// records are handed out. Whether the reads may go on past it: it was read whole and the
    /// read's sink takes another. A wait that kept nothing reads nothing and ends the reads.
    fn read_on(&mut self, now_us: u64, kept: bool) -> bool;

    /// Whether the read owes the session a turn of its own at `now_us` (its bookkeeping, a
    /// periodic job, another row's due, a close), which only the read's turn takes.
    fn owed(&mut self, now_us: u64) -> bool;
}

/// The reads of a group that is the one input its read waits on, on a receive half whose receive
/// waits (`GroupFace::awaits`), up to `deadline_us`, the end of the read's wait, from the read's
/// reading `since_us`: one step of the group's session, begun at `since_us` and ended once, whose
/// reads are a run of waits in the group's receive for what is left of the time, each followed by
/// the datagram it kept, as zenoh-pico's read task handles a datagram a receive
/// (`vendor/zenoh-pico/src/transport/multicast/read.c` @
/// `ret = _z_transport_message_decode(&t_msg, &zbuf);`). The step's beacon, its stop, its carrier
/// and the leases are so paid once a run, and the read's own turn once a deadline, not once a
/// datagram. A step with no time to wait, `deadline_us` at `since_us`, which is every step of a
/// read that does not wait in the group's receive, is the run of no wait: what the receive holds
/// already read once, up to the step's bound, so the one loop reads both. Whether the session
/// ended.
pub(super) fn read_awaited(reads: &mut impl AwaitedReads, deadline_us: u64, since_us: u64) -> bool {
    reads.step(since_us, deadline_us)
}

/// The run of one step's reads in a group's receive ([`read_awaited`]). It ends at a wait that
/// kept nothing, at a datagram after which the reads may not go on (one the read stopped inside, a
/// sink that takes no other, as a closed session's), at the deadline, and where the read owes the
/// session a turn: a datagram that wrote the face's tables, a job that fell due or another row's
/// due waits for no later datagram, however many more the group holds. The deadline is the read's
/// whole wait, which no row's due lies past, so a group whose datagrams never stop holds the
/// session's other rows and timers no longer than a quiet one would. A run with no time to wait
/// reads once, at `since_us`, with no wait and no reading of the clock.
// In line: its one caller a build makes is the step's reader, which it is the reads of.
#[inline]
pub(super) fn run_awaited<R: AwaitedRun + ?Sized>(run: &mut R, deadline_us: u64, since_us: u64) {
    let waits = deadline_us > since_us;
    let mut now_us = since_us;
    loop {
        let kept = !waits || run.await_input(deadline_us.saturating_sub(now_us), now_us);
        if waits {
            now_us = run.now_us();
        }
        if !run.read_on(now_us, kept) || now_us >= deadline_us || run.owed(now_us) {
            return;
        }
    }
}

/// The longest a read waits in a group's receive with the session's wake left out of its wait, in
/// milliseconds: what the wake would have ended at once (a get another
/// thread asks, a stop of the read task, the session's close) is served no later, as zenoh-pico's
/// read task serves it once its socket's default timeout ends a receive
/// (`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(Z_CONFIG_SOCKET_TIMEOUT 100`).
pub(super) const WAKE_LEFT_MOST_MS: u32 = 100;

/// How long a read's wait `on`, bounded at `us` microseconds, waits in a group's receive
/// ([`read_awaited`]), or `None` where it is made on its entries: its one link input is a group's
/// whose receive `awaits` it, and nothing lies beside it but the session's wake `wake`, which then
/// leaves the wait, whose bound is then at most [`WAKE_LEFT_MOST_MS`]. A read that waited on both
/// would make two system calls a datagram, the wait and the receive, and turn the whole session
/// after each, where zenoh-pico's read task makes one receive a datagram. `wake` is `None` where
/// the wake must stay (a clock the program moves, whose word only the wake carries) or the
/// session has none.
#[cfg(feature = "multicast-beside-unicast")]
pub(super) fn awaited_alone(
    on: &mut alloc::vec::Vec<LinkWait>,
    us: u64,
    wake: Option<LinkWait>,
    awaits: impl Fn(&LinkWait) -> bool,
) -> Option<u64> {
    match on.as_slice() {
        [only] => awaits(only).then_some(us),
        [only, beside] if wake.is_some_and(|wake| wake == *beside) && awaits(only) => {
            on.truncate(1);
            Some(us.min(u64::from(WAKE_LEFT_MOST_MS).saturating_mul(1_000)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod gap_asks_tests {
    use super::*;
    use wz_session_core::multicast_peer_arrived::MulticastPeerArrived;
    use wz_session_core::multicast_peer_lost::MulticastPeerLost;

    fn peer(byte: u8) -> MulticastPeerId {
        MulticastPeerId::from_wire(&[byte, 0x5a])
    }

    fn cells() -> RowCells {
        RowCells::new(GROUP_MEMBERS)
    }

    fn lost(byte: u8, reason: MulticastPeerLostReason) -> MulticastPeerLost {
        MulticastPeerLost {
            peer: peer(byte),
            reason,
            sender: 1,
        }
    }

    fn arrived(byte: u8) -> MulticastPeerArrived {
        MulticastPeerArrived {
            peer: peer(byte),
            whatami: wz_session_core::WhatAmI::Peer,
            locator: SocketAddr::from(([10, 0, 0, byte], 7447)),
        }
    }

    /// A join renews the row's cells where they lie as a join not begun: an input marked, a stop,
    /// an end, a JOIN asked, an arrival again owed its asks, a member let go for a gap and a frame
    /// owed the next step, each left by the join before, read as none. The CONTROL is each read
    /// before the renewal. Turned red by a renewal that leaves one of them (`RowCells::renew`,
    /// `GapLost::renew`).
    #[test]
    fn a_join_renews_the_rows_cells_as_a_join_not_begun() {
        let mut row = cells();
        row.took.set(true);
        row.stop.set(true);
        row.write_end(MulticastOutcome::Stopped);
        row.ask_join();
        row.asks_again.set(true);
        row.gap_lost.borrow_mut().lost(peer(1));
        #[cfg(wz_tx_coalesce)]
        assert!(row.owe_drive() && row.owes_drive(), "CONTROL: a frame owed");
        assert!(
            row.took.get() && row.stop.get() && row.end_written() && row.asks_again.get(),
            "CONTROL: the join before left its marks"
        );
        row.renew(GROUP_MEMBERS);
        #[cfg(wz_tx_coalesce)]
        assert!(!row.owes_drive(), "no frame owed");
        assert!(!row.took.get() && !row.stop.get() && !row.asks_again.get());
        assert!(!row.end_written(), "no end");
        assert!(!row.take_join_ask(), "no JOIN asked");
        assert!(
            !row.gap_lost.borrow_mut().arrived(&peer(1)),
            "no member kept for a gap"
        );
    }

    /// The frame a message left open is owed the session's next step once however many messages
    /// ride it, so the row is armed for the first alone, and a step that reached the stage owes
    /// none. Turned red by an owe that answers fresh twice (`RowCells::owe_drive`), or a reach that
    /// leaves the owe (`RowCells::drove`).
    #[cfg(wz_tx_coalesce)]
    #[test]
    fn a_frame_left_open_is_owed_the_next_step_once() {
        let row = cells();
        assert!(!row.owes_drive(), "none owed before a message");
        assert!(row.owe_drive(), "the first message asks for the step");
        assert!(!row.owe_drive(), "the messages riding it do not");
        assert!(row.owes_drive());
        row.drove();
        assert!(!row.owes_drive(), "the step sent it");
        assert!(row.owe_drive(), "the next frame asks again");
    }

    /// A member let go of for a gap is kept until it arrives again, once, and an arrival of a
    /// member never kept is none of them. Turned red by an arrival that does not clear its row,
    /// or a member kept twice.
    #[test]
    fn a_member_let_go_for_a_gap_is_kept_until_it_arrives_again() {
        let mut kept = GapLost::new(GROUP_MEMBERS);
        kept.lost(peer(1));
        kept.lost(peer(1));
        assert!(!kept.arrived(&peer(2)), "a member never let go of");
        assert!(kept.arrived(&peer(1)));
        assert!(!kept.arrived(&peer(1)), "kept once, and arrived once");
    }

    /// When every row holds a member, the one kept first gives way to the next. Turned red by a
    /// full table that drops the newest, or by a row written past the table.
    #[test]
    fn a_full_table_gives_way_from_its_first_member() {
        let mut kept = GapLost::new(GROUP_MEMBERS);
        let first = u8::try_from(GROUP_MEMBERS).expect("the build's members fit a byte");
        for byte in 0..first {
            kept.lost(peer(byte));
        }
        kept.lost(peer(first));
        assert!(kept.arrived(&peer(first)), "the newest is kept");
        if GROUP_MEMBERS > 1 {
            assert!(!kept.arrived(&peer(0)), "the first gave way");
            assert!(kept.arrived(&peer(1)));
        }
    }

    /// A table let grow past its fixed rows keeps as many members let go of for a gap as its
    /// config lets the member table hold, and then gives way from the first; one held to its rows
    /// keeps its rows' worth whatever the config states. Turned red by kept members held to the
    /// fixed rows in a table that grows, or rows added past the members the config allows.
    #[test]
    fn the_kept_members_grow_with_the_member_table() {
        let room = GROUP_MEMBERS + 2;
        let kept = if <crate::PeerGrowth as TableGrowth>::GROWS {
            room
        } else {
            GROUP_MEMBERS
        };
        let last = u8::try_from(kept).expect("the members fit a byte");
        let mut lost = GapLost::new(room);
        for byte in 0..=last {
            lost.lost(peer(byte));
        }
        assert_eq!(
            GROUP_MEMBERS + lost.grown.rows().len(),
            kept,
            "rows past the fixed ones only up to the room"
        );
        assert!(!lost.arrived(&peer(0)), "the first gave way");
        for byte in 1..=last {
            assert!(lost.arrived(&peer(byte)), "member {byte} is kept");
        }
    }

    /// The arrival again of a member let go of for a gap owes the group the asks a join makes;
    /// one let go of any other way, and a member that never left, owe none. Turned red by a
    /// departure of another reason kept (`RowCells::note_members`), or an arrival again that
    /// owes nothing.
    #[test]
    fn only_an_arrival_after_a_gap_owes_the_asks_again() {
        let cells = cells();
        for reason in [
            MulticastPeerLostReason::Closed,
            MulticastPeerLostReason::LeaseExpired,
            MulticastPeerLostReason::CapabilitiesChanged,
        ] {
            cells.note_members(&IterationEvent::MulticastPeerLost(lost(1, reason)));
            cells.note_members(&IterationEvent::MulticastPeerArrived(arrived(1)));
            assert!(!cells.asks_again.get(), "{reason:?} owes no asks");
        }
        cells.note_members(&IterationEvent::MulticastPeerLost(lost(
            2,
            MulticastPeerLostReason::ReliableGap,
        )));
        cells.note_members(&IterationEvent::MulticastPeerArrived(arrived(3)));
        assert!(!cells.asks_again.get(), "another member arrived");
        cells.note_members(&IterationEvent::MulticastPeerArrived(arrived(2)));
        assert!(
            cells.asks_again.get(),
            "the member let go for a gap arrived again"
        );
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

    /// A group whose waits keep what `kept` says in turn, or keep a datagram every time where
    /// `endless`, whose clock reads `clock` in turn, or moves `tick` past its last reading once
    /// `clock` is spent, whose read is owed a turn from the reading `owed_at` on, whose sink
    /// takes no datagram after the first where `closes` (its session ended), and whose reads stop
    /// inside the first where `stops`; each step, wait and read is noted with what it was asked.
    struct Script {
        kept: alloc::vec::Vec<bool>,
        endless: bool,
        clock: alloc::vec::Vec<u64>,
        tick: u64,
        last: u64,
        owed_at: u64,
        closes: bool,
        stops: bool,
        begins: alloc::vec::Vec<u64>,
        waits: alloc::vec::Vec<(u64, u64)>,
        reads: alloc::vec::Vec<(u64, bool)>,
    }

    impl Script {
        fn new(kept: &[bool], clock: &[u64]) -> Self {
            Self {
                kept: kept.to_vec(),
                endless: false,
                clock: clock.to_vec(),
                tick: 0,
                last: 0,
                owed_at: u64::MAX,
                closes: false,
                stops: false,
                begins: alloc::vec::Vec::new(),
                waits: alloc::vec::Vec::new(),
                reads: alloc::vec::Vec::new(),
            }
        }

        /// A group whose waits keep a datagram every time, `tick` apart.
        fn endless(tick: u64) -> Self {
            Self {
                endless: true,
                tick,
                ..Self::new(&[], &[])
            }
        }
    }

    impl AwaitedReads for Script {
        fn step(&mut self, now_us: u64, deadline_us: u64) -> bool {
            self.begins.push(now_us);
            run_awaited(self, deadline_us, now_us);
            self.closes
        }
    }

    impl AwaitedRun for Script {
        fn await_input(&mut self, timeout_us: u64, since_us: u64) -> bool {
            self.waits.push((timeout_us, since_us));
            self.endless || (!self.kept.is_empty() && self.kept.remove(0))
        }

        fn now_us(&mut self) -> u64 {
            self.last = if self.clock.is_empty() {
                self.last.saturating_add(self.tick)
            } else {
                self.clock.remove(0)
            };
            self.last
        }

        fn read_on(&mut self, now_us: u64, kept: bool) -> bool {
            self.reads.push((now_us, kept));
            kept && !self.closes && !self.stops
        }

        fn owed(&mut self, now_us: u64) -> bool {
            now_us >= self.owed_at
        }
    }

    /// A read that waits in a group's receive makes one step of the group, begun at the read's
    /// reading, whose reads are each datagram a wait kept, read at the reading taken after its
    /// wait, and waits again for what is left of its time, measured from that reading; a wait
    /// that keeps nothing is read as nothing, and ends the run. Turned red by a step a datagram
    /// (`begins` past one), which pays the step's beacon, stop, carrier and leases once a
    /// datagram, by a wait asked for its whole time again, or by a run that ends at its first
    /// datagram.
    #[test]
    fn a_waiting_read_reads_each_kept_datagram_in_one_step_and_waits_on_for_what_is_left() {
        let mut script = Script::new(&[true, true, true, false], &[10, 20, 30, 40]);
        assert!(!read_awaited(&mut script, 100, 0));
        assert_eq!(script.begins, [0], "one step for the whole run");
        assert_eq!(script.waits, [(100, 0), (90, 10), (80, 20), (70, 30)]);
        assert_eq!(
            script.reads,
            [(10, true), (20, true), (30, true), (40, false)]
        );
    }

    /// A step with no time to wait, the step of a read that does not wait in the group's receive,
    /// is the run of no wait: begun once at the read's reading, it reads once at that reading what
    /// the receive holds already, waits for nothing, reads no clock, and ends, whatever the
    /// receive held; a session that ended is answered so. Turned red by a run
    /// that waits where it has no time to (`waits` not empty), reads a clock of its own, reads
    /// twice, or reads nothing.
    #[test]
    fn a_run_with_no_time_to_wait_reads_what_is_held_once_and_waits_for_nothing() {
        let mut quiet = Script::new(&[true, true], &[10, 20]);
        assert!(!read_awaited(&mut quiet, 5, 5));
        assert_eq!(quiet.begins, [5], "one step, begun at the read's reading");
        assert!(quiet.waits.is_empty(), "no wait");
        assert_eq!(quiet.reads, [(5, true)], "one read, at the read's reading");
        assert_eq!(quiet.kept, [true, true], "no wait asked");
        assert_eq!(quiet.clock, [10, 20], "no clock read");

        let mut ended = Script::new(&[], &[]);
        ended.closes = true;
        assert!(read_awaited(&mut ended, 0, 0), "the session's end answered");
        assert_eq!(ended.reads, [(0, true)]);
        assert!(ended.waits.is_empty());
    }

    /// The run ends at the deadline, where the read owes the session a turn, at the session's
    /// end, and at a datagram the reads stopped inside, each after the datagram kept is read, and
    /// each in the one step it began. Turned red by a run that waits past the read's deadline,
    /// that leaves a turn owed to a later datagram, that waits again on a session that ended or
    /// past a datagram the read stopped inside, or that answers a session that ended as one
    /// that runs on.
    #[test]
    fn a_waiting_read_ends_at_its_deadline_a_turn_owed_an_end_and_a_datagram_stopped_inside() {
        let mut deadline = Script::new(&[true, true, true], &[50, 100, 150]);
        assert!(!read_awaited(&mut deadline, 100, 0));
        assert_eq!(
            deadline.reads,
            [(50, true), (100, true)],
            "none past the deadline"
        );
        assert_eq!(deadline.waits, [(100, 0), (50, 50)]);
        assert_eq!(deadline.begins, [0]);

        let mut owed = Script::new(&[true, true, true], &[10, 20, 30]);
        owed.owed_at = 20;
        assert!(!read_awaited(&mut owed, 100, 0));
        assert_eq!(
            owed.reads,
            [(10, true), (20, true)],
            "the turn owed is the read's next"
        );
        assert_eq!(owed.begins, [0]);

        let mut ended = Script::new(&[true, true], &[10, 20]);
        ended.closes = true;
        assert!(read_awaited(&mut ended, 100, 0), "the session ended");
        assert_eq!(ended.reads, [(10, true)]);
        assert_eq!(ended.waits, [(100, 0)], "no wait on a session that ended");
        assert_eq!(ended.begins, [0]);

        let mut inside = Script::new(&[true, true], &[10, 20]);
        inside.stops = true;
        assert!(!read_awaited(&mut inside, 100, 0));
        assert_eq!(
            inside.waits,
            [(100, 0)],
            "no wait again past a datagram the read stopped inside"
        );
        assert_eq!(inside.begins, [0]);
    }

    /// A group whose datagrams never stop holds the read no longer than its deadline, the read's
    /// whole wait, which no row's due lies past, and no longer than a turn the read owes the
    /// session (a job or another row that fell due, which the session's due word says): the run
    /// ends at the first datagram at or past either, however many more the group holds. The
    /// CONTROL is the deadline alone, read to its end. Turned red by a run with no end but the
    /// group's own quiet (`run_awaited` without its deadline or its ask of `owed`).
    #[test]
    fn a_run_of_endless_datagrams_ends_at_its_deadline_and_at_a_turn_owed() {
        let mut busy = Script::endless(10);
        assert!(!read_awaited(&mut busy, 100, 0));
        assert_eq!(busy.reads.len(), 10, "CONTROL: read to its deadline");
        assert_eq!(busy.reads.last(), Some(&(100, true)));
        assert_eq!(busy.begins, [0]);

        let mut due = Script::endless(10);
        due.owed_at = 35;
        assert!(!read_awaited(&mut due, 100, 0));
        assert_eq!(
            due.reads,
            [(10, true), (20, true), (30, true), (40, true)],
            "the turn owed at 35 is taken after the datagram read at 40"
        );
        assert_eq!(due.begins, [0]);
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
        let mut alone = vec![GROUP];
        assert_eq!(
            awaited_alone(&mut alone, 5_000_000, Some(WAKE), group_awaits),
            Some(5_000_000),
            "a wait with no wake keeps its whole bound"
        );
        assert_eq!(alone, [GROUP]);
        let mut beside = vec![GROUP, WAKE];
        assert_eq!(
            awaited_alone(&mut beside, 5_000_000, Some(WAKE), group_awaits),
            Some(u64::from(WAKE_LEFT_MOST_MS) * 1_000),
            "what the wake ends is served within the bound"
        );
        assert_eq!(beside, [GROUP], "the wake left the wait");
        let mut short = vec![GROUP, WAKE];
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
        let mut kept = vec![GROUP, WAKE];
        assert_eq!(
            awaited_alone(&mut kept, 5_000_000, None, group_awaits),
            None
        );
        assert_eq!(kept, [GROUP, WAKE], "a wake the session must keep");
        let other = LinkWait::input(WaitOn::Socket(9));
        let mut links = vec![other, GROUP, WAKE];
        assert_eq!(
            awaited_alone(&mut links, 5_000_000, Some(WAKE), group_awaits),
            None
        );
        assert_eq!(links, [other, GROUP, WAKE], "the wait is left as it was");
        let mut not_the_wake = vec![GROUP, other];
        assert_eq!(
            awaited_alone(&mut not_the_wake, 5_000_000, Some(WAKE), group_awaits),
            None
        );
        assert_eq!(not_the_wake, [GROUP, other]);
        let mut unwaited = vec![GROUP, WAKE];
        assert_eq!(
            awaited_alone(&mut unwaited, 5_000_000, Some(WAKE), |_| false),
            None
        );
        assert_eq!(unwaited, [GROUP, WAKE], "a receive that does not wait");
        let mut none = vec![];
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
    use wz_runtime_coop::reassembly_rx::{mcu_reassembly, CoopReassembly, Fragment, IngestOutcome};
    use wz_session_core::extfragment::FragmentMarkers;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::link::LostCause;
    use wz_session_core::multicast_dispatch::multicast_chain_key;
    use wz_session_core::multicast_join::{encode_join_into_slice, JOIN_MAX_BYTES};
    use wz_session_core::multicast_params::GroupJoinRule;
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
    }

    impl<'e> StepReader for SinkHand<'e> {
        type Sink = dyn EventSink + 'e;

        fn walk<X: GroupStepReads>(&mut self, reads: &mut X, now_ms: u64) {
            walk_reads(reads, now_ms, self);
        }

        fn sink(&mut self) -> &mut (dyn EventSink + 'e) {
            &mut *self.0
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
            join_rule: GroupJoinRule::Pico,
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
            RowCells::new(GROUP_MEMBERS),
        )))
    }

    /// `params` where a group's transmit state would hold them, for as long as the test runs.
    fn held_params(params: MulticastParams) -> InRow<MulticastParams> {
        InRow::of(alloc::boxed::Box::leak(alloc::boxed::Box::new(params)))
    }

    /// What a join writes of its session in the group's place (`Vacant::join`), and the word its
    /// open is lent for its due (`GroupPlace::open`).
    struct Seed<T> {
        transport: T,
        params: InRow<MulticastParams>,
        shared: JoinShared,
        #[cfg(feature = "transport-stats")]
        stats: InRow<RunStats>,
        due: Option<DueLend<LinkWord>>,
        table: core::ptr::NonNull<MemberPlace>,
    }

    /// Write `seed`'s session in `place`, which holds none, and open it, as a join and the seat
    /// after it do.
    fn build<T: GroupTransport>(place: &mut GroupPlace<T>, seed: Seed<T>) {
        let Seed {
            transport,
            params,
            shared,
            #[cfg(feature = "transport-stats")]
            stats,
            due,
            table,
        } = seed;
        place
            .vacant(&shared)
            .expect("a join finds the place empty")
            .join(
                table,
                params,
                transport,
                shared,
                #[cfg(feature = "transport-stats")]
                stats,
            );
        place.open(due);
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
        let mut member = GroupPlace::empty();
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
        let mut group = GroupPlace::empty();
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
        let mut place = GroupPlace::<GroupSide<Socket, Waits>>::empty();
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
        }

        let shell = Shell::new();
        let beacon = member_beacon(&shell);
        let from = SocketAddr::from(([127, 0, 0, 1], 7447));
        let members = member_place();
        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = GroupPlace::empty();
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
        let mut group = GroupPlace::empty();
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

    /// The due the session in `place` holds, in milliseconds on its clock: `None` while it is to
    /// be read anew, or the place holds no session.
    fn held_due(place: &GroupPlace<Socket>) -> Option<u64> {
        place
            .run
            .as_ref()
            .and_then(|run| run.step.as_ref())
            .and_then(SessionStep::held_due_ms)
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
        let mut place = GroupPlace::empty();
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

        fn step(&self, place: &mut GroupPlace<Socket>) -> Option<MulticastOutcome> {
            self.step_into(place, &mut Quiet)
        }

        /// A step of `place` whose events `events` is handed.
        fn step_into(
            &self,
            place: &mut GroupPlace<Socket>,
            events: &mut dyn EventSink,
        ) -> Option<MulticastOutcome> {
            self.step_over(place, &mut *self.router.borrow_mut(), events)
        }

        /// A step of `place` whose members' chains are `chains`, its events handed `events`.
        fn step_over<X>(
            &self,
            place: &mut GroupPlace<Socket>,
            chains: &mut X,
            events: &mut dyn EventSink,
        ) -> Option<MulticastOutcome>
        where
            X: GroupChains<GROUP_MEMBERS, crate::PeerGrowth, Cell<u64>, Resume = GroupResume>,
        {
            place.step(
                &self.clock,
                core::num::NonZeroUsize::MIN,
                self.now_us.get(),
                &mut Beacon,
                chains,
                &mut SinkHand(events),
            )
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
        let mut place = GroupPlace::empty();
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
        let mut place = GroupPlace::empty();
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
        let mut place = GroupPlace::empty();
        assert!(
            place.vacant(&shared).is_some(),
            "CONTROL: an empty place takes a join"
        );
        build(&mut place, seed(&first, &shared));
        assert!(shell.step(&mut place).is_none());
        assert!(
            place.vacant(&shared).is_none(),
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
            place.vacant(&shared).is_none(),
            "an empty place whose row holds an end not read yet takes no join"
        );
        assert_eq!(shared.ended.take(), Some(MulticastOutcome::Stopped));
        let second = Rc::new(RefCell::new(Wire::default()));
        let Seed {
            transport,
            params,
            shared: cells,
            #[cfg(feature = "transport-stats")]
            stats,
            table,
            ..
        } = seed(&second, &shared);
        place
            .vacant(&shared)
            .expect("the place let go of takes the next join")
            .join(
                table,
                params,
                transport,
                cells,
                #[cfg(feature = "transport-stats")]
                stats,
            );
        assert!(!place.holds(), "a join not opened yet holds no session");
        assert!(
            place.vacant(&shared).is_none(),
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
    /// step that leaves no end or one other than it answers (`GroupPlace::step`), a leave that
    /// clears it (`GroupPlace::leave`), or a join that lands on it (`GroupPlace::vacant`).
    #[test]
    fn a_sessions_end_is_kept_in_its_cells_across_its_leave_and_taken_once() {
        let shell = Shell::new();
        let shared = join_cells();
        let mut place = GroupPlace::empty();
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
        assert!(
            place.vacant(&shared).is_none(),
            "no join lands on an end not read"
        );
        assert_eq!(shared.ended.take(), Some(MulticastOutcome::Stopped));
        assert_eq!(shared.ended.take(), None, "the end is taken once");

        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::Stopped),
            "an empty place steps nothing"
        );
        assert_eq!(shared.end(), None, "and leaves no end");
        assert!(
            place.vacant(&shared).is_some(),
            "the end read, a join lands"
        );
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
        let mut place = GroupPlace::empty();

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

    /// A step made for the reader that reads nothing, the stop's (`GroupPump::leave`), carries no
    /// reading: one begun for it, no stop asked, beacons as every begun step does and is left
    /// unended, its next due not held but read anew at the next step; the stop's step made for
    /// it sends its Close and ends the session. The CONTROL is the same first step made for a
    /// reader that reads, which ends it and holds the next beacon. Turned red by a step that ends a
    /// begun step for a reader that reads nothing (`StepReader::READS`), or a stop that sends no
    /// Close for it.
    #[test]
    fn a_step_begun_for_the_reader_that_reads_nothing_is_left_unended() {
        use wz_session_core::driver_loop::Unread;
        let shell = Shell::new();
        let control = Rc::new(RefCell::new(Wire::default()));
        let control_cells = join_cells();
        let mut read = GroupPlace::empty();
        build(&mut read, seed(&control, &control_cells));
        assert!(shell.step(&mut read).is_none());
        assert_eq!(
            held_due(&read),
            Some(1_000),
            "CONTROL: a reader that reads ends the step"
        );

        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = GroupPlace::empty();
        build(&mut place, seed(&wire, &shared));
        let unread = |place: &mut GroupPlace<Socket>| {
            place.step(
                &shell.clock,
                core::num::NonZeroUsize::MIN,
                shell.now_us.get(),
                &mut Beacon,
                &mut *shell.router.borrow_mut(),
                &mut Unread,
            )
        };
        assert!(unread(&mut place).is_none());
        assert_eq!(taken(&wire), ["join"], "the begun step beacons");
        assert_eq!(held_due(&place), None, "left unended: its due is read anew");

        shared.stop.set(true);
        assert_eq!(unread(&mut place), Some(MulticastOutcome::Stopped));
        assert_eq!(taken(&wire), ["join", "close"]);
        assert!(wire.borrow().closed, "the stop released the link");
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
        let mut place = GroupPlace::empty();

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
        let mut place = GroupPlace::empty();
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

    /// Where the members' fragments rejoin in their own buffers (`MemberRejoin`), a session's
    /// first step gives back every buffer the members of a session before it held, and a
    /// session's end gives back its own, as the Router's chains are ended: the next session's
    /// member, given the same row, continues no message of the last. The CONTROL is a step of a
    /// session that runs on, which keeps its member's buffer. Turned red by a first step or an end
    /// that leaves a member's buffer (`GroupChains::let_go_every` in `GroupPlace::step`).
    #[test]
    fn a_sessions_first_step_and_its_end_give_back_every_members_buffer() {
        use wz_session_core::chain_staging::{BuildsOwnStorage, HeapStaging};
        use wz_session_core::face_rejoin::{FaceFragment, MemberRejoin, Rejoin};

        type Rows = MemberRejoin<GROUP_MEMBERS, 4, 64, HeapStaging<4, 64>, crate::PeerGrowth>;

        /// The first fragment of a message of the member at row 0, which claims its buffer.
        fn open(rows: &mut Rows) {
            let first = FaceFragment {
                reliable: true,
                follows: true,
                more: true,
                priority: Priority::DEFAULT,
                markers: None,
                payload: b"part",
            };
            let staged = rows.fragment(0, first, |_| {});
            assert_eq!(staged.rejoin, Rejoin::Staged);
        }

        let shell = Shell::new();
        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut rows = Rows::new(HeapStaging::new());
        let mut place = GroupPlace::empty();
        build(&mut place, seed(&wire, &shared));
        assert!(shell.step_over(&mut place, &mut rows, &mut Quiet).is_none());
        open(&mut rows);
        assert!(shell.step_over(&mut place, &mut rows, &mut Quiet).is_none());
        assert!(
            rows.holds(0, true),
            "CONTROL: a session that runs on keeps its member's buffer"
        );

        place.leave();
        build(&mut place, seed(&wire, &shared));
        assert!(rows.holds(0, true), "a build reaches no buffer");
        assert!(shell.step_over(&mut place, &mut rows, &mut Quiet).is_none());
        assert!(
            !rows.holds(0, true),
            "the new session's first step gave back the former session's buffer"
        );

        open(&mut rows);
        shared.stop.set(true);
        assert!(
            shell.step_over(&mut place, &mut rows, &mut Quiet).is_some(),
            "the stopped session ends"
        );
        assert!(!rows.holds(0, true), "the session's end gave back its own");
    }

    /// A chain a member began between two steps is in the session's due: one that comes before
    /// the held due (here the next beacon, one interval away) has the due read anew, and the next
    /// step holds the first of the beacon and the Router's first chain deadline, while nothing of
    /// the members is read before the held due comes. The CONTROL is the due before the chain:
    /// the beacon's. Turned red by a due that leaves the chains to a sweep on a tick of its own,
    /// or that reads only the beacon (`GroupPlace::step`).
    #[test]
    fn a_chain_begun_between_two_steps_is_in_the_sessions_due() {
        let shell = Shell::new();
        let wire = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = GroupPlace::empty();
        build(&mut place, seed(&wire, &shared));
        assert!(shell.step(&mut place).is_none());
        assert_eq!(held_due(&place), Some(1_000), "CONTROL: the next beacon");
        shell.open_chain(0);
        let chain_ms = shell.router.borrow().due_ms();
        assert_ne!(chain_ms, u64::MAX, "CONTROL: a chain begun has a deadline");
        assert!(shell.step(&mut place).is_none());
        if chain_ms < 1_000 {
            assert_eq!(
                held_due(&place),
                None,
                "a chain first has the due read anew"
            );
            assert!(shell.step(&mut place).is_none());
        }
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

    /// The session's table of groups holds a row for each group its config states, made at the
    /// open, holding no join until one is held in it: a handle on a row reaches the row's member
    /// table, which no session built yet, and the row's one place of its session, which holds
    /// none; a row past the table is none; the key a group's place names of a row reads no group
    /// before a join is held in it, and none is let go of. Where the session's transport is its one
    /// group (no `multicast-beside-unicast`), the table makes that group's row alone, whatever the
    /// config names. Turned red by a table that makes no row, or a row past its one group where
    /// that group is the transport (`GroupTable::filled`), hands a handle or a key past its rows
    /// (`GroupTable::row`, `GroupTable::key`), or reads a row holding no join as a group
    /// (`GroupTable::joins`, `GroupTable::let_go_next`).
    #[test]
    fn a_table_of_groups_has_a_row_for_each_group_and_none_past_them() {
        type Table = GroupTable<
            dyn wz_session_core::link::BoxedLinkDriver,
            Frozen,
            wz_runtime_coop::group_transport::NoGroup,
            wz_capi_port::PortCallbacks,
        >;
        #[cfg(not(wz_on_use))]
        let mut table = {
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
            // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
            // leaked, so nothing else uses it and it outlives every table lent from it.
            let mut arena =
                unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
            #[cfg(not(feature = "grow-with-peers"))]
            let chains = wz_runtime_coop::reassembly_rx::LentChainTable::over(
                arena
                    .lend_byte_cells(16, 1)
                    .expect("the arena holds the chain table"),
                1,
            );
            #[cfg(feature = "grow-with-peers")]
            let chains = wz_runtime_coop::reassembly_rx::HeapChains::try_sized(16, 1, 1)
                .expect("the allocator has the chain table's count");
            let mut lend = Placer::over(&mut arena);
            let rows = Table::lent_rows(&mut lend, 2);
            lend.whole().expect("the arena holds both rows");
            Table::over(rows, 2, &chains, member_keys())
        };
        #[cfg(wz_on_use)]
        let chains = wz_runtime_coop::reassembly_rx::HeapChains::try_sized(16, 1, 1)
            .expect("the allocator has the chain table's count");
        #[cfg(wz_on_use)]
        let mut table =
            Table::counted(2, &chains, member_keys()).expect("the allocator holds both rows");
        let first = table.slot(0).expect("the first group's row");
        #[cfg(feature = "multicast-beside-unicast")]
        assert!(table.slot(1).is_some(), "the second group's row");
        #[cfg(not(feature = "multicast-beside-unicast"))]
        {
            assert!(
                table.slot(1).is_none(),
                "the transport's one group's row alone"
            );
            assert!(
                table.key(1).is_none(),
                "no key past the transport's one group"
            );
        }
        assert!(table.slot(2).is_none(), "no row past the config's groups");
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
            table.slot(0).map(|again| again.place()),
            Some(first.place()),
            "every handle on the row reaches its one place"
        );
        let first_key = table.key(0).expect("the first group's key");
        assert_eq!(
            table.key_at(FIRST_GROUP_PLACE),
            Some(first_key),
            "the first group's place names its row"
        );
        assert!(
            table.key_at(0).is_none(),
            "CONTROL: the dial role's place names no group"
        );
        assert!(table.group(first_key).is_none(), "no row holds a join yet");
        assert!(table.group_mut(first_key).is_none());
        assert_eq!(table.joins().count(), 0);
        assert_eq!(table.let_go_next(), None, "no join to let go of");
        assert!(table.key(2).is_none(), "no key past the config's groups");
        assert!(
            group_place(2).and_then(|at| table.key_at(at)).is_none(),
            "no key at a place past the config's groups"
        );
    }

    /// A table of groups over rows the open's lend refused makes no row: the lend hands a table of
    /// no row and answers its refusal once, at its end. Turned red by a lend that hands rows past
    /// what the arena holds (`GroupTable::lent_rows`), or a table that makes a row past the rows
    /// lent (`GroupTable::filled`).
    #[cfg(not(wz_on_use))]
    #[test]
    fn a_table_of_groups_over_rows_the_lend_refused_makes_none() {
        type Table = GroupTable<
            dyn wz_session_core::link::BoxedLinkDriver,
            Frozen,
            wz_runtime_coop::group_transport::NoGroup,
            wz_capi_port::PortCallbacks,
        >;
        let mut arena = wz_session_core::bounded::Arena::empty();
        let mut lend = Placer::over(&mut arena);
        let rows = Table::lent_rows(&mut lend, 2);
        #[cfg(not(feature = "grow-with-peers"))]
        let cells = lend.byte_cells(16, 1);
        assert!(
            lend.whole().is_err(),
            "an arena of no bytes holds no group's row"
        );
        #[cfg(not(feature = "grow-with-peers"))]
        let chains = wz_runtime_coop::reassembly_rx::LentChainTable::over(cells, 1);
        #[cfg(feature = "grow-with-peers")]
        let chains = wz_runtime_coop::reassembly_rx::HeapChains::try_sized(16, 1, 1)
            .expect("the allocator has the chain table's count");
        let table = Table::over(rows, 2, &chains, member_keys());
        assert!(table.slot(0).is_none(), "no row made over rows not lent");
        assert!(table.key(0).is_none(), "no key of a row not made");
        assert_eq!(table.joins().count(), 0);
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
        let (_, _, first) = unsafe {
            row.place(
                noted("first transport", "first closed"),
                GROUP_MEMBERS,
                joined_over(noted("first pace", "")),
                made,
            )
        }
        .expect("the heap takes the driver");
        first.stop.set(true);
        assert!(log.borrow().is_empty(), "CONTROL: nothing went");

        // SAFETY: as above.
        let refused = unsafe {
            row.place(
                noted("second transport", "second closed"),
                GROUP_MEMBERS,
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
        let (_, _, third) = unsafe {
            row.place(
                noted("third transport", ""),
                GROUP_MEMBERS,
                joined_over(noted("third pace", "")),
                made,
            )
        }
        .expect("the heap takes the driver");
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
        let (_, state, cells) = unsafe {
            row.place(
                noted("first transport", ""),
                GROUP_MEMBERS,
                joined_over(noted("first pace", "")),
                made,
            )
        }
        .expect("the heap takes the driver");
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
                GROUP_MEMBERS,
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
    /// before a member comes: the member table and the members' rejoin buffers take their rows
    /// at the member's first use, as every other on-use table does, so a group of one member holds
    /// one member's row and not the build's bound of them. Turned red by a member table or a
    /// rejoin table that lays out every row of the bound inside the group's row.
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
mod life_input_tests {
    use super::{join_answer, life_input, GroupOpen};
    use wz_session_core::link_life::{LinkInput, LinkPhase};

    const DIALING: LinkPhase = LinkPhase::Dialing { row: 0 };
    const HANDSHAKING: LinkPhase = LinkPhase::Handshaking {
        row: 0,
        deadline_us: 9,
    };

    /// What a group brings its row's life: the open at the row's first look whatever the join
    /// stands at, the end of a session to read, the stack's late answer, and the join over once a
    /// step ran on past it. The CONTROL is a step that ran on with the life up, which brings
    /// nothing. Turned red by a first look read as anything but the open (`LinkPhase::Idle`), by
    /// an end read as the life's time only, by a late answer not told, and by a join held over
    /// past a step that ran on (`Established` not read for a life in its handshake).
    #[test]
    fn a_group_brings_its_life_the_open_its_end_its_answer_and_its_first_step() {
        for waiting in [None, Some(GroupOpen::UnderWay), Some(GroupOpen::Joined)] {
            assert_eq!(
                life_input(LinkPhase::Idle, Some(false), waiting, false),
                LinkInput::Open,
                "{waiting:?}: the row's first look opens the life"
            );
        }
        assert_eq!(
            life_input(LinkPhase::Up, Some(true), None, false),
            LinkInput::Ended,
            "an end to read"
        );
        assert_eq!(
            life_input(DIALING, Some(false), Some(GroupOpen::Joined), false),
            LinkInput::DialMade,
            "joined after the call returned"
        );
        assert_eq!(
            life_input(DIALING, Some(false), Some(GroupOpen::Refused), false),
            LinkInput::DialRefused,
            "refused after the call returned"
        );
        assert_eq!(
            life_input(DIALING, Some(false), Some(GroupOpen::UnderWay), false),
            LinkInput::Tick,
            "still under way"
        );
        assert_eq!(
            life_input(HANDSHAKING, Some(false), None, true),
            LinkInput::Established,
            "a step ran on past the join's first"
        );
        assert_eq!(
            life_input(HANDSHAKING, Some(false), None, false),
            LinkInput::Tick,
            "a look with no step before it holds the join in its handshake"
        );
        assert_eq!(
            life_input(HANDSHAKING, None, None, true),
            LinkInput::Tick,
            "a join whose end was read went past nothing"
        );
        assert_eq!(
            life_input(LinkPhase::Up, Some(false), None, true),
            LinkInput::Tick,
            "CONTROL: a step that ran on with the life up"
        );
    }

    /// What a join came to at once, as the life's dial reads it: under way, made or refused.
    /// Turned red by a join under way read as made, which builds a session on a group the stack
    /// has not joined, and by a refusal read as under way, which waits out the deadline for an
    /// answer given.
    #[test]
    fn a_groups_join_answers_its_lifes_dial_as_the_stack_stands() {
        assert_eq!(join_answer(GroupOpen::UnderWay), LinkInput::DialPending);
        assert_eq!(join_answer(GroupOpen::Joined), LinkInput::DialMade);
        assert_eq!(join_answer(GroupOpen::Refused), LinkInput::DialRefused);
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
