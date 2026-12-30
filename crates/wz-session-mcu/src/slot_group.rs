// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The group plane of the client node on the slot profile: a multicast group the node is a member
//! of, beside the sessions it dials and accepts, with no allocator.
//!
//! A group has no handshake and no session with anyone: a member announces itself with a JOIN
//! beacon, admits the members whose beacons it hears, and puts what it publishes on the group for
//! all of them. So the node's plane is one task, [`crate::group_drive`]'s pump over a
//! [`GroupTransport`] in a cell of a [`MulticastSlots`] table the image declared, and what the
//! node does with what the group carries is what it does with what a session carries: the
//! datagrams of the group become the same [`IterationEvent`]s, fanned to the same observer (the
//! subscriptions the image registered), and the node's publishers put on the group by the same
//! [`Publishing`] that puts on a session: the same arrival processes, the same catch-up, the same
//! count of how late a put was.
//!
//! ## What the group carries
//!
//! In a build with no allocator the group's outbound vocabulary is the literal Put (the offer of
//! `multicast_tx_offer_put_literal`): the replies a queryable writes, the request a querier asks
//! with and the answer a token gives to an interest are heap-only forms in the shared emit, so a
//! node that has a group carries PUBLISHERS and SUBSCRIPTIONS and no more (the node declaration
//! refuses the rest, by name, where it is written). Inbound, a group's Frame is a lent record
//! like a session's, so a subscription keeps the latest sample of any member's put.
//!
//! One group is one set of peer tables for every member: an alias a member declares
//! (`DeclKexpr`) is an id of the whole group, not of that member. A put that names its key in full
//! (a literal, which is what a member that declares nothing sends, as zenoh-pico's multicast
//! peer does) is unaffected; two members that alias different keys under one id are not told
//! apart, which is the shared table's limit and is stated here rather than discovered.
//!
//! ## What it owns
//!
//! The members the group has, counted from the arrivals and departures the pump reports
//! ([`GroupState::members`]); how many puts each publisher offered (counted in the
//! [`PublishCounts`] the image gives it, the node's sessions' own); and when the group is lost (its receiver failed) or could not be joined, the node tries again a
//! second later, as the connect manager does for a dial.
//!
//! This module does not link `alloc`.

use core::cell::{Cell, RefCell};

use wz_runtime_coop::group_transport::GroupTransport;
use wz_runtime_coop::{ClockSource, CoopLocalJoinHandle, CoopLocalSet, CoopRuntime, CoopTime};
use wz_runtime_core::TimeSource;
use wz_session_core::driver_loop::IterationEvent;
use wz_session_core::limits::SessionLimits;
use wz_session_core::multicast_dispatch::{MulticastConfig, MulticastDispatcher};
use wz_session_core::multicast_params::{MulticastOutcome, MulticastParams};
use wz_session_core::multicast_tx::{multicast_tx_offer_put_literal, MulticastTxOffer};
use wz_session_core::peer_tables::PeerTables;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::slot_observer::{ObserverCell, Requesters};
use wz_session_core::transport_refusal::LinkOpenError;
use wz_session_core::WhatAmI;

use crate::app_layer::NoReplies;
use crate::group_drive::{multicast_pump_task, MulticastRef, MulticastSession, MulticastSlots};
use crate::slot_client::DocumentSinks;
use crate::slot_plane::{Plane, PlaneContext, PlaneRunning};
use crate::slot_publisher::{Body, Publication, PublishCounts, Publishing};
use crate::slot_schedule::Outcome;

/// How long after a group was lost, or could not be joined, the node tries to join it again.
pub const REJOIN_MS: u64 = 1_000;

/// The sequence-number resolution a group's members agree on, as its JOINs advertise it. There is
/// no negotiation on a group: a JOIN that advertises another is refused, so this is the value the
/// stock peers share (zenoh-pico's `Z_SN_RESOLUTION`, `0x02`, the 28-bit ring).
pub const GROUP_SN_RESOLUTION: u8 = 0x02;

// The group's width is a constant of the image, not a value an open is handed, so the test every
// open makes of a width holds it to the build's `sn-resolution` domain when the image is compiled.
const _: () = assert!(
    wz_session_core::sn::sn_resolution_admitted(
        wz_session_core::policy::SnResolution::from_wire_code(GROUP_SN_RESOLUTION)
    )
    .is_ok(),
    "the group's sequence-number width is outside the build's sn-resolution domain"
);

