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

use alloc::rc::Rc;
use core::cell::{Cell, RefCell};
use core::net::SocketAddr;

use wz_capi_port::group::{GroupDeclarations, GroupJoin};
use wz_capi_port::{FanoutError, FilterId, FilterPlane, WireKey};
#[cfg(wz_round)]
use wz_runtime_coop::executor::SpawnRefusal;
#[cfg(all(feature = "threads", not(wz_round)))]
use wz_runtime_coop::group_transport::ReadyRead;
use wz_runtime_coop::group_transport::{GroupReceive, GroupSend, GroupTransport};
use wz_runtime_coop::link_cells::CellRc;
use wz_runtime_coop::session_drive::{DynSink, LinkWait, LinkWaits, WaitOn};
use wz_runtime_coop::transport::GroupRecord;
use wz_runtime_coop::ClockSource;
#[cfg(not(wz_round))]
use wz_runtime_coop::CoopRuntime;
#[cfg(wz_round)]
use wz_runtime_coop::{CoopLocalJoinHandle, CoopLocalSet};
use wz_session_core::bounded::{BoundedVec, Static};
use wz_session_core::caps;
use wz_session_core::declare_form::{GroupDeclaration, GroupKey, RetractionKey};
use wz_session_core::driver_loop::IterationEvent;
use wz_session_core::interest_build::InterestKinds;
use wz_session_core::lent_control::{interest_exact, interest_final, kexpr_declaration};
use wz_session_core::limits::SessionLimits;
use wz_session_core::link::SessionRuntime;
use wz_session_core::locality::Locality;
use wz_session_core::metadata::PushMetadata;
use wz_session_core::multicast_dispatch::MulticastConfig;
use wz_session_core::multicast_dispatch::MulticastMember;
use wz_session_core::multicast_params::{MulticastOutcome, MulticastParams};
use wz_session_core::multicast_peer_lost::MulticastPeerId;
use wz_session_core::multicast_reply_sink::{
    asks_for_declarations, GroupKeyexprAnswers, MulticastReply, MulticastReplyEnqueue,
    MulticastReplySink,
};
use wz_session_core::multicast_tx::{
    multicast_tx_declaration, multicast_tx_group_announcement, multicast_tx_group_retraction,
    multicast_tx_interest, multicast_tx_publication, GroupDeclare, MulticastTxEncoded,
};
#[cfg(any(wz_round, feature = "connectivity", feature = "queryable"))]
use wz_session_core::placed::PlacedRef;
#[cfg(wz_round)]
use wz_session_core::policy::SessionPolicy;
use wz_session_core::qos::Priority;
#[cfg(feature = "queryable")]
use wz_session_core::response_sink::ResponseSink;
use wz_session_core::sample::SampleKind;
use wz_session_core::session_tables::WireForm;
use wz_session_core::tx_deadline::PushOutcome;
use wz_session_core::wire_id::{EntityId, ExprId};
#[cfg(not(wz_round))]
use {
    super::SessionReassembly,
    core::mem::MaybeUninit,
    wz_runtime_coop::CoopTime,
    wz_session_core::chain_staging::ChainStaging,
    wz_session_core::driver_loop::EventSink,
    wz_session_core::handshake_encode::encode_multicast_close_into_slice,
    wz_session_core::link::LostCause,
    wz_session_core::multicast_dispatch::MulticastDispatcher,
    wz_session_core::multicast_rx::{
        dispatch_multicast_inbound_kept, sweep_multicast_kept, GroupDatagram, GroupResume,
        GroupWalk,
    },
    wz_session_core::multicast_stats::MulticastStatsRecorder,
    wz_session_core::reassembly_dispatch::ReassemblyDispatcher,
    wz_session_mcu::group_drive::{perform_link_duties, GroupTxAnswers},
};

#[cfg(not(wz_round))]
use super::direct::FaceRecords;
#[cfg(wz_round)]
use wz_session_mcu::group_drive::{try_spawn_multicast_session_seeded, MulticastSessionSeed};
use wz_session_mcu::group_drive::{
    GroupDriver, GroupLink, GroupSender, GroupShared, GroupTxPace, GroupTxStage, HeldFrame,
};
#[cfg(feature = "connectivity")]
use {
    super::FacePlane,
    wz_session_core::face::{
        FaceEventKind, FaceLinkRow, FaceSnapshot, GroupEndpoint, GroupMemberLink,
    },
    wz_session_core::face_plane::{Announced, Untold, UntoldChange},
    wz_session_core::multicast_dispatch::RowsHeld,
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
#[cfg(wz_round)]
use crate::round::Round;

/// The rows of each group's member table (`MAX_GROUP_MEMBERS`): a member whose JOIN finds them all
/// held is turned away, as a group whose `max_sessions` is reached turns one away. A table that
/// does not grow, so that what a group holds is what it was given when it was joined; the tokio
/// engine's group face starts from the same count of rows and grows past it, and zenoh-pico states
/// no cap.
pub(super) const GROUP_MEMBERS: usize = caps::MAX_GROUP_MEMBERS;

/// A member as a row of the group's member table holds it. With `connectivity`, a member that went
/// while a change of its row is untold stays in its row, gone, until the change is told.
#[derive(Clone, Copy)]
struct MemberRow {
    member: MulticastMember,
    #[cfg(feature = "connectivity")]
    gone: bool,
    /// The row's arrival and departure the session's watchers of its faces are not told yet,
    /// which keep a gone member's row, and move with the row.
    #[cfg(feature = "connectivity")]
    untold: Untold<MulticastMember>,
}

impl MemberRow {
    fn of(member: MulticastMember) -> Self {
        Self {
            member,
            #[cfg(feature = "connectivity")]
            gone: false,
            #[cfg(feature = "connectivity")]
            untold: Untold::new(),
        }
    }

    /// Whether a gone member's row is owed to no one: the watchers of the faces were told every
    /// change it holds.
    #[cfg(feature = "connectivity")]
    fn is_spent(&self) -> bool {
        self.gone && self.untold.is_empty()
    }

    /// Whether a gone member's row holds a change its watchers are not told yet: a row no member
    /// that comes takes, counted against the group's admission (`RowsHeld`).
    #[cfg(feature = "connectivity")]
    fn holds_untold(&self) -> bool {
        self.gone && !self.untold.is_empty()
    }

    /// Whether the member stands: a gone member's row is held for its untold changes alone.
    fn stands(&self) -> bool {
        #[cfg(feature = "connectivity")]
        {
            !self.gone
        }
        #[cfg(not(feature = "connectivity"))]
        {
            true
        }
    }
}

/// The members a group holds, in the order they came, in as many rows as its session's member
/// table: reserved when the group is joined, so a member that comes or goes allocates nothing and
/// a reader of the session's faces reads each member in place. A row that holds a change the
/// watchers of the faces are not told is kept until it is told, and the group's admission counts
/// it, so no member that comes needs it.
struct MemberRows {
    /// The rows held, in the order their members came, and only those: a member's row is written
    /// when it comes, so a group joined writes no row.
    rows: BoundedVec<MemberRow, GROUP_MEMBERS, Static>,
}

impl MemberRows {
    const fn new() -> Self {
        Self {
            rows: BoundedVec::new_static(),
        }
    }

    /// Note `member`; `false` when every row is held, by a member that stands or by one whose
    /// changes are untold, which the group's admission counts (`Self::rows_held`), so a row holds
    /// one member's changes alone and its watchers lose none of them.
    fn push(&mut self, member: MulticastMember) -> bool {
        self.rows.push(MemberRow::of(member)).is_ok()
    }

    /// The rows kept for members that went whose changes their watchers are not told yet, which
    /// no member that comes takes: what the group's admission counts beside the members that
    /// stand.
    #[cfg(feature = "connectivity")]
    fn rows_held(&self) -> usize {
        self.rows.iter().filter(|row| row.holds_untold()).count()
    }

    /// The member `peer` went: hand it back, its row let go of, the ones after it moving up a
    /// row, or kept while a change of it is untold.
    fn remove(&mut self, peer: &MulticastPeerId) -> Option<MulticastMember> {
        let at = self.position(|row| row.stands() && row.member.peer == *peer)?;
        let member = self.rows.get(at)?.member;
        #[cfg(feature = "connectivity")]
        if let Some(row) = self.rows.get_mut(at).filter(|row| !row.untold.is_empty()) {
            row.gone = true;
            return Some(member);
        }
        self.drop_row(at);
        Some(member)
    }

    /// The place of the first row that `found` says is the one.
    fn position(&self, found: impl FnMut(&MemberRow) -> bool) -> Option<usize> {
        self.rows.iter().position(found)
    }

    /// Let go of the row at `at`, the ones after it moving up a row; nothing past the rows.
    fn drop_row(&mut self, at: usize) {
        if at < self.rows.len() {
            self.rows.remove(at);
        }
    }

    /// The members that stand, in the order they came.
    fn iter(&self) -> impl Iterator<Item = &MulticastMember> {
        self.rows
            .iter()
            .filter(|row| row.stands())
            .map(|row| &row.member)
    }

    #[cfg(feature = "query")]
    fn len(&self) -> usize {
        self.iter().count()
    }

    /// Keep, gone, the members of `ended` whose changes are untold: the rows of a join that ended,
    /// its members gone with it, which this table takes over.
    #[cfg(feature = "connectivity")]
    fn keep_untold_of(&mut self, ended: &Self) {
        for row in ended.rows.iter() {
            if row.untold.is_empty() {
                continue;
            }
            if self.rows.push(MemberRow { gone: true, ..*row }).is_err() {
                return;
            }
        }
    }
}

#[cfg(feature = "connectivity")]
impl MemberRows {
    /// The place of the standing member `peer`, to hold a change of it untold in.
    fn place_of(&mut self, peer: &MulticastPeerId) -> Option<&mut MemberRow> {
        self.rows
            .iter_mut()
            .find(|row| row.stands() && row.member.peer == *peer)
    }

    /// The place of the member that came last, to hold its arrival untold in.
    fn last_place(&mut self) -> Option<&mut MemberRow> {
        self.rows.last_mut()
    }

    /// The member of the `at`-th row the watchers were last told stands, among the members of a
    /// known role (`Untold::announced`): a row whose arrival is untold is not read, one whose
    /// departure alone is untold is read as the member it went as, and one that holds nothing
    /// untold as its member when it stands. Past the last, `None`, with `at` moved on by the rows
    /// read.
    fn announced(&self, at: &mut usize) -> Option<MulticastMember> {
        for row in self.rows.iter() {
            let member = match row.untold.announced() {
                Announced::Absent => continue,
                Announced::As(member) => *member,
                Announced::AsItStands if row.stands() => row.member,
                Announced::AsItStands => continue,
            };
            if member.whatami.is_none() {
                continue;
            }
            match at.checked_sub(1) {
                Some(rest) => *at = rest,
                None => return Some(member),
            }
        }
        None
    }

    /// The stamp of the first change the rows hold untold.
    fn first_untold(&self) -> Option<u64> {
        self.rows.iter().filter_map(|row| row.untold.first()).min()
    }

    /// The change of the lowest stamp the rows hold untold, taken out, with the member it tells
    /// of: an arrival of the member its row holds, or of the one its departure, untold too, is
    /// of. A gone member's row owed to no one more is let go of.
    fn take_untold(&mut self) -> Option<(FaceEventKind, MulticastMember)> {
        let at = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(at, row)| Some((row.untold.first()?, at)))
            .min()?
            .1;
        let row = self.rows.get_mut(at)?;
        let change = match row.untold.take_first()? {
            UntoldChange::Came(went) => (FaceEventKind::Up, went.unwrap_or(row.member)),
            UntoldChange::Went(member) => (FaceEventKind::Down, member),
        };
        if row.is_spent() {
            self.drop_row(at);
        }
        Some(change)
    }
}

