// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The multicast groups a session joins, each a face of the session beside its links.
//!
//! A group's session is stepped as each link's session is: where the read steps each face where it
//! lies, the read steps the group's (`GroupPump`), the session core's dispatcher and the group's
//! stage held in one place made for the group, and where the faces are tasks of one set
//! (`wz_round`) it is the session shell's task (`wz_session_mcu::group_drive`), the one an MCU
//! image runs. Its JOIN beacon, the members it admits, its lease sweep and the per-member order of
//! what they send follow the session core's rules (`multicast_dispatch`, `multicast_rx`,
//! `multicast_tx`) in either form. What the session sends on the group is sent by the thread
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

use wz_capi_port::group::GroupDeclarations;
#[cfg(feature = "connectivity")]
use wz_capi_port::group::GroupJoin;
use wz_capi_port::{FanoutError, FilterPlane, WireKey};
#[cfg(wz_round)]
use wz_runtime_coop::executor::SpawnRefusal;
use wz_runtime_coop::group_transport::{
    GroupOpen, GroupReceive, GroupSend, GroupTransport, SplitGroup,
};
use wz_runtime_coop::session_drive::{DynSink, LinkWait, LinkWaits, WaitOn};
use wz_runtime_coop::transport::GroupRecord;
use wz_runtime_coop::ClockSource;
#[cfg(not(wz_round))]
use wz_runtime_coop::CoopRuntime;
#[cfg(wz_round)]
use wz_runtime_coop::{CoopLocalJoinHandle, CoopLocalSet};
#[cfg(not(wz_on_use))]
use wz_session_core::bounded::{Arena, LendRefused, Lent};
use wz_session_core::bounded::{BoundedVec, KeyBacking};
use wz_session_core::caps;
use wz_session_core::driver_loop::IterationEvent;
#[cfg(wz_round)]
use wz_session_core::driver_loop::RecordKind;
use wz_session_core::interest_build::InterestKinds;
use wz_session_core::lent_control::{declare_kexpr, interest_exact, interest_final};
use wz_session_core::limits::SessionLimits;
use wz_session_core::link::SessionRuntime;
#[cfg(not(wz_round))]
use wz_session_core::link_life::RetryPace;
use wz_session_core::locality::Locality;
use wz_session_core::metadata::PushMetadata;
use wz_session_core::multicast_dispatch::MulticastConfig;
use wz_session_core::multicast_params::{MulticastOutcome, MulticastParams};
use wz_session_core::multicast_peer_lost::{MulticastPeerId, MulticastPeerLostReason};
use wz_session_core::multicast_reply_sink::{asks_for_declarations, MulticastReplySink};
use wz_session_core::multicast_tx::{
    multicast_tx_declaration, multicast_tx_group_announcement, multicast_tx_group_retraction,
    multicast_tx_interest, multicast_tx_publication, GroupDeclare,
};
use wz_session_core::placed::PlacedRef;
#[cfg(wz_round)]
use wz_session_core::policy::SessionPolicy;
use wz_session_core::qos::Priority;
#[cfg(feature = "queryable")]
use wz_session_core::response_sink::ResponseSink;
use wz_session_core::sample::SampleKind;
use wz_session_core::session_tables::{Retracting, WireForm};
use wz_session_core::transport_tx::OutboundMessage;
#[cfg(not(wz_round))]
use wz_session_core::transport_tx::{Outbound, TxCount};
use wz_session_core::tx_deadline::PushOutcome;
#[cfg(not(wz_round))]
use {
    super::direct::LinkWord,
    super::SessionReassembly,
    core::sync::atomic::{AtomicUsize, Ordering},
    wz_runtime_coop::CoopTime,
    wz_session_core::chain_staging::ChainStaging,
    wz_session_core::driver_loop::EventSink,
    wz_session_core::due_word::DueLend,
    wz_session_core::face_read::{FaceRead, FaceRx, ReadInput, RecordHand},
    wz_session_core::group_step::{GroupHost, StepInput, StepParts},
    wz_session_core::multicast_reply_sink::{MulticastReply, MulticastReplyEnqueue},
    wz_session_core::multicast_rx::GroupResume,
    wz_session_core::multicast_stats::MulticastStatsRecorder,
    wz_session_core::owned_send::{with_send, OwnedSend},
    wz_session_core::reassembly_dispatch::{ChainPeers, PeerKey, ReassemblyDispatcher},
    wz_session_core::tx_buf::{kept_body, write_body_into},
    wz_session_mcu::group_drive::HeldFrame,
};
#[cfg(wz_on_use)]
use {crate::arena::ArenaRefused, wz_session_core::bounded::OnUse};