// The KeepAlives a group of zenoh-pico's rule sends in a lease are the build's limit
// (`group_params`), so the count every open refuses is refused when the image is compiled, under the
// rule and the pace the image starts its sessions from.
#[cfg(feature = "transport-keepalive")]
const _: () = {
    use wz_session_core::policy::{GroupJoinRule, KeepAlivePace};
    use wz_session_core::policy_binding::PolicyValue;
    assert!(
        matches!(
            <GroupJoinRule as PolicyValue>::DEFAULT,
            GroupJoinRule::Zenoh
        ) || wz_session_core::lease::pace_keeps_lease(
            SessionLimits::BUILD.pico_keepalives_per_lease() as u32,
            <KeepAlivePace as PolicyValue>::DEFAULT,
        ),
        "PICO_KEEPALIVES_PER_LEASE KeepAlives paced by the tick leave the group silent for its lease"
    );
};

/// The batch a group's members agree on, in bytes: a JOIN that advertises another is refused, and
/// a put whose frame is longer leaves as a fragment chain. zenoh-pico's `BATCH_MULTICAST_SIZE`.
pub const GROUP_BATCH_BYTES: u16 = 2_048;

/// What the group plane keeps between its task and the program's loop, in storage the image
/// declares: the peer tables its pump dispatches against and the members it has. One `static`
/// whose initial value is all zero bytes, so it is `.bss`.
pub struct GroupState {
    peers: RefCell<PeerTables>,
    members: Cell<u32>,
    joins: Cell<u32>,
    refused: Cell<u32>,
    turned_away: Cell<u32>,
    chains_dropped: Cell<u32>,
    untaken: Cell<u32>,
}

// SAFETY: the profile's rule: one thread drives the node, and the pump task (which writes) and the
// program's loop (which reads) run on it, never at the same moment.
unsafe impl Sync for GroupState {}

impl GroupState {
    /// A state with no members and empty peer tables.
    pub const fn new() -> Self {
        Self {
            peers: RefCell::new(PeerTables::new_static()),
            members: Cell::new(0),
            joins: Cell::new(0),
            refused: Cell::new(0),
            turned_away: Cell::new(0),
            chains_dropped: Cell::new(0),
            untaken: Cell::new(0),
        }
    }

    /// The members the group has now: the peers whose JOIN was admitted and who have neither said
    /// Close nor outlived their lease.
    pub fn members(&self) -> u32 {
        self.members.get()
    }

    /// How many times the group was joined: once at the start, and again after each loss.
    pub fn joins(&self) -> u32 {
        self.joins.get()
    }

    /// How many times a join was refused (no socket, no route, no cell, no task).
    pub fn join_refused(&self) -> u32 {
        self.refused.get()
    }

    /// How many JOINs the group's member table turned away because every row held a member, in the
    /// group's current join (it starts again at none with each join, as the members do). A peer
    /// that is turned away announces itself again each join interval, so this counts beacons: a
    /// number above none is the table being full, which nothing else says.
    pub fn members_turned_away(&self) -> u32 {
        self.turned_away.get()
    }

    /// How many chains of a member's put the group's reassembly gave up since the node started:
    /// dropped at ingest (one longer than the reassembly slot, out of order, refused for room) or
    /// evicted past its deadline. A put cut into a chain that never comes whole is said nowhere
    /// else.
    pub fn chains_dropped(&self) -> u32 {
        self.chains_dropped.get()
    }

    /// Take what the pump reports of the group: a member that arrived or left, and the chains its
    /// reassembly gave up.
    fn heard(&self, event: &IterationEvent<'_, '_>) {
        match event {
            IterationEvent::MulticastPeerArrived(_) => self.member_arrived(),
            IterationEvent::MulticastPeerLost(_) => self.member_lost(),
            IterationEvent::ReassemblyDropped(_) => self.chains_given_up(1),
            IterationEvent::ReassemblyTimeout(chains) => {
                self.chains_given_up(u32::try_from(*chains).unwrap_or(u32::MAX));
            }
            _ => {}
        }
    }

    /// How many puts of the group's members no subscription of the node took since the node
    /// started: on a key it does not subscribe to, refused by its key gate, or dropped before any
    /// match (a key that does not resolve). The receive path delivers such a put to no one and
    /// says it nowhere else.
    pub fn pushes_untaken(&self) -> u32 {
        self.untaken.get()
    }