impl Default for MemberRows {
    fn default() -> Self {
        Self::new()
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

/// The driver a group's transmit state sends through: the face's link, held weakly, waited on
/// with the session's pace, which holds the stack's waits. It names no type of the session's
/// stack, so the stack's closed set can hold it as the one kind it adds (`ComposedLinks::Closed`).
pub(super) type FaceDriver = GroupDriver<alloc::boxed::Box<dyn GroupTransport>, DriverPace>;

/// A group's driver as the session's links hold it (`CoopLinks::hold_group`), in one cell: the
/// sink of the type the links' sessions send through, `K`, and the driver the stage reads.
pub(super) type HeldGroup<K> = (
    CellRc<K, super::LinkCount>,
    CellRc<FaceDriver, super::LinkCount>,
);

/// What a join holds its group's driver with: the session's links' own (`CoopLinks::hold_group`).
pub(super) type HoldGroup<K> = fn(FaceDriver) -> Option<HeldGroup<K>>;

/// A group's stage, in the runtime the engine's links run on, over its typed driver, its transmit
/// state's sink the type the links' sessions send through (`K`, `SinkOf`): the driver is held as a
/// link of the links' set, so where the set is closed over it the stage's walk is the links' own
/// instance, and no call through an object is made on a send.
pub(super) type GroupStage<K, C> =
    GroupTxStage<super::LinkRuntime<C, K>, CellRc<FaceDriver, super::LinkCount>>;

/// What a group's dispatch hands what it answers to: the group's stage, which sends it at once.
pub(super) type GroupReplies<K, C> = MulticastReplySink<GroupStage<K, C>>;

/// How the session reports a member of a group as a transport of its own: the endpoint the group
/// was joined by, held once for every row of its members, whose locator this node's end of the
/// member's link is labelled by too (the address the program's stack sends from is the stack's to
/// know, as on the tokio engine's group over a program's stack), and whether its transports are
/// shared-memory ones.
#[cfg(feature = "connectivity")]
struct GroupLabel {
    endpoint: GroupEndpoint,
    is_shm: bool,
}

#[cfg(feature = "connectivity")]
impl GroupLabel {
    fn of(join: &GroupJoin) -> Self {
        Self {
            endpoint: GroupEndpoint::of(&join.endpoint),
            is_shm: join.is_shm,
        }
    }

    /// `member` as a transport: the session core's snapshot of a group member, over the link its
    /// group is.
    fn snapshot(&self, member: &MulticastMember) -> Option<FaceSnapshot> {
        let group = self.endpoint.locator();
        FaceSnapshot::of_group_member(
            member,
            GroupMemberLink::of_group(group, member, group, self.endpoint.as_str()),
            self.is_shm,
        )
    }
}

/// The face events a group's members are, for the session's watchers of its faces: a member the
/// group admits came up, and one it lost went down, each held untold in the member's row
/// (`connectivity`).
#[cfg(feature = "connectivity")]
struct MemberEvents {
    watchers: PlacedRef<FacePlane>,
    label: GroupLabel,
    /// The rows the member table keeps for members that went whose changes are untold, which the
    /// group's session counts at each admission.
    held: RowsHeld,
}

#[cfg(feature = "connectivity")]
impl MemberEvents {
    /// Tell the group's session the rows `rows` keeps for members that went whose changes are
    /// untold: written after each change of the table that moves them.
    fn publish(&self, rows: &MemberRows) {
        self.held.set(rows.rows_held());
    }

    /// Hold untold in `row` that its member came, while anything watches.
    fn came(&self, row: &mut MemberRow) {
        if self.watchers.watched() {
            self.watchers.came(&mut row.untold);
        }
    }

    /// Hold untold in `row` that its member went, while anything watches.
    fn went(&self, row: &mut MemberRow) {
        if self.watchers.watched() {
            let member = row.member;
            self.watchers.went(&mut row.untold, member);
        }
    }

    /// The row the session's watchers are told `member` by; `None` for a member of no known
    /// role, which no row reports.
    fn row_of(&self, member: &MulticastMember) -> Option<FaceLinkRow> {
        let label = &self.label;
        FaceLinkRow::of_group_member(member, &label.endpoint, label.is_shm)
    }
}

/// What one join of a group shares between its face, the read or the task that steps its session,
/// and its receive half, beside what its session reads ([`GroupShared`]), in the one value the
/// join makes: its members, the keyexpr asks of its members, the mark of input its socket may still
/// hold, the stop the session's close asks for, where the read leaves how its session ended, and
/// what the session's watchers of its faces are told of its members.
struct FaceCells {
    members: RefCell<MemberRows>,
    /// The keyexprs this join of the group was told, and the members' asks for them the session
    /// owes an answer ([`GroupKeyexprAnswers`]).
    keyexprs: RefCell<GroupKeyexprAnswers>,
    /// Whether the group's socket may hold a datagram not yet read ([`GroupFace::took_input`]).
    took: Cell<bool>,
    /// Whether the group's session is to stop at its next step ([`GroupFace::stop`]).
    stop: Cell<bool>,
    /// Where the read that steps the group's session leaves how it ended.
    #[cfg(not(wz_round))]
    end: GroupEnd,
    /// What the session's watchers of its faces are told of the members (`connectivity`).
    #[cfg(feature = "connectivity")]
    events: MemberEvents,
}

/// The cells of one join of a group, the group's session's and its face's, as one value.
type JoinCells = GroupShared<FaceCells>;

/// The stack's group transport, its receive taken out at the join, which the group's face holds and
/// its session opens, beacons on and lets go of: one cell, which no read holds, and which the
/// group's driver reaches only weakly (`GroupLink::sender`).
type FaceLink = GroupLink<alloc::boxed::Box<dyn GroupTransport>>;

/// The group's transport as its session holds it, in either form: the half that sends in the cell
/// the group's face shares, which a publish on any thread writes through, and the half that
/// receives held apart from it, so a reply the session answers inside a read reaches the socket
/// as zenoh-pico's read task sends one without the receive's lock
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `static z_result_t _z_transport_tx_send_n_msg_inner(`).
pub(super) struct GroupSide {
    link: FaceLink,
    rx: ReceiveHalf,
}

/// The group's transport as its session holds it.
type SessionLink = GroupSide;

/// The receive half of a group's transport, which its session reads and, where the read steps the
/// session itself, its read slot waits in (`GroupPump::await_input`): both are stepped by the
/// one thread that holds the slot.
type ReceiveHalf = Rc<RefCell<alloc::boxed::Box<dyn GroupReceive>>>;

impl GroupSide {
    /// The session's side of `link`, receiving through `rx`, the half split out of the transport.
    fn new(link: &FaceLink, rx: alloc::boxed::Box<dyn GroupReceive>) -> Self {
        Self {
            link: link.clone(),
            rx: Rc::new(RefCell::new(rx)),
        }
    }
}

/// What a read may wait for in the receive of `rx` itself (`GroupReceive::await_input`): the
/// half's own input, on a half whose receive waits; `None` for a half whose receive returns at
/// once, which a read waits on beside the session's links instead.
#[cfg(not(wz_round))]
fn awaited_input(rx: &(dyn GroupReceive + 'static)) -> Option<WaitOn> {
    if rx.awaits_input() {
        rx.input_wait()
    } else {
        None
    }
}

/// What a quiet read's run reads of one group under the session's lock (`GroupFace::in_run`).
#[cfg(all(feature = "threads", not(wz_round)))]
#[derive(Clone, Copy)]
struct RunFacts {
    /// The join owes the group's row its session (`GroupFace::take_seat`).
    seat_owed: bool,
    /// The join is still to ask the group for its members' keyexprs.
    ask_owed: bool,
    /// The group's last step read to its bound, so its socket may hold more.
    holds_input: bool,
    /// The group's session runs.
    runs: bool,
    /// What a read waits on for the group's datagrams.
    input: Option<WaitOn>,
    /// When the group must next be looked at (`GroupFace::due_us`).
    due_us: Option<u64>,
}

/// Whether a group whose facts are `facts` stays in a quiet read's run at `now_us`: what the run
/// waits on for its datagrams (none for a group waiting to be joined again) and when it is due,
/// `u64::MAX` for never. `None` where only a whole read serves the group: its row owed its
/// session, its join owed an ask, its socket may hold what its last step left, something of it
/// due by `now_us` (its end to read, its first step, a write its stage holds, its beacon, its
/// join again), or a running session over a stack that gives no wait for its input.
#[cfg(all(feature = "threads", not(wz_round)))]
fn run_entry(facts: RunFacts, now_us: u64) -> Option<(Option<WaitOn>, u64)> {
    if facts.seat_owed || facts.ask_owed || facts.holds_input {
        return None;
    }
    let due_us = facts.due_us.unwrap_or(u64::MAX);
    if due_us <= now_us {
        return None;
    }
    if !facts.runs {
        return Some((None, due_us));
    }
    Some((Some(facts.input?), due_us))
}

/// The receive half where the group's session is a task: it is marked each time it hands the task
/// a datagram, since the task takes one datagram a step, as the group's loop always has, so a
/// group that took one may hold more, and the session's read steps it again at once rather than
/// after a tick; a half that leaves what it lends where it lies until its next receive lends it to
/// the session's round of deliveries, whose records read it there, and the buffer it gives back as
/// the group is left goes back through the round ([`Round::keep_rx`]).
#[cfg(wz_round)]
struct RoundReceive {
    inner: alloc::boxed::Box<dyn GroupReceive>,
    /// The cells of the join, whose mark of input the half leaves.
    cells: JoinCells,
    /// The session's round of deliveries.
    lane: PlacedRef<Round>,
}

// A read that hands each record out as it is read leaves nothing in the buffer the half gives
// back, which goes with the half.
#[cfg(wz_round)]
impl Drop for RoundReceive {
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
impl GroupReceive for RoundReceive {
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

    fn failed(&self) -> bool {
        self.inner.failed()
    }

    fn close(&mut self) {
        self.inner.close();
    }
}

impl GroupTransport for GroupSide {
    fn open(&mut self) -> bool {
        self.link.open()
    }

    fn close(&mut self) {
        self.link.close();
        self.rx.borrow_mut().close();
    }

    fn service(&self) {
        self.link.service();
    }

    fn carrier_up(&self) -> bool {
        self.link.carrier_up() && !self.rx.borrow().failed()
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
        self.rx.borrow().input_wait()
    }

    #[inline]
    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        self.rx.borrow_mut().recv_with(f)
    }

    fn keeps_input(&self) -> bool {
        self.rx.borrow().keeps_input()
    }

    fn keep(&mut self) {
        self.rx.borrow_mut().keep();
    }

    fn lends_until_next_receive(&self) -> bool {
        self.rx.borrow().lends_until_next_receive()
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
pub(super) struct GroupJoining {
    /// The group's face: its id and the place its tables, and its room, lie at.
    pub(super) face: HeldFace,
    pub(super) join: GroupJoin,
    /// The stack's transport, which sends, its receive taken out (`receive`).
    pub(super) transport: alloc::boxed::Box<dyn GroupTransport>,
    /// The half of the transport that receives, held apart from the half that sends.
    pub(super) receive: alloc::boxed::Box<dyn GroupReceive>,
    /// The round's room for one record of the group's batch, which the group's sink asks before
    /// each read of the group (`GroupSink`).
    #[cfg(wz_round)]
    pub(super) record_room: crate::round::ReadRoom,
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
    pub(super) pace: Rc<dyn Pace>,
    /// The generation a member's query is held and answered under (`queryable`).
    #[cfg(feature = "queryable")]
    pub(super) generation: u64,
    /// The session's watchers of its faces, told of each member (`connectivity`).
    #[cfg(feature = "connectivity")]
    pub(super) watchers: PlacedRef<FacePlane>,
}

/// The parts of a group's session one join makes beside its face (`GroupFace::made`), which
/// each form of the join builds the session of: as the MCU image's task where the faces are
/// tasks of one set (`wz_round`), and in the group's place where the read steps it.
struct GroupParts {
    config: MulticastConfig,
    link: SessionLink,
    params: MulticastParams,
    #[cfg(wz_round)]
    policy: SessionPolicy,
    #[cfg(wz_round)]
    lane: PlacedRef<Round>,
    #[cfg(wz_round)]
    record_room: crate::round::ReadRoom,
}

/// The sink of a group's session where each face's session is a task (`wz_round`): every event
/// goes to `on_event`, and the session takes another datagram, message or record of the group
/// only while no message of the session holds the group's conduits and the round takes one
/// (`round::takes_a_group_read`). The task runs inside a message's wait for room while that
/// message holds the conduits, and a reply its dispatch answered then could take no sequence
/// number until the message lets them go, so the input stays in the socket.
#[cfg(wz_round)]
struct GroupSink<F, K: ?Sized + DynSink, C: ClockSource> {
    on_event: F,
    stage: GroupStage<K, C>,
    round: PlacedRef<Round>,
    room: crate::round::ReadRoom,
}

#[cfg(wz_round)]
impl<F, K, C> wz_session_core::driver_loop::EventSink for GroupSink<F, K, C>
where
    F: FnMut(IterationEvent<'_, '_>),
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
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

/// One group of the session: its face, its task, its stage, its members and its stop, and its
/// transmit state made in the runtime of the session's clock `C`, sending through the type the
/// session's links are sent through, `K` (`SinkOf`).
pub(super) struct GroupFace<K: ?Sized + DynSink, C: ClockSource> {
    face: HeldFace,
    join: GroupJoin,
    /// The group's session; `None` once the session's end was read ([`Self::take_outcome`]).
    #[cfg(wz_round)]
    task: Option<CoopLocalJoinHandle<MulticastOutcome>>,
    /// Whether the end the read that stepped the group's session left was read
    /// ([`Self::take_outcome`]).
    #[cfg(not(wz_round))]
    end_read: bool,
    /// When the group, whose session ended on its own, is joined again.
    rejoin_at_us: Option<u64>,
    /// The group's stage, which the session's messages and the group's replies are sent through,
    /// framed and numbered, on the thread that sends them.
    tx: GroupStage<K, C>,
    /// The group's transport, which the task opens and lets go of, and which the stage's driver
    /// reaches only weakly; `None` once the session's end was read ([`Self::take_outcome`]), the
    /// transport then dropped with what it holds of the session's (its receive buffer, one of the
    /// groups' table), so a join of the group again finds it free whatever still holds the stage.
    link: Option<FaceLink>,
    /// What this join owes the group's read slot, the row of the group's place in the read
    /// slots' table, until the holder of that slot takes it and builds the session there
    /// (`CoopEngine::step_groups`).
    #[cfg(not(wz_round))]
    seat: Option<GroupSeat<K, C>>,
    /// What a read may wait for in the group's receive itself while the session runs
    /// (`awaited_input`), read off the receive half as the join split it.
    #[cfg(not(wz_round))]
    awaited: Option<WaitOn>,
    /// The session's pace (its tasks, its clock and its stack's waits), which the group's driver
    /// waits with too.
    pace: Rc<dyn Pace>,
    /// What a wait for room on the group's socket waits on, asked from outside its task; `None`
    /// for a stack that gives none.
    room: Option<WaitOn>,
    /// What a read waits on for the group socket's input, beside the session's links; `None` for
    /// a stack that gives none, whose group is looked at on its tick.
    input: Option<WaitOn>,
    /// The cells of this join, its session's and its own, as one value: when its session is next
    /// due with nothing arriving on it, as its last step said, the JOIN the session asks of the
    /// group between two beacons ([`Self::ask_join`]), the spacing of the transport messages it
    /// received (`resource-snapshot`, retired into the session's reading when the join is replaced
    /// or the session closes, `Core::retired_groups`), and the face's own ([`FaceCells`]).
    shared: JoinCells,
    /// Whether this join is still to ask the group for its members' keyexprs
    /// ([`Self::owes_keyexpr_ask`]).
    keyexpr_ask_owed: Cell<bool>,
    /// The write filters that asked this join of the group, each by the interest id it asked by.
    filters: RefCell<Vec<(FilterId, u64)>>,
    /// The entities this join of the group was told of, which their retractions are told by.
    announced: RefCell<Vec<AnnouncedEntity>>,
    /// The generation a member's query is held and answered under (`queryable`).
    #[cfg(feature = "queryable")]
    generation: u64,
    /// The sink a member's query is answered through and a declaration of the application's
    /// answers the members' Interests on ([`Self::replies`]).
    replies: GroupReplies<K, C>,
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static> GroupFace<K, C> {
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
        joining: GroupJoining,
        dispatch: D,
        hold: HoldGroup<K>,
    ) -> Result<Self, SpawnRefusal>
    where
        D: FnMut(IterationEvent<'_, '_>, &GroupReplies<K, C>) + 'static,
    {
        let (mut face, parts) = Self::made(joining, hold).ok_or(SpawnRefusal::HeapRefused)?;
        let seed = MulticastSessionSeed::<SessionLink, GROUP_MEMBERS>::new(
            parts.config,
            parts.link,
            parts.params,
            parts.policy,
            u64::from(GROUP_TICK_MS),
        )
        .with_shared(face.shared.unnamed())
        .with_tx_stage(face.tx.answers());
        #[cfg(feature = "connectivity")]
        let seed = seed.with_rows_held(face.cells().events.held.clone());
        // The round's room for a record of the group's batch, and the group's conduits, gate what
        // the group is handed (`GroupSink`).
        let on_event = GroupSink {
            on_event: {
                let shared = face.shared.clone();
                let replies = MulticastReplySink::new(face.tx.clone());
                let tx = face.tx.clone();
                let mut dispatch = dispatch;
                move |event: IterationEvent<'_, '_>| {
                    answer_asks(&event, &shared, &tx);
                    note_members(&event, shared.host());
                    dispatch(event, &replies);
                }
            },
            stage: face.tx.clone(),
            round: parts.lane,
            room: parts.record_room,
        };
        let should_stop = {
            let shared = face.shared.clone();
            move || shared.host().stop.get()
        };
        // Everything the group sends is pushed onto its stage, which the face and the task write
        // from: the task's pull seam yields nothing.
        let task = try_spawn_multicast_session_seeded(local, seed, on_event, || None, should_stop)?;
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
        joining: GroupJoining,
        #[cfg(feature = "queryable")] plane: PlacedRef<super::query::QueryPlane>,
        hold: HoldGroup<K>,
    ) -> Option<Self> {
        let (mut face, parts) = Self::made(joining, hold)?;
        // The receive half is the session's, which its read slot waits in, shared with the
        // session's side of the transport.
        let rx = Rc::clone(&parts.link.rx);
        // A read that hands each record out as it is read needs no room for it: no input gate.
        let seed = GroupSessionSeed {
            config: parts.config,
            transport: parts.link,
            params: parts.params,
            shared: face.shared.unnamed(),
            stage: face.tx.answers(),
            #[cfg(feature = "connectivity")]
            rows_held: face.cells().events.held.clone(),
        };
        let reads = GroupReads {
            shared: face.shared.clone(),
            tx: face.tx.clone(),
        };
        let records = FaceRecords {
            face: face.face,
            actions: MulticastReplySink::new(face.tx.clone()),
            #[cfg(feature = "queryable")]
            plane,
            #[cfg(feature = "queryable")]
            generation: face.generation,
            after_pushes: false,
        };
        face.seat = Some(GroupSeat {
            seed,
            reads,
            records,
            rx,
        });
        Some(face)
    }

    /// The face of the group `joining` names, and the parts its session is built of: the one body
    /// both forms of the join make them in. What the face shares with the session (its stage and
    /// the cells of the join) is the face's, which each form hands its session. `None` when the
    /// heap refused the group's driver.
    fn made(joining: GroupJoining, hold: HoldGroup<K>) -> Option<(Self, GroupParts)> {
        let GroupJoining {
            face,
            join,
            transport,
            receive,
            #[cfg(wz_round)]
            record_room,
            #[cfg(wz_round)]
            lane,
            params,
            #[cfg(wz_round)]
            policy,
            limits,
            pace,
            #[cfg(feature = "queryable")]
            generation,
            #[cfg(feature = "connectivity")]
            watchers,
        } = joining;
        let room = transport.room_wait();
        let input = receive.input_wait();
        #[cfg(not(wz_round))]
        let awaited = awaited_input(&*receive);
        let shared = JoinCells::new(FaceCells {
            members: RefCell::new(MemberRows::new()),
            keyexprs: RefCell::new(GroupKeyexprAnswers::default()),
            took: Cell::new(false),
            stop: Cell::new(false),
            #[cfg(not(wz_round))]
            end: GroupEnd::default(),
            #[cfg(feature = "connectivity")]
            events: MemberEvents {
                watchers,
                label: GroupLabel::of(&join),
                held: RowsHeld::default(),
            },
        });
        // The session core's config for a group, the tokio engine's group face's too, with each
        // member's declarations kept apart: the group's events feed one session's tables.
        let config = MulticastConfig::of_group(&params, true);
        // The link is held by the face and the session, which opens it as its link; the driver the
        // group's sends leave by reaches it weakly, so the face that lets it go frees it. The
        // stage's frames are cut to the transport's datagram, as the tokio engine's group pipeline
        // frames to its link's budget, and the replies it admits are bounded by the session's
        // limits. The receive half is the session's alone: a receive then holds nothing a send, the
        // session's own reply among them, reaches.
        let (link, tx) = GroupStage::<K, C>::joined(
            transport,
            &params,
            &limits,
            |link| DriverPace {
                pace: Rc::clone(&pace),
                room,
                link,
            },
            hold,
        )?;
        #[cfg(wz_round)]
        let receive: alloc::boxed::Box<dyn GroupReceive> = alloc::boxed::Box::new(RoundReceive {
            inner: receive,
            cells: shared.clone(),
            lane,
        });
        let parts = GroupParts {
            config,
            link: GroupSide::new(&link, receive),
            params,
            #[cfg(wz_round)]
            policy,
            #[cfg(wz_round)]
            lane,
            #[cfg(wz_round)]
            record_room,
        };
        let keyexpr_ask_owed = Cell::new(join.declarations.declares_keyexprs());
        let face = Self {
            face,
            join,
            #[cfg(wz_round)]
            task: None,
            #[cfg(not(wz_round))]
            end_read: false,
            rejoin_at_us: None,
            #[cfg(feature = "queryable")]
            generation,
            replies: MulticastReplySink::new(tx.clone()),
            tx,
            link: Some(link),
            #[cfg(not(wz_round))]
            seat: None,
            #[cfg(not(wz_round))]
            awaited,
            pace,
            room,
            input,
            shared,
            keyexpr_ask_owed,
            filters: RefCell::new(Vec::new()),
            announced: RefCell::new(Vec::new()),
        };
        Some((face, parts))
    }

    /// The face's own cells of this join.
    fn cells(&self) -> &FaceCells {
        self.shared.host()
    }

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
    fn push_lent(&self, message: &MulticastTxEncoded<'_>) -> PushOutcome {
        self.tx.push_encoded(message)
    }

    /// Open the group's batch window (zenoh-pico `zp_batch_start` on its multicast transport):
    /// whether it was opened, which it is not on a group whose session ended.
    pub(super) fn batch_start(&self) -> bool {
        if self.has_ended() {
            return false;
        }
        self.tx.batch_start();
        true
    }

    /// Write what the group's batch window holds and keep it open (zenoh-pico `zp_batch_flush`):
    /// whether the group was flushed, which one whose session ended is not.
    pub(super) fn batch_flush(&self) -> bool {
        if self.has_ended() {
            return false;
        }
        self.tx.batch_flush();
        true
    }

    /// Close the group's batch window and write what it held (zenoh-pico `zp_batch_stop`):
    /// whether the group was stopped, which one whose session ended is not.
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
        self.tx.drops(priority)
    }

    /// How many messages the group dropped before they reached its socket (`transport-stats`):
    /// the session's own, of every priority, that found no room within their wait, and the replies
    /// past the reply limit or the socket's room (`GroupTxStage::drops_total`), as the tokio
    /// engine's group counts every message it drops, a reply among them, as the transport's. A
    /// frame its driver dropped once numbered is in [`Self::stats_report`] already.
    #[cfg(feature = "transport-stats")]
    pub(super) fn drops_total(&self) -> u32 {
        self.tx.drops_total()
    }

    /// What the group's session counted (`transport-stats`): the bytes and transport messages of
    /// the datagrams it sent and received, and the network messages read out of those received.
    #[cfg(feature = "transport-stats")]
    pub(super) fn stats_report(&self) -> wz_session_core::stats::TransportStatsReport {
        self.tx.stats().report()
    }

    /// What this join of the group received, spaced (`resource-snapshot`): cumulative.
    #[cfg(feature = "resource-snapshot")]
    pub(super) fn message_reading(
        &self,
    ) -> wz_session_core::resource_snapshot::BuildMessageReading {
        self.shared.meter().reading()
    }

    /// The group's stage, as its dispatch stages a reply on it. Read only by
    /// `CoopEngine::stage_group_replies`, and compiled where it is.
    #[cfg(all(
        test,
        feature = "std",
        feature = "app-transport",
        feature = "transport-stats"
    ))]
    pub(super) fn reply_stage(&self) -> &GroupStage<K, C> {
        &self.tx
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

    /// The sink a member's query is answered through, and what a declaration of the application's
    /// owes the members' Interests: the group's stage, which sends each at once.
    pub(super) fn replies(&self) -> &GroupReplies<K, C> {
        &self.replies
    }

    /// How many members the group holds now, each of which owes a get asked of the group one
    /// Final, as the tokio engine's group counts them (`query`).
    #[cfg(feature = "query")]
    pub(super) fn member_count(&self) -> u32 {
        if self.has_ended() {
            return 0;
        }
        u32::try_from(self.cells().members.borrow().len()).unwrap_or(u32::MAX)
    }

    /// Ask the group the query `rid` on `keyexpr`, named to the peers as `wire`, asking what
    /// `query` states. The key is named as a put on the group names it: by the declaration the
    /// group was told when it is told the session's keyexprs, and in full otherwise
    /// (`GroupDeclarations::key`). Written straight into the group's stage by the writer a link's
    /// query is written by, and sent reliably on the group, as zenoh-pico sends one on its
    /// multicast transport, its timestamp stack included. One asked from inside another push's wait is kept by the
    /// stage and framed after it. `false` when nothing was queued: the key names none, or the
    /// query cannot be written.
    #[cfg(feature = "query")]
    pub(super) fn ask(
        &self,
        rid: RequestId,
        keyexpr: &str,
        wire: &WireKey,
        query: QueryParts<'_>,
    ) -> bool {
        let key = self.join.declarations.key(keyexpr, wire);
        let Some(key) = wz_session_core::wire_key::WireKey::from_parts(key.mapping_id, key.suffix)
        else {
            return false;
        };
        let writer = RequestWriter::new(GetParts { rid, key, query });
        multicast_tx_request(&writer, query.qos, |message| self.push_lent(message)).is_some()
    }

    /// The face the group's tables are in.
    pub(super) fn id(&self) -> FaceId {
        self.face.id()
    }

    /// The place of the group's face in the session's tables, its room's among them.
    pub(super) fn at(&self) -> usize {
        self.face.at()
    }

    /// What the session tells the group of its declarations.
    pub(super) fn declarations(&self) -> GroupDeclarations {
        self.join.declarations
    }

    /// The group as the ABI stated it, which it is joined again by.
    pub(super) fn group_join(&self) -> &GroupJoin {
        &self.join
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
    /// The members it held go with it, and so does its transport, whose last holder the face is
    /// once the task's output is taken: the group's receive buffer goes back to the session before
    /// the group is joined again, which takes one of the same table.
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
        // The members go with the group's link, and a watcher of the faces is told each went: their
        // rows stay until it was.
        let gone = core::mem::take(&mut *self.cells().members.borrow_mut());
        #[cfg(feature = "connectivity")]
        {
            let mut gone = gone;
            for row in gone.rows.iter_mut().filter(|row| row.stands()) {
                self.cells().events.went(row);
            }
            let mut members = self.cells().members.borrow_mut();
            members.keep_untold_of(&gone);
            self.cells().events.publish(&members);
        }
        #[cfg(not(feature = "connectivity"))]
        let _ = gone;
        // A finished task's output is taken without stepping anything.
        #[cfg(wz_round)]
        let outcome = local.block_on_local(task).ok();
        #[cfg(not(wz_round))]
        let outcome = self.cells().end.outcome.take();
        drop(self.link.take());
        outcome
    }

    /// Join the group again at `at_us`, on the session's clock.
    pub(super) fn wait_to_rejoin(&mut self, at_us: u64) {
        self.rejoin_at_us = Some(at_us);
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

    /// Whether the group stays in a quiet read's run at `now_us` (`CoopEngine::read_quiet`),
    /// read under the session's lock: what the run waits on for its datagrams, and when it is
    /// due (`run_entry`). Nothing is taken: the marks a whole read answers stay for it.
    #[cfg(all(feature = "threads", not(wz_round)))]
    pub(super) fn in_run(&self, now_us: u64) -> Option<(Option<WaitOn>, u64)> {
        let runs = !self.has_ended();
        run_entry(
            RunFacts {
                seat_owed: self.seat.is_some(),
                ask_owed: runs && self.keyexpr_ask_owed.get() && self.tx.announced(),
                holds_input: self.holds_input(),
                runs,
                input: self.input,
                due_us: self.due_us(),
            },
            now_us,
        )
    }

    /// What this join owes the group's read slot, taken once by the holder of that slot, which
    /// builds the join's session in its row (`CoopEngine::step_groups`).
    #[cfg(not(wz_round))]
    pub(super) fn take_seat(&mut self) -> Option<GroupSeat<K, C>> {
        self.seat.take()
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
    /// due.
    pub(super) fn due_us(&self) -> Option<u64> {
        match self.finished() {
            Some(true) => Some(0),
            Some(false) if self.tx.holds() => {
                let tick_us = self.pace.now_us().saturating_add(GROUP_TICK_US);
                Some(self.shared.due_us().map_or(0, |due_us| due_us.min(tick_us)))
            }
            Some(false) => Some(self.shared.due_us().unwrap_or(0)),
            None => self.rejoin_at_us,
        }
    }

    /// Ask the group's session to stop: at its next step it tells the group it leaves and lets
    /// the group's link go.
    pub(super) fn stop(&self) {
        self.cells().stop.set(true);
    }

    /// The first member at or past place `from` of the group's member table, whatever role it
    /// announced, with its place; a group whose session ended holds none.
    pub(super) fn member_zid_from(
        &self,
        from: usize,
    ) -> Option<(usize, wz_session_core::session_zid::SessionZid)> {
        if self.has_ended() {
            return None;
        }
        self.cells()
            .members
            .borrow()
            .iter()
            .enumerate()
            .skip(from)
            .find_map(|(at, member)| {
                Some((
                    at,
                    wz_session_core::session_zid::SessionZid::new(member.peer.as_slice()).ok()?,
                ))
            })
    }

    /// The members the group holds, each as the transport it is reported as (`connectivity`); a
    /// group whose session ended holds none.
    #[cfg(feature = "connectivity")]
    pub(super) fn member_snapshots(&self) -> Vec<FaceSnapshot> {
        if self.has_ended() {
            return Vec::new();
        }
        self.cells()
            .members
            .borrow()
            .iter()
            .filter_map(|member| self.cells().events.label.snapshot(member))
            .collect()
    }

    /// How many rows the group's members are read in (`connectivity`): one for each member of a
    /// known role, as [`Self::member_snapshots`] lists them; a group whose session ended holds
    /// none.
    #[cfg(feature = "connectivity")]
    pub(super) fn member_rows(&self) -> usize {
        if self.has_ended() {
            return 0;
        }
        self.cells()
            .members
            .borrow()
            .iter()
            .filter(|member| member.whatami.is_some())
            .count()
    }

    /// The `at`-th of the rows [`Self::member_rows`] counts, read in place: the member's transport
    /// and its one link, every text in the row, so nothing is allocated (`connectivity`).
    #[cfg(feature = "connectivity")]
    pub(super) fn member_row(&self, at: usize) -> Option<FaceLinkRow> {
        if self.has_ended() {
            return None;
        }
        let members = self.cells().members.borrow();
        let member = members
            .iter()
            .filter(|member| member.whatami.is_some())
            .nth(at)?;
        let label = &self.cells().events.label;
        FaceLinkRow::of_group_member(member, &label.endpoint, label.is_shm)
    }

    /// The row of the `at`-th member the session's watchers were last told stands
    /// (`SessionEngine::announced_face_link_at`), among the members of a known role, read off its
    /// row in place; past the last, `None`, with `at` moved on by the members read.
    #[cfg(feature = "connectivity")]
    pub(super) fn announced_member_row(&self, at: &mut usize) -> Option<FaceLinkRow> {
        let member = self.cells().members.borrow().announced(at)?;
        self.cells().events.row_of(&member)
    }

    /// The stamp of the first change of a member the group holds untold.
    #[cfg(feature = "connectivity")]
    pub(super) fn first_untold(&self) -> Option<u64> {
        self.cells().members.borrow().first_untold()
    }

    /// The change of a member of the lowest stamp the group holds untold, taken out, with the row
    /// it is told by; `None` for one of a member no row reports.
    #[cfg(feature = "connectivity")]
    pub(super) fn take_untold(&self) -> Option<(FaceEventKind, FaceLinkRow)> {
        let mut members = self.cells().members.borrow_mut();
        let taken = members.take_untold();
        self.cells().events.publish(&members);
        drop(members);
        let (kind, member) = taken?;
        Some((kind, self.cells().events.row_of(&member)?))
    }

    /// Take over the rows of `ended`, the join of this group that ended, which this one replaces,
    /// whose changes are untold.
    #[cfg(feature = "connectivity")]
    pub(super) fn keep_untold_of(&self, ended: &Self) {
        let ended = ended.cells().members.borrow();
        let mut members = self.cells().members.borrow_mut();
        members.keep_untold_of(&ended);
        self.cells().events.publish(&members);
    }

    /// Tell the group of `entity`, which the session declared, as the group's declarations say
    /// (the port's rules: `GroupDeclarations::announced_id`, `key`, `retraction_key`, the tokio
    /// engine's groups' too), the `Declare` built by the session core's builder
    /// (`multicast_tx_group_announcement`, written from its parts) and pushed onto the group's stage. What a later retraction
    /// names is kept when the group is told retractions. Best effort, as a put on the group is:
    /// a key past the codec's bound is announced nowhere, and a group whose session ended is told
    /// nothing.
    pub(super) fn announce(&self, entity: GroupEntity<'_>) {
        if self.has_ended() {
            return;
        }
        let told = self.join.declarations;
        let Some(id) = told.announced_id(entity.what, entity.entity, entity.allowed_origin) else {
            return;
        };
        let _ = multicast_tx_group_announcement(
            entity.what,
            id,
            told.key(entity.keyexpr, entity.wire),
            |message| self.push_lent(message),
        );
        if told.retracts() {
            let key = told.retraction_key(entity.keyexpr, entity.wire, entity.retraction);
            self.announced.borrow_mut().push(AnnouncedEntity {
                entity: entity.entity,
                what: entity.what,
                id,
                mapping_id: key.mapping_id,
                suffix: key.suffix.map(String::from),
            });
        }
    }

    /// Tell the group that the entity `entity` it was told of is retracted
    /// (`multicast_tx_group_retraction`); an entity it was not told of, or a group that is told no
    /// retraction, is told nothing.
    pub(super) fn retract(&self, entity: EntityId) {
        let announced = {
            let mut announced = self.announced.borrow_mut();
            let at = announced.iter().position(|told| told.entity == entity);
            at.map(|at| announced.remove(at))
        };
        let Some(announced) = announced else {
            return;
        };
        if self.has_ended() {
            return;
        }
        let key = GroupKey {
            mapping_id: announced.mapping_id,
            suffix: announced.suffix.as_deref(),
        };
        let _ = multicast_tx_group_retraction(announced.what, announced.id, key, |message| {
            self.push_lent(message)
        });
    }

    /// Ask the group for its members' liveliness tokens on the key of the liveliness subscriber
    /// `id` (the Interest is the subscriber's, by its id): the ones to come, and with `history`
    /// the ones alive now. Asked when the group's declarations say so
    /// (`GroupDeclarations::asks_for_liveliness`), as the tokio engine's group asks: zenoh-pico
    /// sends the subscriber's `Interest` over whatever transport it holds (`liveliness`).
    #[cfg(feature = "liveliness")]
    pub(super) fn ask_liveliness(
        &self,
        id: EntityId,
        keyexpr: &str,
        wire: &WireKey,
        history: bool,
    ) {
        let told = self.join.declarations;
        if self.has_ended() || !told.asks_for_liveliness() {
            return;
        }
        let key = told.key(keyexpr, wire);
        if let Ok(interest) = interest_exact(
            u64::from(id),
            InterestKinds::TOKENS,
            history,
            /*future=*/ true,
            Some((key.mapping_id, key.suffix)),
        ) {
            multicast_tx_interest(&interest, |message| self.push_lent(message));
        }
    }

    /// End on the group the Interest [`Self::ask_liveliness`] asked for the liveliness subscriber
    /// `id`: its `Interest(Final)`, as zenoh-pico sends one when it undeclares the subscriber
    /// (`liveliness`).
    #[cfg(feature = "liveliness")]
    pub(super) fn end_liveliness_ask(&self, id: EntityId) {
        if self.has_ended() || !self.join.declarations.asks_for_liveliness() {
            return;
        }
        multicast_tx_interest(&interest_final(u64::from(id)), |message| {
            self.push_lent(message)
        });
    }

    /// Tell the group the keyexpr the session declared as `id`, when it is told the session's
    /// keyexprs (`GroupDeclarations::declares_keyexprs`), as the tokio engine's group is told it,
    /// and hold it for the members that ask for it.
    pub(super) fn announce_keyexpr(&self, id: ExprId, keyexpr: &str) {
        let Some(declared) = core::num::NonZero::new(id) else {
            return;
        };
        if self.has_ended() || !self.join.declarations.declares_keyexprs() {
            return;
        }
        // A keyexpr the wire cannot carry is neither held for the members that ask nor sent.
        if kexpr_declaration(declared, keyexpr).is_err() {
            return;
        }
        self.cells().keyexprs.borrow_mut().declared(id, keyexpr);
        multicast_tx_declaration(
            GroupDeclare::Keyexpr {
                mapping_id: declared,
                keyexpr,
            },
            |message| self.push_lent(message),
        );
    }

    /// Retract from the group the keyexpr [`Self::announce_keyexpr`] told it as `id`.
    pub(super) fn retract_keyexpr(&self, id: ExprId) {
        if self.has_ended() || !self.join.declarations.declares_keyexprs() {
            return;
        }
        self.cells().keyexprs.borrow_mut().retracted(id);
        multicast_tx_declaration(
            GroupDeclare::UndeclareKeyexpr { mapping_id: id },
            |message| self.push_lent(message),
        );
    }

    /// Whether this join is still to ask the group for its members' keyexprs, which it is once,
    /// when it comes up, when the group is told the session's keyexprs; the look answers it. Owed
    /// until the join's first JOIN has left (`GroupTxStage::announced`): before it, the link may
    /// not be open yet, and every member drops a frame of a session whose JOIN it has not heard,
    /// so an ask made then would be spent and reach no one.
    pub(super) fn owes_keyexpr_ask(&self) -> bool {
        self.tx.announced() && self.keyexpr_ask_owed.replace(false) && !self.has_ended()
    }

    /// Ask the group for its members' keyexprs, the ones held now, by `interest_id`, as
    /// zenoh-pico asks when it opens its multicast transport
    /// (`vendor/zenoh-pico/src/session/interest.c` @
    /// `z_result_t _z_interest_pull_resource_from_peers(_z_session_t *zn) {`).
    pub(super) fn ask_keyexprs(&self, interest_id: u64) {
        if let Ok(interest) = interest_exact(
            interest_id,
            InterestKinds::KEYEXPRS,
            /*current=*/ true,
            /*future=*/ false,
            None,
        ) {
            multicast_tx_interest(&interest, |message| self.push_lent(message));
        }
    }

    /// Ask the group for its members' declarations on `plane` and `keyexpr` (named as the group
    /// was told it, `wire`) for the write filter `filter`, by `interest_id`, when a write filter
    /// asks it (`GroupDeclarations::asks_for_filters`): the current ones and the kind alone, as a
    /// zenoh-pico peer puts its filter's Interest on its multicast transport
    /// (`vendor/zenoh-pico/src/net/filtering.c` @
    /// `uint8_t flags = interest_flag | _Z_INTEREST_FLAG_RESTRICTED | _Z_INTEREST_FLAG_CURRENT;`).
    /// The group keeps the id for [`Self::end_filter`].
    pub(super) fn ask_filter(
        &self,
        filter: FilterId,
        interest_id: u64,
        plane: FilterPlane,
        keyexpr: &str,
        wire: &WireKey,
    ) {
        let told = self.join.declarations;
        if self.has_ended() || !told.asks_for_filters() {
            return;
        }
        let kinds = match plane {
            FilterPlane::Subscribers => InterestKinds::SUBSCRIBERS,
            FilterPlane::Queryables { .. } => InterestKinds::QUERYABLES,
        };
        let key = told.key(keyexpr, wire);
        if let Ok(interest) = interest_exact(
            interest_id,
            kinds,
            /*current=*/ true,
            /*future=*/ false,
            Some((key.mapping_id, key.suffix)),
        ) {
            multicast_tx_interest(&interest, |message| self.push_lent(message));
            self.filters.borrow_mut().push((filter, interest_id));
        }
    }

    /// End on the group the Interest write filter `filter` asked it by: its `Interest(Final)`.
    pub(super) fn end_filter(&self, filter: FilterId) {
        let asked = {
            let mut filters = self.filters.borrow_mut();
            let at = filters.iter().position(|(asked, _)| *asked == filter);
            at.map(|at| filters.remove(at).1)
        };
        if let (Some(interest_id), false) = (asked, self.has_ended()) {
            multicast_tx_interest(&interest_final(interest_id), |message| {
                self.push_lent(message)
            });
        }
    }

    /// Put a publication on the group, naming its key by the declaration the group was told when
    /// it is told the session's keyexprs (`GroupDeclarations::declares_keyexprs`), and in full
    /// otherwise, as a group whose session tells it its entities, or less, is. Written from its parts
    /// by the session core's publication writer, as a link's is, framed with the sequence number of
    /// its channel as it is pushed onto the group's stage, and written by this call
    /// ([`Self::push_lent`]). A group whose
    /// session ended is sent nothing.
    pub(super) fn publish(&self, put: GroupPut<'_>) -> Result<usize, FanoutError> {
        if self.has_ended() {
            return Ok(0);
        }
        // A group told the session's keyexprs is sent the key by its declaration, as the tokio
        // engine's group is; any other by its literal.
        let key = self.join.declarations.key(put.keyexpr, put.wire);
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
            |message| self.push_lent(message),
        )
        .map_err(|_| FanoutError::ExceedsCapacity)?;
        Ok(0)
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
/// input the socket may still hold, the members, the keyexpr asks, the JOIN ask, the stop, and
/// where its end is left), and the stage.
#[cfg(not(wz_round))]
struct GroupReads<K: ?Sized + DynSink, C: ClockSource> {
    shared: JoinCells,
    tx: GroupStage<K, C>,
}

/// What one join of a group gives its session: the parts the session is built of in the group's
/// place ([`GroupPlace::build`]), among them the cells of the join as the session holds them,
/// their face's own unnamed ([`GroupShared::unnamed`]), and the group's stage as the session reads
/// it (the frame its driver holds, the numbers its JOIN advertises, the counters).
#[cfg(not(wz_round))]
struct GroupSessionSeed<T> {
    config: MulticastConfig,
    transport: T,
    params: MulticastParams,
    shared: GroupShared,
    stage: Rc<dyn GroupTxAnswers>,
    /// The rows the member table keeps for members that went, which the session counts at each
    /// admission (`MemberEvents::publish`).
    #[cfg(feature = "connectivity")]
    rows_held: RowsHeld,
}

/// The records of a group's replies, a set for each face, that the group's read hands out.
#[cfg(not(wz_round))]
pub(super) type GroupRecords<K, C> = FaceRecords<GroupReplies<K, C>>;

/// What one join of a group gives the group's read slot: the seed of the join's session, what
/// the read notes each event against, and what it hands each record out with.
#[cfg(not(wz_round))]
pub(super) struct GroupSeat<K: ?Sized + DynSink, C: ClockSource> {
    seed: GroupSessionSeed<SessionLink>,
    reads: GroupReads<K, C>,
    records: GroupRecords<K, C>,
    rx: ReceiveHalf,
}

/// A group's dispatcher, its members' gates the type a link's are (`RxConduitWords`) in the
/// dispatcher's own word, a cell: each member's frame is judged under the one hold of the place
/// the dispatcher lies in (`GroupStep::run`), so no two judges meet at a gate, and the links'
/// word, an atomic where threads share the session, would add a compare-and-swap to each frame
/// for an order nothing needs.
#[cfg(not(wz_round))]
type GroupDispatcher = MulticastDispatcher<GROUP_MEMBERS>;

/// The place of a group's session, made once for the group and kept across its joins: the
/// session core's dispatcher, built where it lies (a slot machine for each peer, kilobytes in
/// all), and the rest of the session beside it. The read steps the dispatcher and the stage
/// itself, as it steps a link's session; the MCU image's loop over the same parts
/// (`wz_session_mcu::group_drive::MulticastPump`) is that image's. The dispatcher is built
/// exactly while `run` holds a session. The members' fragment chains are not the place's: a
/// member is a peer of the group's face, and its chains lie in the face's Router, keyed by the
/// member, staged in the session's chain buffers under the session's one bound, which each step
/// is lent (`Self::step`).
#[cfg(not(wz_round))]
struct GroupPlace<T> {
    dispatcher: MaybeUninit<GroupDispatcher>,
    run: Option<GroupRun<T>>,
}

/// One session of a group, beside its dispatcher in the group's place: its
/// parameters, its transport, the cells of its join as the session holds them (the JOIN its face
/// asks, where it says when it is next due, the meter it spaces what it receives on), the group's
/// stage as it reads it, where the walk of a datagram the transport keeps stopped, and its
/// beacon's and sweep's cadences on the clock's epoch.
#[cfg(not(wz_round))]
struct GroupRun<T> {
    params: MulticastParams,
    transport: T,
    shared: GroupShared,
    stage: Rc<dyn GroupTxAnswers>,
    resume: Option<GroupResume>,
    next_join_ms: u64,
    next_sweep_ms: u64,
    /// The transport did not open as the session's link: the first step reports the loss.
    lost_at_open: bool,
    /// Whether the last step's reads ended on their bound, where the socket may hold more.
    read_to_bound: bool,
    /// Whether the session has not stepped yet: the Router its first step is lent may still hold
    /// the chains of the members of a session before it, whose keys are this one's members' again.
    fresh: bool,
}

/// What one step of a group's session reads beside its place: the runtime's clock and the
/// session's epoch on it, the stop the session's close asks, the most datagrams the step reads,
/// and the read's reading of the clock.
#[cfg(not(wz_round))]
struct GroupTurn<'a, C: ClockSource + 'static> {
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
    fn of<K: ?Sized + DynSink>(
        runtime: &'a CoopRuntime<C>,
        clock: &'a CoopTime<C>,
        reads: &'a GroupReads<K, C>,
        most: core::num::NonZeroUsize,
        now_us: u64,
    ) -> Self {
        Self {
            runtime,
            clock,
            stop: &reads.shared.host().stop,
            most,
            now_us,
        }
    }
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource> GroupReads<K, C> {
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
    fn empty() -> alloc::boxed::Box<Self> {
        alloc::boxed::Box::new(Self {
            dispatcher: MaybeUninit::uninit(),
            run: None,
        })
    }

    /// Whether the place holds a session: from a build to the next leave.
    fn holds(&self) -> bool {
        self.run.is_some()
    }

    /// Whether the session's last step read to its bound; `false` while the place holds none.
    fn read_to_bound(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.read_to_bound)
    }

    /// Let go of the session the place holds, its transport with it, and keep the place.
    fn leave(&mut self) {
        if self.run.take().is_some() {
            // SAFETY: the dispatcher is built while a session is held (`Self::build`); the
            // session is marked gone first, so it is dropped once.
            unsafe { self.dispatcher.assume_init_drop() };
        }
    }
}

#[cfg(not(wz_round))]
impl<T> Drop for GroupPlace<T> {
    fn drop(&mut self) {
        self.leave();
    }
}

#[cfg(not(wz_round))]
impl<T: GroupTransport> GroupPlace<T> {
    /// Build the session `seed` holds in the place at `now_ms` on the session's epoch, the one
    /// it held let go of first: the dispatcher comes up where it lies and opens the transport as
    /// its link, and the first beacon and sweep are due at once. A transport that does not open
    /// is reported by the first step.
    fn build(&mut self, seed: GroupSessionSeed<T>, now_ms: u64) {
        self.leave();
        let GroupSessionSeed {
            config,
            mut transport,
            params,
            shared,
            stage,
            #[cfg(feature = "connectivity")]
            rows_held,
        } = seed;
        let dispatcher = MulticastDispatcher::new_in_place(&mut self.dispatcher, config);
        #[cfg(feature = "connectivity")]
        dispatcher.set_rows_held(Some(rows_held));
        let created = dispatcher.create();
        let lost_at_open = !perform_link_duties(dispatcher, &mut transport, created);
        self.run = Some(GroupRun {
            params,
            transport,
            shared,
            stage,
            resume: None,
            next_join_ms: now_ms,
            next_sweep_ms: now_ms,
            lost_at_open,
            read_to_bound: false,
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
    /// `transport/link/rx/max_message_size`, as a link's receive bounds it at each fragment.
    fn step<C: ClockSource + 'static, const SLOTS: usize, const CAP: usize, S>(
        &mut self,
        turn: GroupTurn<'_, C>,
        reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S>,
        events: &mut dyn EventSink,
    ) -> Option<MulticastOutcome>
    where
        S: ChainStaging<SLOTS, CAP>,
    {
        let Some(run) = self.run.as_mut() else {
            return Some(MulticastOutcome::Stopped);
        };
        // SAFETY: the dispatcher is built while a session is held (`Self::build`).
        let dispatcher = unsafe { self.dispatcher.assume_init_mut() };
        if core::mem::take(&mut run.fresh) {
            reasm.abort_every();
        }
        reasm.set_max_message_bytes(run.params.link_rx.max_message_size);
        if run.shared.take_join_ask() {
            run.next_join_ms = 0;
        }
        let outcome = run.step(dispatcher, reasm, &turn, events);
        match outcome {
            None => run.shared.publish_due(run.next_due_us(dispatcher, &turn)),
            Some(_) => {
                reasm.abort_every();
            }
        }
        outcome
    }
}

#[cfg(not(wz_round))]
impl<T: GroupTransport> GroupRun<T> {
    /// When the session next has work no datagram brings, as a reading of the runtime's clock:
    /// at once while a datagram the transport keeps is to be read on, else its beacon, and its
    /// sweep while the group holds a member or the stage's driver holds back a frame.
    fn next_due_us<C: ClockSource + 'static>(
        &self,
        dispatcher: &GroupDispatcher,
        turn: &GroupTurn<'_, C>,
    ) -> u64 {
        if self.resume.is_some() {
            return turn.runtime.clock().now_us();
        }
        let ticks = dispatcher.active_peers() > 0 || self.stage.holds();
        let due_ms = if ticks {
            self.next_join_ms.min(self.next_sweep_ms)
        } else {
            self.next_join_ms
        };
        turn.clock.us_at_ms(due_ms)
    }

    /// One step: the stop, the carrier, the frame the stage's driver holds, the beacon, then up
    /// to `turn.most` datagrams read, each walked into `events` as it is read, and the sweep on a
    /// step that read none. The order is the MCU image's loop's over a stage
    /// (`MulticastPump::step_reading`), whose comments say why each part stands where it does;
    /// everything the group sends leaves through the stage on the thread that sends it, so no pull
    /// seam is read and nothing is written here but the frame the socket refused, the beacon and
    /// the Close.
    fn step<C: ClockSource + 'static, const SLOTS: usize, const CAP: usize, S>(
        &mut self,
        dispatcher: &mut GroupDispatcher,
        reasm: &mut ReassemblyDispatcher<SLOTS, CAP, S>,
        turn: &GroupTurn<'_, C>,
        events: &mut dyn EventSink,
    ) -> Option<MulticastOutcome>
    where
        S: ChainStaging<SLOTS, CAP>,
    {
        if core::mem::take(&mut self.lost_at_open) {
            return Some(MulticastOutcome::LinkLost(LostCause::OsError));
        }
        let Self {
            params,
            transport,
            #[cfg(feature = "resource-snapshot")]
            shared,
            stage,
            resume,
            next_join_ms,
            next_sweep_ms,
            read_to_bound,
            ..
        } = self;
        // The stage's counters are the group's: its sends are counted there by its walk, and what
        // the session receives and beacons is counted there too.
        #[cfg(feature = "transport-stats")]
        let stats = stage.stats();
        #[cfg(not(feature = "transport-stats"))]
        let stats = &();
        // The low 32 bits of the microsecond clock: the meter reads spans modulo 2^32.
        #[cfg(feature = "resource-snapshot")]
        let tapped =
            wz_session_core::multicast_stats::IntervalTap::new(stats, Some(shared.meter()), || {
                turn.runtime.clock().now_us() as u32
            });
        #[cfg(feature = "resource-snapshot")]
        let stats = &tapped;

        if !dispatcher.is_running() {
            return Some(MulticastOutcome::Stopped);
        }
        if turn.stop.get() {
            // What the stage holds, a batch window's open frames among them, leaves ahead of the
            // Close, as zenoh-pico sends its batch before a transport message.
            stage.batch_flush();
            let _ = stage.offer_held();
            let mut dgram = [0u8; 2];
            if let Some(close) = encode_multicast_close_into_slice(&mut dgram)
                .ok()
                .and_then(|len| dgram.get(..len))
            {
                transport.send_to_group(close);
                stats.datagram_sent(close.len(), 1);
            }
            transport.service();
            let stopped = dispatcher.stop();
            perform_link_duties(dispatcher, &mut *transport, stopped);
            return Some(MulticastOutcome::Stopped);
        }
        if !transport.carrier_up() {
            let lost = dispatcher.notify_link_lost();
            perform_link_duties(dispatcher, &mut *transport, lost);
            return Some(MulticastOutcome::LinkLost(LostCause::OsError));
        }

        let now = turn.clock.ms_at(turn.now_us);
        // The frame the socket refused goes first, and the beacon waits behind it: the beacon
        // advertises the numbers the stage handed its driver, that frame's among them.
        let full = stage.offer_held();
        if now >= *next_join_ms && !full {
            // The JOIN the stage states, which a JOIN it sends ahead of an answer states too: a
            // batch window's open frames are handed to the driver first, so it advertises their
            // numbers as well.
            stage.write_join(&mut |join| {
                transport.send_to_group(join);
                stats.datagram_sent(join.len(), 1);
                true
            });
            *next_join_ms = now.saturating_add(params.join_interval_ms);
        }
        transport.service();

        let may_stop = transport.keeps_input();
        let mut received = false;
        let mut read: usize = 0;
        while read < turn.most.get() {
            let mut stopped = None;
            let took = transport.recv_with(&mut |bytes, src| {
                let walked_from = resume.take();
                // A kept datagram walked on from where it stopped was counted at its first walk.
                #[cfg(feature = "transport-stats")]
                if walked_from.is_none() {
                    stats.datagram_received(bytes.len());
                }
                stopped = dispatch_multicast_inbound_kept(
                    dispatcher,
                    reasm,
                    params,
                    GroupDatagram {
                        bytes,
                        src,
                        now_ms: now,
                    },
                    GroupWalk {
                        resume: walked_from,
                        may_stop,
                    },
                    events,
                    stats,
                );
            });
            if let Some(stopped) = stopped {
                transport.keep();
                *resume = Some(stopped);
                received |= took;
                break;
            }
            if !took {
                break;
            }
            received = true;
            read = read.saturating_add(1);
        }
        *read_to_bound = read == turn.most.get();
        if received {
            return None;
        }
        if now >= *next_sweep_ms {
            sweep_multicast_kept(dispatcher, reasm, now, &mut |event: IterationEvent<
                '_,
                '_,
            >| {
                events.event(event)
            });
            *next_sweep_ms = now.saturating_add(u64::from(GROUP_TICK_MS));
        }
        None
    }
}

/// What a group's read notes each event of the group's session against before it is handed out,
/// as only a group's events ask: the asks of its members, and its members.
#[cfg(not(wz_round))]
pub(super) struct GroupNotes<'a, K: ?Sized + DynSink, C: ClockSource> {
    reads: &'a GroupReads<K, C>,
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource + 'static> GroupNotes<'_, K, C> {
    /// Note `event` against the group: a member's ask answered ahead of the dispatch, and the
    /// member it admits or loses noted in the group's rows.
    pub(super) fn note(&self, event: &IterationEvent<'_, '_>) {
        answer_asks(event, &self.reads.shared, &self.reads.tx);
        note_members(event, self.reads.shared.host());
    }
}

/// What a group's pump lends for one step ([`GroupPump::lend`]), each part apart: the step, and
/// what the read's sink holds while the step runs, the notes its events are noted against and the
/// records they are handed out with.
#[cfg(not(wz_round))]
pub(super) struct GroupLent<'a, K: ?Sized + DynSink, C: ClockSource + 'static> {
    pub(super) step: GroupStep<'a, K, C>,
    pub(super) notes: GroupNotes<'a, K, C>,
    pub(super) records: &'a mut GroupRecords<K, C>,
}

/// How many datagrams a step of a group reads, and what the end of its reads leaves the next wait
/// (`GroupStep::run`).
#[cfg(not(wz_round))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepReads {
    /// Up to this many, reads that end on the bound leaving the group's mark of input
    /// (`GroupFace::took_input`): the socket may hold more, which the next read takes with no
    /// wait.
    UpTo(core::num::NonZeroUsize),
    /// The one datagram a wait found ready and the group's receive half kept
    /// (`GroupPump::read_ready`), with no mark left: the wait is level-triggered, so the next
    /// one tells whether the socket holds more, and no receive is asked of a socket that holds
    /// none.
    #[cfg(feature = "threads")]
    Ready,
}

#[cfg(not(wz_round))]
impl StepReads {
    /// The most datagrams the step reads, and whether reads that end on that bound leave the
    /// group's mark of input.
    fn bound(self) -> (core::num::NonZeroUsize, bool) {
        match self {
            Self::UpTo(most) => (most, true),
            #[cfg(feature = "threads")]
            Self::Ready => (core::num::NonZeroUsize::MIN, false),
        }
    }
}

/// What one receive of the half `rx` found after a wait found `ready` ready
/// (`GroupReceive::read_ready`), made only where `ready` holds the half's own input: `None`, and
/// nothing received, where it does not.
#[cfg(all(feature = "threads", not(wz_round)))]
fn ready_read(rx: &mut (dyn GroupReceive + 'static), ready: &[LinkWait]) -> Option<ReadyRead> {
    let on = rx.input_wait()?;
    ready
        .iter()
        .any(|wait| wait.on == on)
        .then(|| rx.read_ready())
}

/// One step of a group's session, lent apart from what its read hands the step's records out
/// with ([`GroupPump::lend`]), so the read's sink holds those while the step runs.
#[cfg(not(wz_round))]
pub(super) struct GroupStep<'a, K: ?Sized + DynSink, C: ClockSource + 'static> {
    runtime: &'a CoopRuntime<C>,
    clock: &'a CoopTime<C>,
    place: &'a mut GroupPlace<SessionLink>,
    reads: &'a GroupReads<K, C>,
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource + 'static> GroupStep<'_, K, C> {
    /// One step of the group's session at the read's reading `now_us` of the session's clock,
    /// reading the group's datagrams as `bound` says, each event it yields handed to `events` as
    /// it is read, so each datagram's records are handed out before the next is received. The
    /// group's mark of input (`GroupFace::took_input`) is left where the reads ended on a bound
    /// that leaves it, the socket then maybe holding more, and cleared otherwise. Whether the
    /// session ended at this step, its end left for the session to read. The members' chains are
    /// staged in `reasm`, the Router of the group's face.
    pub(super) fn run(
        self,
        events: &mut dyn EventSink,
        reasm: &mut SessionReassembly,
        bound: StepReads,
        now_us: u64,
    ) -> bool {
        let Self {
            runtime,
            clock,
            place,
            reads,
        } = self;
        let (most, marks) = bound.bound();
        let outcome = place.step(
            GroupTurn::of(runtime, clock, reads, most, now_us),
            reasm,
            events,
        );
        let Some(outcome) = outcome else {
            reads.shared.host().took.set(marks && place.read_to_bound());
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
/// session's lock (`CoopEngine::step_groups`), and so is its making and its leave; its receive
/// half alone, which no face shares, is waited in with that lock let go of.
/// It lies in the row of the group's place in the read slots' table, held by the holder of that
/// row's slot, and never moves: the holder builds it there from the seat the group's first join
/// owed the row, a session that ended is let go of with the place kept (`Self::let_go`), and each
/// join again builds its session in the same place (`Self::rejoin`). The slot is one heap place
/// and a few handles.
#[cfg(not(wz_round))]
pub(super) struct GroupPump<K: ?Sized + DynSink, C: ClockSource + 'static> {
    runtime: CoopRuntime<C>,
    /// The epoch the session's cadences are kept on, one for every join of the group.
    clock: CoopTime<C>,
    place: alloc::boxed::Box<GroupPlace<SessionLink>>,
    reads: GroupReads<K, C>,
    /// What each record is handed out with: the group's face, the sink of its replies, and the
    /// generation a member's query is answered under.
    records: GroupRecords<K, C>,
    /// The receive half of the session's transport, which a read waits in before a step.
    rx: Option<ReceiveHalf>,
}

#[cfg(not(wz_round))]
impl<K: ?Sized + DynSink, C: ClockSource + 'static> GroupPump<K, C> {
    /// The read slot of the group's first join, `seat`, its session built on `runtime`'s clock
    /// in a place of its own, the one place the group's joins take.
    pub(super) fn new(runtime: CoopRuntime<C>, seat: GroupSeat<K, C>) -> Self {
        let GroupSeat {
            seed,
            reads,
            records,
            rx,
        } = seat;
        let clock = CoopTime::new(&runtime);
        let mut place = GroupPlace::empty();
        place.build(seed, clock.ms_at(runtime.clock().now_us()));
        Self {
            runtime,
            clock,
            place,
            reads,
            records,
            rx: Some(rx),
        }
    }

    /// Take the group's next join, `seat`, into the slot: its session built in the place the
    /// last one lay in, that one let go of first if the slot still holds it.
    pub(super) fn rejoin(&mut self, seat: GroupSeat<K, C>) {
        let GroupSeat {
            seed,
            reads,
            records,
            rx,
        } = seat;
        let now_ms = self.clock.ms_at(self.runtime.clock().now_us());
        self.place.build(seed, now_ms);
        self.reads = reads;
        self.records = records;
        self.rx = Some(rx);
    }

    /// Whether the group's receive half waits in its receive (`Self::await_input`).
    pub(super) fn awaits_input(&self) -> bool {
        self.rx
            .as_ref()
            .is_some_and(|rx| rx.borrow().awaits_input())
    }

    /// Wait in the group's receive, for at most `timeout_us` of the session's clock past its
    /// reading `since_us`, for a member's datagram, kept for the step that follows to read first;
    /// what the group's own sender sent is dropped inside the wait (`GroupReceive::await_input`).
    /// Whether one was kept.
    pub(super) fn await_input(&mut self, timeout_us: u64, since_us: u64) -> bool {
        let Some(rx) = &self.rx else {
            return false;
        };
        let runtime = &self.runtime;
        rx.borrow_mut()
            .await_input(timeout_us, since_us, &mut || runtime.clock().now_us())
    }

    /// Whether the last step read as many datagrams as it was bound to.
    pub(super) fn read_to_bound(&self) -> bool {
        self.place.read_to_bound()
    }

    /// One receive of the group's half after a wait found `ready` ready, made in the row's slot
    /// with nothing of the session held (`ready_read`): `None` where the wait did not find the
    /// half's input, or the half was let go of.
    #[cfg(feature = "threads")]
    pub(super) fn read_ready(&mut self, ready: &[LinkWait]) -> Option<ReadyRead> {
        let rx = self.rx.as_ref()?;
        ready_read(&mut **rx.borrow_mut(), ready)
    }

    /// Whether the slot holds a session a read steps: from a join to the session's end.
    pub(super) fn holds_session(&self) -> bool {
        self.place.holds()
    }

    /// Let go of the session, which ended: its transport goes now, so the group's next join finds
    /// what it held of the stack's free, and the place stays for that join. The receive half goes
    /// with it: it holds the transport's socket and receive buffer (or, for a transport whose
    /// halves are one, the transport itself), which the next join claims again.
    pub(super) fn let_go(&mut self) {
        self.place.leave();
        self.rx = None;
    }

    /// A reading of the session's clock, for a step with none at hand.
    pub(super) fn now_us(&self) -> u64 {
        self.runtime.clock().now_us()
    }

    /// The step of the group's session, the notes its events are noted against, and the records
    /// they are handed out with, lent apart for one step: the read's sink holds the notes and the
    /// records while the step runs (`CoopEngine::step_group`).
    pub(super) fn lend(&mut self) -> GroupLent<'_, K, C> {
        let Self {
            runtime,
            clock,
            place,
            reads,
            records,
            ..
        } = self;
        let reads = &*reads;
        GroupLent {
            step: GroupStep {
                runtime,
                clock,
                place,
                reads,
            },
            notes: GroupNotes { reads },
            records,
        }
    }

    /// End the group's session: its stop asked, and its last step taken, which tells the group it
    /// leaves and ends its members' chains in `reasm`, the Router of the group's face. A stopped
    /// session's step sends its Close and reads nothing, so it is handed no sink of records. A
    /// slot whose session ended already has nothing to tell.
    pub(super) fn leave(mut self, reasm: &mut SessionReassembly) {
        if !self.holds_session() {
            return;
        }
        self.reads.shared.host().stop.set(true);
        let now_us = self.now_us();
        let turn = GroupTurn::of(
            &self.runtime,
            &self.clock,
            &self.reads,
            core::num::NonZeroUsize::MIN,
            now_us,
        );
        // A stopped step reads nothing: its sink adds no record walk to the sink table's.
        if let Some(outcome) =
            self.place
                .step(turn, reasm, &mut wz_session_core::driver_loop::Unread)
        {
            self.reads.end_with(outcome);
        }
    }
}

/// What the session's transport reads of the group (`wz_runtime_coop::transport`): each a reading
/// of the group's own.
impl<K: ?Sized + DynSink, C: ClockSource + 'static> GroupRecord for GroupFace<K, C> {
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

    #[cfg(feature = "query")]
    fn asks_queries(&self) -> bool {
        self.declarations().asks_queries()
    }

    #[cfg(feature = "queryable")]
    fn answer_sink(&self, generation: u64) -> Option<&dyn ResponseSink> {
        self.answers_as(generation)
            .then_some(self.replies() as &dyn ResponseSink)
    }

    #[cfg(feature = "connectivity")]
    fn member_rows(&self) -> usize {
        GroupFace::member_rows(self)
    }

    #[cfg(feature = "connectivity")]
    fn member_row(&self, at: usize) -> Option<FaceLinkRow> {
        GroupFace::member_row(self, at)
    }

    #[cfg(feature = "connectivity")]
    fn member_snapshots(&self) -> Vec<FaceSnapshot> {
        GroupFace::member_snapshots(self)
    }
}

/// What a group's driver waits with, held apart from the face so the driver, which the face's
/// stage holds, holds nothing of the face: the session's pace (its tasks, its clock and its
/// stack's waits), what the socket's room is waited on by, and the face's link, weakly, whose end
/// is the group's. Public as the type the stack's closed set holds names it
/// (`ComposedLinks::Closed`).
pub struct DriverPace {
    pace: Rc<dyn Pace>,
    room: Option<WaitOn>,
    link: GroupSender<alloc::boxed::Box<dyn GroupTransport>>,
}

/// A frame that waits for room on the group's socket runs the session's tasks, waits on the
/// socket and spends the session's clock; a group whose session let its link go has nothing to
/// wait for.
impl GroupTxPace for DriverPace {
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

/// What a group's session's event asks of the group before it is dispatched: a member's interest
/// in what is declared now has the group send a JOIN first, as zenoh-pico pushes one
/// (`asks_for_declarations`), and a member's ask for the session's keyexprs is answered ahead of
/// the session's other declarations (`GroupKeyexprAnswers`), as the tokio engine's group answers
/// both.
fn answer_asks<R: SessionRuntime, D: HeldFrame>(
    event: &IterationEvent<'_, '_>,
    shared: &JoinCells,
    tx: &GroupTxStage<R, D>,
) {
    if asks_for_declarations(event) {
        // Every answer is sent at once, these and the dispatch's after them, so the JOIN goes
        // ahead of them now: a member that asks as it joins has not admitted this session yet,
        // and drops a frame of no member it admitted.
        tx.join_ahead(shared);
        let mut keyexprs = shared.host().keyexprs.borrow_mut();
        keyexprs.asked(event);
        keyexprs.take_declarations(|reply| tx.enqueue_reply(MulticastReply::Declaration(reply)));
    }
}

/// Note the member a group's session's event admits or loses, each told to the session's
/// watchers of its faces (`connectivity`), before the event is dispatched.
fn note_members(event: &IterationEvent<'_, '_>, cells: &FaceCells) {
    let members = &cells.members;
    #[cfg(feature = "connectivity")]
    let events = &cells.events;
    match event {
        IterationEvent::MulticastPeerArrived(arrived) => {
            let member = MulticastMember {
                peer: arrived.peer,
                whatami: arrived.whatami,
                locator: arrived.locator,
            };
            // The session's member table has as many rows, so it admits no member past them.
            let mut rows = members.borrow_mut();
            let noted = rows.push(member);
            debug_assert!(noted, "a member past the group's rows was admitted");
            #[cfg(feature = "connectivity")]
            if let Some(row) = rows.last_place().filter(|_| noted) {
                events.came(row);
            }
        }
        IterationEvent::MulticastPeerLost(lost) => {
            let mut rows = members.borrow_mut();
            // Held untold before the row is let go of, which its departure then keeps.
            #[cfg(feature = "connectivity")]
            if let Some(row) = rows.place_of(&lost.peer) {
                events.went(row);
            }
            let _gone = rows.remove(&lost.peer);
            #[cfg(feature = "connectivity")]
            events.publish(&rows);
        }
        _ => {}
    }
}

/// The ABI's form of a key the session's tables name `form` on the wire, for a group told the
/// entity it names: the declaration's id and the rest of the key by its length, read against the
/// key handed beside it ([`WireKey::names_in`]), so the tables stay the one place the form lies
/// and nothing of the key is copied.
pub(super) fn wire_key_of(form: WireForm<'_>) -> WireKey {
    WireKey::aliased_tail(form.mapping, form.suffix.len())
}

/// One entity the session declared, as a group is told of it: its kind, its entity id, the key
/// it is declared on and how that key is named to the peers, the key its retraction names, and
/// the traffic it takes.
#[derive(Clone, Copy)]
pub(super) struct GroupEntity<'a> {
    pub(super) what: GroupDeclaration,
    pub(super) entity: EntityId,
    pub(super) keyexpr: &'a str,
    pub(super) wire: &'a WireKey,
    pub(super) retraction: Option<&'a RetractionKey>,
    pub(super) allowed_origin: Locality,
}

/// An entity the group was told of, and what its retraction is told by: the id it was announced
/// under and the key its retraction names.
struct AnnouncedEntity {
    entity: EntityId,
    what: GroupDeclaration,
    id: u64,
    mapping_id: ExprId,
    suffix: Option<String>,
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
/// `generation`, so the answer it is owed is the group's and no link's.
#[cfg(all(wz_round, feature = "queryable"))]
pub(super) fn dispatch<K: ?Sized + DynSink, C: ClockSource + 'static>(
    registry: super::RegistryLend,
    face: HeldFace,
    plane: PlacedRef<super::query::QueryPlane>,
    generation: u64,
) -> impl FnMut(IterationEvent<'_, '_>, &GroupReplies<K, C>) + 'static {
    use wz_session_core::response_sink::ResponseSink;
    move |event, replies| {
        let dispatched = registry.with(|registry| {
            plane.set_arriving(generation);
            registry.dispatch_event(face, event);
            registry.flush_pending_replies(face, replies);
            for (rid, qos) in registry.take_pending_final_rids(face) {
                if plane.with_holds(|holds| holds.owe(generation, rid, qos)) {
                    replies.send_response_final(rid, qos);
                }
            }
        });
        debug_assert!(dispatched.is_some(), "{}", super::UNLENT);
    }
}

/// The dispatch of a group whose session has no queryable: the registry's, with everything it
/// staged queued on the group at once.
#[cfg(all(wz_round, not(feature = "queryable")))]
pub(super) fn dispatch<K: ?Sized + DynSink, C: ClockSource + 'static>(
    registry: super::RegistryLend,
    face: HeldFace,
) -> impl FnMut(IterationEvent<'_, '_>, &GroupReplies<K, C>) + 'static {
    move |event, replies| {
        let dispatched = registry.with(|registry| registry.dispatch(face, event, replies));
        debug_assert!(dispatched.is_some(), "{}", super::UNLENT);
    }
}

#[cfg(all(test, feature = "connectivity"))]
mod told_tests {
    use super::*;