#[cfg(not(wz_round))]
use super::direct::FaceRecords;
#[cfg(wz_round)]
use wz_session_mcu::group_drive::{try_spawn_multicast_session_over, MulticastSessionSeed};
use wz_session_mcu::group_drive::{
    GroupDriver, GroupLink, GroupLinkCell, GroupSender, GroupShared, GroupTxCore, GroupTxCounts,
    GroupTxPace, GroupTxStage, JoinCells,
};
#[cfg(feature = "connectivity")]
use {
    wz_session_core::face::{member_link_kind, EndpointId, FaceLinkRow},
    wz_session_core::link::LinkKind,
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

use super::registry::{FaceId, HeldFace};
use super::replay::Delta;
#[cfg(wz_round)]
use crate::round::Round;

/// The rows of each group's member table (`MAX_GROUP_MEMBERS`): a member whose JOIN finds them all
/// held is turned away, as a group whose `max_sessions` is reached turns one away. A table that
/// does not grow, so that what a group holds is what it was given when it was joined; the tokio
/// engine's group face starts from the same count of rows and grows past it, and zenoh-pico states
/// no cap.
pub(super) const GROUP_MEMBERS: usize = caps::MAX_GROUP_MEMBERS;

/// A group's member table: the session core's dispatcher of the group's session, its peer rows the
/// members it admitted. One table for both forms of the session, so a holder reads either alike. What the session's watchers of its faces are told of the members is
/// the face table's: each member is a peer row of the group's face there.
#[cfg(any(feature = "query", all(test, not(wz_round))))]
type MemberTable = wz_session_core::multicast_dispatch::MulticastDispatcher<GROUP_MEMBERS>;

/// Where a group's member table lies for as long as the session does: in the group's row of the
/// session's table of groups ([`GroupSlot`]), built there once and renewed for each session after
/// (`TablePlace`), so no session of the group takes its kilobytes of the heap.
type MemberPlace = wz_session_core::multicast_dispatch::TablePlace<GROUP_MEMBERS>;

/// One group's row of the session's table of groups ([`GroupTable`]), made at the open for a group
/// the config states and kept where it lies for the session's life: the group's current join, held
/// from its first and reached by the key its face's place names ([`GroupKey`]); the
/// transport, transmit state and
/// cells each join places in it ([`GroupRow`]); and the group's member table, which each join's
/// session is stepped over and renews. What a join hands its session, its read slot and its records reaches the row by a handle
/// ([`SlotRef`]); no `&mut` of a row is made, so a handle stays good while the join is replaced.
pub(super) struct GroupSlot<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    // The join goes first, then what its handles reached, the row in its own order, then the
    // member table.
    held: core::cell::UnsafeCell<Option<GroupFace<K, C, G>>>,
    /// The place of the group's session, where the read steps it, which the group's read slot
    /// alone reaches (`GroupPump`), across the group's joins.
    #[cfg(not(wz_round))]
    place: core::cell::UnsafeCell<GroupPlace<SessionLink<G>>>,
    row: GroupRow<K, C, G>,
    members: MemberPlace,
    /// The send place of the group's row in the face table, which the read's turn that seats a
    /// join names (`CoopEngine::group_look`): what the group's replies are tried through before
    /// they are queued (`RowReplies`). `None` before the group's first join is seated. Held as
    /// the trait's object: the face table's row is `direct::DirectFace<L, C>`, of the stack `L`,
    /// and a row of groups is of the stack's sink, clock and group transport alone (`K`, `C`,
    /// `G`), from which `L` is not found (`K` and `G` are its associated types), so the
    /// row's type cannot be named here without every type of this module taking `L`.
    #[cfg(not(wz_round))]
    row_place: Cell<Option<RowPlaceRef<K, C, G>>>,
    /// The group's share of the replies its session queues while another holder has its row's
    /// send place (`ReplySlots`).
    #[cfg(not(wz_round))]
    replies: ReplySlots,
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupSlot<K, C, G> {
    /// A row that holds no join, made in `slot`, where it stays: the member table's room is left
    /// as it is, so a row of kilobytes is made with no copy of them in a frame. Its replies are
    /// queued in `replies`, its share of the table of them.
    fn init_in(slot: &mut core::mem::MaybeUninit<Self>, #[cfg(not(wz_round))] replies: ReplySlots) {
        let at = slot.as_mut_ptr();
        // SAFETY: `at` is storage for one row, each field written once here; the member table's
        // place is made where it lies, as a `MaybeUninit` of its own type.
        unsafe {
            core::ptr::addr_of_mut!((*at).held).write(core::cell::UnsafeCell::new(None));
            #[cfg(not(wz_round))]
            core::ptr::addr_of_mut!((*at).place)
                .write(core::cell::UnsafeCell::new(GroupPlace::empty()));
            core::ptr::addr_of_mut!((*at).row).write(GroupRow::vacant());
            #[cfg(not(wz_round))]
            core::ptr::addr_of_mut!((*at).row_place).write(Cell::new(None));
            #[cfg(not(wz_round))]
            core::ptr::addr_of_mut!((*at).replies).write(replies);
            MemberPlace::init_in(
                &mut *core::ptr::addr_of_mut!((*at).members)
                    .cast::<core::mem::MaybeUninit<MemberPlace>>(),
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
#[cfg(any(feature = "multicast-beside-unicast", all(test, not(wz_round))))]
pub(super) const fn group_place(row: usize) -> Option<usize> {
    FIRST_GROUP_PLACE.checked_add(row)
}

/// A handle on the send place of a group's row in the face table (`GroupSlot::row_place`).
#[cfg(not(wz_round))]
type RowPlaceRef<K, C, G> = core::ptr::NonNull<dyn GroupRowPlace<K, C, G>>;

/// A handle on a group's row of the session's table of groups ([`GroupSlot`]), which the row's
/// joins, the read slot that steps the group and the group's session task hold: the row lies where
/// the open made it until the session's state goes, after every holder of a handle.
pub(super) struct SlotRef<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup>(
    core::ptr::NonNull<GroupSlot<K, C, G>>,
);

impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> Clone for SlotRef<K, C, G> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> Copy for SlotRef<K, C, G> {}

impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> SlotRef<K, C, G> {
    fn slot(&self) -> &GroupSlot<K, C, G> {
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
    #[cfg(not(wz_round))]
    fn place(&self) -> core::ptr::NonNull<GroupPlace<SessionLink<G>>> {
        // SAFETY: an `UnsafeCell`'s pointer is never null.
        unsafe { core::ptr::NonNull::new_unchecked(self.slot().place.get()) }
    }

    /// The group's share of the replies its session queues.
    #[cfg(not(wz_round))]
    fn replies(&self) -> &ReplySlots {
        &self.slot().replies
    }

    /// The send place of the group's row in the face table, once a join of the group was seated.
    #[cfg(not(wz_round))]
    fn row_place(&self) -> Option<&dyn GroupRowPlace<K, C, G>> {
        let place = self.slot().row_place.get()?;
        // SAFETY: the place lies in its row of the face table, which stays where it lies until the
        // engine's drop (`DirectFace::init_at`); a reply is sent only while the engine stands,
        // under its session's lock, and none once its drop lets the rows go.
        Some(unsafe { place.as_ref() })
    }
}

/// The rows of the session's table of groups: lent by the arena at the open, or, where the tables
/// take their memory on use, taken of the allocator at the open, all at once, as a counted table's
/// first push takes its rows. A row never moves while the table stands.
#[cfg(not(wz_on_use))]
type GroupSlots<K, C, G> = BoundedVec<GroupSlot<K, C, G>, { usize::MAX }, Lent>;
#[cfg(wz_on_use)]
type GroupSlots<K, C, G> = BoundedVec<GroupSlot<K, C, G>, { usize::MAX }, OnUse>;

impl<L: super::CoopLinks + 'static, C: ClockSource + Clone + 'static> super::CoopEngine<L, C> {
    /// The bytes of one group's row of the session's table of groups, a row of the table the open
    /// lays out where the arena holds it (`crate::arena::ArenaPlan::lay_group_rows`).
    #[cfg(not(wz_on_use))]
    pub(crate) const GROUP_ROW_BYTES: usize =
        core::mem::size_of::<GroupSlot<super::SinkOf<L>, C, super::GroupOf<L>>>();

    /// The bytes of the head of one reply a group's session queues, a row of the table the open
    /// lays out where the arena holds it (`crate::arena::ArenaPlan::lay_group_replies`).
    #[cfg(all(not(wz_on_use), not(wz_round)))]
    pub(crate) const GROUP_REPLY_BYTES: usize = core::mem::size_of::<Option<QueuedReply>>();
}

/// The session's table of groups (`EngineHalf::groups`), the face table's subtype table: a row for
/// each group the config states, in the config's order, made at the open
/// (`crate::arena::ArenaPlan::lay_group_rows`), holding what a group alone has. The place of a group's
/// face names its row (`GroupTable::key_at`), and the session keeps no index of its groups beside
/// the faces.
pub(super) struct GroupTable<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    rows: GroupSlots<K, C, G>,
    /// The heads and the bodies of the replies every group's session queues, each row's share of
    /// them made over them (`ReplySlots`). After the rows, which reach them.
    /// Held for its drop alone: the rows' shares reach its memory.
    #[cfg(not(wz_round))]
    _replies: ReplyTable,
}

/// One reply a group's session queued while another holder had its row's send place
/// ([`ReplySlots`]): how it rides and is counted, and how many bytes of its slot its body took.
#[cfg(not(wz_round))]
#[derive(Clone, Copy)]
pub(super) struct QueuedReply {
    outbound: Outbound,
    count: TxCount,
    len: usize,
}

/// The heads of the replies every group's session queues, a row each: lent by the arena at the
/// open, or taken of the allocator there where the tables take their memory on use.
#[cfg(all(not(wz_round), not(wz_on_use)))]
type ReplyHeads = BoundedVec<Option<QueuedReply>, { usize::MAX }, Lent>;
#[cfg(all(not(wz_round), wz_on_use))]
type ReplyHeads = BoundedVec<Option<QueuedReply>, { usize::MAX }, OnUse>;
/// The bodies of the replies every group's session queues, a group's batch each: a span of the
/// arena, lent at the open and never filled, as a keep writes each body before a drain reads it,
/// or, where the tables take their memory on use, taken of the allocator as the heads are.
#[cfg(all(not(wz_round), not(wz_on_use)))]
type ReplyBodies = core::ptr::NonNull<u8>;
#[cfg(all(not(wz_round), wz_on_use))]
type ReplyBodies = BoundedVec<u8, { usize::MAX }, OnUse>;

/// The table of the replies every group's session queues (`GroupTable::replies`): a head and a
/// body of `stride` bytes for each of the `count` replies of each group, each group's a share of
/// it ([`Self::share`]).
#[cfg(not(wz_round))]
struct ReplyTable {
    heads: ReplyHeads,
    bodies: ReplyBodies,
    count: usize,
    stride: usize,
}

#[cfg(not(wz_round))]
impl ReplyTable {
    /// The table of the replies of `rows` groups, `count` each of `stride` bytes, lent by
    /// `arena`: the heads, then the bodies, as the plan lays them out.
    #[cfg(not(wz_on_use))]
    fn lent_in(
        arena: &mut Arena,
        rows: usize,
        (count, stride): ReplyShape,
    ) -> Result<Self, LendRefused> {
        let slots = rows.saturating_mul(count);
        let heads = arena.lend(slots)?;
        let bodies = arena.lend_span(slots.checked_mul(stride))?;
        Ok(Self::filled(heads, bodies, count, stride))
    }

    /// The table of the replies of `rows` groups, `count` each of `stride` bytes, taken of the
    /// allocator now. Refused when the allocator has no room for them.
    #[cfg(wz_on_use)]
    fn counted(rows: usize, (count, stride): ReplyShape) -> Result<Self, ArenaRefused> {
        let slots = rows.saturating_mul(count);
        let bytes = slots.saturating_mul(stride);
        let table = Self::filled(
            BoundedVec::counted(slots),
            BoundedVec::counted(bytes),
            count,
            stride,
        );
        if table.heads.len() < slots || table.bodies.len() < bytes {
            return Err(ArenaRefused::NoMemory {
                bytes: slots
                    .saturating_mul(core::mem::size_of::<Option<QueuedReply>>())
                    .saturating_add(bytes),
            });
        }
        Ok(table)
    }

    /// `heads` filled to their rows, a head holding no reply, over `bodies`: an allocation's
    /// bodies are filled with zeros too, a span of the arena is left as lent.
    fn filled(mut heads: ReplyHeads, bodies: ReplyBodies, count: usize, stride: usize) -> Self {
        while heads.push(None).is_ok() {}
        #[cfg(wz_on_use)]
        let mut bodies = bodies;
        #[cfg(wz_on_use)]
        while bodies.push(0).is_ok() {}
        Self {
            heads,
            bodies,
            count,
            stride,
        }
    }

    /// Where the bodies start: the arena's span.
    #[cfg(not(wz_on_use))]
    fn bodies_start(&mut self) -> *mut u8 {
        self.bodies.as_ptr()
    }

    /// Where the bodies start: the allocation's first byte.
    #[cfg(wz_on_use)]
    fn bodies_start(&mut self) -> *mut u8 {
        self.bodies.as_mut_ptr()
    }

    /// The share of the group of the config's row `row`: its `count` heads and bodies.
    fn share(&mut self, row: usize) -> ReplySlots {
        let first = row.saturating_mul(self.count);
        ReplySlots {
            heads: self.heads.as_mut_ptr().wrapping_add(first),
            bodies: self
                .bodies_start()
                .wrapping_add(first.saturating_mul(self.stride)),
            count: self.count,
            stride: self.stride,
            first: Cell::new(0),
            queued: AtomicUsize::new(0),
            #[cfg(any(feature = "transport-stats", test))]
            dropped: Cell::new(0),
            join_owed: core::sync::atomic::AtomicBool::new(false),
        }
    }
}

/// A group's share of the replies its session queues while another holder has its row's send
/// place (`RowReplies`), sent in the order they were queued once the read's turn holds the place
/// (`Self::drain`). Every queue and drain is made under the session's lock; how many are
/// queued, and whether a JOIN is owed ahead of them, is read with no lock, so a turn that owes
/// nothing takes neither the place nor the lock for it.
#[cfg(not(wz_round))]
pub(super) struct ReplySlots {
    heads: *mut Option<QueuedReply>,
    bodies: *mut u8,
    count: usize,
    stride: usize,
    /// The slot of the reply queued first.
    first: Cell<usize>,
    queued: AtomicUsize,
    /// How many replies were dropped for want of a slot or of room in one, which the group's
    /// counts read (`transport-stats`).
    #[cfg(any(feature = "transport-stats", test))]
    dropped: Cell<u32>,
    /// Whether a member's ask owed the group a JOIN ahead of the replies when the place was held.
    join_owed: core::sync::atomic::AtomicBool,
}

#[cfg(not(wz_round))]
impl ReplySlots {
    /// Whether the share owes the group a JOIN or a queued reply.
    fn owes(&self) -> bool {
        self.queued.load(Ordering::Acquire) > 0 || self.join_owed.load(Ordering::Acquire)
    }

    /// How many replies are queued.
    fn queued(&self) -> usize {
        self.queued.load(Ordering::Acquire)
    }

    /// How many replies were dropped for want of a slot or of room in one.
    #[cfg(any(feature = "transport-stats", test))]
    fn dropped(&self) -> u32 {
        self.dropped.get()
    }

    /// One reply dropped, counted where the group's counts read it (`transport-stats`).
    fn count_drop(&self) {
        #[cfg(any(feature = "transport-stats", test))]
        self.dropped.set(self.dropped.get().saturating_add(1));
    }

    /// Owe the group a JOIN ahead of the replies, sent at the next drain.
    fn owe_join(&self) {
        self.join_owed.store(true, Ordering::Release);
    }

    /// Queue `message`, its body written into the next slot: whether it was queued. One past the
    /// slots, or whose body takes more than its slot holds, is dropped and counted once.
    fn keep(&self, message: &OutboundMessage<'_>) -> bool {
        let queued = self.queued.load(Ordering::Relaxed);
        if queued >= self.count {
            self.count_drop();
            return false;
        }
        let Some((at, offset)) = self.slot_after(queued) else {
            self.count_drop();
            return false;
        };
        // SAFETY: `at` is below `count`, so the body at `offset` lies in the group's share of the
        // table, which stands for the session's life; the share is reached under the session's
        // lock alone, and a body is borrowed only for the call that writes or sends it.
        let body = unsafe { core::slice::from_raw_parts_mut(self.bodies.add(offset), self.stride) };
        let Some(len) = write_body_into(message.body, body) else {
            self.count_drop();
            return false;
        };
        // SAFETY: as above, for the head of slot `at`.
        unsafe {
            *self.heads.add(at) = Some(QueuedReply {
                outbound: message.outbound,
                count: message.count,
                len,
            });
        }
        self.queued
            .store(queued.saturating_add(1), Ordering::Release);
        true
    }

    /// The slot `after` slots past the first queued, below `count` on the ring, and where its body
    /// starts among the share's bodies; `None` for a share with no slot.
    fn slot_after(&self, after: usize) -> Option<(usize, usize)> {
        let at = self
            .first
            .get()
            .checked_add(after)?
            .checked_rem(self.count)?;
        Some((at, at.checked_mul(self.stride)?))
    }

    /// Hand `admit` each queued reply in the order queued, after `join` where a JOIN is owed
    /// ahead of them, and leave the share empty. Out of line, over its callers' sends as objects:
    /// a settle's send through an operation's hold and a turn's through the read's are one body.
    #[inline(never)]
    fn drain(&self, join: &mut dyn FnMut(), admit: &mut dyn FnMut(&OutboundMessage<'_>)) {
        if self.join_owed.swap(false, Ordering::AcqRel) {
            join();
        }
        let mut queued = self.queued.load(Ordering::Relaxed);
        while queued > 0 {
            let Some((at, offset)) = self.slot_after(0) else {
                break;
            };
            // SAFETY: as in `Self::keep`, for the head of slot `at`, below `count`.
            let head = unsafe { (*self.heads.add(at)).take() };
            if let Some(head) = head {
                // SAFETY: as in `Self::keep`: the body `head` names, written by its keep.
                let bytes =
                    unsafe { core::slice::from_raw_parts(self.bodies.add(offset), head.len) };
                let kept = kept_body(bytes);
                admit(&OutboundMessage {
                    outbound: head.outbound,
                    count: head.count,
                    body: &kept,
                });
            }
            self.first
                .set(self.slot_after(1).map_or(0, |(next, _)| next));
            queued = queued.saturating_sub(1);
            self.queued.store(queued, Ordering::Release);
        }
    }
}

/// What the open makes the queued replies of a table of groups of: how many replies each group's
/// session queues while another holder has its row's send place, and the bytes of each
/// (`crate::arena::ArenaPlan::group_replies`), where the read steps each group's session itself.
#[cfg(not(wz_round))]
pub(super) type ReplyShape = (usize, usize);
/// Nothing where each face's session is a task: a group's replies are sent through its stage
/// under the session's lock, which no holder of a row's place shares.
#[cfg(wz_round)]
pub(super) type ReplyShape = NoReplySlots;
/// The shape of the replies of a table of groups where each face's session is a task: none.
#[cfg(wz_round)]
#[derive(Clone, Copy)]
pub(super) struct NoReplySlots;
/// The shape of the replies of a table of groups where each face's session is a task.
#[cfg(wz_round)]
pub(super) const NO_REPLY_SLOTS: ReplyShape = NoReplySlots;

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupTable<K, C, G> {
    /// The table of `rows` groups' rows, lent by `arena`, each made where it lies, then the
    /// replies their sessions queue, laid out as `replies` says, in the order the plan lays them
    /// out (`crate::arena::ArenaPlan::lay_group_replies`).
    #[cfg(all(not(wz_on_use), not(wz_round)))]
    pub(super) fn lent_in(
        arena: &mut Arena,
        rows: usize,
        replies: ReplyShape,
    ) -> Result<Self, LendRefused> {
        let table = arena.lend(rows)?;
        let replies = ReplyTable::lent_in(arena, rows, replies)?;
        Ok(Self::filled(table, rows, replies))
    }

    /// The table of `rows` groups' rows, lent by `arena`, each made where it lies.
    #[cfg(all(not(wz_on_use), wz_round))]
    pub(super) fn lent_in(
        arena: &mut Arena,
        rows: usize,
        NoReplySlots: ReplyShape,
    ) -> Result<Self, LendRefused> {
        Ok(Self::filled(arena.lend(rows)?, rows))
    }

    /// The table of `rows` groups' rows, taken of the allocator now, each made where it lies,
    /// and the replies their sessions queue, laid out as `replies` says. Refused when the
    /// allocator has no room for them.
    #[cfg(all(wz_on_use, not(wz_round)))]
    pub(super) fn counted(rows: usize, replies: ReplyShape) -> Result<Self, ArenaRefused> {
        let replies = ReplyTable::counted(rows, replies)?;
        let table = Self::filled(BoundedVec::counted(rows), rows, replies);
        if table.rows.len() < rows {
            return Err(ArenaRefused::NoMemory {
                bytes: rows.saturating_mul(core::mem::size_of::<GroupSlot<K, C, G>>()),
            });
        }
        Ok(table)
    }

    /// The table of `rows` groups' rows, taken of the allocator now, each made where it lies.
    /// Refused when the allocator has no room for them.
    #[cfg(all(wz_on_use, wz_round))]
    pub(super) fn counted(rows: usize, NoReplySlots: ReplyShape) -> Result<Self, ArenaRefused> {
        let table = Self::filled(BoundedVec::counted(rows), rows);
        if table.rows.len() < rows {
            return Err(ArenaRefused::NoMemory {
                bytes: rows.saturating_mul(core::mem::size_of::<GroupSlot<K, C, G>>()),
            });
        }
        Ok(table)
    }

    /// `rows` rows made in `table`, as many as it takes and the build's groups count
    /// (`GROUP_FACES`), each over its share of `replies`.
    #[cfg(not(wz_round))]
    fn filled(mut table: GroupSlots<K, C, G>, rows: usize, mut replies: ReplyTable) -> Self {
        for row in 0..rows.min(crate::arena::GROUP_FACES) {
            let share = replies.share(row);
            // SAFETY: `init_in` leaves a whole row in the place it is handed, and does not unwind.
            if unsafe { table.push_in_place(|slot| GroupSlot::init_in(slot, share)) }.is_none() {
                break;
            }
        }
        Self {
            rows: table,
            _replies: replies,
        }
    }

    /// `rows` rows made in `table`, as many as it takes and the build's groups count
    /// (`GROUP_FACES`).
    #[cfg(wz_round)]
    fn filled(mut table: GroupSlots<K, C, G>, rows: usize) -> Self {
        for _ in 0..rows.min(crate::arena::GROUP_FACES) {
            // SAFETY: `init_in` leaves a whole row in the place it is handed, and does not unwind.
            if unsafe { table.push_in_place(GroupSlot::init_in) }.is_none() {
                break;
            }
        }
        Self { rows: table }
    }

    /// The row of the config's group `row`; `None` past the table.
    #[cfg(feature = "multicast-beside-unicast")]
    fn row(&self, row: usize) -> Option<&GroupSlot<K, C, G>> {
        self.rows.get(row)
    }

    /// The row of the config's group `row`: the session's one group's, the first; `None` past
    /// it, or where the config names no group.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    fn row(&self, row: usize) -> Option<&GroupSlot<K, C, G>> {
        self.rows.first().filter(|_| row == 0)
    }

    /// The row `key` names.
    #[cfg(feature = "multicast-beside-unicast")]
    fn keyed(&self, key: GroupKey) -> Option<&GroupSlot<K, C, G>> {
        self.rows.get(key.0)
    }

    /// The row `key` names: the session's one group's.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    fn keyed(&self, GroupKey: GroupKey) -> Option<&GroupSlot<K, C, G>> {
        self.rows.first()
    }

    /// The handle on the row of the config's group `row`; `None` past the table.
    pub(super) fn slot(&self, row: usize) -> Option<SlotRef<K, C, G>> {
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
        self.key(at.checked_sub(FIRST_GROUP_PLACE)?)
    }

    /// The group the row `key` names holds, while it holds a join of it.
    pub(super) fn group(&self, key: GroupKey) -> Option<&GroupFace<K, C, G>> {
        // SAFETY: a join is changed only with the table borrowed unique (`Self::group_mut`,
        // `Self::hold`, `Self::let_go_next`), and the row's other handles (`SlotRef`) never reach it,
        // so no unique borrow of it is live beside this shared one.
        self.keyed(key)
            .and_then(|slot| unsafe { &*slot.held.get() }.as_ref())
    }

    /// The group the row `key` names holds, to change it.
    pub(super) fn group_mut(&mut self, key: GroupKey) -> Option<&mut GroupFace<K, C, G>> {
        // SAFETY: the table is borrowed unique, so this is the one borrow of the row's join.
        self.keyed(key)
            .and_then(|slot| unsafe { &mut *slot.held.get() }.as_mut())
    }

    /// Hold `group` in the row `key` names, the join it replaces let go of.
    pub(super) fn hold(&mut self, key: GroupKey, group: GroupFace<K, C, G>) {
        if let Some(slot) = self.keyed(key) {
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
    pub(super) fn joins(&self) -> impl Iterator<Item = &GroupFace<K, C, G>> {
        // SAFETY: as in `Self::group`.
        self.rows
            .iter()
            .filter_map(|slot| unsafe { &*slot.held.get() }.as_ref())
    }

    /// The group the session's transport is, while a join of it is held: no walk, as the table
    /// holds its one row.
    #[cfg(not(feature = "multicast-beside-unicast"))]
    pub(super) fn joins(&self) -> impl Iterator<Item = &GroupFace<K, C, G>> {
        // SAFETY: as in `Self::group`.
        self.rows
            .first()
            .and_then(|slot| unsafe { &*slot.held.get() }.as_ref())
            .into_iter()
    }

    /// [`Self::joins`], each with the place of its face in the face table.
    pub(super) fn placed(&self) -> impl Iterator<Item = (usize, &GroupFace<K, C, G>)> {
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
/// transport `G` (`SessionLinks::Group`), held weakly, waited on with the session's pace, which
/// holds the stack's waits. It names no other type of the session's stack, so the stack's closed
/// set can hold it as the one kind it adds (`ComposedLinks::Closed`).
pub(super) type FaceDriver<G> = GroupDriver<G, DriverPace<G>>;

/// A group's driver as the session's links hold it (`CoopLinks::hold_group`), in one cell: its
/// owner, the sink of the type the links' sessions send through, `K`, and a reference on the
/// driver the stage reads.
pub(super) type HeldGroup<K, G> =
    wz_runtime_coop::session_drive::HeldLink<K, FaceDriver<G>, super::LinkCount>;

/// The typed handle a group's transmit state reads its driver by: the hold that owns the driver's
/// cell beside the row the state's walk sends through (`place_held`).
pub(super) type GroupDriverHold<K, G> =
    wz_runtime_coop::owned_session::TypedHold<FaceDriver<G>, K, super::SessionLock>;

/// A group's driver placed in a row of its own ([`place_group`]): the place the group's walk sends
/// through, as the engine's runtime names it, and the typed hold on the driver.
type PlacedGroup<K, C, G> = (
    <super::LinkRuntime<C, K> as SessionRuntime>::LinkPlace,
    GroupDriverHold<K, G>,
);

/// `held`, a group's driver the session's links hold, placed on a gate of `gates`, the runtime's
/// table: the place the group's walk sends through and the typed hold on the driver. `None` when
/// the heap has no room for another chunk of the table.
///
/// # Safety
///
/// As for `place_held`: every copy of the place is let go of, or never read again, before the
/// last count on the table goes, the typed hold's among them, as the group's transmit state does
/// with the pair (`GroupTxCore::placed`).
unsafe fn place_group<K, C, G>(
    held: HeldGroup<K, G>,
    gates: &wz_runtime_coop::gates::GatesRef,
) -> Option<PlacedGroup<K, C, G>>
where
    K: ?Sized + wz_runtime_coop::session_drive::DynSink,
    C: ClockSource + 'static,
    G: GroupTransport + 'static,
{
    // SAFETY: this function's contract is `place_held`'s.
    unsafe {
        wz_runtime_coop::owned_session::place_held::<FaceDriver<G>, K, super::SessionLock>(
            held, gates,
        )
    }
}

/// What a join holds its group's driver with: the session's links' own (`CoopLinks::hold_group`).
///
/// Unsafe to call: the driver's reference is read only while its owner lives (`HoldsLink::hold`).
pub(super) type HoldGroup<K, G> = unsafe fn(FaceDriver<G>) -> Option<HeldGroup<K, G>>;

/// A group's transmit state, in the runtime the engine's links run on, over its typed driver, its
/// sink the type the links' sessions send through (`K`, `SinkOf`): the driver is held as a link of
/// the links' set, so where the set is closed over it the stage's walk is the links' own instance,
/// and no call through an object is made on a send. Placed in the group's row ([`GroupRow`]).
pub(super) type GroupCore<K, C, G> = GroupTxCore<super::LinkRuntime<C, K>, GroupDriverHold<K, G>>;

/// A group's stage: a handle on the transmit state its row holds ([`GroupCore`]), which the row
/// keeps for the session's life.
pub(super) type GroupStage<K, C, G> =
    GroupTxStage<'static, super::LinkRuntime<C, K>, GroupDriverHold<K, G>>;

/// What a group's dispatch hands what it answers to: where each face's session is a task, the
/// group's stage, which sends it at once under the session's lock.
#[cfg(wz_round)]
pub(super) type GroupReplies<K, C, G> = MulticastReplySink<GroupStage<K, C, G>>;
/// Where the read steps each group's session itself, the group's row's send place, tried, and the
/// group's queue of replies while another holder has it (`RowReplies`).
#[cfg(not(wz_round))]
pub(super) type GroupReplies<K, C, G> = MulticastReplySink<RowReplies<K, C, G>>;

/// How the session reports a member of a group as a transport of its own: the endpoint the group
/// was joined by, named by its row of the config's list of groups, which every row of its members
/// names and whose locator this node's end of the member's link is labelled by too (the address
/// the program's stack sends from is the stack's to know, as on the tokio engine's group over a
/// program's stack), the kind of link its members are reached on, and whether its transports are
/// shared-memory ones.
#[cfg(feature = "connectivity")]
pub(super) struct GroupLabel {
    group: EndpointId,
    kind: Option<LinkKind>,
    is_shm: bool,
}

#[cfg(feature = "connectivity")]
impl GroupLabel {
    /// The label of the group `join` states in row `row` of the config's list of groups.
    pub(super) fn of(join: &GroupJoin, row: usize) -> Self {
        Self {
            // The list's rows are fewer than the build's task cells; a row past a handle names no
            // endpoint, and reads as none.
            group: EndpointId::new(u16::try_from(row).unwrap_or(u16::MAX)),
            kind: member_link_kind(&join.endpoint),
            is_shm: join.is_shm,
        }
    }

    /// `peer`'s row: the session core's row of a group member, over the link its group is.
    fn row_of(&self, peer: &wz_session_core::face_table::PeerFacts) -> FaceLinkRow {
        FaceLinkRow::of_group_peer(peer, self.group, self.kind, self.is_shm)
    }
}

/// What one join of a group shares between its face, the read or the task that steps its session,
/// and its receive half, beside what its session reads ([`GroupShared`]), in the one value the
/// join makes: its members, the mark of input its socket may still hold, the stop the session's
/// close asks for, and where the read leaves how its session ended.
pub(super) struct FaceCells {
    /// Whether the group's socket may hold a datagram not yet read ([`GroupFace::took_input`]).
    took: Cell<bool>,
    /// Whether the group's session is to stop at its next step ([`GroupFace::stop`]).
    stop: Cell<bool>,
    /// Where the read that steps the group's session leaves how it ended.
    #[cfg(not(wz_round))]
    end: GroupEnd,
    /// The word of the group's row the session holds its due in, as the read slot that steps it
    /// lends it to the join it seats (`GroupPump::lend_to_face`); `None` before the seat.
    #[cfg(not(wz_round))]
    row_due: Cell<Option<RowDue>>,
    /// The members the session let go of for a gap on their reliable channel, not yet arrived
    /// again ([`GapLost`]).
    gap_lost: RefCell<GapLost>,
    /// Whether a member let go for a gap arrived again, which owes the group the asks a join of
    /// it makes ([`GroupFace::renew_asks`]).
    asks_again: Cell<bool>,
}

impl FaceCells {
    /// Note `event` against the join's members, before it is handed out: a member let go for a
    /// gap on its reliable channel is kept, and its arrival again owes the group the asks a join
    /// makes. A member let go of for a gap held declarations this node then retracted, and
    /// zenoh-pico asks nothing of a member that arrives, so nothing else tells it what that
    /// member declared. A member that left another way is owed nothing: its arrival is a JOIN
    /// as any first one, which the member answers by declaring as it does to every new peer.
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
            _ => {}
        }
    }
}

/// The members of one join of a group let go of for a gap on their reliable channel and not yet
/// arrived again, as many as the group's member table holds: when every row holds one, the row
/// noted first gives way, as a member that never came back is the one least likely to.
struct GapLost {
    ids: [Option<MulticastPeerId>; GROUP_MEMBERS],
}

impl GapLost {
    /// No member let go of.
    const fn new() -> Self {
        Self {
            ids: [None; GROUP_MEMBERS],
        }
    }

    /// Keep `peer`, let go of for a gap; one kept already is kept once.
    fn lost(&mut self, peer: MulticastPeerId) {
        if self.ids.iter().flatten().any(|id| *id == peer) {
            return;
        }
        if let Some(free) = self.ids.iter_mut().find(|id| id.is_none()) {
            *free = Some(peer);
            return;
        }
        if self.ids.is_empty() {
            return;
        }
        self.ids.rotate_left(1);
        if let Some(last) = self.ids.last_mut() {
            *last = Some(peer);
        }
    }

    /// Whether `peer`, arriving, was let go of for a gap: kept no more.
    fn arrived(&mut self, peer: &MulticastPeerId) -> bool {
        match self.ids.iter_mut().find(|id| id.as_ref() == Some(peer)) {
            Some(id) => {
                *id = None;
                true
            }
            None => false,
        }
    }
}

/// A handle on the cells of one join of a group, which the group's row holds for the session's
/// life.
type JoinShared = GroupShared<'static, FaceCells>;

/// What a group's row of the session's table of groups ([`GroupSlot`]) holds of the group's current
/// join, kept in place across the group's joins: its transport, its transmit state and its cells,
/// each placed in the place of the join before's ([`Self::place`]). What holds a join's handles
/// (its face, the read or the task that steps its session, its receive half, its records) is let
/// go of before the table of groups, so a handle never outlives the row; one of a join before
/// reaches the current join's, whole. The cells are those of a host `X`, the face's own
/// ([`FaceCells`]) in the session.
pub(super) struct GroupRow<K: ?Sized + DynSink, C: ClockSource, G, X = FaceCells> {
    core: core::cell::UnsafeCell<core::mem::MaybeUninit<GroupCore<K, C, G>>>,
    link: core::cell::UnsafeCell<core::mem::MaybeUninit<FaceLinkCell<G>>>,
    cells: core::cell::UnsafeCell<core::mem::MaybeUninit<JoinCells<X>>>,
    /// Whether a join placed its transport.
    linked: Cell<bool>,
    /// Whether a join placed its transmit state and its cells.
    joined: Cell<bool>,
}

impl<K, C, G, X> GroupRow<K, C, G, X>
where
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: GroupTransport + 'static,
    X: 'static,
{
    /// A row no join placed anything in yet.
    pub(super) fn vacant() -> Self {
        Self {
            core: core::cell::UnsafeCell::new(core::mem::MaybeUninit::uninit()),
            link: core::cell::UnsafeCell::new(core::mem::MaybeUninit::uninit()),
            cells: core::cell::UnsafeCell::new(core::mem::MaybeUninit::uninit()),
            linked: Cell::new(false),
            joined: Cell::new(false),
        }
    }

    /// Place a join of the group: its `transport` first, in the place of the join before's, then
    /// the transmit state over it and the join's `cells`, each in the place of the join before's,
    /// which goes then; and hand back the handles the join holds them by. The state is made in two
    /// halves: `hold` holds its driver over the transport, the one step that can refuse the join,
    /// and `make` makes the state of what `hold` held, written where the row keeps it once the
    /// state before is let go of, so it is built in its place and not copied there. `None` when
    /// `hold` held no driver: the transport is closed, which lets go of what it holds of the
    /// stack's, and the transmit state and the cells of the join before stay.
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
        cells: JoinCells<X>,
        hold: impl FnOnce(FaceLink<G>) -> Option<H>,
        make: impl FnOnce(H) -> GroupCore<K, C, G>,
    ) -> Option<JoinHandles<K, C, G, X>> {
        let link_at = self.link.get().cast::<FaceLinkCell<G>>();
        let core_at = self.core.get().cast::<GroupCore<K, C, G>>();
        let cells_at = self.cells.get().cast::<JoinCells<X>>();
        // SAFETY: each place holds a whole value while its flag says so, which no reference
        // reaches now (the caller's contract): each is dropped once and written whole, and the
        // handles are made of places that hold whole values and do not move while they are used.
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
                core::ptr::drop_in_place(cells_at);
            }
            core_at.write(make(held));
            cells_at.write(cells);
            Some((
                link,
                GroupTxStage::at(core::ptr::NonNull::new_unchecked(core_at)),
                GroupShared::at(core::ptr::NonNull::new_unchecked(cells_at)),
            ))
        }
    }
}

// Under bounds a holder of the row's handle reads it by in its drop: the cells name no transport.
// Its one holder is the pump of the form that keeps no round (`GroupPump`).
#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource, G, X: 'static> GroupRow<K, C, G, X> {
    /// The cells of the join placed last; `None` before the first.
    fn cells(&self) -> Option<GroupShared<'static, X>> {
        let cells_at = self.cells.get().cast::<JoinCells<X>>();
        // SAFETY: the place holds whole cells while `joined` says so, and a handle of the row's is
        // used only while the row lies where it is (`Self::place`).
        self.joined
            .get()
            .then(|| unsafe { GroupShared::at(core::ptr::NonNull::new_unchecked(cells_at)) })
    }
}

// The transmit state goes first, as its driver sends on the transport, which goes before the cells.
impl<K: ?Sized + DynSink, C: ClockSource, G, X> Drop for GroupRow<K, C, G, X> {
    fn drop(&mut self) {
        let joined = self.joined.replace(false);
        // SAFETY: each place holds a whole value while its flag says so, dropped once.
        unsafe {
            if joined {
                self.core.get_mut().assume_init_drop();
            }
            if self.linked.replace(false) {
                self.link.get_mut().assume_init_drop();
            }
            if joined {
                self.cells.get_mut().assume_init_drop();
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
/// transport, its transmit state and its cells.
type JoinHandles<K, C, G, X> = (FaceLink<G>, GroupStage<K, C, G>, GroupShared<'static, X>);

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
/// transport hands out (`SplitGroup::Receive`), held by value, and where each face's session is a
/// task, inside what lends its datagrams to the round of deliveries (`RoundReceive`).
#[cfg(not(wz_round))]
type SessionReceive<G> = <G as SplitGroup>::Receive;
#[cfg(wz_round)]
type SessionReceive<G> = RoundReceive<<G as SplitGroup>::Receive>;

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
#[cfg(not(wz_round))]
fn awaited_input(rx: &impl GroupReceive) -> Option<WaitOn> {
    if rx.awaits_input() {
        rx.input_wait()
    } else {
        None
    }
}

/// The receive half where the group's session is a task: it is marked each time it hands the task
/// a datagram, since the task takes one datagram a step, as the group's loop always has, so a
/// group that took one may hold more, and the session's read steps it again at once rather than
/// after a tick; a half that leaves what it lends where it lies until its next receive lends it to
/// the session's round of deliveries, whose records read it there, and the buffer it gives back as
/// the group is left goes back through the round ([`Round::keep_rx`]).
#[cfg(wz_round)]
struct RoundReceive<R: GroupReceive> {
    inner: R,
    /// The cells of the join, whose mark of input the half leaves.
    cells: JoinShared,
    /// The session's round of deliveries.
    lane: PlacedRef<Round>,
}

// A read that hands each record out as it is read leaves nothing in the buffer the half gives
// back, which goes with the half.
#[cfg(wz_round)]
impl<R: GroupReceive> Drop for RoundReceive<R> {
    fn drop(&mut self) {
        if let Some(buf) = self.inner.give_back_rx() {
            // SAFETY: the group's receive half is let go of by the session's step, or by the
            // engine's drop, which holds the session's state alone, and nothing borrows the round's
            // table.
            unsafe { self.lane.keep_rx(buf) };
        }
    }
}

#[cfg(wz_round)]
impl<R: GroupReceive> GroupReceive for RoundReceive<R> {
    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        let took = if self.inner.lends_until_next_receive() {
            let lane = &self.lane;
            self.inner.recv_with(&mut |datagram, from| {
                // SAFETY: a group's receive half is read by the session's step alone, under its
                // lock, and this one leaves the bytes where they lie until it is next asked to
                // receive, which the group's input gate holds back while a record lies in them
                // (`round::takes_a_group_read`).
                unsafe { lane.set_lending(Some(datagram)) };
                f(datagram, from);
                // SAFETY: as above.
                unsafe { lane.set_lending(None) };
            })
        } else {
            self.inner.recv_with(f)
        };
        if took {
            self.cells.host().took.set(true);
        }
        took
    }

    fn keeps_input(&self) -> bool {
        self.inner.keeps_input()
    }

    fn keep(&mut self) {
        self.inner.keep();
    }

    fn lends_until_next_receive(&self) -> bool {
        self.inner.lends_until_next_receive()
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.inner.input_wait()
    }

    fn holds_input(&self) -> bool {
        self.inner.holds_input()
    }

    fn failed(&self) -> bool {
        self.inner.failed()
    }

    fn carrier_up(&self) -> bool {
        self.inner.carrier_up()
    }

    fn opening(&self) -> GroupOpen {
        self.inner.opening()
    }

    fn service(&self) {
        self.inner.service();
    }

    fn close(&mut self) {
        self.inner.close();
    }
}

impl<G: GroupTransport, R: GroupReceive> GroupTransport for GroupSide<G, R> {
    fn open(&mut self) -> bool {
        self.link.open()
    }

    // Where the read steps the group's session itself, the send half is the row's send place's,
    // let go of under that place, by the stop's own sends or as the read reads the session's end
    // (`GroupTx::close_link`); the end is marked on it at once, so whatever holds the place
    // meanwhile sends nothing more (`GroupLink::end`). Where the session is a task, its step lets
    // it go.
    fn close(&mut self) {
        #[cfg(wz_round)]
        self.link.close();
        #[cfg(not(wz_round))]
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
#[cfg(wz_round)]
pub(super) type GroupPace<C, W> = SessionPace<C, W>;
/// The pace the session's groups wait with, of the form the build steps them in.
#[cfg(not(wz_round))]
pub(super) type GroupPace<C, W> = ClockPace<C, W>;

/// The session's own tasks and clock, and its stack's waits `W`, as a group's waits use them.
#[cfg(wz_round)]
pub(super) struct SessionPace<C: ClockSource, W> {
    pub(super) local: CoopLocalSet<C>,
    pub(super) clock: C,
    pub(super) waits: W,
}

#[cfg(wz_round)]
impl<C: ClockSource, W: LinkWaits> Pace for SessionPace<C, W> {
    fn pass(&self) {
        self.local.run_until_idle();
    }

    fn now_us(&self) -> u64 {
        self.clock.now_us()
    }

    fn wait_room(&self, room: WaitOn, wait_us: u64) -> bool {
        self.waits.wait_room(room, wait_us)
    }
}

/// The session's clock and its stack's waits `W`, as a group's waits use them where the read steps
/// the group's session itself: a wait for room runs no task, the socket's own drain being what
/// frees it.
#[cfg(not(wz_round))]
pub(super) struct ClockPace<C: ClockSource, W> {
    pub(super) clock: C,
    pub(super) waits: W,
}

#[cfg(not(wz_round))]
impl<C: ClockSource, W: LinkWaits> Pace for ClockPace<C, W> {
    fn pass(&self) {}

    fn now_us(&self) -> u64 {
        self.clock.now_us()
    }

    fn wait_room(&self, room: WaitOn, wait_us: u64) -> bool {
        self.waits.wait_room(room, wait_us)
    }
}

/// What a group is joined with: the face its tables are in, the group as the ABI stated it (where
/// it is, what the session advertises and tells it), the stack's transport, the parameters its
/// session runs with, and what the session's messages wait with on a full queue.
pub(super) struct GroupJoining<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    /// The group's face: its id and the place its tables, and its room, lie at.
    pub(super) face: HeldFace,
    /// What the session tells the group of its declarations, as the config's group states it.
    pub(super) declarations: GroupDeclarations,
    /// How the group's members are reported as transports, from the config's group.
    #[cfg(feature = "connectivity")]
    pub(super) label: GroupLabel,
    /// The config's row the group is stated in, which a refusal of it names, and the one copy of
    /// the group, the config's, is read by.
    pub(super) row: usize,
    /// The stack's transport, which sends, its receive taken out (`receive`).
    pub(super) transport: G,
    /// The half of the transport that receives, held apart from the half that sends.
    pub(super) receive: G::Receive,
    /// The round's room for one record of the group's batch, which the group's sink asks before
    /// each read of the group (`GroupSink`).
    #[cfg(wz_round)]
    pub(super) record_room: crate::round::ReadRoom,
    /// The group's row of the session's table of groups, which the join places its transport, its
    /// transmit state and its cells in and its session is stepped over the member table of.
    pub(super) slot: SlotRef<K, C, G>,
    /// The session's round of deliveries, which reads what the group's transport lends where it
    /// lies and keeps the buffer it gives back while a record still reads it.
    #[cfg(wz_round)]
    pub(super) lane: PlacedRef<Round>,
    pub(super) params: MulticastParams,
    /// The session's policy, which the MCU image's task builds the group's Router under; where
    /// the read steps the group, its members' chains lie in the Router of the group's face.
    #[cfg(wz_round)]
    pub(super) policy: SessionPolicy,
    /// The session limits the session's open resolved: the group's replies are held to them.
    pub(super) limits: SessionLimits,
    pub(super) pace: PaceRef,
    /// A count on the runtime's gate table the group's driver is placed on a gate of
    /// (`wz_runtime_coop::gates`), which its typed hold keeps.
    pub(super) gates: wz_runtime_coop::gates::GatesRef,
    /// The generation a member's query is held and answered under (`queryable`).
    #[cfg(feature = "queryable")]
    pub(super) generation: u64,
    /// Where every conduit of the group starts, when its endpoint states it (`link-settings`).
    #[cfg(feature = "link-settings")]
    pub(super) initial_sn: Option<u64>,
}

/// The parts of a group's session one join makes beside its face (`GroupFace::made`), which
/// each form of the join builds the session of: as the MCU image's task where the faces are
/// tasks of one set (`wz_round`), and in the group's place where the read steps it.
struct GroupParts<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    config: MulticastConfig,
    link: SessionLink<G>,
    params: MulticastParams,
    #[cfg(wz_round)]
    policy: SessionPolicy,
    #[cfg(wz_round)]
    lane: PlacedRef<Round>,
    #[cfg(wz_round)]
    record_room: crate::round::ReadRoom,
    /// The join's send part, the one reach of its transmit state and its link's send half, which
    /// the read's turn that seats the join places in the row's send place (`JoinSeat`).
    #[cfg(not(wz_round))]
    send: GroupTx<K, C, G>,
    /// Where each face's session is a task, the face keeps the join's stage itself (`GroupFace`).
    #[cfg(wz_round)]
    stage_kept: core::marker::PhantomData<fn(&K, &C)>,
}

/// The sink of a group's session where each face's session is a task (`wz_round`): every event
/// goes to `on_event`, and the session takes another datagram, message or record of the group
/// only while no message of the session holds the group's conduits and the round takes one
/// (`round::takes_a_group_read`). The task runs inside a message's wait for room while that
/// message holds the conduits, and a reply its dispatch answered then could take no sequence
/// number until the message lets them go, so the input stays in the socket.
#[cfg(wz_round)]
struct GroupSink<F, K: ?Sized + DynSink, C: ClockSource, G: 'static> {
    on_event: F,
    stage: GroupStage<K, C, G>,
    round: PlacedRef<Round>,
    room: crate::round::ReadRoom,
}

#[cfg(wz_round)]
impl<F, K, C, G> wz_session_core::driver_loop::EventSink for GroupSink<F, K, C, G>
where
    F: FnMut(IterationEvent<'_, '_>),
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: GroupTransport + 'static,
{
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        (self.on_event)(event);
    }

    fn takes_another(&mut self) -> bool {
        // SAFETY: a group's session is stepped by the session's step alone, under its lock, and
        // the round's owner outlives the group (`GroupJoining::lane`).
        !self.stage.sending() && unsafe { crate::round::takes_a_group_read(&self.round, self.room) }
    }
}

/// Where the open of a group stands until a join of it is joined: a join the stack refuses before
/// any was joined, or one whose session ends at its first step (its link did not open), is judged
/// as the open judges a group it could not join (`Core::group_refused`), and is tried again at
/// the pace of the open's persistence, counted from the group's first refusal, as a port is. A
/// join is joined once its session went past its first step.
#[cfg(not(wz_round))]
#[derive(Clone, Copy, Debug)]
pub(super) struct GroupOpening {
    /// No join of the group was joined yet.
    first: bool,
    /// The session of the group's join the stack joined is seated, and has not gone past its first
    /// step yet: its link may still not open (`GroupFace::went_on`).
    seated: bool,
    /// The stack refused a join of the group again when asked for it, not judged yet.
    refused: bool,
    /// The pace the group's joins are tried again at, from its first refusal on.
    pace: Option<RetryPace>,
    /// When the group is joined again, set while the session of the refused join has not ended
    /// yet: its end, once read, joins the group again then, not at the redial.
    again_us: Option<u64>,
}

#[cfg(not(wz_round))]
impl GroupOpening {
    /// The open of a group none of whose joins was made yet.
    const FIRST: Self = Self {
        first: true,
        seated: false,
        refused: false,
        pace: None,
        again_us: None,
    };

    /// The open of a group a join of which was joined: over.
    const JOINED: Self = Self {
        first: false,
        ..Self::FIRST
    };
}

/// One group of the session: its face, its task, its stage, its members and its stop, and its
/// transmit state made in the runtime of the session's clock `C`, sending through the type the
/// session's links are sent through, `K` (`SinkOf`).
pub(super) struct GroupFace<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    face: HeldFace,
    /// What the session tells the group of its declarations, as the config's group states it.
    declarations: GroupDeclarations,
    /// How the group's members, the peers of its face in the face table, are reported as
    /// transports (`connectivity`).
    #[cfg(feature = "connectivity")]
    label: GroupLabel,
    /// The group's row of the session's table of groups: this join's transport, transmit state and
    /// cells, which the group's next join places its own in, and the member table this join's
    /// session is stepped over and its face reads under the session's lock.
    slot: SlotRef<K, C, G>,
    /// The config's row the group is stated in: a group is found by its face's place, and named
    /// by this row where it is refused.
    row: usize,
    /// The group's session; `None` once the session's end was read ([`Self::take_outcome`]).
    #[cfg(wz_round)]
    task: Option<CoopLocalJoinHandle<MulticastOutcome>>,
    /// Whether the end the read that stepped the group's session left was read
    /// ([`Self::take_outcome`]).
    #[cfg(not(wz_round))]
    end_read: bool,
    /// When the group, whose session ended on its own, is joined again.
    rejoin_at_us: Option<u64>,
    /// Where the open of the group stands until a join of it is joined, carried from each join to
    /// the join again that takes its place (`Core::upkeep_group`).
    #[cfg(not(wz_round))]
    opening: GroupOpening,
    /// Whether the session passed the group over, its first join refused with nothing to try
    /// again: it is joined again no more, and holds no transport.
    passed_over: bool,
    /// The group's stage, which the session's messages and the group's replies are sent through,
    /// framed and numbered, on the thread that sends them, where each face's session is a task.
    #[cfg(wz_round)]
    tx: GroupStage<K, C, G>,
    /// What the group's transmit state counts and tells of itself, read with no hold of the row's
    /// send place, where the read steps the group's session itself: the transmit state is reached
    /// only through that place, which owns the join's send part (`JoinSeat::tx`).
    #[cfg(not(wz_round))]
    counts: &'static GroupTxCounts<super::LinkRuntime<C, K>>,
    /// The counters the group's sends and receives are counted into (`transport-stats`), atomics
    /// read with no hold of the row's send place.
    #[cfg(all(not(wz_round), feature = "transport-stats"))]
    stats: &'static wz_session_core::stats::TransportStats,
    /// The group's transport, which the session opens and lets go of, and which the stage's driver
    /// sends on while it is open; `None` once the session's end was read ([`Self::take_outcome`]),
    /// the transport then closed, which lets go of what it holds of the stack's, so a join of the
    /// group again finds it free whatever still holds the stage. Where the read steps the session
    /// itself, the link is the join's send part's (`GroupTx::close_link`).
    #[cfg(wz_round)]
    link: Option<FaceLink<G>>,
    /// What this join owes the group's read slot, the row of the group's place in the read
    /// slots' table, until the holder of that slot takes it and builds the session there
    /// (`CoopEngine::group_look`).
    #[cfg(not(wz_round))]
    seat: Option<JoinSeat<K, C, G>>,
    /// What a read may wait for in the group's receive itself while the session runs
    /// (`awaited_input`), read off the receive half as the join split it.
    #[cfg(not(wz_round))]
    awaited: Option<WaitOn>,
    /// The session's pace (its tasks, its clock and its stack's waits), which the group's driver
    /// waits with too.
    pace: PaceRef,
    /// What a wait for room on the group's socket waits on, asked from outside its task; `None`
    /// for a stack that gives none.
    room: Option<WaitOn>,
    /// What a read waits on for the group socket's input, beside the session's links; `None` for
    /// a stack that gives none, whose group is looked at on its tick.
    input: Option<WaitOn>,
    /// The cells of this join, its session's and its own, as one value: when its session is next
    /// due with nothing arriving on it, as its last step said, the JOIN the session asks of the
    /// group between two beacons ([`Self::ask_join`]), the spacing of the transport messages it
    /// received (`resource-snapshot`, retired into the session's reading when the join's end is
    /// read or the session closes, `EngineHalf::retired_groups`), and the face's own
    /// ([`FaceCells`]).
    shared: JoinShared,
    /// Whether this join is still to ask the group for its members' keyexprs
    /// ([`Self::owes_keyexpr_ask`]).
    keyexpr_ask_owed: Cell<bool>,
    /// Whether this join, a join of the group again, is still to ask the group for the tokens of
    /// the session's liveliness subscribers, which the read's turn asks once it holds the group's
    /// row's send place (`Core::ask_group`).
    #[cfg(all(feature = "liveliness", not(wz_round)))]
    liveliness_ask_owed: Cell<bool>,
    /// The generation a member's query is held and answered under (`queryable`).
    #[cfg(feature = "queryable")]
    generation: u64,
    /// The sink a member's query is answered through ([`Self::replies`]); a member's Interest is
    /// answered from the tables through the group's reads, so a build that answers no query holds
    /// none.
    #[cfg(feature = "queryable")]
    replies: GroupReplies<K, C, G>,
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupFace<K, C, G> {
    /// Join the group `joining` names, whose tables the registry holds already, its session
    /// spawned on `local`: each event of it goes through `dispatch`, with the sink the group's
    /// replies are queued on, after the members it admits and loses are noted. The task opens the
    /// transport as the session's link at its first step, which the caller runs. `Err` when the
    /// session's runtime has no cell for the task (its tables are reserved when the session
    /// opens), the transport let go of with what the task was to be made of. The group's driver is
    /// held as a link of the session's links by `hold`.
    #[cfg(wz_round)]
    pub(super) fn join<D>(
        local: &CoopLocalSet<C>,
        joining: GroupJoining<K, C, G>,
        dispatch: D,
        hold: HoldGroup<K, G>,
    ) -> Result<Self, SpawnRefusal>
    where
        D: FnMut(IterationEvent<'_, '_>, &GroupReplies<K, C, G>) + 'static,
    {
        let (mut face, parts) = Self::made(joining, hold).ok_or(SpawnRefusal::HeapRefused)?;
        let seed = MulticastSessionSeed::<SessionLink<G>, GROUP_MEMBERS>::new(
            parts.config,
            parts.link,
            parts.params,
            parts.policy,
            u64::from(GROUP_TICK_MS),
        )
        .with_shared(face.shared.unnamed())
        .with_tx_stage(face.tx.answers());
        // The round's room for a record of the group's batch, and the group's conduits, gate what
        // the group is handed (`GroupSink`).
        let on_event = GroupSink {
            on_event: {
                let shared = face.shared;
                let replies = MulticastReplySink::new(face.tx);
                let tx = face.tx;
                let told = face.declarations;
                let mut dispatch = dispatch;
                move |event: IterationEvent<'_, '_>| {
                    if owes_join_ahead(&event, told) {
                        tx.join_ahead(&shared);
                    }
                    shared.host().note_members(&event);
                    dispatch(event, &replies);
                }
            },
            stage: face.tx,
            round: parts.lane,
            room: parts.record_room,
        };
        let should_stop = {
            let shared = face.shared;
            move || shared.host().stop.get()
        };
        // Everything the group sends is pushed onto its stage, which the face and the task write
        // from: the task's pull seam yields nothing.
        // SAFETY: the member table lies in the group's row of the session's table of groups, which
        // stays where the open made it until the session's state goes, after its local set and the
        // group's task in it; the task's holder reads the table only under the session's state,
        // between the passes of its tasks.
        let task = unsafe {
            try_spawn_multicast_session_over(
                local,
                seed,
                core::ptr::NonNull::from(face.slot.members()),
                on_event,
                || None,
                should_stop,
            )
        }?;
        face.task = Some(task);
        Ok(face)
    }

    /// Join the group `joining` names, whose tables the registry holds already: the face, which
    /// owes the group's read slot what it takes of this join (`GroupSeat`, `Self::take_seat`), a
    /// member's query held in `plane` (`queryable`). The session is built in the slot's place when
    /// the seat is taken (`GroupPump::new`, `GroupPump::rejoin`), and opens the transport as its
    /// link then; one that does not open is told by the first step. The group's driver is held as
    /// a link of the session's links by `hold`. `None` when the heap refused the group's driver.
    #[cfg(not(wz_round))]
    pub(super) fn join(
        joining: GroupJoining<K, C, G>,
        #[cfg(feature = "queryable")] plane: PlacedRef<super::query::QueryPlane>,
        hold: HoldGroup<K, G>,
    ) -> Option<Self> {
        let (mut face, parts) = Self::made(joining, hold)?;
        // A read that hands each record out as it is read needs no room for it: no input gate.
        let seed = GroupSessionSeed {
            config: parts.config,
            transport: parts.link,
            params: parts.params,
            shared: face.shared.unnamed(),
            #[cfg(feature = "transport-stats")]
            stats: face.stats,
            due: None,
            table: core::ptr::NonNull::from(face.slot.members()),
        };
        let reads = GroupReads {
            shared: face.shared,
            replies: RowReplies { slot: face.slot },
            answering: Answering {
                row: face.row,
                told: face.declarations,
            },
        };
        let records = FaceRecords {
            face: face.face,
            actions: MulticastReplySink::new(RowReplies { slot: face.slot }),
            #[cfg(feature = "queryable")]
            plane,
            #[cfg(feature = "queryable")]
            generation: face.generation,
            after_pushes: false,
            #[cfg(wz_interest_future)]
            settled: 0,
        };
        face.seat = Some(JoinSeat {
            seat: GroupSeat {
                seed,
                reads,
                records,
                slot: face.slot,
            },
            tx: parts.send,
        });
        Some(face)
    }

    /// The face of the group `joining` names, and the parts its session is built of: the one body
    /// both forms of the join make them in. What the face shares with the session (its stage and
    /// the cells of the join) is the face's, which each form hands its session. `None` when the
    /// heap refused the group's driver.
    fn made(
        joining: GroupJoining<K, C, G>,
        hold: HoldGroup<K, G>,
    ) -> Option<(Self, GroupParts<K, C, G>)> {
        let GroupJoining {
            face,
            declarations,
            #[cfg(feature = "connectivity")]
            label,
            row,
            transport,
            receive,
            #[cfg(wz_round)]
            record_room,
            slot,
            #[cfg(wz_round)]
            lane,
            params,
            #[cfg(wz_round)]
            policy,
            limits,
            pace,
            gates,
            #[cfg(feature = "queryable")]
            generation,
            #[cfg(feature = "link-settings")]
            initial_sn,
        } = joining;
        let room = transport.room_wait();
        let input = receive.input_wait();
        #[cfg(not(wz_round))]
        let awaited = awaited_input(&receive);
        let cells = JoinCells::new(FaceCells {
            took: Cell::new(false),
            stop: Cell::new(false),
            #[cfg(not(wz_round))]
            end: GroupEnd::default(),
            #[cfg(not(wz_round))]
            row_due: Cell::new(None),
            gap_lost: RefCell::new(GapLost::new()),
            asks_again: Cell::new(false),
        });
        // The session core's config for a group, the tokio engine's group face's too, with each
        // member's declarations kept apart: the group's events feed one session's tables.
        let config = MulticastConfig::of_group(&params, true);
        // The link lies in the group's row, opened by the session as its link and closed by the face
        // once the session's end was read, and the driver the group's sends leave by sends on it
        // while it is open. The stage's frames are cut to the transport's datagram, as the tokio
        // engine's group pipeline frames to its link's budget, and the replies it admits are
        // bounded by the session's limits. The receive half is the session's alone: a receive then
        // holds nothing a send, the session's own reply among them, reaches.
        // SAFETY: the row lies in the session's table of groups, where the open made it, until the
        // session's state goes, after every holder of a handle of the join (the read slot, the
        // task); a group is joined under the session's lock with no step of it under way, so no
        // reference made through a handle of the join before is live. The transmit state is
        // joined over `place_group`'s pair, whose typed hold keeps the place's gate, and it lets
        // the place go before the hold (`GroupTxCore::placed`).
        let (link, tx, shared) = unsafe {
            slot.row().place(
                transport,
                cells,
                |link| {
                    GroupCore::<K, C, G>::hold_driver(
                        link,
                        &params,
                        |sender| DriverPace {
                            pace,
                            room,
                            link: sender,
                        },
                        // A held datagram is the session's to have only by its policy: off, as
                        // zenoh-pico's group send, a send waits on the socket.
                        |driver| {
                            let driver = driver.with_send_hold(params.policy.multicast_send_hold());
                            place_group::<K, C, G>(hold(driver)?, &gates)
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
        }?;
        #[cfg(wz_round)]
        let receive = RoundReceive {
            inner: receive,
            cells: shared,
            lane,
        };
        let parts = GroupParts {
            config,
            link: GroupSide::new(link, receive),
            params,
            #[cfg(wz_round)]
            policy,
            #[cfg(wz_round)]
            lane,
            #[cfg(wz_round)]
            record_room,
            #[cfg(not(wz_round))]
            send: GroupTx {
                stage: tx,
                declarations,
                link: Some(link),
            },
            #[cfg(wz_round)]
            stage_kept: core::marker::PhantomData,
        };
        let keyexpr_ask_owed = Cell::new(declarations.declares_keyexprs());
        let face = Self {
            face,
            declarations,
            #[cfg(feature = "connectivity")]
            label,
            slot,
            row,
            #[cfg(wz_round)]
            task: None,
            #[cfg(not(wz_round))]
            end_read: false,
            rejoin_at_us: None,
            #[cfg(not(wz_round))]
            opening: GroupOpening::FIRST,
            passed_over: false,
            #[cfg(feature = "queryable")]
            generation,
            #[cfg(all(wz_round, feature = "queryable"))]
            replies: MulticastReplySink::new(tx),
            #[cfg(all(not(wz_round), feature = "queryable"))]
            replies: MulticastReplySink::new(RowReplies { slot }),
            #[cfg(wz_round)]
            tx,
            #[cfg(wz_round)]
            link: Some(link),
            #[cfg(not(wz_round))]
            counts: tx.counts(),
            #[cfg(all(not(wz_round), feature = "transport-stats"))]
            stats: tx.stats(),
            #[cfg(not(wz_round))]
            seat: None,
            #[cfg(not(wz_round))]
            awaited,
            pace,
            room,
            input,
            shared,
            keyexpr_ask_owed,
            #[cfg(all(feature = "liveliness", not(wz_round)))]
            liveliness_ask_owed: Cell::new(false),
        };
        Some((face, parts))
    }

    /// Whether this join waits with `pace`, the session's one pace: read where the engine's reader
    /// of it is compiled (`CoopEngine::groups_wait_with_the_sessions_pace`).
    #[cfg(all(test, feature = "std", feature = "app-transport", feature = "threads"))]
    pub(super) fn waits_with(&self, pace: &dyn Pace) -> bool {
        core::ptr::addr_eq(&*self.pace, pace)
    }

    /// The face's own cells of this join.
    fn cells(&self) -> &FaceCells {
        self.shared.host()
    }

    /// Open the group's batch window (zenoh-pico `zp_batch_start` on its multicast transport):
    /// whether it was opened, which it is not on a group whose session ended.
    #[cfg(wz_round)]
    pub(super) fn batch_start(&self) -> bool {
        if self.has_ended() {
            return false;
        }
        self.tx.batch_start();
        true
    }

    /// Write what the group's batch window holds and keep it open (zenoh-pico `zp_batch_flush`):
    /// whether the group was flushed, which one whose session ended is not.
    #[cfg(wz_round)]
    pub(super) fn batch_flush(&self) -> bool {
        if self.has_ended() {
            return false;
        }
        self.tx.batch_flush();
        true
    }

    /// Close the group's batch window and write what it held (zenoh-pico `zp_batch_stop`):
    /// whether the group was stopped, which one whose session ended is not.
    #[cfg(wz_round)]
    pub(super) fn batch_stop(&self) -> bool {
        if self.has_ended() {
            return false;
        }
        self.tx.batch_stop();
        true
    }

    /// What a wait for room on the group's socket waits on, which a message of the session that
    /// finds the session held asks as it asks a link's.
    pub(super) fn room(&self) -> Option<WaitOn> {
        self.room
    }

    /// How many messages of `priority` the session put on the group were dropped for want of room.
    /// Read only by `CoopEngine::group_congestion_drops`, and compiled where it is.
    #[cfg(all(test, feature = "std", feature = "app-transport"))]
    pub(super) fn congestion_drops(&self, priority: Priority) -> u32 {
        self.counts().drops(priority)
    }

    /// What the group's transmit state counts and tells of itself, read with no hold of the row's
    /// send place.
    fn counts(&self) -> &GroupTxCounts<super::LinkRuntime<C, K>> {
        #[cfg(wz_round)]
        {
            self.tx.counts()
        }
        #[cfg(not(wz_round))]
        {
            self.counts
        }
    }

    /// How many messages the group dropped before they reached its socket (`transport-stats`):
    /// the session's own, of every priority, that found no room within their wait, and the replies
    /// past the reply limit or the socket's room (`GroupTxStage::drops_total`), as the tokio
    /// engine's group counts every message it drops, a reply among them, as the transport's. A
    /// frame its driver dropped once numbered is in [`Self::stats_report`] already.
    #[cfg(feature = "transport-stats")]
    pub(super) fn drops_total(&self) -> u32 {
        #[cfg(not(wz_round))]
        {
            self.counts
                .drops_total()
                .saturating_add(self.slot.replies().dropped())
        }
        #[cfg(wz_round)]
        {
            self.tx.drops_total()
        }
    }

    /// How many replies the group's session queued while its row's send place was held, which a
    /// test of a reply made while another holder has the place reads as its witness, through
    /// `CoopEngine::group_replies_queued`, which the host's tests read (`std`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "app-transport",
        feature = "threads",
        feature = "query",
        feature = "queryable",
        not(wz_round)
    ))]
    pub(super) fn replies_queued(&self) -> usize {
        self.slot.replies().queued()
    }

    /// Name the send place of the group's row in the face table, `row`, which the group's replies
    /// are tried through: by the read's turn that seats a join of the group, under the session's
    /// lock (`CoopEngine::group_look`). The row stands until the engine's drop.
    #[cfg(not(wz_round))]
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
        #[cfg(wz_round)]
        {
            self.tx.stats().report()
        }
        #[cfg(not(wz_round))]
        {
            self.stats.report()
        }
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
        self.shared.meter().reading()
    }

    /// The group's stage, as its dispatch stages a reply on it. Read only by
    /// `CoopEngine::stage_group_replies`, and compiled where it is.
    #[cfg(all(
        test,
        feature = "std",
        feature = "app-transport",
        feature = "transport-stats",
        wz_round
    ))]
    pub(super) fn reply_stage(&self) -> &GroupStage<K, C, G> {
        &self.tx
    }

    /// What the group's dispatch stages a reply through where the read steps the session itself:
    /// the row's send place, tried, and the group's queue behind it. Read only by
    /// `CoopEngine::stage_group_replies`, and compiled where it is.
    #[cfg(all(
        test,
        feature = "std",
        feature = "app-transport",
        feature = "transport-stats",
        not(wz_round)
    ))]
    pub(super) fn reply_stage(&self) -> RowReplies<K, C, G> {
        RowReplies { slot: self.slot }
    }

    /// Ask the group's session for its JOIN at its next step, between two beacons, as the tokio
    /// engine's group sends one when it is asked (zenoh-pico's `zp_send_join`): whether the group
    /// was asked, which one whose session ended is not.
    pub(super) fn ask_join(&self) -> bool {
        if self.has_ended() {
            return false;
        }
        self.shared.ask_join();
        true
    }

    /// Whether a query that came in under `generation` came on this group, whose session has
    /// not ended: where its answer goes (`queryable`).
    #[cfg(feature = "queryable")]
    pub(super) fn answers_as(&self, generation: u64) -> bool {
        self.generation == generation && !self.has_ended()
    }

    /// The sink a member's query is answered through: the group's stage, which sends each at once.
    #[cfg(feature = "queryable")]
    pub(super) fn replies(&self) -> &GroupReplies<K, C, G> {
        &self.replies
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

    /// Ask the group the query `rid` on `keyexpr`, named to the peers as `wire`, asking what
    /// `query` states. The key is named as a put on the group names it: by the declaration the
    /// group was told when it is told the session's keyexprs, and in full otherwise
    /// (`GroupDeclarations::names`). Written straight into the group's stage by the writer a link's
    /// query is written by, and sent reliably on the group, as zenoh-pico sends one on its
    /// multicast transport, its timestamp stack included. One asked from inside another push's wait is kept by the
    /// stage and framed after it. `false` when nothing was queued: the key names none, or the
    /// query cannot be written.
    #[cfg(feature = "query")]
    pub(super) fn ask<P: GroupPush + ?Sized>(
        &self,
        push: &P,
        rid: RequestId,
        keyexpr: &str,
        wire: &WireKey,
        query: QueryParts<'_>,
    ) -> bool {
        let key = self.declarations.names(keyexpr, wire.names_in(keyexpr));
        let Some(key) = wz_session_core::wire_key::WireKey::from_parts(key.mapping_id, key.suffix)
        else {
            return false;
        };
        let writer = RequestWriter::new(GetParts { rid, key, query });
        multicast_tx_request(&writer, query.qos, |message| push.push(message)).is_some()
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
        #[cfg(wz_round)]
        {
            self.task.as_ref().map(|task| task.is_finished())
        }
        #[cfg(not(wz_round))]
        {
            (!self.end_read).then(|| self.cells().end.finished.get())
        }
    }

    /// How the group's session ended, read once: `None` while it runs, and after it was read.
    /// The members it held go with it, and its transport is closed: what the transport holds of
    /// the stack's goes back before the group is joined again, which takes the same again.
    pub(super) fn take_outcome(
        &mut self,
        #[cfg(wz_round)] local: &CoopLocalSet<impl ClockSource + 'static>,
    ) -> Option<MulticastOutcome> {
        if !self.finished()? {
            return None;
        }
        #[cfg(wz_round)]
        let task = self.task.take()?;
        #[cfg(not(wz_round))]
        {
            self.end_read = true;
        }
        // The members went with the group's link: the session's end held each departure in its row
        // of the group's table, which keeps it until it is told.
        // A finished task's output is taken without stepping anything.
        #[cfg(wz_round)]
        let outcome = local.block_on_local(task).ok();
        #[cfg(not(wz_round))]
        let outcome = self.cells().end.outcome.take();
        // Where each face's session is a task, the face lets the link go; where the read steps the
        // session, the read let its send half go under the row's send place as it read the end
        // (`CoopEngine::group_look`).
        #[cfg(wz_round)]
        if let Some(mut link) = self.link.take() {
            link.close();
        }
        outcome
    }

    /// Join the group again at `at_us`, on the session's clock.
    pub(super) fn wait_to_rejoin(&mut self, at_us: u64) {
        self.rejoin_at_us = Some(at_us);
    }

    /// Whether the read's turn of the group's row at `now_us` changes what the row's send place
    /// reaches: a join to seat, whose session opens the group's link, or an end to read or a join
    /// again, which places the next join's transport in the row (`CoopEngine::group_look`).
    #[cfg(not(wz_round))]
    pub(super) fn changes_send_half(&self, now_us: u64) -> bool {
        (self.seat.is_some() && !self.join_under_way())
            || self.finished() == Some(true)
            || self.rejoin_due(now_us)
    }

    /// Whether the stack has not said yet whether it joined the group for the join this face owes
    /// the group's read slot (`GroupReceive::opening`): a program that answers the join after
    /// the call that asked for it returned. No session is seated on the group until it says, so
    /// none sends the group a JOIN it never joined; one it refused is seated all the same, and its
    /// session ends at its open as a group whose link was lost (`GroupStep::opened`), so a join
    /// refused late is read as one that failed to open after the session's open returned, once
    /// the session judged it (`Core::group_join_judged`).
    #[cfg(not(wz_round))]
    fn join_under_way(&self) -> bool {
        self.seat_opening() == GroupOpen::UnderWay
    }

    /// Where the join this face owes the group's read slot stands, as its receive says; joined
    /// once its seat was taken.
    #[cfg(not(wz_round))]
    fn seat_opening(&self) -> GroupOpen {
        self.seat.as_ref().map_or(GroupOpen::Joined, |seat| {
            seat.seat.seed.transport.rx.opening()
        })
    }

    /// Whether no join of the group was joined yet and the stack refused this one, a refusal the
    /// session has not judged yet: refused after the call that asked for it returned, its seat
    /// not taken yet, or refused at once when asked for a join again (`Self::refused_again`).
    #[cfg(not(wz_round))]
    pub(super) fn first_join_refused(&self) -> bool {
        self.opening.first && (self.opening.refused || self.seat_opening() == GroupOpen::Refused)
    }

    /// Whether the session of a join the stack joined, none of the group's joins joined before
    /// it, ended at its first step, the group not judged yet: its link did not open.
    #[cfg(not(wz_round))]
    pub(super) fn link_did_not_open(&self) -> bool {
        self.opening.first && self.opening.seated && !self.passed_over && self.has_ended()
    }

    /// The session of the join seated went past its first step without ending: the group is
    /// joined, its open over. Whether that changed what the group is.
    #[cfg(not(wz_round))]
    pub(super) fn went_on(&mut self) -> bool {
        if !(self.opening.first && self.opening.seated) || self.has_ended() {
            return false;
        }
        self.opening = GroupOpening::JOINED;
        true
    }

    /// Where the open of the group stands, for the join again that takes this one's place.
    #[cfg(not(wz_round))]
    pub(super) fn opening(&self) -> GroupOpening {
        self.opening
    }

    /// Go on with the open of the group where the join this one took the place of left it: its
    /// pace, and whether any join of the group was joined.
    #[cfg(not(wz_round))]
    pub(super) fn carry_opening(&mut self, before: GroupOpening) {
        self.opening = GroupOpening {
            pace: before.pace,
            ..if before.first {
                GroupOpening::FIRST
            } else {
                GroupOpening::JOINED
            }
        };
    }

    /// The pace the group's joins are tried again at, kept from its first refusal on.
    #[cfg(not(wz_round))]
    pub(super) fn open_pace(&self) -> Option<RetryPace> {
        self.opening.pace
    }

    /// Join the group again at `at_us`, on the session's clock, at the pace `pace` moved to:
    /// its join was refused before any was joined. A session of the refused join still to end
    /// joins it again once its end is read (`Self::take_open_again`).
    #[cfg(not(wz_round))]
    pub(super) fn retry_open(&mut self, pace: RetryPace, at_us: u64) {
        self.opening = GroupOpening {
            pace: Some(pace),
            ..GroupOpening::FIRST
        };
        if self.finished().is_none() {
            self.rejoin_at_us = Some(at_us);
        } else {
            self.opening.again_us = Some(at_us);
        }
    }

    /// When the group, whose join was refused before any was joined, is joined again once the
    /// refused join's session ended, taken as that end is read.
    #[cfg(not(wz_round))]
    pub(super) fn take_open_again(&mut self) -> Option<u64> {
        self.opening.again_us.take()
    }

    /// The stack refused the join of the group again when asked: one made before any was joined
    /// is judged as the open judges it (`Core::group_refused`), not joined again at its old time.
    #[cfg(not(wz_round))]
    pub(super) fn refused_again(&mut self) -> bool {
        if !self.opening.first {
            return false;
        }
        self.opening.refused = true;
        self.rejoin_at_us = None;
        true
    }

    /// Pass the group over: its join, refused, is not made again, and the group holds no
    /// transport. A session seated on the refused join all the same ends at its open.
    #[cfg(not(wz_round))]
    pub(super) fn pass_over(&mut self) {
        self.passed_over = true;
        self.rejoin_at_us = None;
        self.opening.refused = false;
        self.opening.again_us = None;
    }

    /// Whether the group is joined again once its session ended on its own: not once the session
    /// passed it over.
    pub(super) fn rejoins(&self) -> bool {
        !self.passed_over
    }

    /// Whether the group is joined (`GroupRecord::joined`): its stack said it joined, and the
    /// session did not pass it over. A group whose session ended on its own counts until it is
    /// joined again, as the open holds its row from the open to the close.
    pub(super) fn joined(&self) -> bool {
        #[cfg(not(wz_round))]
        if self.opening.first || self.seat_opening() != GroupOpen::Joined {
            return false;
        }
        !self.passed_over
    }

    /// Whether the group still stands for the session: joined, under way, or to be joined again;
    /// not once its session ended for good or the session passed it over.
    pub(super) fn stands(&self) -> bool {
        #[cfg(not(wz_round))]
        if !self.passed_over && self.opening.again_us.is_some() {
            return true;
        }
        !self.passed_over && (!self.has_ended() || self.rejoin_at_us.is_some())
    }

    /// When the group is to be joined again, while it waits to be: read where the engine's reader
    /// of it is compiled (`CoopEngine::group_row_and_rejoin_due_us`).
    #[cfg(all(
        test,
        not(wz_round),
        feature = "std",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(super) fn rejoin_at_us(&self) -> Option<u64> {
        self.rejoin_at_us
    }

    /// Whether the group waits to be joined again and its time has come.
    pub(super) fn rejoin_due(&self, now_us: u64) -> bool {
        self.rejoin_at_us.is_some_and(|at_us| now_us >= at_us)
    }

    /// Whether the group's socket may hold a datagram not yet read, since this was last asked:
    /// its task took one (`wz_round`), or the read's last step of it read to its bound.
    pub(super) fn took_input(&self) -> bool {
        self.cells().took.replace(false)
    }

    /// Whether the group's task took a datagram since `took_input` was last asked, the mark left
    /// for it.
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
    #[cfg(not(wz_round))]
    pub(super) fn awaits(&self, wait: &LinkWait) -> bool {
        !self.has_ended() && self.awaited.is_some_and(|on| LinkWait::input(on) == *wait)
    }

    /// What this join owes the group's read slot, taken once by the holder of that slot, which
    /// builds the join's session in its row (`CoopEngine::group_look`): not while the stack has
    /// not said whether it joined (`Self::join_under_way`).
    /// A join the stack joined is seated; the group is joined once its session went past its
    /// first step (`Self::went_on`).
    #[cfg(not(wz_round))]
    pub(super) fn take_seat(&mut self) -> Option<JoinSeat<K, C, G>> {
        let opening = self.seat_opening();
        if opening == GroupOpen::UnderWay {
            return None;
        }
        let seat = self.seat.take();
        if seat.is_some() && opening == GroupOpen::Joined {
            self.opening.seated = true;
        }
        seat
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
    /// it again; once its end was read, when it is joined again. `None`: nothing is
    /// due, as while the stack has not said whether it joined (`Self::join_under_way`): what it
    /// says reaches the session with the step that follows it.
    // Out of line: the read's wait and the turn of the group's row read it alike.
    #[inline(never)]
    pub(super) fn due_us(&self) -> Option<u64> {
        #[cfg(not(wz_round))]
        if self.join_under_way() {
            return None;
        }
        match self.finished() {
            Some(true) => Some(0),
            Some(false) if self.counts().holds() => {
                let tick_us = self.pace.now_us().saturating_add(GROUP_TICK_US);
                Some(
                    self.session_due_us()
                        .map_or(0, |due_us| due_us.min(tick_us)),
                )
            }
            Some(false) => Some(self.session_due_us().unwrap_or(0)),
            None => self.rejoin_at_us,
        }
    }

    /// When the group's session is next due with nothing arriving on it, on the session's clock in
    /// microseconds, as its last step held it: the word of the group's row of the read slots,
    /// which the session holds its due in (`GroupRun::due`), or, where the session is a task, what
    /// the task published. `None` until the session has a word, or stepped: due at once.
    fn session_due_us(&self) -> Option<u64> {
        #[cfg(wz_round)]
        {
            self.shared.due_us()
        }
        #[cfg(not(wz_round))]
        {
            self.cells().row_due.get().map(|row| row.due_us())
        }
    }

    /// Ask the group's session to stop: at its next step it tells the group it leaves and lets
    /// the group's link go.
    pub(super) fn stop(&self) {
        self.cells().stop.set(true);
    }

    /// `peer`, a member of the group as the group's face holds it among its peers, as its row: the
    /// member's transport and its one link, labelled by the group (`connectivity`).
    #[cfg(feature = "connectivity")]
    pub(super) fn peer_row(&self, peer: &wz_session_core::face_table::PeerFacts) -> FaceLinkRow {
        self.label.row_of(peer)
    }

    /// The group's member table, which this face holds and the group's session is stepped over,
    /// by the read or as a task; `None` before a session built it.
    #[cfg(feature = "query")]
    fn table(&self) -> Option<&MemberTable> {
        // SAFETY: a face of the group is read under the session's lock. Where the read steps the
        // group's session, a step holds that lock whenever it changes the table's rows, and one
        // that hands a record out holds the table shared, so the reference made here is a shared
        // one beside another (`TableRef`); where the session is a task, the tasks are run under
        // the session's state, so no step of it is under way while a face is read. The reference
        // is let go of before this face's caller lets the lock go.
        unsafe { self.slot.members().read() }
    }

    /// Tell the group `change`, a change of the session's declarations as the links are told it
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
    /// as a put on the group is: a key past the codec's bound is told nowhere, and a group whose
    /// session ended is told nothing. The group keeps no list of what it was asked: a member told
    /// the end of an Interest it was not asked (one asked before this join of the group) has
    /// nothing to end.
    pub(super) fn tell<P: GroupPush + ?Sized>(&self, push: &P, change: &Delta<'_>) {
        if self.has_ended() {
            return;
        }
        let told = self.declarations;
        match *change {
            Delta::Keyexpr(id, keyexpr) => {
                let Some(declared) = core::num::NonZero::new(id) else {
                    return;
                };
                // A keyexpr the wire cannot carry is not sent.
                if !told.declares_keyexprs() || declare_kexpr(declared, keyexpr).is_err() {
                    return;
                }
                multicast_tx_declaration(
                    GroupDeclare::Keyexpr {
                        mapping_id: declared,
                        keyexpr,
                    },
                    |message| push.push(message),
                );
            }
            Delta::KeyexprGone(id) if told.declares_keyexprs() => {
                multicast_tx_declaration(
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
                let wire = key.wire();
                let key = told.names(key.text(), (wire.id(), wire.suffix()));
                let _ = multicast_tx_group_announcement(what, announced, key, |message| {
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
                    FilterPlane::Subscribers => InterestKinds::SUBSCRIBERS,
                    FilterPlane::Queryables { .. } => InterestKinds::QUERYABLES,
                };
                let key = told.names(filter.keyexpr, filter.wire.names_in(filter.keyexpr));
                ask(push, filter.id, kinds, true, false, key);
            }
            Delta::InterestEnds {
                id,
                groups: Some(asked),
                ..
            } if asked.asked_on(told) => {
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
            } if told.retracts() => {
                // A retraction's writer reads no `complete` (`multicast_tx_group_retraction`).
                let what = kind.on_group(false);
                let Some(announced) = told.announced_id(what, id, gone.origin) else {
                    return;
                };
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
                let _ = multicast_tx_group_retraction(what, announced, key, |message| {
                    push.push(message)
                });
            }
            _ => {}
        }
    }

    /// Whether this join is still to ask the group for its members' keyexprs, which it is once,
    /// when it comes up, when the group is told the session's keyexprs; the look answers it. Owed
    /// until the join's first JOIN has left (`GroupTxStage::announced`): before it, the link may
    /// not be open yet, and every member drops a frame of a session whose JOIN it has not heard,
    /// so an ask made then would be spent and reach no one.
    pub(super) fn owes_keyexpr_ask(&self) -> bool {
        self.counts().announced() && self.keyexpr_ask_owed.replace(false) && !self.has_ended()
    }

    /// Owe the group the asks of the session's liveliness subscribers, as a join again of the group
    /// does: the read's turn asks them once it holds the row's send place.
    #[cfg(all(feature = "liveliness", not(wz_round)))]
    pub(super) fn owe_liveliness_ask(&self) {
        self.liveliness_ask_owed.set(true);
    }

    /// Whether the join owed the group the asks of the session's liveliness subscribers, which
    /// the caller now asks: owed no more.
    #[cfg(all(feature = "liveliness", not(wz_round)))]
    pub(super) fn take_liveliness_ask(&self) -> bool {
        self.liveliness_ask_owed.replace(false)
    }

    /// Whether the join owes the group an ask the read's turn makes through the row's send place:
    /// its members' keyexprs once its first JOIN has left, the tokens of the session's liveliness
    /// subscribers, or both again for a member let go of for a gap that arrived again
    /// ([`Self::renew_asks`]). Read under the session's lock, owing nothing it reads.
    #[cfg(not(wz_round))]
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
    /// last asked (`FaceCells::note_members`), which owes the group again what a join of it asks:
    /// its members' keyexprs, owed again here where the group is told keyexprs, and what the
    /// caller asks once this answers `true`, the tokens of the session's liveliness subscribers
    /// and the declarations its write filters ask for. Asked ahead of the asks, by the read's
    /// turn (`Core::ask_group`) or the round's bookkeeping (`Core::ask_group_for_keyexprs`).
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

    /// The join's send part where each face's session is a task: the handle on the transmit state
    /// its row of the table of groups holds, and what the session tells the group of its
    /// declarations.
    #[cfg(wz_round)]
    pub(super) fn send_tx(&self) -> GroupTx<K, C, G> {
        GroupTx {
            stage: self.tx,
            declarations: self.declarations,
        }
    }

    /// Put a publication on the group where each face's session is a task, which keeps no send
    /// place of a row: through the join's send part (`GroupTx::publish`), under the session's
    /// lock. A group whose session ended is sent nothing.
    #[cfg(wz_round)]
    pub(super) fn publish(&self, put: GroupPut<'_>) -> Result<usize, FanoutError> {
        if self.has_ended() {
            return Ok(0);
        }
        self.send_tx().publish(put)
    }
}

/// The send part of a group's row (`direct::RowTx`): a handle on the group's transmit state,
/// which lies in the group's row of the table of groups for the session's life, and what the
/// session tells the group of its declarations, which a put's key is named by. Where the read
/// steps each group's session itself, the row's send place owns it and is the one reach of the
/// transmit state, so one thread at a time reaches that state, with no other lock; where each
/// face's session is a task, it is reached under the session's lock.
pub(super) struct GroupTx<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    stage: GroupStage<K, C, G>,
    declarations: GroupDeclarations,
    /// The send half of the group's transport, which the row's send place owns where the read
    /// steps each group's session itself: let go of under that place as the session's end is read
    /// (`Self::close_link`). `None` for a join whose link went before it was seated.
    #[cfg(not(wz_round))]
    link: Option<FaceLink<G>>,
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupTx<K, C, G> {
    /// Whether the group's driver holds a frame its socket refused, which the group's next step
    /// offers again: what makes the group due on its tick (`GroupFace::due_us`).
    #[cfg(not(wz_round))]
    pub(super) fn holds_frame(&self) -> bool {
        self.stage.holds()
    }

    /// Put a publication on the group, naming its key by the declaration the group was told when
    /// it is told the session's keyexprs (`GroupDeclarations::declares_keyexprs`), and in full
    /// otherwise, as a group whose session tells it its entities, or less, is. Written from its
    /// parts by the session core's publication writer, as a link's is, framed with the sequence
    /// number of its channel as it is pushed onto the group's stage, and written by this call.
    /// Where the read steps the group's session, a group whose link is not open (a join not yet
    /// seated, a session that ended) is sent nothing.
    pub(super) fn publish(&self, put: GroupPut<'_>) -> Result<usize, FanoutError> {
        #[cfg(not(wz_round))]
        if !self.is_live() {
            return Ok(0);
        }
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

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupTx<K, C, G> {
    /// Whether the group's link is open: a join seated and its session not ended.
    pub(super) fn is_live(&self) -> bool {
        self.link.is_some_and(|link| link.is_open())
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

    /// Send `message`, a reply, at once: admitted by the replies' quota, or dropped and counted
    /// (`GroupTxAnswers::admit_reply`).
    #[cfg(not(wz_round))]
    fn admit(&self, message: &OutboundMessage<'_>);

    /// Send the group a JOIN ahead of the replies to come.
    #[cfg(not(wz_round))]
    fn join_ahead(&self, shared: &JoinShared);

    /// Hand `f` the sink a member's query is answered through, which sends each answer at once.
    #[cfg(feature = "queryable")]
    fn answer(&self, f: &mut dyn FnMut(&dyn ResponseSink));
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupPush
    for GroupTx<K, C, G>
{
    fn push(&self, message: &OutboundMessage<'_>) -> PushOutcome {
        self.stage.push_encoded(message)
    }

    #[cfg(not(wz_round))]
    fn admit(&self, message: &OutboundMessage<'_>) {
        self.stage.admit_reply(message);
    }

    #[cfg(not(wz_round))]
    fn join_ahead(&self, shared: &JoinShared) {
        self.stage.join_ahead(shared);
    }

    #[cfg(feature = "queryable")]
    fn answer(&self, f: &mut dyn FnMut(&dyn ResponseSink)) {
        f(&MulticastReplySink::new(self.stage));
    }
}

/// How a group's session ended, left by the read that stepped it for the session to read
/// ([`GroupFace::take_outcome`]).
#[cfg(not(wz_round))]
#[derive(Default)]
pub(super) struct GroupEnd {
    finished: Cell<bool>,
    outcome: RefCell<Option<MulticastOutcome>>,
}

/// What the read of a group shares with the group's face: the cells of the join (the mark of
/// input the socket may still hold, the members, the JOIN ask, the stop, and where its end is
/// left), what its answers to its members' asks are sent through, and how the group answers one.
#[cfg(not(wz_round))]
struct GroupReads<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    shared: JoinShared,
    replies: RowReplies<K, C, G>,
    answering: Answering,
}

/// What one join of a group gives its session: the parts the session is built of in the group's
/// place ([`GroupPlace::build`]), among them the cells of the join as the session holds them,
/// their face's own unnamed ([`GroupShared::unnamed`]), and the counters of the group's transmit
/// state, which the session counts what it receives into (`transport-stats`). The stage itself is
/// not the session's: its own sends reach it through the group's row's send place (`StepSends`).
#[cfg(not(wz_round))]
struct GroupSessionSeed<T> {
    config: MulticastConfig,
    transport: T,
    params: MulticastParams,
    shared: GroupShared<'static>,
    #[cfg(feature = "transport-stats")]
    stats: &'static wz_session_core::stats::TransportStats,
    /// The word of the group's row the session holds its due in, lent by the read slot that
    /// builds it (`GroupPump`); `None` keeps a word of the session's own.
    due: Option<DueLend<LinkWord>>,
    /// The group's member table, in its row of the session's table of groups, which the session is
    /// stepped over.
    table: core::ptr::NonNull<MemberPlace>,
}

/// The records of a group's replies, a set for each face, that the group's read hands out.
#[cfg(not(wz_round))]
pub(super) type GroupRecords<K, C, G> = FaceRecords<GroupReplies<K, C, G>>;

/// What one join of a group owes the read's turn of its row, taken whole by that turn
/// (`GroupFace::take_seat`): the join's session, which the turn builds in the row's read slot
/// (`GroupSeat`), and the join's send part, which the same turn places in the row's send place
/// it holds (`CoopEngine::group_look`). The one owner of both until then, so the send part is
/// handed to nothing else.
#[cfg(not(wz_round))]
pub(super) struct JoinSeat<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    pub(super) seat: GroupSeat<K, C, G>,
    pub(super) tx: GroupTx<K, C, G>,
}

/// What one join of a group gives the group's read slot: the seed of the join's session, what
/// the read notes each event against, and what it hands each record out with.
#[cfg(not(wz_round))]
pub(super) struct GroupSeat<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    seed: GroupSessionSeed<SessionLink<G>>,
    reads: GroupReads<K, C, G>,
    records: GroupRecords<K, C, G>,
    /// The group's row, which the seed's, the reads' and the records' handles reach into.
    slot: SlotRef<K, C, G>,
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> GroupSeat<K, C, G> {
    /// The group's row of the session's table of groups, which the group's row part in the read
    /// slots is made over (`GroupRowPart::new`).
    pub(super) fn slot(&self) -> SlotRef<K, C, G> {
        self.slot
    }
}

/// The place of a group's session, made once for the group and kept across its joins: the
/// session core's dispatcher, built where it lies (a slot machine for each peer, kilobytes in
/// all), and the rest of the session beside it. The read steps the dispatcher and the stage
/// itself, as it steps a link's session; the MCU image's loop over the same parts
/// (`wz_session_mcu::group_drive::MulticastPump`) is that image's. The dispatcher is the group's
/// member table: built at the group's first session and renewed for each one after
/// (`MulticastDispatcher::renew`). The members' fragment chains are not the place's: a
/// member is a peer of the group's face, and its chains lie in the face's Router, keyed by the
/// member, staged in the session's chain buffers under the session's one bound, which each step
/// is lent (`Self::step`).
#[cfg(not(wz_round))]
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

/// One session of a group, beside its dispatcher in the group's place: its parameters, its
/// transport, the cells of its join as the session holds them (the JOIN its face asks, the meter it
/// spaces what it receives on), the counters of the group's transmit state (`transport-stats`),
/// and what the session core's one step body keeps between its steps.
#[cfg(not(wz_round))]
struct GroupRun<T> {
    params: MulticastParams,
    transport: T,
    shared: GroupShared<'static>,
    #[cfg(feature = "transport-stats")]
    stats: &'static wz_session_core::stats::TransportStats,
    /// What the session keeps between its steps, which the session core's one step body steps
    /// ([`wz_session_core::group_step::GroupStep`]): when its last JOIN left, its one due, held in
    /// the word of the group's row the read slot lends it, which the group's wait reads, where the
    /// walk of a datagram the transport keeps stopped, and whether its link did not open.
    step: SessionStep,
    /// Whether the session has not stepped yet: the Router its first step is lent may still hold
    /// the chains of the members of a session before it, whose keys are this one's members' again.
    fresh: bool,
}

/// The state the session core's one step body keeps for a group's session between its steps.
#[cfg(not(wz_round))]
type SessionStep = wz_session_core::group_step::GroupStep<LinkWord, GroupResume>;

/// A group's transport as the session core's one step body uses it.
#[cfg(not(wz_round))]
struct StepLink<'a, T: ?Sized>(&'a mut T);

#[cfg(not(wz_round))]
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
}

/// What a step of a group's session sends of its own (what the socket refused, the beacon, a batch
/// window's open frames ahead of the Close) goes through: the group's stage, as the holder of the
/// step reaches it. Everything else the group sends leaves through the stage on the thread that
/// sends it, so the step sends nothing of its own but these, and reads no pull seam.
#[cfg(not(wz_round))]
trait StepSends {
    /// The runtime the stage's transmit state is made in.
    type Runtime: SessionRuntime + 'static;
    /// The typed handle the stage reads its driver by.
    type Driver: HeldFrame + 'static;

    /// Lend `f` the group's stage, as the holder reaches it now: whether it was lent.
    fn lend(&mut self, f: &mut dyn FnMut(&StageOf<Self>)) -> bool;

    /// The step's beacon found no stage to leave through: owe it again at the next step.
    fn owe_join(&mut self);

    /// Let the group's link go, the send half the stage sends on, as the stop's last send.
    fn close_link(&mut self);

    /// The step's own sends are made: let go of what was held for them.
    fn let_go(&mut self);
}

/// The stage a step's own sends of `S` reach.
#[cfg(not(wz_round))]
type StageOf<S> = GroupTxStage<'static, <S as StepSends>::Runtime, <S as StepSends>::Driver>;

/// The host of the one step body over the step's own sends, `S`.
#[cfg(not(wz_round))]
struct SendsHost<S>(S);

#[cfg(not(wz_round))]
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
        self.0.lend(&mut |stage| full = stage.offer_held());
        full
    }

    // The JOIN the stage states, which a JOIN it sends ahead of an answer states too: a batch
    // window's open frames are handed to the driver first, so it advertises their numbers as well.
    // It leaves through the stage's driver, the send half the row's place owns, not the step's
    // link.
    fn write_join<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        _link: &mut L,
        _params: &MulticastParams,
        stats: &R,
    ) {
        let lent = self.0.lend(&mut |stage| {
            stage.write_join(&mut |join| {
                let sent = stage.send_unframed(join);
                if sent {
                    stats.datagram_sent(join.len(), 1);
                }
                sent
            });
        });
        if !lent {
            self.0.owe_join();
        }
    }

    // The Close leaves as the JOIN does, through the stage's driver.
    fn write_close<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        _link: &mut L,
        close: &[u8],
        stats: &R,
    ) {
        self.0.lend(&mut |stage| {
            if stage.send_unframed(close) {
                stats.datagram_sent(close.len(), 1);
            }
        });
        self.0.close_link();
    }

    // What the stage holds, a batch window's open frames among them, leaves ahead of the Close.
    fn flush_before_close<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        _link: &mut L,
        _stats: &R,
    ) {
        self.0.lend(&mut |stage| {
            stage.batch_flush();
            let _ = stage.offer_held();
        });
    }

    fn sent(&mut self) {
        self.0.let_go();
    }
}