    /// Count the pushes of one event no subscription took, as the observer's dispatch says them.
    fn pushes_left(&self, pushes: usize) {
        self.untaken.set(
            self.untaken
                .get()
                .saturating_add(u32::try_from(pushes).unwrap_or(u32::MAX)),
        );
    }

    fn chains_given_up(&self, chains: u32) {
        self.chains_dropped
            .set(self.chains_dropped.get().saturating_add(chains));
    }

    fn member_arrived(&self) {
        self.members.set(self.members.get().saturating_add(1));
    }

    fn member_lost(&self) {
        self.members.set(self.members.get().saturating_sub(1));
    }
}

impl Default for GroupState {
    fn default() -> Self {
        Self::new()
    }
}

/// How a stack opens the transport of the group: the socket bound and joined, out of whatever the
/// stack keeps for it. The group's counterpart of `Bind`, which takes the locator a dial names;
/// the group a node joins is the one the image states, so there is nothing to pass.
pub trait GroupBind<T> {
    /// A transport joined to the group, or why the stack could not give one
    /// ([`LinkOpenError::Exhausted`] for no socket, [`LinkOpenError::Refused`] for a group the
    /// kernel would not let it join).
    fn bind(&mut self) -> Result<T, LinkOpenError>;
}

/// The timing of a group session, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupTiming {
    /// The lease the node advertises in its JOIN and holds the other members for.
    pub lease_ms: u64,
    /// The time between two JOIN beacons.
    pub join_interval_ms: u64,
    /// The cadence of the sweep that evicts members past their lease.
    pub tick_ms: u64,
}

impl GroupTiming {
    /// zenoh's own: a lease of ten seconds, a beacon every 2.5 s, a sweep every second.
    pub const ZENOH: Self = Self {
        lease_ms: 10_000,
        join_interval_ms: 2_500,
        tick_ms: 1_000,
    };
}

/// The parameters a node of zenoh id `zid` advertises on the group, with `timing`, under
/// `policy`, the node's snapshot: the parameters carry it to the group's drive loop, and the
/// queue its session is made with is made from it.
fn group_params(zid: SessionZid, timing: &GroupTiming, policy: &SessionPolicy) -> MulticastParams {
    // The node's image resolves no limits snapshot of its own: the build's limits are the ones
    // its group runs with, named here, and its queue and machines read them from the parameters.
    let limits = wz_session_core::limits::SessionLimits::BUILD;
    MulticastParams {
        whatami: WhatAmI::Peer,
        zid,
        lease_ms: timing.lease_ms,
        join_interval_ms: timing.join_interval_ms,
        seq_num_res: GROUP_SN_RESOLUTION,
        req_id_res: GROUP_SN_RESOLUTION,
        batch_size: GROUP_BATCH_BYTES,
        is_qos: false,
        compression: false,
        tx_queue: TxQueueConf::of_snapshot(policy, &limits),
        link_rx: LinkRxConf::default(),
        // The MCU session is zenoh-pico's.
        // zenoh-pico states no cap on a group's members; the table the image declares
        // (`MEMBERS`) is the bound.
        max_sessions: None,
        policy: *policy,
        limits,
    }
}

/// The publishers of a group, played by the same [`Publishing`] a session's are, one round per
/// drain of the pump's outbound seam: the seam is drained until it says `None`, which is the end of
/// the round, and the next call starts the next one.
struct GroupPublisher<const P: usize> {
    publishing: Publishing<P>,
    in_round: bool,
}

impl<const P: usize> GroupPublisher<P> {
    const fn new() -> Self {
        Self {
            publishing: Publishing::new(),
            in_round: false,
        }
    }

    /// The next publication to offer at `now_ms` in this round, or `None` at its end.
    fn next(&mut self, now_ms: u64, items: &[Publication]) -> Option<usize> {
        if !self.in_round {
            self.publishing.begin_round(now_ms, items);
            self.in_round = true;
        }
        let next = self.publishing.next(now_ms, items);
        self.in_round = next.is_some();
        next
    }

    /// The put of publication `at` went as `outcome` at `now_ms`.
    fn settle(&mut self, at: usize, now_ms: u64, outcome: Outcome, counts: &PublishCounts<P>) {
        self.publishing.settle(at, now_ms, outcome, counts);
    }