    fn member(first: u8) -> MulticastMember {
        MulticastMember {
            peer: MulticastPeerId::from_wire(&[first; 16]),
            whatami: Some(wz_session_core::WhatAmI::Peer),
            locator: core::net::SocketAddr::from(([127, 0, 0, 1], 7447)),
        }
    }

    /// A group joined holds no member; a member that goes, told to no listener, leaves its row and
    /// the members after it keep the order they came in; a member that never came is not handed
    /// back. Turned red by a row let go of out of order (the last row moved into its place).
    #[test]
    fn a_member_that_goes_keeps_the_order_of_the_others() {
        let mut rows = MemberRows::new();
        assert_eq!(rows.iter().count(), 0, "a group joined holds no member");
        for first in 1..=3 {
            assert!(rows.push(member(first)));
        }
        assert_eq!(rows.remove(&member(2).peer), Some(member(2)));
        assert_eq!(rows.remove(&member(9).peer), None, "no such member");
        let left: Vec<MulticastMember> = rows.iter().copied().collect();
        assert_eq!(left, [member(1), member(3)]);
        assert_eq!(rows.rows.len(), 2);
    }

    /// A member that comes to rows every one of which a member that stands holds is refused.
    /// Turned red by a push past the rows.
    #[test]
    fn a_member_past_full_rows_is_refused() {
        let mut rows = MemberRows::new();
        for first in 0..GROUP_MEMBERS {
            assert!(rows.push(member(u8::try_from(first).expect("a few members"))));
        }
        assert!(!rows.push(member(200)), "no row past members that stand");
        assert_eq!(rows.iter().count(), GROUP_MEMBERS);
    }