/// A hold of a group's row's send place, as the read takes it for a step's own sends
/// (`direct::GroupRowHold`): the group's send part, held until the hold drops.
#[cfg(not(wz_round))]
pub(super) trait HeldRow<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    /// The group's send part the held place holds.
    fn tx(&mut self) -> Option<&GroupTx<K, C, G>>;
}

/// A step's own sends as the read reaches the group's stage: through the hold of the group's row's
/// send place it took for the step before the session's lock, let go of once those sends are made,
/// or, where it took none, by a try of that place, which waits for nothing under the lock.
#[cfg(not(wz_round))]
struct RowSends<'r, K: ?Sized + DynSink, C: ClockSource, G: SplitGroup, H> {
    held: Option<H>,
    row: Option<&'r dyn GroupRowPlace<K, C, G>>,
    /// The cells of the join, which a beacon that found the place held is asked of again.
    shared: &'r JoinShared,
}

#[cfg(not(wz_round))]
impl<K, C, G, H> StepSends for RowSends<'_, K, C, G, H>
where
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: SplitGroup + 'static,
    H: HeldRow<K, C, G>,
{
    type Runtime = super::LinkRuntime<C, K>;
    type Driver = GroupDriverHold<K, G>;

    fn lend(&mut self, f: &mut dyn FnMut(&GroupStage<K, C, G>)) -> bool {
        if let Some(held) = self.held.as_mut() {
            let Some(tx) = held.tx() else {
                return false;
            };
            f(&tx.stage);
            return true;
        }
        self.row
            .is_some_and(|row| row.try_tx(&mut |tx| f(&tx.stage)))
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
            let _ = row.try_tx(&mut |tx| tx.close_link());
        }
    }

    fn let_go(&mut self) {
        self.held = None;
    }
}