    /// The offer of the next put at `now_ms`, counted in `counts`, or `None` at the end of the
    /// round. A put the wire cannot carry is refused and the round goes on, and so is a body made
    /// for each put: the group's offer borrows its bytes for as long as the pump holds it, which a
    /// body made in the node's one buffer cannot give, so the node declaration refuses one on a node
    /// with a group and the image asserts the same of the constants it was generated.
    fn offer(
        &mut self,
        now_ms: u64,
        items: &[Publication],
        counts: &PublishCounts<P>,
    ) -> Option<MulticastTxOffer<'static>> {
        loop {
            let at = self.next(now_ms, items)?;
            // A place the round names is one of `items`; one that were not is refused as a
            // put the wire cannot carry.
            let offer = items.get(at).and_then(|item| match item.body {
                Body::Text(text) => multicast_tx_offer_put_literal(item.key, text.as_bytes()),
                Body::Made { .. } => None,
            });
            match offer {
                Some(offer) => {
                    self.settle(at, now_ms, Outcome::Sent, counts);
                    return Some(offer);
                }
                None => self.settle(at, now_ms, Outcome::Refused, counts),
            }
        }
    }
}

/// What the group's task is made of besides its pump: the state it shares with the loop, the
/// observer its events are dispatched to and the snapshots it states to that observer and holds
/// its requesters to, the clock its offers read, and what it publishes and counts. Plain values
/// the task's two callbacks are built from ([`group_task`]).
struct GroupTaskParts<C: ClockSource + 'static, const P: usize> {
    state: &'static GroupState,
    observer: &'static ObserverCell<DocumentSinks>,
    policy: SessionPolicy,
    limits: SessionLimits,
    clock: CoopTime<C>,
    publications: [Publication; P],
    counts: &'static PublishCounts<P>,
}

/// The group's session as a task: the pump driven by its two callbacks, the events it raises
/// (dispatched to the node's observer, counting the members that come and go) and the puts it
/// offers (the publishers of the declaration, one round per drain).
///
/// The callbacks are made HERE, from [`GroupTaskParts`], so that the task is a function of two
/// named types and its future is a type that [`group_task_cell_bytes`] can name: a closure a caller
/// made has a type no one else can write, and a cell derived from it could not be declared.
fn group_task<C, T, const MEMBERS: usize, const P: usize>(
    pump: MulticastRef<C, T, MEMBERS>,
    parts: GroupTaskParts<C, P>,
) -> impl core::future::Future<Output = MulticastOutcome>
where
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
{
    let GroupTaskParts {
        state,
        observer,
        policy,
        limits,
        clock,
        publications,
        counts,
    } = parts;
    let mut requesters = Requesters::<NoReplies, NoReplies>::with_limits(&limits);
    // The group is a face of its own: its answer to a query it cannot resolve is its policy's,
    // stated once for the group's tables.
    state
        .peers
        .borrow_mut()
        .queries
        .set_unanswerable_final(policy.query_unanswerable_final());
    let on_event = move |event: IterationEvent<'_, '_>| {
        state.heard(&event);
        // The cell lends nothing only before its install or to a dispatch from inside a
        // dispatch; the one task never makes either, and the event then has no observer.
        if let Some(mut observer) = observer.try_borrow_mut() {
            let mut peers = state.peers.borrow_mut();
            // A member's Interest and query are read and answered with nothing: the group's task
            // has no writer of declarations or replies onto the group, so an answer has nowhere
            // to go.
            let untaken = observer.dispatch_event(
                &mut (),
                &mut peers,
                &mut requesters,
                event,
                &wz_session_core::declare_reply_sink::Unanswered,
                &wz_session_core::declare_reply_sink::Unanswered,
            );
            state.pushes_left(untaken);
        }
    };
    let mut publisher = GroupPublisher::<P>::new();
    let next_tx = move || publisher.offer(clock.now_monotonic_ms(), &publications, counts);
    multicast_pump_task(pump, on_event, next_tx, || false)
}

/// The bytes of the task cell that holds a group's task (`group_task`) over these types, as a
/// constant of them: the size an image declares for its runtime's cells, so that a group that
/// grows (more publications, a larger member table) is a number that follows and not a spawn the
/// runtime refuses.
pub const fn group_task_cell_bytes<C, T, const MEMBERS: usize, const P: usize>() -> usize
where
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
{
    wz_runtime_coop::executor::cell_bytes_of(group_task::<C, T, MEMBERS, P>)
}