    /// A plane of the faces made in a box of its own, where it stays.
    fn plane() -> alloc::boxed::Box<FacePlane> {
        let mut place = alloc::boxed::Box::<FacePlane>::new_uninit();
        // SAFETY: the box's place is valid for writes of a plane and aligned for it, and the
        // plane stays there until the box drops it; `init_at` writes a whole plane.
        unsafe {
            FacePlane::init_at(core::ptr::NonNull::from(&mut *place).cast::<FacePlane>());
            place.assume_init()
        }
    }

    /// A gone member's row that holds a change its watchers are not told is given to no member
    /// that comes: at full rows that member finds none, and the row is what the group's admission
    /// counts (`rows_held`), so the group's session turns it away first. Once the change is told
    /// the row goes and a member takes its place. Turned red by a push that gives up a row that
    /// holds a change untold, or by `rows_held` counting a row that holds none.
    #[test]
    fn a_row_whose_departure_is_untold_is_given_to_no_member() {
        let plane = plane();
        let mut rows = MemberRows::new();
        assert!(rows.push(member(0)));
        let place = rows.place_of(&member(0).peer).expect("the member stands");
        let went = place.member;
        plane.went(&mut place.untold, went);
        assert_eq!(rows.remove(&member(0).peer), Some(member(0)));
        assert_eq!(rows.rows_held(), 1, "kept for its departure");
        for first in 1..GROUP_MEMBERS {
            assert!(rows.push(member(u8::try_from(first).expect("a few members"))));
        }
        assert_eq!(rows.rows_held(), 1, "a member that stands is no row held");
        assert!(!rows.push(member(200)), "no row is free of a change untold");
        assert_eq!(rows.take_untold(), Some((FaceEventKind::Down, member(0))));
        assert_eq!(rows.rows_held(), 0, "told, the row goes");
        assert!(rows.push(member(200)));
    }