/// What one step of a group's session reads beside its place: the runtime's clock and the
/// session's epoch on it, the stop the session's close asks, the most datagrams the step reads,
/// and the read's reading of the clock.
#[cfg(not(wz_round))]
struct GroupTurn<'a, C: ClockSource + 'static> {
    /// The runtime whose clock the meter spaces the session's transport messages on.
    #[cfg(feature = "resource-snapshot")]
    runtime: &'a CoopRuntime<C>,
    clock: &'a CoopTime<C>,
    stop: &'a Cell<bool>,
    most: core::num::NonZeroUsize,
    now_us: u64,
}

#[cfg(not(wz_round))]
impl<'a, C: ClockSource + 'static> GroupTurn<'a, C> {
    /// The turn of a step at `now_us` that reads up to `most` datagrams: on `runtime`'s clock
    /// and the session's epoch `clock`, with the stop of `reads`.
    fn of<K: ?Sized + DynSink, G: SplitGroup>(
        runtime: &'a CoopRuntime<C>,
        clock: &'a CoopTime<C>,
        reads: &'a GroupReads<K, C, G>,
        most: core::num::NonZeroUsize,
        now_us: u64,
    ) -> Self {
        #[cfg(not(feature = "resource-snapshot"))]
        let _ = runtime;
        Self {
            #[cfg(feature = "resource-snapshot")]
            runtime,
            clock,
            stop: &reads.shared.host().stop,
            most,
            now_us,
        }
    }
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> GroupReads<K, C, G> {
    /// Leave the session's `outcome` for the session to read, the session ended.
    fn end_with(&self, outcome: MulticastOutcome) {
        let end = &self.shared.host().end;
        *end.outcome.borrow_mut() = Some(outcome);
        end.finished.set(true);
    }
}