/// A node's group: the table its pump lives in, the state it shares with the loop, how the stack
/// joins the group, what the node publishes on it, and its timing.
pub struct SlotGroup<C, T, B, const MEMBERS: usize, const P: usize>
where
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
    B: GroupBind<T>,
{
    /// The table the group's session is put in: one cell, the group's.
    pub slots: &'static MulticastSlots<C, T, MEMBERS, 1>,
    /// What the group keeps for the loop.
    pub state: &'static GroupState,
    /// How the group is joined.
    pub bind: B,
    /// What the node puts on the group, and how often.
    pub publications: [Publication; P],
    /// Where the puts are counted: the counts of the node's sessions' puts, so a publication that
    /// goes out on a session and on the group is one count of puts that went out.
    pub counts: &'static PublishCounts<P>,
    /// The timing of the session.
    pub timing: GroupTiming,
}

/// A [`SlotGroup`] that has started: it holds the group's task and joins again when it ends.
pub struct SlotGroupRunning<C, T, B, const MEMBERS: usize, const P: usize>
where
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
    B: GroupBind<T>,
{
    plane: SlotGroup<C, T, B, MEMBERS, P>,
    runtime: CoopRuntime<C>,
    observer: &'static ObserverCell<DocumentSinks>,
    zid: SessionZid,
    /// The node's snapshot, which each session the group joins with is made from.
    policy: SessionPolicy,
    /// The node's limits, which the group's peer tables are held to at each join.
    limits: SessionLimits,
    task: Option<CoopLocalJoinHandle<MulticastOutcome>>,
    join_at_ms: u64,
}

impl<C, T, B, const MEMBERS: usize, const P: usize> Plane<C> for SlotGroup<C, T, B, MEMBERS, P>
where
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
    B: GroupBind<T>,
{
    type Running = SlotGroupRunning<C, T, B, MEMBERS, P>;

    fn start(self, context: PlaneContext<'_, C>) -> Self::Running {
        SlotGroupRunning {
            plane: self,
            runtime: context.runtime,
            observer: context.observer,
            zid: context.zid,
            policy: *context.policy,
            limits: context.limits,
            task: None,
            // The first tick joins.
            join_at_ms: 0,
        }
    }
}

impl<C, T, B, const MEMBERS: usize, const P: usize> SlotGroupRunning<C, T, B, MEMBERS, P>
where
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
    B: GroupBind<T>,
{
    // Not inlined into the tick that calls it, for the reason `SlotDialer::dial` is not: the
    // session (a peer table, the parameters) is built by value on the way into its cell, and that
    // frame should exist for the length of one join.
    #[inline(never)]
    fn join(&mut self) -> bool {
        let state = self.plane.state;
        // The group's peer tables outlive each of its sessions: every join holds them to the node's
        // limits before a member can write a row, and before the socket is asked for, so a join
        // that is refused still leaves them held. A snapshot of no byte has one value, the build's,
        // which the tables hold from their making, so a build whose every limit is one value hands
        // nothing and borrows nothing here.
        if const { core::mem::size_of::<SessionLimits>() != 0 } {
            state.peers.borrow_mut().limit_to(&self.limits);
        }
        let Ok(transport) = self.plane.bind.bind() else {
            return false;
        };
        let session = MulticastSession {
            dispatcher: MulticastDispatcher::new(MulticastConfig::new(self.plane.timing.lease_ms)),
            transport,
            params: group_params(self.zid, &self.plane.timing, &self.policy),
            policy: self.policy,
            tick_ms: self.plane.timing.tick_ms,
            max_iters: None,
        };
        let Ok(pump) = self.plane.slots.claim(self.runtime.clone(), session) else {
            // The table counted the refusal, and dropped the session with its socket.
            return false;
        };
        let parts = GroupTaskParts {
            state,
            observer: self.observer,
            policy: self.policy,
            limits: self.limits,
            clock: CoopTime::new(&self.runtime),
            publications: self.plane.publications,
            counts: self.plane.counts,
        };
        let local = CoopLocalSet::new(&self.runtime);
        // Made in the cell: the task holds the node's state and a frame as large as it would be
        // on the stack of the loop that joins.
        match local.spawn_local_with(move || group_task(pump, parts)) {
            Ok(task) => {
                // The table of a fresh session holds nobody and has turned nobody away.
                state.members.set(0);
                state.turned_away.set(0);
                state.joins.set(state.joins.get().saturating_add(1));
                self.task = Some(task);
                true
            }
            // The runtime's task table refused it, and counted that; the pump went with it.
            Err(_) => false,
        }
    }
}