    /// The rows of a join that ended whose changes are untold are taken over, gone, by the join
    /// that replaces it, counted as held until the change is told. Turned red by
    /// `keep_untold_of` copying nothing (the departure is lost) or every row (a member whose
    /// changes were all told kept).
    #[test]
    fn a_rejoin_keeps_the_rows_whose_changes_are_untold() {
        let plane = plane();
        let mut ended = MemberRows::new();
        assert!(ended.push(member(3)));
        assert!(ended.push(member(4)));
        let place = ended.place_of(&member(3).peer).expect("the member stands");
        let went = place.member;
        plane.went(&mut place.untold, went);
        let mut joined = MemberRows::new();
        joined.keep_untold_of(&ended);
        assert_eq!(joined.rows.len(), 1, "only the row holding a change untold");
        assert_eq!(joined.iter().count(), 0, "kept gone");
        assert_eq!(joined.rows_held(), 1);
        assert_eq!(joined.take_untold(), Some((FaceEventKind::Down, member(3))));
        assert_eq!(joined.rows.len(), 0, "told, the row goes");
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

#[cfg(test)]
mod split_tests {
    use super::*;
    use alloc::boxed::Box;
    use alloc::vec::Vec;

    /// The address a member's datagrams come from.
    fn member() -> SocketAddr {
        SocketAddr::from(([192, 0, 2, 7], 7447))
    }

    /// The half that sends: what it was handed, in order.
    struct Socket(Rc<RefCell<Vec<Vec<u8>>>>);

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

    /// The face's link, opened, the session's side of it over a half that failed or not, and what
    /// the link sent.
    fn joined(failed: bool) -> (FaceLink, GroupSide, Rc<RefCell<Vec<Vec<u8>>>>) {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let transport: Box<dyn GroupTransport> = Box::new(Socket(Rc::clone(&sent)));
        let mut link: FaceLink = GroupLink::new(transport);
        assert!(link.open());
        let side = GroupSide::new(&link, Box::new(Half { failed }));
        (link, side, sent)
    }

    /// The session's side of a group reads on the half split out of its transport, apart from the
    /// cell the face sends through, in either form: a reply sent through the face's link inside
    /// the read leaves on the socket, and a receive half that failed ends the link as a lost
    /// carrier does. Turned red by a side that reads through the face's cell (the send would find
    /// it held), or a carrier that does not read the half (`GroupSide::carrier_up`).
    #[test]
    fn a_reply_sent_inside_the_sessions_read_leaves_on_the_socket() {
        let (link, mut side, sent) = joined(false);
        let mut face = link.clone();
        let mut answered = None;
        assert!(side.recv_with(&mut |bytes, from| {
            assert_eq!((bytes, from), (&b"ask"[..], member()));
            answered = Some(face.try_send_to_group(b"reply"));
        }));
        assert_eq!(answered, Some(GroupSend::Sent));
        assert_eq!(sent.borrow().as_slice(), [b"reply".to_vec()]);
        assert!(side.carrier_up());
        let (_link, broken, _sent) = joined(true);
        assert!(!broken.carrier_up(), "a failed receive half ends the link");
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

    /// A receive half on socket 7 that answers each ready read with `answer`, and counts them.
    #[cfg(feature = "threads")]
    struct Ready {
        answer: ReadyRead,
        reads: usize,
    }

    #[cfg(feature = "threads")]
    impl GroupReceive for Ready {
        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }

        fn input_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(7))
        }

        fn read_ready(&mut self) -> ReadyRead {
            self.reads += 1;
            self.answer
        }

        fn close(&mut self) {}
    }