#[cfg(not(wz_round))]
impl<T> GroupPlace<T> {
    /// A place that holds no session yet.
    const fn empty() -> Self {
        Self {
            table: None,
            run: None,
        }
    }

    /// Whether the place holds a session: from a build to the next leave.
    fn holds(&self) -> bool {
        self.run.is_some()
    }

    /// Whether the session's last step read to its bound; `false` while the place holds none.
    fn read_to_bound(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(|run| run.step.read_to_bound())
    }

    /// Let go of the session the place holds, its transport with it, and keep the place and its
    /// member table.
    fn leave(&mut self) {
        self.run = None;
    }
}

#[cfg(not(wz_round))]
impl<G, R: GroupReceive + 'static> GroupPlace<GroupSide<G, R>> {
    /// The receive half of the transport of the session the place holds, which the group's read
    /// slot waits in before a step (`GroupPump::await_input`); `None` while it holds none.
    fn receive(&self) -> Option<&(dyn GroupReceive + 'static)> {
        self.run
            .as_ref()
            .map(|run| &run.transport.rx as &(dyn GroupReceive + 'static))
    }

    /// [`Self::receive`], to wait in.
    fn receive_mut(&mut self) -> Option<&mut (dyn GroupReceive + 'static)> {
        self.run
            .as_mut()
            .map(|run| &mut run.transport.rx as &mut (dyn GroupReceive + 'static))
    }
}

#[cfg(not(wz_round))]
impl<T: GroupTransport> GroupPlace<T> {
    /// Build the session `seed` holds in the place, the one it held let go of first: the
    /// dispatcher comes up where it lies, built at the group's first session and renewed for each
    /// after (a session that still ran is stopped by the renewal), and opens the transport as its link, and its first JOIN is owed at once,
    /// at whatever reading of the clock its first step is made at. A transport that does not open
    /// is reported by the first step.
    fn build(&mut self, seed: GroupSessionSeed<T>) {
        let GroupSessionSeed {
            config,
            mut transport,
            params,
            shared,
            #[cfg(feature = "transport-stats")]
            stats,
            due,
            table,
        } = seed;
        self.table = Some(table);
        // SAFETY: the member table lies in the group's row, which outlives the place.
        let table = unsafe { table.as_ref() };
        // SAFETY: a session is built under the session's lock with no step of the group under way,
        // so no handle of the table and no reader's reference to it is live.
        let mut prepared = unsafe { table.prepare(config) };
        // SAFETY: as above: nothing is handed out while the session is built.
        let dispatcher = unsafe { prepared.exclusive() };
        // The last session's transport goes once its stop was made.
        self.run = None;
        let step = SessionStep::opened(dispatcher, &mut StepLink(&mut transport), due);
        self.run = Some(GroupRun {
            params,
            transport,
            shared,
            #[cfg(feature = "transport-stats")]
            stats,
            step,
            fresh: true,
        });
    }

    /// One step of the session the place holds, its members' chains staged in `reasm`, the
    /// Router of the group's face: a JOIN the face asked is made due, the step taken, and a
    /// session that runs on says when it is next due. `Some(outcome)` once the session ended;
    /// a place that holds none steps nothing and answers [`MulticastOutcome::Stopped`].
    ///
    /// The Router is the face's across the group's joins, and a member's chains are keyed by its
    /// row in the dispatcher, which the next session gives again: a session's first step ends
    /// every chain a session before it left, and a session's end ends its own, which gives their
    /// buffers back to the session's chains at once. Each step bounds a message by the group's
    /// `transport/link/rx/max_message_size`, as a link's receive bounds it at each fragment. What
    /// the step sends of its own leaves through `host` (`SendsHost`), which is told once those
    /// sends are made, before anything the step reads is handed out. The step's reads are handed
    /// to `reader` as a face's receive, which it walks as a face's reads are walked, then the step
    /// is ended with its departures told the sink `reader` hands.
    fn step<C: ClockSource + 'static, const SLOTS: usize, const CAP: usize, S, P, H, D>(
        &mut self,
        turn: GroupTurn<'_, C>,
        host: &mut H,
        reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S, P>,
        reader: &mut D,
    ) -> Option<MulticastOutcome>
    where
        S: ChainStaging<SLOTS, CAP>,
        P: ChainPeers<Peer = PeerKey>,
        H: for<'l> GroupHost<StepLink<'l, T>>,
        D: StepReader + ?Sized,
    {
        let Self { table, run } = self;
        let Some(run) = run.as_mut() else {
            return Some(MulticastOutcome::Stopped);
        };
        // SAFETY: the member table lies in the group's row, which outlives the place; the step is
        // made under the session's lock, which every reader of the table reads it under, and
        // changes the table only between two hand-outs (`TableRef::exclusive`).
        let Some(mut dispatcher) = (*table).and_then(|table| unsafe { table.as_ref().handle() })
        else {
            return Some(MulticastOutcome::Stopped);
        };
        if core::mem::take(&mut run.fresh) {
            reasm.abort_every();
        }
        reasm.set_max_message_bytes(run.params.link_rx.max_message_size);
        if run.shared.take_join_ask() {
            run.step.ask_join();
        }

        // The stage's counters are the group's: its sends are counted there by its walk, and what
        // the session receives and beacons is counted there too.
        #[cfg(feature = "transport-stats")]
        let stats = run.stats;
        #[cfg(not(feature = "transport-stats"))]
        let stats = &();
        // The low 32 bits of the microsecond clock: the meter reads spans modulo 2^32.
        #[cfg(feature = "resource-snapshot")]
        let tapped = wz_session_core::multicast_stats::IntervalTap::new(
            stats,
            Some(run.shared.meter()),
            || turn.runtime.clock().now_us() as u32,
        );
        #[cfg(feature = "resource-snapshot")]
        let stats = &tapped;
        let now_ms = turn.clock.ms_at(turn.now_us);
        let input = StepInput {
            params: &run.params,
            now_ms,
            most: turn.most,
            stop: turn.stop.get(),
        };
        let mut link = StepLink(&mut run.transport);
        let mut parts = StepParts {
            table: &mut dispatcher,
            link: &mut link,
            host,
            chains: &mut *reasm,
        };
        let outcome = match run.step.begin(input, &mut parts, stats) {
            Ok(begun) => {
                let mut reads = run.step.reads(begun, turn.most, parts, stats);
                reader.walk(&mut reads, now_ms);
                reader.end(&mut |events| reads.settle(events));
                None
            }
            Err(outcome) => Some(outcome),
        };
        if outcome.is_some() {
            reasm.abort_every();
        }
        outcome
    }
}

/// What a begun step of a group's session hands its reads to (`GroupPlace::step`): the read's
/// hand, which walks them as a face's reads are walked, or nothing, for the stop of
/// `GroupPump::leave`, whose step reads nothing.
#[cfg(not(wz_round))]
pub(super) trait StepReader {
    /// Walk `reads`, the step's reads as a face's receive, at the step's reading `now_ms`.
    fn walk<X: FaceRx>(&mut self, reads: &mut X, now_ms: u64);

    /// Hand `end` the sink the step's end tells the departures it judges.
    fn end(&mut self, end: &mut dyn FnMut(&mut dyn EventSink));
}

/// Walk `reads`, a begun step's reads as a face's receive, at the step's reading `now_ms`, into
/// `hand` by the walk every face's reads are walked by: the step's bookkeeping lies before and
/// after its reads, so they are walked on, not served. The units the walk took.
#[cfg(not(wz_round))]
pub(super) fn walk_reads<X: FaceRx, H: RecordHand>(
    reads: &mut X,
    now_ms: u64,
    hand: &mut H,
) -> usize {
    let mut read = FaceRead::over(reads);
    read.walk(ReadInput::Resume, now_ms, hand);
    read.taken()
}

// A stopped step reads nothing and judges nothing: it is begun alone.
#[cfg(not(wz_round))]
impl StepReader for wz_session_core::driver_loop::Unread {
    fn walk<X: FaceRx>(&mut self, _reads: &mut X, _now_ms: u64) {}

    fn end(&mut self, end: &mut dyn FnMut(&mut dyn EventSink)) {
        end(self);
    }
}

/// What a group's read notes each event of the group's session against before it is handed out,
/// as only a group's events ask: the asks of its members, and its members.
#[cfg(not(wz_round))]
pub(super) struct GroupNotes<'a, K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    reads: &'a GroupReads<K, C, G>,
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static>
    GroupNotes<'_, K, C, G>
{
    /// Note `event` against the group: the JOIN a member's ask owes ahead of its answer.
    pub(super) fn note(&self, event: &IterationEvent<'_, '_>) {
        if owes_join_ahead(event, self.reads.answering.told) {
            self.reads.replies.join_ahead(&self.reads.shared);
        }
        self.reads.shared.host().note_members(event);
    }

    /// How the group answers a member's Interest, and the sink it answers through: what the
    /// record's hand answers one with (`Dispatch::answer_member`).
    pub(super) fn answering(&self) -> (Answering, GroupReplies<K, C, G>) {
        (
            self.reads.answering,
            MulticastReplySink::new(self.reads.replies),
        )
    }

    /// Whether the group owes a JOIN or a reply its session queued while another holder had its
    /// row's send place, read with no lock.
    pub(super) fn owes_replies(&self) -> bool {
        self.reads.replies.slot.replies().owes()
    }

    /// Lend `f` the group's send part, waiting for whatever holds its row's send place now:
    /// whether it was lent, which it is not before the group's first join was seated.
    pub(super) fn hold_row(&self, f: &mut dyn FnMut(&GroupTx<K, C, G>)) -> bool {
        self.reads
            .replies
            .slot
            .row_place()
            .is_some_and(|row| row.hold_tx(f))
    }

    /// Send what the group's session queued through `tx`, the group's send part as a hold of its
    /// row's send place lends it, in the order it was queued: a JOIN a member's ask owed first.
    /// Under the session's lock, which every queue is made under.
    pub(super) fn drain_into(&self, tx: &GroupTx<K, C, G>) {
        self.reads
            .replies
            .slot
            .replies()
            .drain(&mut || tx.join_ahead(&self.reads.shared), &mut |message| {
                tx.admit(message)
            });
    }
}

/// What a group's pump lends for one step ([`GroupPump::lend`]), each part apart: the step, and
/// what the read's sink holds while the step runs, the notes its events are noted against and the
/// records they are handed out with.
#[cfg(not(wz_round))]
pub(super) struct GroupLent<'a, K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup> {
    pub(super) step: GroupStep<'a, K, C, G>,
    pub(super) notes: GroupNotes<'a, K, C, G>,
    pub(super) records: &'a mut GroupRecords<K, C, G>,
}

/// One step of a group's session, lent apart from what its read hands the step's records out
/// with ([`GroupPump::lend`]), so the read's sink holds those while the step runs.
#[cfg(not(wz_round))]
pub(super) struct GroupStep<'a, K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup> {
    runtime: &'a CoopRuntime<C>,
    clock: &'a CoopTime<C>,
    place: &'a mut GroupPlace<SessionLink<G>>,
    reads: &'a GroupReads<K, C, G>,
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static>
    GroupStep<'_, K, C, G>
{
    /// One step of the group's session at the read's reading `now_us` of the session's clock,
    /// reading up to `most` of the group's datagrams, walked by `reader` as a face's reads are
    /// walked (`StepReader`), so each datagram's records are handed out before the next is
    /// received. The
    /// group's mark of input (`GroupFace::took_input`) is left where the reads ended on `most`,
    /// the socket then maybe holding more, and cleared where they ended on a receive that found
    /// none. Whether the session ended at this step, its end left for the session to read. The
    /// members' chains are staged in `reasm`, the Router of the group's face. The step's own sends
    /// leave through `held`, the hold of the group's row's send place the read took for them,
    /// let go of once they are made; with none, through a try of that place.
    pub(super) fn run<H: HeldRow<K, C, G>, D: StepReader + ?Sized>(
        self,
        reader: &mut D,
        reasm: &mut SessionReassembly,
        most: core::num::NonZeroUsize,
        now_us: u64,
        held: Option<H>,
    ) -> bool {
        let Self {
            runtime,
            clock,
            place,
            reads,
        } = self;
        let mut host = SendsHost(RowSends {
            held,
            row: reads.replies.slot.row_place(),
            shared: &reads.shared,
        });
        let outcome = place.step(
            GroupTurn::of(runtime, clock, reads, most, now_us),
            &mut host,
            reasm,
            reader,
        );
        let Some(outcome) = outcome else {
            reads.shared.host().took.set(place.read_to_bound());
            return false;
        };
        reads.end_with(outcome);
        true
    }
}

/// The read slot of a group (`docs/c-abi-architecture.md` 8.8): the group's session, in the
/// place its read steps it, and what that read notes each event against before it is handed out.
/// It lies apart from the group's face, which the session's state holds, so that the read steps
/// it with the session let go of while each record it read is handed out, and takes the session's
/// lock for each record it dispatches. Its values are one thread's, shared with the group's face:
/// where other threads reach the session (`threads`) the rest of a step is made under the
/// session's lock (`CoopEngine::group_step`), and so is its making and its leave; its receive
/// half alone, which no face shares, is waited in with that lock let go of.
/// It lies in the row of the group's place in the read slots' table, held by the holder of that
/// row's slot, and never moves: the holder builds it there from the seat the group's first join
/// owed the row, a session that ended is let go of with the place kept (`Self::let_go`), and each
/// join again builds its session in the same place (`Self::rejoin`). The place lies in the group's
/// row of the session's table of groups; the slot holds handles.
#[cfg(not(wz_round))]
pub(super) struct GroupPump<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup> {
    /// What the row holds for the group's life, whatever join it is at.
    row: GroupRowPart<K, C, G>,
    /// What the join the row is at gave it, from the join's seat.
    join: GroupJoinPart<K, C, G>,
}

/// The part of a group's session its row of the read slots holds for the group's life, whatever
/// join the group is at: the runtime and the session's clock, the row's due word, the place of the
/// session and the row of the session's table of groups that place lies in. Made from what the row
/// and the group's row of the table of groups are, with no join's seat (`group-face.md` 5.3).
#[cfg(not(wz_round))]
pub(super) struct GroupRowPart<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup> {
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
    slot: SlotRef<K, C, G>,
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup> GroupRowPart<K, C, G> {
    /// The row part of the group whose row of the session's table of groups is `slot`, its
    /// session's due held in `row_due`, the word of the group's row of the read slots, on
    /// `runtime` and the session's `clock`.
    pub(super) fn new(
        runtime: CoopRuntime<C>,
        clock: CoopTime<C>,
        row_due: core::ptr::NonNull<LinkWord>,
        slot: SlotRef<K, C, G>,
    ) -> Self {
        Self {
            runtime,
            clock,
            row_due,
            place: slot.place(),
            slot,
        }
    }
}

/// The part of a group's session one join gives its row, from the join's seat: what the read
/// notes each event against, and what each record is handed out with (the group's face, the sink
/// of its replies, and the generation a member's query is answered under).
#[cfg(not(wz_round))]
struct GroupJoinPart<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup> {
    reads: GroupReads<K, C, G>,
    records: GroupRecords<K, C, G>,
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupPump<K, C, G> {
    /// The read slot of the group's first join, `seat`, over the group's `row` part: the join's
    /// session built in the row's place, the one place the group's joins take, its due held in the
    /// row's due word. The seat's row of the table of groups is the row part's own.
    pub(super) fn new(row: GroupRowPart<K, C, G>, seat: GroupSeat<K, C, G>) -> Self {
        let GroupSeat {
            mut seed,
            reads,
            records,
            slot: _,
        } = seat;
        seed.due = Some(Self::due_lend(row.row_due));
        let mut pump = Self {
            row,
            join: GroupJoinPart { reads, records },
        };
        pump.place_mut().build(seed);
        pump.lend_to_face();
        pump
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
        if let Some(cells) = self.row.slot.row().cells() {
            cells.host().row_due.set(Some(RowDue {
                word: self.row.row_due,
                epoch_us: self.row.clock.us_at_ms(0),
            }));
        }
    }

    /// Take the group's next join, `seat`, into the slot: its session built in the place the
    /// last one lay in, that one let go of first if the slot still holds it.
    pub(super) fn rejoin(&mut self, seat: GroupSeat<K, C, G>) {
        let GroupSeat {
            mut seed,
            reads,
            records,
            slot: _,
        } = seat;
        seed.due = Some(Self::due_lend(self.row.row_due));
        self.place_mut().build(seed);
        self.withdraw_from_face();
        self.join = GroupJoinPart { reads, records };
        self.lend_to_face();
    }

    /// Whether the group's receive half waits in its receive (`Self::await_input`).
    pub(super) fn awaits_input(&self) -> bool {
        self.place().receive().is_some_and(|rx| rx.awaits_input())
    }

    /// Wait in the group's receive, for at most `timeout_us` of the session's clock past its
    /// reading `since_us`, for a member's datagram, kept for the step that follows to read first;
    /// what the group's own sender sent is dropped inside the wait (`GroupReceive::await_input`).
    /// Whether one was kept.
    pub(super) fn await_input(&mut self, timeout_us: u64, since_us: u64) -> bool {
        let runtime = &self.row.runtime;
        // SAFETY: as `Self::place_mut`.
        let Some(rx) = unsafe { self.row.place.as_mut() }.receive_mut() else {
            return false;
        };
        rx.await_input(timeout_us, since_us, &mut || runtime.clock().now_us())
    }

    /// Name the group's input to a wait over the session's links again, after a read waited in
    /// the group's receive (`GroupReceive::rest_input_wait`).
    pub(super) fn rest_input_wait(&mut self) {
        // SAFETY: as `Self::place_mut`.
        if let Some(rx) = unsafe { self.row.place.as_mut() }.receive_mut() {
            rx.rest_input_wait();
        }
    }

    /// Whether the last step read as many datagrams as it was bound to.
    pub(super) fn read_to_bound(&self) -> bool {
        self.place().read_to_bound()
    }

    /// Whether the slot holds a session a read steps: from a join to the session's end.
    pub(super) fn holds_session(&self) -> bool {
        self.place().holds()
    }

    /// Whether a step at the reading `now_us` of the session's clock sends the session's beacon,
    /// its first one or one an interval after the last: the step whose own sends the read holds
    /// the group's row's send place for (`CoopEngine::step_group`). A due a member's JOIN re-armed
    /// owes no send, so the read waits behind no holder of the place for each beacon of a member.
    /// Read off the session the slot alone reaches.
    pub(super) fn owes_sends(&self, now_us: u64) -> bool {
        let now_ms = self.row.clock.ms_at(now_us);
        self.place()
            .run
            .as_ref()
            .is_some_and(|run| run.step.owes_beacon(now_ms, run.params.join_interval_ms))
    }

    /// Let go of the session, which ended: its transport goes now, so the group's next join finds
    /// what it held of the stack's free, and the place stays for that join. The receive half goes
    /// with it: it holds the transport's socket and receive buffer (or, for a transport whose
    /// halves are one, the transport itself), which the next join claims again.
    pub(super) fn let_go(&mut self) {
        self.place_mut().leave();
        self.take_due_back();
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
    /// sends the replies the session queued through once a step is made (`CoopEngine::group_step`).
    pub(super) fn notes(&self) -> GroupNotes<'_, K, C, G> {
        GroupNotes {
            reads: &self.join.reads,
        }
    }

    /// The step of the group's session, the notes its events are noted against, and the records
    /// they are handed out with, lent apart for one step: the read's sink holds the notes and the
    /// records while the step runs (`CoopEngine::step_group`).
    pub(super) fn lend(&mut self) -> GroupLent<'_, K, C, G> {
        let Self {
            row:
                GroupRowPart {
                    runtime,
                    clock,
                    place,
                    ..
                },
            join: GroupJoinPart { reads, records },
        } = self;
        let reads = &*reads;
        GroupLent {
            step: GroupStep {
                runtime,
                clock,
                // SAFETY: as `Self::place_mut`, the place's field borrowed alone for the lend.
                place: unsafe { place.as_mut() },
                reads,
            },
            notes: GroupNotes { reads },
            records,
        }
    }

    /// End the group's session: its stop asked, and its last step taken, which tells the group it
    /// leaves and ends its members' chains in `reasm`, the Router of the group's face. A stopped
    /// session's step sends its Close and reads nothing, so it is handed no sink of records. A
    /// slot whose session ended already has nothing to tell. The stop's own sends (a batch
    /// window's open frames, then the Close) leave through `held`, the hold of the group's row's
    /// send place its caller took before the session's lock; with none, the place holds no
    /// group's send part, and a try of it finds none either.
    pub(super) fn leave<H: HeldRow<K, C, G>>(
        mut self,
        reasm: &mut SessionReassembly,
        held: Option<H>,
    ) {
        if !self.holds_session() {
            return;
        }
        self.join.reads.shared.host().stop.set(true);
        let now_us = self.now_us();
        let turn = GroupTurn::of(
            &self.row.runtime,
            &self.row.clock,
            &self.join.reads,
            core::num::NonZeroUsize::MIN,
            now_us,
        );
        let mut host = SendsHost(RowSends {
            held,
            row: self.join.reads.replies.slot.row_place(),
            shared: &self.join.reads.shared,
        });
        // A stopped step reads nothing: its sink adds no record walk to the sink table's.
        // SAFETY: as `Self::place_mut`; the turn borrows the slot's other fields alone.
        let place = unsafe { self.row.place.as_mut() };
        if let Some(outcome) = place.step(
            turn,
            &mut host,
            reasm,
            &mut wz_session_core::driver_loop::Unread,
        ) {
            self.join.reads.end_with(outcome);
        }
        self.take_due_back();
    }
}

// Under the struct's own bounds, which its drop is held to: the withdrawal reads only the join's
// cells, and the place's leave lets its session go, neither naming the transport's own calls.
#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup> GroupPump<K, C, G> {
    /// Withdraw from the group's current join what `Self::lend_to_face` lent it.
    fn withdraw_from_face(&self) {
        if let Some(cells) = self.row.slot.row().cells() {
            cells.host().row_due.set(None);
        }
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

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup> Drop for GroupPump<K, C, G> {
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
#[cfg(not(wz_round))]
#[derive(Clone, Copy)]
struct RowDue {
    word: core::ptr::NonNull<LinkWord>,
    epoch_us: u64,
}

#[cfg(not(wz_round))]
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
impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupRecord
    for GroupFace<K, C, G>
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

    fn due_us(&self) -> Option<u64> {
        GroupFace::due_us(self)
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

    #[cfg(feature = "queryable")]
    fn answer_sink(&self, generation: u64) -> Option<&dyn ResponseSink> {
        self.answers_as(generation)
            .then_some(self.replies() as &dyn ResponseSink)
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

/// The send place of a group's row in the face table, as the group's replies reach it
/// (`RowReplies`) where the read steps each group's session itself: the group's send part lent by
/// a try of the place, or with the place waited for.
#[cfg(not(wz_round))]
pub(super) trait GroupRowPlace<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    /// Lend `f` the group's send part by a try of the row's place: whether it was lent, which it
    /// is not while another holder has the place or the place holds no group's.
    fn try_tx(&self, f: &mut dyn FnMut(&GroupTx<K, C, G>)) -> bool;

    /// Lend `f` the group's send part, waiting for whatever holds the row's place now: whether it
    /// was lent, which it is not while the place holds no group's.
    fn hold_tx(&self, f: &mut dyn FnMut(&GroupTx<K, C, G>)) -> bool;
}

/// What a group's session's replies are sent through where the read steps it itself: tried
/// through the group's row's send place, and queued in the group's share of the replies
/// ([`ReplySlots`]) while another holder has that place, or while a reply queued before waits,
/// so the replies leave in the order they were made. The read's turn sends what is queued once it
/// holds the place (`GroupNotes::drain_into`).
#[cfg(not(wz_round))]
pub(super) struct RowReplies<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> {
    slot: SlotRef<K, C, G>,
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> Clone for RowReplies<K, C, G> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource, G: SplitGroup> Copy for RowReplies<K, C, G> {}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> RowReplies<K, C, G> {
    /// Lend `f` the group's send part by a try of its row's send place, unless a reply queued
    /// before still waits: whether it was lent.
    fn try_tx(&self, f: &mut dyn FnMut(&GroupTx<K, C, G>)) -> bool {
        self.slot.replies().queued() == 0 && self.slot.row_place().is_some_and(|row| row.try_tx(f))
    }

    /// Send `message`, a reply its caller encoded where it lies, through the row's send place, or
    /// queue it behind the replies that wait. Out of line: every reply kind and every method of the
    /// sink reaches this one body, so a reply is encoded once, at its caller, whichever way it
    /// leaves.
    #[inline(never)]
    fn admit(&self, message: &OutboundMessage<'_>) {
        if !self.try_tx(&mut |tx| tx.stage.admit_reply(message)) {
            let _ = self.slot.replies().keep(message);
        }
    }
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> MulticastReplyEnqueue
    for RowReplies<K, C, G>
{
    fn enqueue(&self, send: OwnedSend) {
        let _ = with_send(&send, |message| self.admit(&message));
    }

    // Out of line: one body encodes every kind of reply, smaller than the encode of each kind
    // inlined at each of the sink's callers.
    #[inline(never)]
    fn enqueue_reply(&self, reply: MulticastReply<'_>) {
        let _ = reply.encoded(|message| self.admit(message));
    }
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> RowReplies<K, C, G> {
    /// Send the group a JOIN ahead of the answers to come, through a try of its row's send place,
    /// or owed ahead of the queued answers where another holder has it.
    fn join_ahead(&self, shared: &JoinShared) {
        if !self.try_tx(&mut |tx| tx.stage.join_ahead(shared)) {
            self.slot.replies().owe_join();
        }
    }
}

/// A group as a member's Interest is answered on it (`replay::answer_member`): its row of the
/// session's list of groups, which a declaration's links are tested against, and what the session
/// tells it of its declarations, whose dialect the answer is in.
#[derive(Clone, Copy)]
pub(super) struct Answering {
    pub(super) row: usize,
    pub(super) told: GroupDeclarations,
}

/// Whether `event` is a member's Interest in what is declared now that the group answers
/// (`GroupDeclarations::answers_interests`): the group sends a JOIN ahead of the answer, as
/// zenoh-pico pushes one (`asks_for_declarations`). Every answer is sent at once, so the JOIN goes
/// ahead of it now: a member that asks as it joins has not admitted this session yet, and drops a
/// frame of no member it admitted.
fn owes_join_ahead(event: &IterationEvent<'_, '_>, told: GroupDeclarations) -> bool {
    told.answers_interests() && asks_for_declarations(event)
}

/// Ask the group by `interest_id` for its members' declarations of `kinds` on `key`: the ones
/// that stand now when `current`, the ones to come when `future`. Best effort: an Interest the
/// codec cannot write is asked nowhere.
fn ask<P: GroupPush + ?Sized>(
    push: &P,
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

/// A write filter's ask of each group's members' declarations, as its declaration makes it: the
/// id the filter spent, what it counts, its key and how the session's peers were told that key.
/// Its row keeps no part of it, so only the declaration tells it ([`Delta::Filter`]).
#[derive(Clone, Copy)]
pub(super) struct FilterAsk<'a> {
    pub(super) id: u64,
    pub(super) plane: FilterPlane,
    pub(super) keyexpr: &'a str,
    pub(super) wire: &'a WireKey,
}

/// The ABI's form of a key the session's tables name `form` on the wire, for a group asked again
/// for the declarations on a write filter's key (`Core::ask_filters_of`): the declaration's id
/// and the rest of the key by its length, read against the key handed beside it
/// ([`WireKey::names_in`]), so the tables stay the one place the form lies and nothing of the key
/// is copied.
// Out of line: each entity a group is told of inlined the cut of its key's tail.
#[inline(never)]
pub(super) fn wire_key_of(form: WireForm<'_>) -> WireKey {
    WireKey::aliased_tail(form.mapping, form.suffix.len())
}

/// What an Interest the session asked the groups asked for, which says whether a group's
/// declarations asked it there (`GroupDeclarations::asks_for_filters`, `asks_for_liveliness`),
/// and so whether the group is owed its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Asked {
    /// A write filter's ask of the members' declarations.
    Filter,
    /// A liveliness subscriber's ask of the members' tokens.
    Liveliness,
}

impl Asked {
    /// Whether a group whose declarations are `told` was asked it.
    fn asked_on(self, told: GroupDeclarations) -> bool {
        match self {
            Self::Filter => told.asks_for_filters(),
            Self::Liveliness => told.asks_for_liveliness(),
        }
    }
}

/// What a group is told of an entity retracted, read off the facts its row handed as it went
/// ([`Retracting`]), so it is told after the row and the declarations it held went: the traffic
/// it took, its key whole and the form the peers were told that key by, which the row's
/// declaration may have gone with. Its kind is the retraction's own (`Delta::EntityGone`).
#[derive(Clone, Copy)]
pub(super) struct Gone<'t> {
    pub(super) origin: Locality,
    pub(super) key: &'t str,
    pub(super) wire: WireForm<'t>,
}

impl<'t> Gone<'t> {
    /// What a group is told of the entity `facts` hands.
    pub(super) fn of<K: KeyBacking>(facts: &'t Retracting<K>) -> Self {
        Self {
            origin: facts.origin(),
            key: facts.key(),
            wire: facts.wire_form(),
        }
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
}

/// The dispatch of a group whose session answers queries outside its lock: the registry's, with
/// the `ResponseFinal`s it owes held for the queries a callback is still to answer, as a link's
/// is, and what it staged queued on the group. A member's query is held under the group's own
/// `generation`, so the answer it is owed is the group's and no link's. A member's Interest is
/// answered on the group as `answering` says and handed to no plane (`Dispatch::answer_member`).
#[cfg(all(wz_round, feature = "queryable"))]
pub(super) fn dispatch<
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: GroupTransport + 'static,
    Rec: 'static,
>(
    registry: super::RegistryLend<Rec>,
    face: HeldFace,
    answering: Answering,
    plane: PlacedRef<super::query::QueryPlane>,
    generation: u64,
) -> impl FnMut(IterationEvent<'_, '_>, &GroupReplies<K, C, G>) + 'static {
    use wz_session_core::response_sink::ResponseSink;
    move |event, replies| {
        let dispatched = registry.with(|lent| {
            let mut hand = lent.parts();
            plane.set_arriving(generation);
            // A member's record is handed by its kind, an event that is no record to the planes; a
            // query arrives at its row of the plane, which keeps what it owes of its Final.
            match event {
                IterationEvent::InPlace(record) if record.kind() == RecordKind::Interest => {
                    hand.answer_member(face, &record, answering, replies);
                }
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
            // The Finals the dispatch owes leave after the answers it staged.
            hand.drain_interest_answers(face, replies);
            plane.end_arrivals(generation, |rid, qos| replies.send_response_final(rid, qos));
        });
        debug_assert!(dispatched.is_some(), "{}", super::UNLENT);
    }
}

/// The dispatch of a group whose session has no queryable: the registry's, with everything it
/// staged queued on the group at once. A member's Interest is answered on the group as
/// `answering` says and handed to no plane (`Dispatch::answer_member`).
#[cfg(all(wz_round, not(feature = "queryable")))]
pub(super) fn dispatch<
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: GroupTransport + 'static,
    Rec: 'static,
>(
    registry: super::RegistryLend<Rec>,
    face: HeldFace,
    answering: Answering,
) -> impl FnMut(IterationEvent<'_, '_>, &GroupReplies<K, C, G>) + 'static {
    move |event, replies| {
        let dispatched = registry.with(|lent| {
            let mut hand = lent.parts();
            // A member's record is handed by its kind, an event that is no record to the planes;
            // the answers either staged are sent after it.
            match event {
                IterationEvent::InPlace(record) if record.kind() == RecordKind::Interest => {
                    hand.answer_member(face, &record, answering, replies);
                }
                IterationEvent::InPlace(record) => {
                    hand.dispatch_record(face, &record);
                    hand.drain_interest_answers(face, replies);
                }
                event => {
                    hand.dispatch_event(face, event);
                    hand.drain_interest_answers(face, replies);
                }
            }
        });
        debug_assert!(dispatched.is_some(), "{}", super::UNLENT);
    }
}

/// What a read that waits in a group's receive does with the group between two turns of its own
/// ([`read_awaited`]): the group's pump, stepped by the read's engine.
#[cfg(not(wz_round))]
pub(super) trait AwaitedReads {
    /// Wait in the group's receive for at most `timeout_us` past the reading `since_us`
    /// ([`GroupPump::await_input`]): whether a member's datagram was kept.
    fn await_input(&mut self, timeout_us: u64, since_us: u64) -> bool;

    /// A reading of the session's clock.
    fn now_us(&mut self) -> u64;

    /// A step of the group at `now_us`, reading up to `most` datagrams: whether its session
    /// ended.
    fn step(&mut self, most: core::num::NonZeroUsize, now_us: u64) -> bool;

    /// Whether the last step read as many datagrams as it was bound to.
    fn read_to_bound(&self) -> bool;

    /// Whether the read owes the session a turn of its own at `now_us` (its bookkeeping, a
    /// periodic job), which only the read's turn takes.
    fn owed(&mut self, now_us: u64) -> bool;
}

/// The reads of a group that is the one input its read waits on, on a receive half whose receive
/// waits (`GroupFace::awaits`), up to `deadline_us`, the end of the read's wait, from the read's
/// reading `since_us`: each a wait in the group's receive for what is left of the time, then a
/// step that reads the datagram the wait kept, as zenoh-pico's read task handles a datagram a
/// receive (`vendor/zenoh-pico/src/transport/multicast/read.c` @
/// `ret = _z_transport_message_decode(&t_msg, &zbuf);`). The read's own turn and its wait are so
/// paid once a deadline and not once a datagram. The reads end at a wait that kept nothing, which
/// is stepped with `most` as a read with no wait of its own steps, at the session's end, at a step
/// that read nothing, at the deadline, and where the read owes the session a turn, which the read
/// then takes: a datagram that wrote the face's tables, or a job that fell due, waits for no later
/// datagram. Whether the session ended.
#[cfg(not(wz_round))]
pub(super) fn read_awaited(
    reads: &mut impl AwaitedReads,
    most: core::num::NonZeroUsize,
    deadline_us: u64,
    since_us: u64,
) -> bool {
    let mut now_us = since_us;
    loop {
        let kept = reads.await_input(deadline_us.saturating_sub(now_us), now_us);
        now_us = reads.now_us();
        if !kept {
            return reads.step(most, now_us);
        }
        // One datagram a step: the next is waited for in the receive, where a step's own receive
        // would find none and cost a system call that answers nothing, when the reader keeps up.
        if reads.step(core::num::NonZeroUsize::MIN, now_us) {
            return true;
        }
        if !reads.read_to_bound() || now_us >= deadline_us || reads.owed(now_us) {
            return false;
        }
    }
}

/// The longest a read waits in a group's receive with the session's wake left out of its wait
/// ([`awaited_alone`]), in milliseconds: what the wake would have ended at once (a get another
/// thread asks, a stop of the read task, the session's close) is served no later, as zenoh-pico's
/// read task serves it once its socket's default timeout ends a receive
/// (`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(Z_CONFIG_SOCKET_TIMEOUT 100`).
#[cfg(not(wz_round))]
pub(super) const WAKE_LEFT_MOST_MS: u32 = 100;

/// How long a read's wait `on`, bounded at `ms` milliseconds, waits in a group's receive
/// ([`read_awaited`]), or `None` where it is made on its entries: its one link input is a group's
/// whose receive `awaits` it, and nothing lies beside it but the session's wake `wake`, which then
/// leaves the wait, whose bound is then at most [`WAKE_LEFT_MOST_MS`]. A read that waited on both
/// would make two system calls a datagram, the wait and the receive, and turn the whole session
/// after each, where zenoh-pico's read task makes one receive a datagram. `wake` is `None` where
/// the wake must stay (a clock the program moves, whose word only the wake carries) or the
/// session has none.
#[cfg(not(wz_round))]
pub(super) fn awaited_alone(
    on: &mut alloc::vec::Vec<LinkWait>,
    ms: u32,
    wake: Option<LinkWait>,
    awaits: impl Fn(&LinkWait) -> bool,
) -> Option<u32> {
    match on.as_slice() {
        [only] => awaits(only).then_some(ms),
        [only, beside] if wake.is_some_and(|wake| wake == *beside) && awaits(only) => {
            on.truncate(1);
            Some(ms.min(WAKE_LEFT_MOST_MS))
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

    fn cells() -> FaceCells {
        FaceCells {
            took: Cell::new(false),
            stop: Cell::new(false),
            #[cfg(not(wz_round))]
            end: GroupEnd::default(),
            #[cfg(not(wz_round))]
            row_due: Cell::new(None),
            gap_lost: RefCell::new(GapLost::new()),
            asks_again: Cell::new(false),
        }
    }

    fn lost(byte: u8, reason: MulticastPeerLostReason) -> MulticastPeerLost {
        MulticastPeerLost {
            peer: peer(byte),
            reason,
        }
    }

    fn arrived(byte: u8) -> MulticastPeerArrived {
        MulticastPeerArrived {
            peer: peer(byte),
            whatami: wz_session_core::WhatAmI::Peer,
            locator: SocketAddr::from(([10, 0, 0, byte], 7447)),
        }
    }

    /// A member let go of for a gap is kept until it arrives again, once, and an arrival of a
    /// member never kept is none of them. Turned red by an arrival that does not clear its row,
    /// or a member kept twice.
    #[test]
    fn a_member_let_go_for_a_gap_is_kept_until_it_arrives_again() {
        let mut kept = GapLost::new();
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
        let mut kept = GapLost::new();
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

    /// The arrival again of a member let go of for a gap owes the group the asks a join makes;
    /// one let go of any other way, and a member that never left, owe none. Turned red by a
    /// departure of another reason kept (`FaceCells::note_members`), or an arrival again that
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

#[cfg(all(test, not(wz_round)))]
mod reply_slot_tests {
    use super::*;
    use alloc::vec::Vec;

    /// A share of `heads.len()` replies of `stride` bytes over `heads` and `bodies`.
    fn share(heads: &mut [Option<QueuedReply>], bodies: &mut [u8], stride: usize) -> ReplySlots {
        ReplySlots {
            heads: heads.as_mut_ptr(),
            bodies: bodies.as_mut_ptr(),
            count: heads.len(),
            stride,
            first: Cell::new(0),
            queued: AtomicUsize::new(0),
            #[cfg(any(feature = "transport-stats", test))]
            dropped: Cell::new(0),
            join_owed: core::sync::atomic::AtomicBool::new(false),
        }
    }

    /// The bytes the Final of the Interest `id` is written as, as a sender writes it.
    fn final_bytes(id: u64) -> Vec<u8> {
        let mut room = [0u8; 64];
        let len = multicast_tx_interest(&interest_final(id), |message| {
            write_body_into(message.body, &mut room)
        })
        .flatten()
        .expect("an Interest's Final is written");
        room[..len].to_vec()
    }

    /// Queue the Final of the Interest `id` in `slots`: whether it was queued.
    fn keep_final(slots: &ReplySlots, id: u64) -> bool {
        multicast_tx_interest(&interest_final(id), |message| slots.keep(message)).unwrap_or(false)
    }

    /// The bytes of each message `slots` hands its drain, in order.
    fn drained(slots: &ReplySlots) -> Vec<Vec<u8>> {
        let mut sent = Vec::new();
        slots.drain(&mut || {}, &mut |message| {
            let mut room = [0u8; 64];
            let len = write_body_into(message.body, &mut room).expect("a kept body is written");
            sent.push(room[..len].to_vec());
        });
        sent
    }

    /// Replies queued while their group's row's send place is held by another holder leave once,
    /// in the order they were queued, at the drain the read's turn makes once that holder lets go,
    /// none of them dropped; a drain after it sends nothing. Turned red by a drain that sends a
    /// reply twice or out of its order, or a queue that drops a reply it has room for
    /// (`ReplySlots::keep`, `ReplySlots::drain`).
    #[test]
    fn replies_queued_while_the_place_is_held_leave_once_in_order_after_it_is_let_go() {
        let mut heads = [None; 4];
        let mut bodies = [0u8; 4 * 64];
        let slots = share(&mut heads, &mut bodies, 64);
        assert!(keep_final(&slots, 1));
        assert!(keep_final(&slots, 2));
        assert!(slots.owes());
        assert_eq!(drained(&slots), [final_bytes(1), final_bytes(2)]);
        assert_eq!(slots.dropped(), 0, "no reply was dropped");
        assert!(!slots.owes());
        assert!(drained(&slots).is_empty(), "a drain after it sends nothing");
        // The slots are reused round their ring.
        for id in 3..=6 {
            assert!(keep_final(&slots, id));
        }
        assert_eq!(
            drained(&slots),
            (3..=6).map(final_bytes).collect::<Vec<_>>()
        );
    }

    /// A reply past the group's share of the slots is dropped and counted once, and the ones
    /// before it still leave. Turned red by a queue that grows past its share, or counts a drop
    /// twice or not at all (`ReplySlots::keep`).
    #[test]
    fn a_reply_past_the_slots_is_dropped_and_counted_once() {
        let mut heads = [None; 2];
        let mut bodies = [0u8; 2 * 64];
        let slots = share(&mut heads, &mut bodies, 64);
        assert!(keep_final(&slots, 1));
        assert!(keep_final(&slots, 2));
        assert!(!keep_final(&slots, 3), "the third finds no slot");
        assert_eq!(slots.dropped(), 1);
        assert_eq!(drained(&slots), [final_bytes(1), final_bytes(2)]);
        assert_eq!(slots.dropped(), 1, "counted once");
    }

    /// A JOIN a member's ask owed while the place was held leaves ahead of the replies queued with
    /// it. Turned red by a drain that sends the replies first, or forgets the JOIN
    /// (`ReplySlots::drain`).
    #[test]
    fn a_join_owed_leaves_ahead_of_the_queued_replies() {
        let mut heads = [None; 2];
        let mut bodies = [0u8; 2 * 64];
        let slots = share(&mut heads, &mut bodies, 64);
        slots.owe_join();
        assert!(slots.owes(), "a JOIN alone is owed");
        assert!(keep_final(&slots, 1));
        let order = RefCell::new(Vec::new());
        slots.drain(&mut || order.borrow_mut().push("join"), &mut |_| {
            order.borrow_mut().push("reply")
        });
        assert_eq!(*order.borrow(), ["join", "reply"]);
        assert!(!slots.owes());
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
}

#[cfg(all(test, not(wz_round)))]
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

    /// A group whose waits keep what `kept` says in turn, whose clock reads `clock` in turn, whose
    /// read is owed a turn from the reading `owed_at` on, and whose steps end the session or read
    /// to their bound as `ends` and `reads` say; each wait and step is noted with what it was asked.
    struct Script {
        kept: alloc::vec::Vec<bool>,
        clock: alloc::vec::Vec<u64>,
        owed_at: u64,
        ends: bool,
        reads: bool,
        waits: alloc::vec::Vec<(u64, u64)>,
        steps: alloc::vec::Vec<(usize, u64)>,
    }

    impl Script {
        fn new(kept: &[bool], clock: &[u64]) -> Self {
            Self {
                kept: kept.to_vec(),
                clock: clock.to_vec(),
                owed_at: u64::MAX,
                ends: false,
                reads: true,
                waits: alloc::vec::Vec::new(),
                steps: alloc::vec::Vec::new(),
            }
        }
    }

    impl AwaitedReads for Script {
        fn await_input(&mut self, timeout_us: u64, since_us: u64) -> bool {
            self.waits.push((timeout_us, since_us));
            !self.kept.is_empty() && self.kept.remove(0)
        }

        fn now_us(&mut self) -> u64 {
            if self.clock.is_empty() {
                u64::MAX
            } else {
                self.clock.remove(0)
            }
        }

        fn step(&mut self, most: core::num::NonZeroUsize, now_us: u64) -> bool {
            self.steps.push((most.get(), now_us));
            self.ends
        }

        fn read_to_bound(&self) -> bool {
            self.reads
        }

        fn owed(&mut self, now_us: u64) -> bool {
            now_us >= self.owed_at
        }
    }

    /// The bound of a read's steps in these tests.
    const MOST: core::num::NonZeroUsize = core::num::NonZeroUsize::MIN.saturating_add(7);

    /// A read that waits in a group's receive steps each datagram a wait kept, one a step, at the
    /// reading taken after its wait, and waits again for what is left of its time, measured from
    /// that reading; a wait that keeps nothing is stepped with the read's bound, and ends the
    /// reads. Turned red by reads that return to the read after the first datagram
    /// (`read_awaited` without its loop), which pays the read's turn once a datagram, or by a
    /// wait asked for its whole time again.
    #[test]
    fn a_waiting_read_steps_each_kept_datagram_and_waits_on_for_what_is_left() {
        let mut script = Script::new(&[true, true, true, false], &[10, 20, 30, 40]);
        assert!(!read_awaited(&mut script, MOST, 100, 0));
        assert_eq!(script.waits, [(100, 0), (90, 10), (80, 20), (70, 30)]);
        assert_eq!(script.steps, [(1, 10), (1, 20), (1, 30), (8, 40)]);
    }

    /// The reads end at the deadline, where the read owes the session a turn, at the session's
    /// end, and at a step that read nothing, each after the step of the datagram kept. Turned red
    /// by reads that wait past the read's deadline, that leave a turn owed to a later datagram, or
    /// that wait again on a session that ended or a datagram no step took.
    #[test]
    fn a_waiting_read_ends_at_its_deadline_a_turn_owed_an_end_and_a_step_that_read_none() {
        let mut deadline = Script::new(&[true, true, true], &[50, 100, 150]);
        assert!(!read_awaited(&mut deadline, MOST, 100, 0));
        assert_eq!(
            deadline.steps,
            [(1, 50), (1, 100)],
            "none past the deadline"
        );
        assert_eq!(deadline.waits, [(100, 0), (50, 50)]);

        let mut owed = Script::new(&[true, true, true], &[10, 20, 30]);
        owed.owed_at = 20;
        assert!(!read_awaited(&mut owed, MOST, 100, 0));
        assert_eq!(
            owed.steps,
            [(1, 10), (1, 20)],
            "the turn owed is the read's next"
        );

        let mut ended = Script::new(&[true, true], &[10, 20]);
        ended.ends = true;
        assert!(read_awaited(&mut ended, MOST, 100, 0), "the session ended");
        assert_eq!(ended.steps, [(1, 10)]);

        let mut none = Script::new(&[true, true], &[10, 20]);
        none.reads = false;
        assert!(!read_awaited(&mut none, MOST, 100, 0));
        assert_eq!(
            none.waits,
            [(100, 0)],
            "no wait again for a datagram no step took"
        );
    }
}

#[cfg(all(test, not(wz_round)))]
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
            awaited_alone(&mut alone, 5_000, Some(WAKE), group_awaits),
            Some(5_000),
            "a wait with no wake keeps its whole bound"
        );
        assert_eq!(alone, [GROUP]);
        let mut beside = vec![GROUP, WAKE];
        assert_eq!(
            awaited_alone(&mut beside, 5_000, Some(WAKE), group_awaits),
            Some(WAKE_LEFT_MOST_MS),
            "what the wake ends is served within the bound"
        );
        assert_eq!(beside, [GROUP], "the wake left the wait");
        let mut short = vec![GROUP, WAKE];
        assert_eq!(
            awaited_alone(&mut short, 30, Some(WAKE), group_awaits),
            Some(30)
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
        assert_eq!(awaited_alone(&mut kept, 5_000, None, group_awaits), None);
        assert_eq!(kept, [GROUP, WAKE], "a wake the session must keep");
        let other = LinkWait::input(WaitOn::Socket(9));
        let mut links = vec![other, GROUP, WAKE];
        assert_eq!(
            awaited_alone(&mut links, 5_000, Some(WAKE), group_awaits),
            None
        );
        assert_eq!(links, [other, GROUP, WAKE], "the wait is left as it was");
        let mut not_the_wake = vec![GROUP, other];
        assert_eq!(
            awaited_alone(&mut not_the_wake, 5_000, Some(WAKE), group_awaits),
            None
        );
        assert_eq!(not_the_wake, [GROUP, other]);
        let mut unwaited = vec![GROUP, WAKE];
        assert_eq!(
            awaited_alone(&mut unwaited, 5_000, Some(WAKE), |_| false),
            None
        );
        assert_eq!(unwaited, [GROUP, WAKE], "a receive that does not wait");
        let mut none = vec![];
        assert_eq!(
            awaited_alone(&mut none, 5_000, Some(WAKE), group_awaits),
            None
        );
    }
}

#[cfg(all(test, not(wz_round)))]
mod place_tests {
    use super::*;
    use alloc::rc::Rc;
    use wz_runtime_coop::reassembly_rx::{mcu_reassembly, CoopReassembly, Fragment, IngestOutcome};
    use wz_session_core::extfragment::FragmentMarkers;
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

    impl RecordHand for SinkHand<'_> {}

    impl StepReader for SinkHand<'_> {
        fn walk<X: FaceRx>(&mut self, reads: &mut X, now_ms: u64) {
            walk_reads(reads, now_ms, self);
        }

        fn end(&mut self, end: &mut dyn FnMut(&mut dyn EventSink)) {
            end(&mut *self.0);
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

        fn write_join<R: MulticastStatsRecorder + ?Sized>(
            &mut self,
            link: &mut L,
            params: &MulticastParams,
            stats: &R,
        ) {
            let conduits = MulticastTxConduits::new(mask_from_res(params.seq_num_res));
            let mut beacon = [0u8; JOIN_MAX_BYTES];
            if let Some(join) = encode_join_into_slice(params, &conduits, &mut beacon)
                .ok()
                .and_then(|len| beacon.get(..len))
            {
                link.send_to_group(join);
                stats.datagram_sent(join.len(), 1);
            }
        }
    }

    /// The counters of a group's transmit state, left to the heap for as long as the tests run, as
    /// a session's row holds them.
    #[cfg(feature = "transport-stats")]
    fn idle_stats() -> &'static wz_session_core::stats::TransportStats {
        alloc::boxed::Box::leak(alloc::boxed::Box::default())
    }

    /// What a group's transmit state counts is in words of the session's lock kind: where threads
    /// share the session, one thread counts a drop and another reads it with no hold of the
    /// group's send path. Turned red by counts kept in cells (`GroupTxCounts`), which no other
    /// thread may read.
    #[cfg(all(feature = "std", feature = "threads"))]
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
    fn join_cells() -> GroupShared<'static, ()> {
        GroupShared::of(alloc::boxed::Box::leak(alloc::boxed::Box::new(
            JoinCells::new(()),
        )))
    }

    /// A join's session over `wire`, sharing the cells `shared` with its face.
    fn seed(
        wire: &Rc<RefCell<Wire>>,
        shared: &GroupShared<'static, ()>,
    ) -> GroupSessionSeed<Socket> {
        GroupSessionSeed {
            config: MulticastConfig::new(5_000),
            transport: Socket(Rc::clone(wire)),
            params: params(),
            shared: shared.unnamed(),
            #[cfg(feature = "transport-stats")]
            stats: idle_stats(),
            due: None,
            table: core::ptr::NonNull::from(member_place()),
        }
    }

    /// A place of a group's member table that holds none yet, left to the heap for as long as the
    /// tests run, as a row of the session's table of groups holds one.
    fn member_place() -> &'static MemberPlace {
        MemberPlace::init_in(alloc::boxed::Box::leak(
            alloc::boxed::Box::<MemberPlace>::new_uninit(),
        ))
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
        member.build(GroupSessionSeed {
            params: member_params,
            ..seed(&member_wire, &member_shared)
        });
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
        group.build(GroupSessionSeed {
            table: core::ptr::NonNull::from(members),
            ..seed(&wire, &shared)
        });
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
        place.build(GroupSessionSeed {
            config: plain.config,
            transport: GroupSide::new(link, Waits),
            params: plain.params,
            shared: plain.shared,
            #[cfg(feature = "transport-stats")]
            stats: plain.stats,
            due: None,
            table: plain.table,
        });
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
        place.build(GroupSessionSeed {
            table: core::ptr::NonNull::from(members),
            ..seed(&wire, &shared)
        });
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
        group.build(GroupSessionSeed {
            table: core::ptr::NonNull::from(members),
            ..seed(&wire, &shared)
        });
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
        place.run.as_ref().and_then(|run| run.step.held_due_ms())
    }

    /// A session's due lies in the word its row lends it: the lend has it read at once, and the
    /// first step holds the next beacon there, which the row's wait reads. The CONTROL is a session
    /// built with no lend, which leaves the row's word holding no due. Turned red by a session
    /// that keeps its due in a word of its own whatever its row lends (`GroupPlace::build`).
    #[test]
    fn a_sessions_due_lies_in_the_word_its_row_lends() {
        use wz_session_core::due_word::{wait_due_ms, NO_DUE};
        use wz_session_core::runtime_cell::WordCell;
        let row = <LinkWord as WordCell>::new(NO_DUE);
        let shell = Shell::new();
        let first = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = GroupPlace::empty();
        place.build(seed(&first, &shared));
        assert!(shell.step(&mut place).is_none());
        assert_eq!(
            wait_due_ms(&row),
            NO_DUE,
            "CONTROL: no lend leaves the row's word"
        );

        let second = Rc::new(RefCell::new(Wire::default()));
        let again = join_cells();
        place.build(GroupSessionSeed {
            // SAFETY: `row` outlives the place, and only the session it is lent to writes it.
            due: Some(unsafe { DueLend::new(core::ptr::NonNull::from(&row), None) }),
            ..seed(&second, &again)
        });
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

    /// What a step reads beside the place: the read's clock, the stop, and the Router of the
    /// group's face the step is lent, a Router of many peers as the face's is.
    struct Shell {
        runtime: CoopRuntime<Frozen>,
        clock: CoopTime<Frozen>,
        stop: Cell<bool>,
        router: RefCell<CoopReassembly>,
        /// The read's reading of the clock each step is made at.
        now_us: Cell<u64>,
    }

    impl Shell {
        fn new() -> Self {
            let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
            let clock = CoopTime::new(&runtime);
            Self {
                runtime,
                clock,
                stop: Cell::new(false),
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
            #[cfg(not(feature = "resource-snapshot"))]
            let _ = &self.runtime;
            place.step(
                GroupTurn {
                    #[cfg(feature = "resource-snapshot")]
                    runtime: &self.runtime,
                    clock: &self.clock,
                    stop: &self.stop,
                    most: core::num::NonZeroUsize::MIN,
                    now_us: self.now_us.get(),
                },
                &mut Beacon,
                &mut *self.router.borrow_mut(),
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
    /// face asks at the next, says after each step when it is next due, and a session built
    /// again in the same place beacons on its own transport while the first's is let go of. The
    /// CONTROL is the step between, which beacons nothing. Turned red by a step that takes no
    /// JOIN ask (`GroupPlace::step`), holds no due, or a build that keeps the last session.
    #[test]
    fn a_session_in_its_place_beacons_at_its_first_step_and_an_asked_join_and_is_built_again_there()
    {
        let shell = Shell::new();
        let first = Rc::new(RefCell::new(Wire::default()));
        let shared = join_cells();
        let mut place = GroupPlace::empty();
        place.build(seed(&first, &shared));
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
        place.build(seed(&second, &again));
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
        place.build(seed(&first, &shared));
        assert!(shell.step(&mut place).is_none());

        place.leave();
        assert!(!place.holds());
        assert_eq!(Rc::strong_count(&first), 1, "the transport was let go of");
        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::Stopped),
            "an empty place steps nothing"
        );

        place.build(seed(&second, &shared));
        assert!(place.holds());
        assert!(shell.step(&mut place).is_none());
        assert_eq!(taken(&second), ["join"], "the next session beacons");
        assert_eq!(taken(&first), ["join"], "the first hears nothing more");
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
        place.build(seed(&wire, &shared));
        assert!(shell.step(&mut place).is_none());
        shell.stop.set(true);
        assert_eq!(shell.step(&mut place), Some(MulticastOutcome::Stopped));
        assert_eq!(taken(&wire), ["join", "close"]);
        assert!(wire.borrow().closed, "the stop released the link");
        shell.stop.set(false);

        let refused = Rc::new(RefCell::new(Wire {
            refuses: true,
            ..Wire::default()
        }));
        place.build(seed(&refused, &shared));
        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::LinkLost(LostCause::OsError(0)))
        );
        assert!(
            taken(&refused).is_empty(),
            "a link not opened is sent nothing"
        );

        let gone = Rc::new(RefCell::new(Wire::default()));
        place.build(seed(&gone, &shared));
        assert!(shell.step(&mut place).is_none());
        gone.borrow_mut().carrier_down = true;
        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::LinkLost(LostCause::OsError(0)))
        );
        assert_eq!(taken(&gone), ["join"], "no Close on a link that went away");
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

        let mut first = seed(&wire, &shared);
        first.params.link_rx.max_message_size = 100;
        place.build(first);
        assert!(shell.step(&mut place).is_none());
        assert_eq!(shell.router.borrow().max_message_bytes(), 100);

        let mut second = seed(&wire, &shared);
        second.params.link_rx.max_message_size = 200;
        place.build(second);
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
        place.build(seed(&wire, &shared));
        assert!(shell.step(&mut place).is_none());
        shell.open_chain(0);
        assert!(shell.step(&mut place).is_none());
        assert_eq!(
            shell.router.borrow().active_chains(),
            1,
            "CONTROL: a session that runs on keeps its member's chain"
        );

        place.build(seed(&wire, &shared));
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
        shell.stop.set(true);
        assert!(shell.step(&mut place).is_some(), "the stopped session ends");
        assert_eq!(
            shell.router.borrow().active_chains(),
            0,
            "the session's end ended its own chain"
        );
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
        place.build(seed(&wire, &shared));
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
        fn wait(&self, _on: &[LinkWait], _timeout_ms: u32) {}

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

    /// A row's driver held, the first half of its join (`GroupTxCore::hold_driver`).
    type RowHeld = wz_session_mcu::group_drive::HeldDriver<
        super::super::LinkRuntime<Frozen, dyn wz_session_core::link::BoxedLinkDriver>,
        GroupDriverHold<dyn wz_session_core::link::BoxedLinkDriver, Noted>,
    >;

    /// The transmit state of a held driver, the second half of its join (`HeldDriver::placed`).
    fn made(held: RowHeld) -> RowCore {
        held.placed(&params(), &SessionLimits::BUILD)
    }

    /// What makes a transmit state over a row's transport, its driver waiting with `pace`.
    fn joined_over(pace: Noted) -> impl FnOnce(FaceLink<Noted>) -> Option<RowHeld> {
        move |link| {
            let gates = wz_runtime_coop::gates::new_gates().expect("the heap has room");
            let hold: HoldGroup<dyn wz_session_core::link::BoxedLinkDriver, Noted> =
                <dyn wz_session_core::link::BoxedLinkDriver as wz_runtime_coop::session_drive::HoldsLink<
                    FaceDriver<Noted>,
                    super::super::LinkCount,
                >>::hold;
            // SAFETY: `place_group`'s pair goes whole to the transmit state, whose typed hold
            // keeps the place's gate and which lets the place go before the hold
            // (`GroupTxCore::placed`).
            unsafe {
                RowCore::hold_driver(
                    link,
                    &params(),
                    move |sender| DriverPace {
                        pace: PlacedRef::of_static(alloc::boxed::Box::leak(
                            alloc::boxed::Box::new(pace),
                        )),
                        room: None,
                        link: sender,
                    },
                    move |driver| {
                        super::place_group::<
                            dyn wz_session_core::link::BoxedLinkDriver,
                            Frozen,
                            Noted,
                        >(hold(driver)?, &gates)
                    },
                )
            }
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
        >;
        // A table whose groups queue no reply: the rows alone are lent.
        #[cfg(not(wz_round))]
        let replies = (0, 0);
        #[cfg(wz_round)]
        let replies = NO_REPLY_SLOTS;
        #[cfg(not(wz_on_use))]
        let mut table = {
            use wz_session_core::bounded::ARENA_ALIGN;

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
                    >,
                >(),
            )
            .expect("within the address space");
            let region: &'static mut [Block] =
                alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
            // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
            // leaked, so nothing else uses it and it outlives every table lent from it.
            let mut arena =
                unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
            Table::lent_in(&mut arena, 2, replies).expect("the arena holds both rows")
        };
        #[cfg(wz_on_use)]
        let mut table = Table::counted(2, replies).expect("the allocator holds both rows");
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

    /// A group's row keeps a join in place until another replaces it: a join whose transmit state
    /// was not made closes its transport and leaves the join before's state and cells, a join
    /// made replaces them, which a handle of the join before then reaches, and the row lets its
    /// transport go before the cells the join's session reads. The driver holds the session's pace
    /// by a handle that counts nothing, so its own drop leaves no mark here. Turned red by a row
    /// that lets its cells go ahead of its transport (`GroupRow`'s drop), lets the join before go
    /// ahead of the transmit state made, or leaves a refused join's transport open
    /// (`GroupRow::place`).
    #[test]
    fn a_groups_row_replaces_a_join_in_place_and_closes_a_refused_joins_transport() {
        let log: Rc<RefCell<alloc::vec::Vec<&'static str>>> = Rc::default();
        let noted = |gone, closed| Noted {
            log: Rc::clone(&log),
            gone,
            closed,
        };
        /// A join's cells, which note their drop.
        struct Cells {
            join: u32,
            gone: &'static str,
            log: Rc<RefCell<alloc::vec::Vec<&'static str>>>,
        }
        impl Drop for Cells {
            fn drop(&mut self) {
                self.log.borrow_mut().push(self.gone);
            }
        }
        let cells = |join, gone| {
            JoinCells::new(Cells {
                join,
                gone,
                log: Rc::clone(&log),
            })
        };
        let row =
            GroupRow::<dyn wz_session_core::link::BoxedLinkDriver, Frozen, Noted, Cells>::vacant();
        // SAFETY: the row lies on this frame past every handle the test makes of it, and no
        // reference made through one is live across a placement.
        let (_, _, first) = unsafe {
            row.place(
                noted("first transport", "first closed"),
                cells(1, "first cells"),
                joined_over(noted("first pace", "")),
                made,
            )
        }
        .expect("the heap takes the driver");
        assert_eq!(first.host().join, 1);
        assert!(log.borrow().is_empty(), "CONTROL: nothing went");

        // SAFETY: as above.
        let refused = unsafe {
            row.place(
                noted("second transport", "second closed"),
                cells(2, "second cells"),
                |_link| None,
                made,
            )
        };
        assert!(refused.is_none());
        assert_eq!(
            *log.borrow(),
            ["first transport", "second closed", "second cells"]
        );
        assert_eq!(first.host().join, 1, "the join before stays");

        // SAFETY: as above.
        let (_, _, third) = unsafe {
            row.place(
                noted("third transport", ""),
                cells(3, "third cells"),
                joined_over(noted("third pace", "")),
                made,
            )
        }
        .expect("the heap takes the driver");
        assert_eq!(
            *log.borrow(),
            [
                "first transport",
                "second closed",
                "second cells",
                "second transport",
                "first cells"
            ]
        );
        assert_eq!(
            (first.host().join, third.host().join),
            (3, 3),
            "a handle of the join before reaches the join that replaced it"
        );
        log.borrow_mut().clear();
        drop(row);
        assert_eq!(*log.borrow(), ["third transport", "third cells"]);
    }

    /// A join refused at its driver's hold makes no transmit state and leaves the state and the
    /// cells of the join before in place, read through that join's handles: the refusal comes
    /// before anything of the join before is let go of. The CONTROL is the join before's state and
    /// cells, read before the refusal. Turned red by a row that lets the state or the cells before
    /// go ahead of the hold, or makes a state for a join whose hold refused it (`GroupRow::place`).
    #[test]
    fn a_refused_join_leaves_the_join_befores_state_in_place() {
        let log: Rc<RefCell<alloc::vec::Vec<&'static str>>> = Rc::default();
        let noted = |gone, closed| Noted {
            log: Rc::clone(&log),
            gone,
            closed,
        };
        let row =
            GroupRow::<dyn wz_session_core::link::BoxedLinkDriver, Frozen, Noted, u32>::vacant();
        // SAFETY: the row lies on this frame past every handle the test makes of it, and no
        // reference made through one is live across a placement.
        let (_, state, cells) = unsafe {
            row.place(
                noted("first transport", ""),
                JoinCells::new(1),
                joined_over(noted("first pace", "")),
                made,
            )
        }
        .expect("the heap takes the driver");
        assert!(!state.announced(), "CONTROL: the state before is read");
        assert_eq!(*cells.host(), 1, "CONTROL: the cells before are read");
        let mut made_any = false;
        // SAFETY: as above.
        let refused = unsafe {
            row.place(
                noted("second transport", "second closed"),
                JoinCells::new(2),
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
        assert_eq!(*cells.host(), 1, "the cells before stay");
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