impl<C, T, B, const MEMBERS: usize, const P: usize> PlaneRunning
    for SlotGroupRunning<C, T, B, MEMBERS, P>
where
    C: ClockSource + 'static,
    T: GroupTransport + 'static,
    B: GroupBind<T>,
{
    fn tick(&mut self, now_ms: u64) {
        if let Some(task) = &self.task {
            if !task.is_finished() {
                self.plane
                    .state
                    .turned_away
                    .set(self.plane.slots.join_refusals());
                return;
            }
            // The group ended (its receiver failed): its members went with it.
            self.task = None;
            self.plane.state.members.set(0);
            self.join_at_ms = now_ms.saturating_add(REJOIN_MS);
            return;
        }
        if now_ms < self.join_at_ms {
            return;
        }
        if !self.join() {
            let state = self.plane.state;
            state.refused.set(state.refused.get().saturating_add(1));
            self.join_at_ms = now_ms.saturating_add(REJOIN_MS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slot_publisher::{Fill, Process, CATCH_UP};
    use alloc::vec::Vec;

    const fn every(key: &'static str, ms: u64) -> Publication {
        Publication {
            key,
            arrivals: Process::Periodic {
                gap_nanos: ms * 1_000_000,
            },
            body: Body::Text(""),
        }
    }

    const ITEMS: [Publication; 2] = [every("lab/a", 100), every("lab/b", 250)];

    /// The group's session is made with the node's snapshot and not with the build: each value of
    /// `tx-no-progress-deadline` the build's domain holds, selected and handed in, is the value
    /// the session's queue carries.
    #[test]
    fn the_group_session_is_made_with_the_snapshot_it_is_handed() {
        use wz_session_core::policy::TxNoProgressDeadline;
        let mut built = 0;
        for on in [false, true] {
            let mut policy = SessionPolicy::defaults();
            if policy
                .select_tx_no_progress_deadline(TxNoProgressDeadline::from(on))
                .is_err()
            {
                // The build's domain leaves this value out: no creator can hand it.
                continue;
            }
            let params = group_params(
                SessionZid::from_array([0x01, 0x02]),
                &GroupTiming::ZENOH,
                &policy,
            );
            assert_eq!(params.tx_queue.no_progress_us.is_some(), on, "{on}");
            assert_eq!(
                params.tx_queue,
                TxQueueConf::of_snapshot(&policy, &wz_session_core::limits::SessionLimits::BUILD)
            );
            assert_eq!(params.lease_ms, GroupTiming::ZENOH.lease_ms);
            built += 1;
        }
        assert!(built >= 1, "the build's domain holds at least its default");
    }

    /// Everything the publisher offers at `now_ms` in one round, in the order it offers it, each
    /// taken as sent.
    fn offered(publisher: &mut GroupPublisher<2>, now_ms: u64) -> Vec<usize> {
        let counts = PublishCounts::<2>::new();
        let mut out = Vec::new();
        while let Some(at) = publisher.next(now_ms, &ITEMS) {
            publisher.settle(at, now_ms, Outcome::Sent, &counts);
            out.push(at);
            assert!(
                out.len() <= 2 * CATCH_UP as usize,
                "a round that never ends is a loop that never yields"
            );
        }
        out
    }

    #[test]
    fn each_due_put_is_offered_once_in_the_order_of_the_declaration() {
        let mut publisher = GroupPublisher::<2>::new();
        assert_eq!(
            offered(&mut publisher, 1_000),
            [0, 1],
            "both are due at the start"
        );
        assert!(
            offered(&mut publisher, 1_050).is_empty(),
            "and neither again within a period"
        );
        assert_eq!(
            offered(&mut publisher, 1_100),
            [0],
            "the shorter period is due on its own"
        );
        assert_eq!(offered(&mut publisher, 1_250), [0, 1]);
    }

    #[test]
    fn a_group_publisher_that_polls_late_makes_up_its_puts_a_round_at_a_time() {
        let mut publisher = GroupPublisher::<2>::new();
        assert_eq!(offered(&mut publisher, 0), [0, 1]);
        // At 300 the first owes the puts of 100, 200 and 300 and the second that of 250, in turn.
        assert_eq!(offered(&mut publisher, 300), [0, 1, 0, 0]);
        // A loop away for a long time makes up at most CATCH_UP of each per round.
        let round = offered(&mut publisher, 10_000);
        assert_eq!(round.len(), 2 * CATCH_UP as usize);
        assert_eq!(&round[..4], [0, 1, 0, 1]);
    }

    #[test]
    fn a_made_body_is_refused_on_a_group_and_the_round_goes_on() {
        let made = Publication {
            body: Body::Made {
                size: 8,
                fill: Fill::Counter,
            },
            ..every("lab/m", 10)
        };
        let items = [made, ITEMS[0]];
        let (mut publisher, counts) = (GroupPublisher::<2>::new(), PublishCounts::<2>::new());
        assert!(
            publisher.offer(0, &items, &counts).is_some(),
            "the text is offered"
        );
        assert!(
            publisher.offer(0, &items, &counts).is_none(),
            "and the round ends"
        );
        assert_eq!((counts.refused(0), counts.sent(0)), (1, 0));
        assert_eq!((counts.refused(1), counts.sent(1)), (0, 1));
    }

    /// A transport that cannot be made: the bind below refuses before one would be.
    enum NoGroup {}

    impl GroupTransport for NoGroup {
        fn open(&mut self) -> bool {
            match *self {}
        }

        fn close(&mut self) {
            match *self {}
        }

        fn service(&self) {
            match *self {}
        }

        fn carrier_up(&self) -> bool {
            match *self {}
        }

        fn send_to_group(&mut self, _datagram: &[u8]) {
            match *self {}
        }

        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], core::net::SocketAddr)) -> bool {
            match *self {}
        }
    }

    /// A stack with no socket for the group: every join is refused at the bind.
    struct NoSocket;

    impl GroupBind<NoGroup> for NoSocket {
        fn bind(&mut self) -> Result<NoGroup, LinkOpenError> {
            Err(LinkOpenError::Exhausted)
        }
    }

    /// A clock that never moves.
    #[derive(Clone, Copy, Default)]
    struct Frozen;

    impl ClockSource for Frozen {
        fn now_us(&self) -> u64 {
            0
        }
    }

    /// The state of a group plane started under `limits` and ticked once: its first join, which
    /// the stack refuses at the bind.
    fn joined_once_under(limits: SessionLimits) -> &'static GroupState {
        use alloc::boxed::Box;
        let state: &'static GroupState = Box::leak(Box::new(GroupState::new()));
        let slots: &'static MulticastSlots<Frozen, NoGroup, 1, 1> =
            Box::leak(Box::new(MulticastSlots::new()));
        let cell: &'static wz_runtime_coop::RuntimeCell<Frozen, 1, 64, 1> =
            Box::leak(Box::new(wz_runtime_coop::RuntimeCell::new()));
        let runtime: CoopRuntime<Frozen> = cell.start(Frozen).expect("the runtime is started once");
        let observer: &'static ObserverCell<DocumentSinks> =
            Box::leak(Box::new(ObserverCell::new()));
        let counts: &'static PublishCounts<0> = Box::leak(Box::new(PublishCounts::new()));
        let plane = SlotGroup {
            slots,
            state,
            bind: NoSocket,
            publications: [],
            counts,
            timing: GroupTiming::ZENOH,
        };
        let mut running = plane.start(PlaneContext {
            runtime,
            observer,
            zid: SessionZid::from_array([0x01, 0x02]),
            policy: &SessionPolicy::defaults(),
            limits,
        });
        running.tick(0);
        assert_eq!(
            (state.joins(), state.join_refused()),
            (0, 1),
            "the join was refused at the bind"
        );
        state
    }

    /// The group's peer tables are held to the limits the node hands its plane at each join: with
    /// `MAX_PENDING_FINALS` stated as two, the third request a member makes finds no room and is
    /// refused and counted, and the refusal leaves the two `Final`s owed. The CONTROL is a plane
    /// started under the build's limits, whose tables owe the third.
    #[test]
    fn a_stated_quota_of_two_finals_refuses_the_third_in_a_group_joined_through_the_plane() {
        use wz_session_core::limit_binding::{LimitSpec, Quota};
        use wz_session_core::limits::MaxPendingFinals;
        use wz_session_core::sample::QosLevel;
        // A build whose finals table holds fewer than three cannot compile the control.
        const { assert!(wz_session_core::caps::MAX_PENDING_FINALS >= 3) };
        let mut stated = SessionLimits::BUILD;
        if stated.select_max_pending_finals(Quota::at_most(2)).is_err() {
            // A build of one value refuses two: it has no other snapshot to hand the plane.
            assert!(MaxPendingFinals::DOMAIN.is_singleton());
            return;
        }

        let held = joined_once_under(stated);
        {
            let mut peers = held.peers.borrow_mut();
            for rid in 0..2 {
                assert!(peers.finals.has_room(), "under the stated quota");
                assert!(peers
                    .finals
                    .arrive(wz_session_core::peer_tables::PEER_LINK, rid, 0));
                peers.finals.owe(
                    wz_session_core::peer_tables::PEER_LINK,
                    rid,
                    QosLevel::DEFAULT,
                );
            }
            assert!(
                !peers.finals.has_room(),
                "the third request finds no room under the stated quota"
            );
            assert!(
                !peers
                    .finals
                    .arrive(wz_session_core::peer_tables::PEER_LINK, u32::MAX, 0),
                "a request past the room is refused"
            );
            assert_eq!((peers.finals.len(), peers.finals.refused()), (2, 1));
        }

        // CONTROL: the build's limits owe the third.
        let built = joined_once_under(SessionLimits::BUILD);
        let mut peers = built.peers.borrow_mut();
        for rid in 0..3 {
            assert!(peers.finals.has_room(), "under the build's limits");
            assert!(peers
                .finals
                .arrive(wz_session_core::peer_tables::PEER_LINK, rid, 0));
            peers.finals.owe(
                wz_session_core::peer_tables::PEER_LINK,
                rid,
                QosLevel::DEFAULT,
            );
        }
        assert_eq!(peers.finals.len(), 3);
    }

    #[test]
    fn the_members_follow_the_arrivals_and_departures_and_never_go_below_none() {
        let state = GroupState::new();
        assert_eq!(state.members(), 0);
        state.member_lost();
        assert_eq!(
            state.members(),
            0,
            "a departure with nobody there leaves nobody"
        );
        state.member_arrived();
        state.member_arrived();
        state.member_lost();
        assert_eq!(state.members(), 1);
        assert_eq!((state.joins(), state.join_refused()), (0, 0));
        assert_eq!(state.members_turned_away(), 0);
    }

    /// Each chain the reassembly gave up is counted, dropped at ingest or evicted by its
    /// deadline, as many as the sweep says it evicted; another event moves neither the count nor
    /// the members, and a drop moves no member.
    #[test]
    fn the_state_counts_every_chain_its_reassembly_gave_up_and_nothing_else() {
        use wz_session_core::driver_loop::ReassemblyDropReason;
        let state = GroupState::new();
        assert_eq!(state.chains_dropped(), 0);
        state.heard(&IterationEvent::ReassemblyDropped(
            ReassemblyDropReason::CapacityOverflow,
        ));
        assert_eq!(state.chains_dropped(), 1, "a chain longer than its slot");
        state.heard(&IterationEvent::ReassemblyTimeout(2));
        assert_eq!(state.chains_dropped(), 3, "two chains past their deadline");
        state.heard(&IterationEvent::ReassemblyTimeout(0));
        assert_eq!(state.chains_dropped(), 3, "a sweep that evicted nothing");
        assert_eq!(state.members(), 0, "a dropped chain is no member");
    }

    /// Each push the observer's dispatch says no subscription took is counted, as many as it
    /// says; an event that says none moves nothing, and the count moves neither the chains
    /// given up nor the members.
    #[test]
    fn the_state_counts_every_push_no_subscription_took() {
        let state = GroupState::new();
        assert_eq!(state.pushes_untaken(), 0);
        state.pushes_left(1);
        state.pushes_left(2);
        assert_eq!(state.pushes_untaken(), 3, "a frame of two after one");
        state.pushes_left(0);
        assert_eq!(state.pushes_untaken(), 3, "an event no push was left by");
        assert_eq!((state.chains_dropped(), state.members()), (0, 0));
    }
}