    /// A ready read receives once from a half whose own input the wait found ready, and answers
    /// what the half found; a wait that found only another input does not read the half. Turned
    /// red by a read that asks every group's half whatever the wait found (`ready_read` without
    /// its match), a receive that answers nothing for each group the wait did not find.
    #[cfg(feature = "threads")]
    #[test]
    fn a_ready_read_reads_only_the_half_whose_input_the_wait_found() {
        let mut half = Ready {
            answer: ReadyRead::Kept,
            reads: 0,
        };
        let other = [LinkWait::input(WaitOn::Socket(8))];
        assert_eq!(ready_read(&mut half, &other), None);
        assert_eq!(half.reads, 0, "another input's wait reads nothing");
        let both = [
            LinkWait::input(WaitOn::Socket(8)),
            LinkWait::input(WaitOn::Socket(7)),
        ];
        assert_eq!(ready_read(&mut half, &both), Some(ReadyRead::Kept));
        assert_eq!(half.reads, 1);
        half.answer = ReadyRead::Nothing;
        assert_eq!(ready_read(&mut half, &both), Some(ReadyRead::Nothing));
        assert_eq!(half.reads, 2);
    }

    /// A step bound to a number leaves the mark of input where its reads end on it; the step of
    /// one ready datagram reads that one and leaves no mark, so a quiet run's next wait tells
    /// whether more is queued. Turned red by a ready step that marks (`StepReads::bound`), which
    /// would end the quiet run at each datagram, or one that reads past its datagram.
    #[test]
    fn a_ready_step_reads_one_datagram_and_leaves_no_mark() {
        let most = core::num::NonZeroUsize::MIN.saturating_add(15);
        assert_eq!(StepReads::UpTo(most).bound(), (most, true));
        #[cfg(feature = "threads")]
        assert_eq!(
            StepReads::Ready.bound(),
            (core::num::NonZeroUsize::MIN, false)
        );
    }

    /// The facts of a group that runs over a stack that gives its input a wait, due at 900.
    #[cfg(feature = "threads")]
    fn running() -> RunFacts {
        RunFacts {
            seat_owed: false,
            ask_owed: false,
            holds_input: false,
            runs: true,
            input: Some(WaitOn::Socket(7)),
            due_us: Some(900),
        }
    }

    /// A group stays in a quiet read's run with its input and its due, a group waiting to be
    /// joined again with its due alone, and either with nothing due with no bound; a group that
    /// owes a whole read anything keeps the run from being entered or ends it. Turned red by a run
    /// that keeps a group whose row owes its session, whose join owes its ask, whose socket may
    /// hold more, which is due, or whose stack gives its input no wait (`run_entry`): each is
    /// served by a whole read alone, which the run would wait past.
    #[cfg(feature = "threads")]
    #[test]
    fn a_group_stays_in_a_quiet_run_only_while_it_owes_a_whole_read_nothing() {
        let input = Some(WaitOn::Socket(7));
        assert_eq!(run_entry(running(), 100), Some((input, 900)));
        assert_eq!(
            run_entry(
                RunFacts {
                    due_us: None,
                    ..running()
                },
                100
            ),
            Some((input, u64::MAX)),
            "a running group with nothing due"
        );
        let ended = RunFacts {
            runs: false,
            input: None,
            ..running()
        };
        assert_eq!(
            run_entry(ended, 100),
            Some((None, 900)),
            "a group waiting to be joined again, its join's time its due"
        );
        assert_eq!(
            run_entry(
                RunFacts {
                    due_us: None,
                    ..ended
                },
                100
            ),
            Some((None, u64::MAX)),
            "a group that is joined no more"
        );
        for (refused, what) in [
            (
                RunFacts {
                    seat_owed: true,
                    ..running()
                },
                "a row owed its session",
            ),
            (
                RunFacts {
                    ask_owed: true,
                    ..running()
                },
                "a join owed its ask",
            ),
            (
                RunFacts {
                    holds_input: true,
                    ..running()
                },
                "a socket that may hold more",
            ),
            (
                RunFacts {
                    due_us: Some(100),
                    ..running()
                },
                "a group due now",
            ),
            (
                RunFacts {
                    due_us: Some(0),
                    ..running()
                },
                "a group due at once",
            ),
            (
                RunFacts {
                    input: None,
                    ..running()
                },
                "a stack that gives no wait",
            ),
        ] {
            assert_eq!(run_entry(refused, 100), None, "{what}");
        }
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
mod place_tests {
    use super::*;
    use wz_runtime_coop::reassembly_rx::{mcu_reassembly, CoopReassembly, Fragment, IngestOutcome};
    use wz_session_core::extfragment::FragmentMarkers;
    use wz_session_core::multicast_dispatch::multicast_chain_key;
    use wz_session_core::multicast_params::GroupJoinRule;
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
    use wz_session_core::sn::mask_from_res;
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

        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }
    }

    /// A sink that takes every event and keeps none.
    struct Quiet;

    impl EventSink for Quiet {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {}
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

    /// What a stage's driver waits with in these tests, which send nothing through it.
    struct Idle;

    impl GroupTxPace for Idle {
        fn pass(&self) {}

        fn now_us(&self) -> u64 {
            0
        }

        fn wait_writable(&self, _wait_us: u64) -> bool {
            true
        }

        fn ended(&self) -> bool {
            false
        }
    }

    /// The stage of a group the tests send nothing through, over a socket of its own, as the
    /// session reads it: no frame held, every number at its start.
    fn idle_stage() -> Rc<dyn GroupTxAnswers> {
        type Runtime =
            super::super::LinkRuntime<Frozen, dyn wz_session_core::link::BoxedLinkDriver>;
        let socket = Socket(Rc::new(RefCell::new(Wire::default())));
        let (_link, stage) = GroupTxStage::<Runtime, _>::joined(
            socket,
            &params(),
            &SessionLimits::BUILD,
            |_link| Idle,
            <dyn wz_session_core::link::BoxedLinkDriver as wz_runtime_coop::session_drive::HoldsLink<
                _,
                _,
            >>::hold,
        )
        .expect("the heap takes the driver");
        stage.answers()
    }

    /// A join's session over `wire`, sharing the cells `shared` with its face.
    fn seed(wire: &Rc<RefCell<Wire>>, shared: &GroupShared<()>) -> GroupSessionSeed<Socket> {
        GroupSessionSeed {
            config: MulticastConfig::new(5_000),
            transport: Socket(Rc::clone(wire)),
            params: params(),
            shared: shared.unnamed(),
            stage: idle_stage(),
            #[cfg(feature = "connectivity")]
            rows_held: RowsHeld::default(),
        }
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
            }
        }

        fn step(&self, place: &mut GroupPlace<Socket>) -> Option<MulticastOutcome> {
            place.step(
                GroupTurn {
                    runtime: &self.runtime,
                    clock: &self.clock,
                    stop: &self.stop,
                    most: core::num::NonZeroUsize::MIN,
                    now_us: 0,
                },
                &mut *self.router.borrow_mut(),
                &mut Quiet,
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
    /// JOIN ask (`GroupPlace::step`), publishes no due, or a build that keeps the last session.
    #[test]
    fn a_session_in_its_place_beacons_at_its_first_step_and_an_asked_join_and_is_built_again_there()
    {
        let shell = Shell::new();
        let first = Rc::new(RefCell::new(Wire::default()));
        let shared = GroupShared::new(());
        let mut place = GroupPlace::empty();
        place.build(seed(&first, &shared), 0);
        assert_eq!(shared.due_us(), None, "due at once until it has stepped");

        assert!(shell.step(&mut place).is_none());
        assert_eq!(taken(&first), ["join"], "the first beacon");
        // The clock stands at zero, so the next beacon is one interval away.
        assert_eq!(shared.due_us(), Some(1_000_000));

        assert!(shell.step(&mut place).is_none());
        assert_eq!(taken(&first), ["join"], "CONTROL: no beacon is due");

        shared.ask_join();
        assert!(shell.step(&mut place).is_none());
        assert_eq!(taken(&first), ["join", "join"], "the JOIN asked for");

        let second = Rc::new(RefCell::new(Wire::default()));
        let again = GroupShared::new(());
        place.build(seed(&second, &again), 0);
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
        assert_eq!(again.due_us(), Some(1_000_000));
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
        let shared = GroupShared::new(());
        let mut place = GroupPlace::empty();
        place.build(seed(&first, &shared), 0);
        assert!(shell.step(&mut place).is_none());

        place.leave();
        assert!(!place.holds());
        assert_eq!(Rc::strong_count(&first), 1, "the transport was let go of");
        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::Stopped),
            "an empty place steps nothing"
        );

        place.build(seed(&second, &shared), 0);
        assert!(place.holds());
        assert!(shell.step(&mut place).is_none());
        assert_eq!(taken(&second), ["join"], "the next session beacons");
        assert_eq!(taken(&first), ["join"], "the first hears nothing more");
    }

    /// A stopped session tells the group it leaves with a Close after its beacon and releases its
    /// link; a link that did not open ends the session at its first step with nothing sent; a
    /// carrier that went away ends it with no Close. Turned red by a stop that sends no Close or
    /// releases nothing (`GroupRun::step`), a first step that does not report the open's loss,
    /// or a lost carrier that is not read.
    #[test]
    fn a_stopped_session_sends_its_close_and_a_link_not_opened_or_gone_ends_it() {
        let shell = Shell::new();
        let shared = GroupShared::new(());
        let mut place = GroupPlace::empty();

        let wire = Rc::new(RefCell::new(Wire::default()));
        place.build(seed(&wire, &shared), 0);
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
        place.build(seed(&refused, &shared), 0);
        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::LinkLost(LostCause::OsError))
        );
        assert!(
            taken(&refused).is_empty(),
            "a link not opened is sent nothing"
        );

        let gone = Rc::new(RefCell::new(Wire::default()));
        place.build(seed(&gone, &shared), 0);
        assert!(shell.step(&mut place).is_none());
        gone.borrow_mut().carrier_down = true;
        assert_eq!(
            shell.step(&mut place),
            Some(MulticastOutcome::LinkLost(LostCause::OsError))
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
        let shared = GroupShared::new(());
        let mut place = GroupPlace::empty();

        let mut first = seed(&wire, &shared);
        first.params.link_rx.max_message_size = 100;
        place.build(first, 0);
        assert!(shell.step(&mut place).is_none());
        assert_eq!(shell.router.borrow().max_message_bytes(), 100);

        let mut second = seed(&wire, &shared);
        second.params.link_rx.max_message_size = 200;
        place.build(second, 0);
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
        let shared = GroupShared::new(());
        let mut place = GroupPlace::empty();
        place.build(seed(&wire, &shared), 0);
        assert!(shell.step(&mut place).is_none());
        shell.open_chain(0);
        assert!(shell.step(&mut place).is_none());
        assert_eq!(
            shell.router.borrow().active_chains(),
            1,
            "CONTROL: a session that runs on keeps its member's chain"
        );

        place.build(seed(&wire, &shared), 0);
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

    /// A group's driver waits for its socket's room with the stack's waits, which the session's
    /// pace holds: the wait is the stack's on the handle the face named, for the time the driver
    /// asked, answered as the stack answers; a socket that names no room is written with no wait
    /// asked. Turned red by a pace that waits on another handle, for another time, or answers other
    /// than its stack (`ClockPace::wait_room`), or a driver that waits past the pace.
    #[test]
    fn a_drivers_wait_for_room_is_the_stacks_through_the_sessions_pace() {
        use core::sync::atomic::Ordering::Relaxed;

        let rooms = alloc::sync::Arc::new(Rooms::default());
        let link = GroupLink::new(alloc::boxed::Box::new(Socket(Rc::new(RefCell::new(
            Wire::default(),
        )))) as alloc::boxed::Box<dyn GroupTransport>);
        let pace = |room| DriverPace {
            pace: Rc::new(ClockPace {
                clock: Frozen,
                waits: Waits(alloc::sync::Arc::clone(&rooms)),
            }),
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
