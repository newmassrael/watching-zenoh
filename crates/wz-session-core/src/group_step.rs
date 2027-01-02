// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one step of a group's session, whatever holds it: the read that steps the group where it
//! lies, and the task an MCU image or the work form spawns for it.
//!
//! A step answers the stop and the carrier, offers the socket what it refused, sends the JOIN
//! beacon when it is due, reads up to a bound of the group's datagrams, each walked into the
//! session's sink as it is read, and at the group's due judges the members' leases and the chains:
//! the beacon is the group's keep-alive, a member's lease a peer's, each due a whole interval after
//! what it last sent or was heard, held in one word re-armed lazily, as a link's lease and keep-alive
//! are. What differs between holders is a parameter of the step, not a second step: the socket
//! ([`GroupLink`]), what the holder sends and runs besides the session's messages ([`GroupHost`]: a
//! stage that frames the session's messages, an MCU image's own framing and pull seam, an executor
//! pass, a test budget), and the members' fragment chains ([`GroupChains`]: the Router of a build
//! that reassembles, or none).

use core::net::SocketAddr;
use core::num::NonZeroUsize;

use crate::driver_loop::{EventSink, IterationEvent};
use crate::due_word::{DueLend, DueWord, DUE_READ_ANEW};
use crate::dues::next_due;
use crate::face_read::{FaceRead, FaceRx, ReadInput, TakeEnd};
use crate::group_hold::{Held, Hold};
use crate::handshake_encode::encode_multicast_close_into_slice;
use crate::link::LostCause;
use crate::member_row::MemberRow;
use crate::multicast_dispatch::{
    tell_duties, tell_lapsed, LapseWalk, MulticastDispatcher, MulticastLinkDuties, TableGrowth,
    TableRef, MISMATCH_ENDS_TRANSPORT,
};
use crate::multicast_params::{MulticastOutcome, MulticastParams};
use crate::multicast_rx::{dispatch_multicast_inbound_held, GroupDatagram, MulticastRxNext};
use crate::multicast_stats::MulticastStatsRecorder;
use crate::runtime_cell::WordCell;

/// The socket a group's session sends and receives through, as its step uses it.
pub trait GroupLink {
    /// Take the socket as the session's link (the machine's `open_multicast_link` duty): `false`
    /// when it cannot carry the group.
    fn open(&mut self) -> bool;
    /// Let the link go (the machine's `release_multicast_link` duty).
    fn close(&mut self);
    /// Advance the stack's input path by one pass.
    fn service(&self);
    /// Whether the interface the group is joined on has a carrier.
    fn carrier_up(&self) -> bool;
    /// Send one datagram to the group, best effort.
    fn send_to_group(&mut self, datagram: &[u8]);
    /// Hand `f` the next datagram the socket holds, with its source: whether there was one.
    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool;
    /// Whether the socket keeps the datagram it lent until it is told to let it go, so a walk may
    /// stop inside it and go on at the next step.
    fn keeps_input(&self) -> bool {
        false
    }
    /// Keep the datagram lent last, to be lent again at the next receive.
    fn keep(&mut self) {}
    /// Wait in the socket's receive itself for at most `timeout_us` microseconds past `since_us`,
    /// the caller's last reading of the clock `now_us` reads, for a member's datagram, kept for the
    /// next [`Self::recv_with`] to lend with no receive of its own: whether one was kept. The
    /// provided form waits for nothing, for a socket whose receive returns at once.
    fn await_input(
        &mut self,
        timeout_us: u64,
        since_us: u64,
        now_us: &mut dyn FnMut() -> u64,
    ) -> bool {
        let _ = (timeout_us, since_us, now_us);
        false
    }
}

/// What a step sends of its own at its due ([`GroupHost::write_own`]).
pub struct OwnSends<'p> {
    /// The group's parameters, where its JOIN beacon is due.
    pub join: Option<&'p MulticastParams>,
    /// The group's keep-alive tick, where it ends.
    pub end_tick: Option<TickEnd<'p>>,
    /// When the beacon after this one is due, which a holder whose JOIN begins its session brings
    /// forward ([`crate::multicast_dispatch::JOIN_BEGUN_MS`]).
    pub next_join_ms: &'p mut u64,
}

/// The end of a group's keep-alive tick ([`OwnSends::end_tick`]).
pub struct TickEnd<'p> {
    /// The step's reading, in milliseconds on the session's epoch.
    pub now_ms: u64,
    /// How long the tick lasts.
    pub interval_ms: u64,
    /// When the group's keep-alive is due next: where the next tick ends, which a holder that
    /// paces its keep-alives after its last send counts from that send instead.
    pub next_ms: &'p mut u64,
}

/// When a group's sends of its own are due next, in milliseconds on the session's epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnDues {
    /// Its beacon, 0 while a JOIN is owed at once.
    pub join_ms: u64,
    /// Its keep-alive, 0 before the first step begins its tick and `u64::MAX` for a group that
    /// keeps none.
    pub alive_ms: u64,
}

impl OwnDues {
    /// When the group's members may let go of this node, unless its tick that runs, `interval_ms`
    /// long, ends before: the longest the node is silent before its keep-alive is due, and then what the
    /// lease `params` states leaves past that ([`crate::lease::lease_left_us`]), which only a node
    /// kept from its sends for that long uses up. A member that let go of it drops all it sends
    /// until its next JOIN, so its next send from then on is one. A group that keeps no tick is kept
    /// by its beacons, and is judged by the next of them.
    pub fn let_go_ms(&self, params: &MulticastParams, interval_ms: u64) -> u64 {
        let (due_ms, interval_ms) = match self.alive_ms {
            u64::MAX => (self.join_ms, params.join_interval_ms),
            alive_ms => (alive_ms, interval_ms),
        };
        let pace = params.policy.keep_alive_pace();
        let left_us = crate::lease::lease_left_us(params.lease_ms, interval_ms, pace);
        due_ms.saturating_add(left_us / 1_000)
    }
}

/// What the holder of a group's session sends and runs beside the session's own messages, which
/// the step asks at its fixed points.
pub trait GroupHost<L: GroupLink + ?Sized> {
    /// Whether what the holder sends of its own while a JOIN waits for its time
    /// ([`MulticastDispatcher::join_due_ms`]) takes one ahead of it: a member met since the
    /// last drops all else. Under a holder that does not, the JOIN leaves at the next step.
    const JOINS_AHEAD: bool = false;
    /// A member met in the step's reads drops all the holder sends until a JOIN leaves: one the
    /// holder's next send takes ahead ([`MulticastDispatcher::tells_owed_join`]).
    fn join_awaited(&mut self) {}
    /// Whether a JOIN left between two steps, ahead of a send of the holder's: whether to every
    /// member met by now, or one was met since. Asked once for each, before the step's own sends.
    fn joined_beside(&mut self) -> Option<bool> {
        None
    }
    /// The next beacon, due at `next_join_ms`, may be due sooner for a JOIN that left so
    /// ([`crate::multicast_dispatch::JOINS_ANSWERED`]).
    fn beacon_behind(&mut self, next_join_ms: &mut u64) {
        let _ = next_join_ms;
    }
    /// The holder heeds the tokens of the group's members since this was asked last, or those of more keys,
    /// and whether it asked the group for those that stand there
    /// ([`MulticastDispatcher::tokens_heard`]). Asked before each datagram read and at the step's end.
    fn heeds_tokens(&mut self) -> Option<bool> {
        None
    }
    /// Whether the group is named keys by the numbers of the session's list from here on
    /// (`crate::peer_list`), told at each step of a session that names any so, ahead of its sends.
    #[cfg(feature = "group-key-form")]
    fn names_by_list(&mut self, by_number: bool) {
        let _ = by_number;
    }
    /// Offer the socket what it refused at an earlier step: whether it still holds some back, which
    /// the beacon waits behind (it advertises the numbers those datagrams carry).
    fn offer_held<R: MulticastStatsRecorder + ?Sized>(&mut self, link: &mut L, stats: &R) -> bool;
    /// Make the step's own sends at its due, in this order and in one reach of the holder's send
    /// path: the JOIN beacon where `sends.join` holds the group's parameters, then the end of the
    /// group's keep-alive tick where `sends.end_tick`, a KeepAlive where nothing of the group left
    /// in the tick, by the rule a link's tick ends by
    /// ([`crate::transmitted::Transmitted::end_tick`], or the pace the session states) over the
    /// mark the holder's sends write, the beacon among them. Each onto `link`, or through the
    /// holder's own send path. Whether the holder reached its send path: where it did not, the tick
    /// ends at a later step, and a holder that could not send its beacon owes it again itself.
    fn write_own<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        link: &mut L,
        sends: OwnSends<'_>,
        stats: &R,
    ) -> bool;
    /// When the group's own sends are due next, where the holder made some of them between two steps
    /// (a callback of a step's reads may run for longer than a member waits to hear the group):
    /// `dues`, the step's own, or later. Asked before the step judges them.
    fn dues_beside(&mut self, dues: OwnDues) -> OwnDues {
        dues
    }
    /// When the group's members may let go of this node: at `dues_ms`, by the step's own dues
    /// ([`OwnDues::let_go_ms`]), or later where a JOIN of the holder's left between two steps, which
    /// they meet it by again. A step at or past it ends its tick with a JOIN.
    fn let_go_ms(&mut self, dues_ms: u64) -> u64 {
        dues_ms
    }
    /// The step made its own sends: they are due next at `dues`, its keep-alive tick lasts
    /// `interval_ms`, told where a tick began at the step, and the group's members may let go of this
    /// node at `let_go_ms` ([`OwnDues::let_go_ms`]), told where the step moved it.
    fn dues_stand(&mut self, dues: OwnDues, interval_ms: Option<u64>, let_go_ms: Option<u64>) {
        let _ = (dues, interval_ms, let_go_ms);
    }
    /// Send what the holder sends of its own after the beacon (an image's pull seam), the socket
    /// `full` as the offer found it.
    fn drain<R: MulticastStatsRecorder + ?Sized>(&mut self, link: &mut L, full: bool, stats: &R) {
        let _ = (link, full, stats);
    }
    /// End the session's link after what the holder held back: its Close, `close` where the
    /// session tells its group, onto `link`, as the provided form does, or through the holder's
    /// own send path where the link's sends are not the step's to make, which then lets its link
    /// go whether or not a Close was written.
    fn end_link<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        link: &mut L,
        close: Option<&[u8]>,
        stats: &R,
    ) {
        if let Some(close) = close {
            link.send_to_group(close);
            stats.datagram_sent(close.len(), 1);
        }
    }
    /// Write what the holder holds back (a batch window's open frames) ahead of the session's
    /// Close. Nothing for a holder whose [`Self::end_link`] sends that first itself, as a send
    /// place does.
    fn flush_before_close<R: MulticastStatsRecorder + ?Sized>(&mut self, link: &mut L, stats: &R) {
        let _ = (link, stats);
    }
    /// The step's own sends are made (what the socket refused, the beacon, the holder's drain, or
    /// on a stop the Close), and nothing the step reads was handed out yet: a holder that holds
    /// its send path for those sends lets go of it here, so a record's callback that sends finds
    /// it free.
    fn sent(&mut self) {}
    /// One pass of the holder's executor, after each service of the link.
    fn pass(&mut self) {}
    /// Spend one step of the holder's budget: whether it was spent already.
    fn spent(&mut self) -> bool {
        false
    }
}

/// The members' fragment chains a group's step walks its datagrams against: the Router of a build
/// that reassembles (`crate::reassembly_dispatch::ReassemblyDispatcher`), or [`NoChains`].
pub trait GroupChains<const MAX_PEERS: usize, G: TableGrowth, W: MemberRow> {
    /// Where a walk of a datagram the socket keeps stopped, to go on from.
    type Resume: Copy;
    /// Walk `read`'s datagram into `events` from where an earlier walk of it stopped, stopping
    /// before a record `events` takes no other where the read may stop: where it stopped, for the
    /// socket to keep the datagram.
    fn walk<E: EventSink + ?Sized, R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        params: &MulticastParams,
        read: GroupRead<'_, Self::Resume>,
        events: &mut E,
        stats: &R,
    ) -> Option<Self::Resume>;
    /// At the group's due: let go of the members whose lease lapsed at `now_ms` and the chains
    /// past their deadline, each told `events`. What is left says when it is next due
    /// ([`MulticastDispatcher::first_lapse_ms`], [`Self::due_ms`]).
    fn sweep<F: EventSink + ?Sized>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        now_ms: u64,
        events: &mut Held<'_, F>,
    );
    /// The first deadline of a chain, `u64::MAX` for none.
    fn due_ms(&self) -> u64;
    /// Let go of every member's chains: a session of the group ended, or one begins over the rows
    /// of the member table a session before it left. No member stands in the table meanwhile, so
    /// what its rows keep of their members' messages was let go of with them.
    fn let_go_every(&mut self);
    /// Bound each message a member's chain rejoins at `max_bytes`, the group's
    /// `transport/link/rx/max_message_size`.
    fn bound_messages(&mut self, max_bytes: usize);
}

/// One datagram a group's step walks: its bytes, its source and when it came, where an earlier walk
/// of it stopped, and whether the walk may stop before a record.
#[derive(Clone, Copy)]
pub struct GroupRead<'d, P> {
    /// The datagram.
    pub datagram: GroupDatagram<&'d [u8]>,
    /// Where an earlier walk of it stopped, `None` for its first.
    pub resume: Option<P>,
    /// Whether the walk may stop before a record, which a socket that keeps its datagram allows.
    pub may_stop: bool,
}

/// No fragment chains: a build that does not reassemble walks each datagram whole, drops a
/// Fragment, and lets a member that closed go before its departure is handed out.
pub struct NoChains;

impl<const MAX_PEERS: usize, G: TableGrowth, W: MemberRow> GroupChains<MAX_PEERS, G, W>
    for NoChains
{
    type Resume = core::convert::Infallible;

    fn walk<E: EventSink + ?Sized, R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        params: &MulticastParams,
        read: GroupRead<'_, Self::Resume>,
        events: &mut E,
        stats: &R,
    ) -> Option<Self::Resume> {
        let GroupDatagram { bytes, src, now_ms } = read.datagram;
        let next =
            dispatch_multicast_inbound_held(table, params, bytes, src, now_ms, events, stats);
        if let MulticastRxNext::Close = next {
            let mut events = Held::of(events);
            let closed = table.exclusive(events.hold()).close_by_src(src, now_ms);
            if let Some(closed) = closed {
                tell_lapsed(&mut events, closed);
            }
        }
        None
    }

    fn sweep<F: EventSink + ?Sized>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        now_ms: u64,
        events: &mut Held<'_, F>,
    ) {
        let mut walk = LapseWalk::new();
        while let Some(lapsed) =
            table
                .exclusive(events.hold())
                .sweep_one(now_ms, &mut walk, &mut |_, _| {})
        {
            tell_lapsed(events, lapsed);
        }
    }

    fn due_ms(&self) -> u64 {
        u64::MAX
    }

    fn let_go_every(&mut self) {}

    fn bound_messages(&mut self, _max_bytes: usize) {}
}

/// The members' fragment chains in a Router of a build that reassembles, keyed by each member's
/// row: a datagram the socket keeps is walked from where it stopped.
#[cfg(feature = "reassembly")]
impl<const MAX_PEERS: usize, G, W, const SLOTS: usize, const CAP: usize, S, P>
    GroupChains<MAX_PEERS, G, W>
    for crate::reassembly_dispatch::ReassemblyDispatcher<SLOTS, CAP, S, P>
where
    G: TableGrowth,
    W: MemberRow,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
{
    type Resume = crate::multicast_rx::GroupResume;

    fn walk<E: EventSink + ?Sized, R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        params: &MulticastParams,
        read: GroupRead<'_, Self::Resume>,
        events: &mut E,
        stats: &R,
    ) -> Option<Self::Resume> {
        crate::multicast_rx::dispatch_multicast_inbound_kept(
            table,
            self,
            params,
            read.datagram,
            crate::multicast_rx::GroupWalk {
                resume: read.resume,
                may_stop: read.may_stop,
            },
            events,
            stats,
        )
    }

    fn sweep<F: EventSink + ?Sized>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        now_ms: u64,
        events: &mut Held<'_, F>,
    ) {
        crate::multicast_rx::sweep_group_kept(table, self, now_ms, events);
    }

    fn due_ms(&self) -> u64 {
        crate::reassembly_dispatch::ReassemblyDispatcher::due_ms(self)
    }

    fn let_go_every(&mut self) {
        self.abort_every();
    }

    fn bound_messages(&mut self, max_bytes: usize) {
        self.set_max_message_bytes(max_bytes);
    }
}

/// The members' fragments rejoined in each member's own buffers, one for each channel, which
/// lie in the member's row (`crate::face_rejoin::MemberRejoin`), as zenoh-pico's member entries hold
/// theirs: a datagram the socket keeps is walked from where it stopped, and no chain has a
/// deadline, but what waits for a JOIN in one has.
#[cfg(feature = "reassembly")]
impl<const MAX_PEERS: usize, G, W, const SLOTS: usize, const CAP: usize, S>
    GroupChains<MAX_PEERS, G, W> for crate::face_rejoin::MemberRejoin<SLOTS, CAP, S>
where
    G: TableGrowth,
    W: MemberRow<Chains = crate::face_rejoin::PeerRejoin<S::Chain>>,
    S: crate::chain_staging::ReclaimsChains<SLOTS, CAP>,
{
    type Resume = crate::multicast_rx::GroupResume;

    fn walk<E: EventSink + ?Sized, R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        params: &MulticastParams,
        read: GroupRead<'_, Self::Resume>,
        events: &mut E,
        stats: &R,
    ) -> Option<Self::Resume> {
        crate::multicast_rx::walk_group_kept(
            table,
            self,
            params,
            read.datagram,
            crate::multicast_rx::GroupWalk {
                resume: read.resume,
                may_stop: read.may_stop,
            },
            events,
            stats,
        )
    }

    fn sweep<F: EventSink + ?Sized>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        now_ms: u64,
        events: &mut Held<'_, F>,
    ) {
        crate::multicast_rx::sweep_group_kept(table, self, now_ms, events);
    }

    fn due_ms(&self) -> u64 {
        crate::face_rejoin::MemberRejoin::due_ms(self)
    }

    fn let_go_every(&mut self) {
        crate::face_rejoin::MemberRejoin::let_go_every(self);
    }

    fn bound_messages(&mut self, max_bytes: usize) {
        crate::face_rejoin::MemberRejoin::bound_messages(self, max_bytes);
    }
}

/// The members' fragment chains of a group whose session chose at its open between the two kinds a
/// build may carry both of: the Router of the group's face, or each member's own buffers. The
/// step is made over this one type rather than over each kind, so a holder that carries both
/// compiles the step's body once; only the chains' own calls differ, and each goes to the kind
/// the session holds (`crate::multicast_dispatch::MemberChains`): the walk of a datagram is
/// one body too, whichever kind a fragment in it is staged into.
#[cfg(feature = "reassembly")]
pub enum ChosenChains<'c, RouterChains, OwnChains> {
    /// The Router of the group's face.
    Router(&'c mut RouterChains),
    /// The members' own buffers.
    Own(&'c mut OwnChains),
}

// Over the two kinds by name and not over any two `GroupChains`: each kind's own walk is the one
// walk with that kind in it, and a choice between two walks holds both.
#[cfg(feature = "reassembly")]
impl<
        const MAX_PEERS: usize,
        G,
        W,
        const SLOTS: usize,
        const CAP: usize,
        S,
        P,
        const OWN_SLOTS: usize,
        const OWN_CAP: usize,
        O,
    > GroupChains<MAX_PEERS, G, W>
    for ChosenChains<
        '_,
        crate::reassembly_dispatch::ReassemblyDispatcher<SLOTS, CAP, S, P>,
        crate::face_rejoin::MemberRejoin<OWN_SLOTS, OWN_CAP, O>,
    >
where
    G: TableGrowth,
    W: MemberRow<Chains = crate::face_rejoin::PeerRejoin<O::Chain>>,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
    O: crate::chain_staging::ReclaimsChains<OWN_SLOTS, OWN_CAP>,
{
    type Resume = crate::multicast_rx::GroupResume;

    fn walk<E: EventSink + ?Sized, R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        params: &MulticastParams,
        read: GroupRead<'_, Self::Resume>,
        events: &mut E,
        stats: &R,
    ) -> Option<Self::Resume> {
        crate::multicast_rx::walk_group_kept(
            table,
            self,
            params,
            read.datagram,
            crate::multicast_rx::GroupWalk {
                resume: read.resume,
                may_stop: read.may_stop,
            },
            events,
            stats,
        )
    }

    fn sweep<F: EventSink + ?Sized>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        now_ms: u64,
        events: &mut Held<'_, F>,
    ) {
        crate::multicast_rx::sweep_group_kept(table, self, now_ms, events);
    }

    fn due_ms(&self) -> u64 {
        match self {
            Self::Router(router) => router.due_ms(),
            Self::Own(own) => own.due_ms(),
        }
    }

    fn let_go_every(&mut self) {
        match self {
            Self::Router(router) => {
                router.abort_every();
            }
            Self::Own(own) => own.let_go_every(),
        }
    }

    fn bound_messages(&mut self, max_bytes: usize) {
        match self {
            Self::Router(router) => router.set_max_message_bytes(max_bytes),
            Self::Own(own) => own.bound_messages(max_bytes),
        }
    }
}

/// Perform the link duties one lifecycle call of `dispatcher` returned on `link`: a release
/// closes it, an open opens it and tells the machine whether it came up, as often as the machine
/// asks. Whether every open asked for opened.
// Out of line: the open, the stop and a lost carrier each reach it, none in a step that runs on.
#[inline(never)]
pub fn perform_link_duties<L, const MAX_PEERS: usize, G, W>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, G, W>,
    link: &mut L,
    mut duties: MulticastLinkDuties,
) -> bool
where
    L: GroupLink + ?Sized,
    G: TableGrowth,
    W: MemberRow,
{
    let mut opened = true;
    loop {
        if duties.release() {
            link.close();
        }
        if !duties.open() {
            return opened;
        }
        duties = if link.open() {
            dispatcher.notify_link_ready()
        } else {
            opened = false;
            dispatcher.notify_link_lost()
        };
    }
}

/// What one step of a group's session reads beside its state: the group's parameters, the
/// session's reading of the clock in milliseconds on its epoch, the most datagrams it reads, and
/// whether the session is to stop.
#[derive(Clone, Copy)]
pub struct StepInput<'a> {
    /// The group's parameters, its beacon's interval among them.
    pub params: &'a MulticastParams,
    /// The session's reading of its clock, in milliseconds on its epoch.
    pub now_ms: u64,
    /// The most datagrams the step reads.
    pub most: NonZeroUsize,
    /// Whether the session is to stop at this step: it sends its Close and lets its link go.
    pub stop: bool,
}

/// What one step of a group's session steps: the member table, the socket, the holder's parts and
/// the members' chains, each lent for the step.
pub struct StepParts<'p, 't, L: ?Sized, H, Q, const MAX_PEERS: usize, G: TableGrowth, W: MemberRow>
{
    /// The member table, read shared while a record is handed out.
    pub table: &'p mut TableRef<'t, MAX_PEERS, G, W>,
    /// The socket.
    pub link: &'p mut L,
    /// What the holder sends and runs beside the session's messages.
    pub host: &'p mut H,
    /// The members' fragment chains.
    pub chains: &'p mut Q,
}

/// What a group's session keeps between its steps: when its beacon is next due, its one due, where
/// the walk of a datagram the socket keeps stopped, whether its last reads ended on their bound,
/// and whether its link did not open.
pub struct GroupStep<W: WordCell, P> {
    /// When the beacon is next due, on the session's epoch: a `join_interval_ms` after the last
    /// was due ([`next_due`]), and 0 while a JOIN is asked for. An instant and not the last JOIN's,
    /// so a step reads its sends' due with no parameter.
    beacon_due_ms: u64,
    /// When the JOIN owed to the members met leaves, or the next ask of one that did not answer is due,
    /// as the last step's end read it off the table ([`MulticastDispatcher::join_due_ms`]): 0 at once,
    /// `u64::MAX` for neither.
    answer_due_ms: u64,
    /// The session's one due, as its last step's end stated it: the first of its sends' due, its
    /// members' first lapse and its chains' first deadline, each held where it is kept. A JOIN
    /// asked or a datagram kept has it read anew.
    due: DueWord<W>,
    /// Where the walk of the datagram the socket keeps stopped.
    resume: Option<P>,
    /// Whether the last step's reads ended on their bound, where the socket may hold more.
    read_to_bound: bool,
    /// The link did not open: the first step reports the loss.
    lost_at_open: bool,
    /// When the keep-alive tick that runs ends, or the holder said its keep-alive is due
    /// ([`TickEnd::next_ms`]), on the session's epoch: 0 before the first step begins one, which is
    /// due at once and ends none, and `u64::MAX` for a group whose preset keeps no tick
    /// ([`MulticastParams::keep_alive`]). A tick never ends at 0, as it lasts at least a
    /// millisecond.
    #[cfg(feature = "transport-keepalive")]
    alive_due_ms: u64,
    /// How many keepalives the group sends in a lease where its endpoint states it; `None` for
    /// its preset's.
    #[cfg(all(feature = "link-times", feature = "transport-keepalive"))]
    keep_alives: Option<u32>,
    /// Where the step being walked stands, kept here between the calls of the receive that walks
    /// it ([`StepReads`]).
    walk: StepWalk,
}

/// Where a step being walked stands ([`GroupStep::reading`]): the session's reading of its clock,
/// whether the step's due came and its members are yet to be judged ([`GroupStep::begin`],
/// [`GroupStep::judge`]), whether a read may stop inside a datagram the socket keeps, whether the
/// session is to stop at the step, the most datagrams the step reads and how many it read since
/// the last wait, whether it stopped inside one the socket keeps, the session's end where its begin
/// found it ended, and how its reads run ([`GroupStep::waits_until`]): the reading in
/// microseconds the last wait ended at and the one the run waits up to. The step keeps it, not the
/// receive that walks it, so a receive walked call by call finds it where the calls before left it.
struct StepWalk {
    now_ms: u64,
    due_came: bool,
    may_stop: bool,
    stop: bool,
    kept: bool,
    most: NonZeroUsize,
    read: usize,
    ended: Option<MulticastOutcome>,
    run: StepRun,
    now_us: u64,
    deadline_us: u64,
}

/// When the JOIN owed at `due_ms` leaves under the holder `H`: then, or at once under one whose own
/// sends take none ahead (`GroupHost::JOINS_AHEAD`), which would lose what they say till then.
/// What asks a node again (`owed` of none) loses nothing by its time.
fn answer_due_ms<L: GroupLink + ?Sized, H: GroupHost<L>>(
    due_ms: u64,
    owed: impl FnOnce() -> bool,
) -> u64 {
    if H::JOINS_AHEAD || !owed() {
        due_ms
    } else {
        0
    }
}

/// How the reads of a step run ([`GroupStep::waits_until`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum StepRun {
    /// Over what the socket holds, at the step's one reading, with no wait.
    Held,
    /// Over what the socket holds, up to the step's bound, the clock read before each datagram for the
    /// run's end ([`GroupStep::ends_by`]).
    Timed,
    /// The run's one wait in the socket's receive comes next ([`GroupStep::waits_once`]): what the
    /// socket holds after it is read as [`Self::Timed`].
    Wait,
    /// A wait in the socket's receive comes next.
    Waits,
    /// Over what the last wait kept, up to the step's bound.
    Reads,
    /// Ended: a wait kept nothing, or the reads after one ended the run.
    Over,
}

impl StepWalk {
    /// A walk of the step at `now_ms` up to `most` datagrams, nothing read yet, `may_stop` where
    /// a read may stop inside a datagram the socket keeps, and `stop` where the session is to stop
    /// at it.
    const fn at(now_ms: u64, most: NonZeroUsize, may_stop: bool, stop: bool) -> Self {
        Self {
            now_ms,
            due_came: false,
            may_stop,
            stop,
            kept: false,
            most,
            read: 0,
            ended: None,
            run: StepRun::Held,
            now_us: 0,
            deadline_us: 0,
        }
    }

    /// Whether the walk may read another datagram: its begin did not end the session, it is below
    /// its bound, and it did not stop inside a datagram the socket keeps.
    fn reads_on(&self) -> bool {
        self.ended.is_none() && self.read < self.most.get() && !self.kept
    }
}

impl<W: WordCell, P: Copy> GroupStep<W, P> {
    /// The session over `dispatcher` brought up on `link`: the machine created and the link
    /// opened as its duties ask, its first JOIN owed at once and its due to be read at its first
    /// step, kept in `due`'s word where its holder lends one. A link that does not open is
    /// reported by the first step.
    pub fn opened<L, const MAX_PEERS: usize, G, W2>(
        dispatcher: &mut MulticastDispatcher<MAX_PEERS, G, W2>,
        link: &mut L,
        due: Option<DueLend<W>>,
    ) -> Self
    where
        L: GroupLink + ?Sized,
        G: TableGrowth,
        W2: MemberRow,
    {
        let created = dispatcher.create();
        let lost_at_open = !perform_link_duties(dispatcher, link, created);
        Self {
            beacon_due_ms: 0,
            answer_due_ms: u64::MAX,
            due: DueWord::of(due),
            resume: None,
            read_to_bound: false,
            lost_at_open,
            #[cfg(feature = "transport-keepalive")]
            alive_due_ms: 0,
            #[cfg(all(feature = "link-times", feature = "transport-keepalive"))]
            keep_alives: None,
            walk: StepWalk::at(0, NonZeroUsize::MIN, false, false),
        }
    }

    /// Have the group send `per_lease` keepalives in a lease from its first tick on, as its
    /// endpoint states, or as its preset sends them for `None`: told before the first step.
    #[cfg(all(feature = "link-times", feature = "transport-keepalive"))]
    pub fn state_keep_alives(&mut self, per_lease: Option<u32>) {
        self.keep_alives = per_lease;
    }

    /// Owe a JOIN at the next step, as one the group's holder asks between two beacons.
    pub fn ask_join(&mut self) {
        self.beacon_due_ms = 0;
        self.due.rearm();
    }

    /// Whether the last step's reads ended on their bound.
    pub fn read_to_bound(&self) -> bool {
        self.read_to_bound
    }

    /// The session's end, where the begin of the step its walk is at found it ended
    /// ([`Self::begin`]).
    pub fn ended(&self) -> Option<MulticastOutcome> {
        self.walk.ended.clone()
    }

    /// Whether the step may read another datagram of what the socket holds: its begin did not end
    /// the session, its reads are below their bound, and none stopped inside a datagram the socket
    /// keeps.
    pub fn holds_input(&self) -> bool {
        self.walk.reads_on()
    }

    /// Whether the step's walk goes on past the datagram it read last ([`StepReads`]'s
    /// `FaceRx::take` and `FaceRx::over`): as [`Self::holds_input`] for reads of what the socket holds,
    /// and, for a run that waits, past the bound of the reads after a wait, to its next wait.
    pub fn holds_whole_unit(&self) -> bool {
        let walk = &self.walk;
        match walk.run {
            StepRun::Held | StepRun::Timed => walk.reads_on(),
            StepRun::Wait | StepRun::Waits | StepRun::Reads => walk.ended.is_none() && !walk.kept,
            StepRun::Over => false,
        }
    }

    /// Whether a datagram the socket keeps is to be walked on at the next step, which no wait on
    /// the socket would see.
    pub fn resumes(&self) -> bool {
        self.resume.is_some()
    }

    /// The session's due as its last step held it, in milliseconds on its epoch (`u64::MAX`: none),
    /// `None` where it is to be read anew at the next step.
    pub fn held_due_ms(&self) -> Option<u64> {
        self.due.held()
    }

    /// Whether a step at `now_ms` makes a send of its own, as [`Self::step`] decides it: its
    /// beacon a `join_interval_ms` after the last was due, or the end of its keep-alive tick. What
    /// a holder that holds its send path for a step's own sends holds it for. A due that came for a
    /// lapse, a chain or a datagram kept owes no send: a member's beacon read between two of the
    /// session's owes the session's own nothing. The due itself is not read: it is never held past
    /// these.
    pub fn owes_sends(&self, now_ms: u64) -> bool {
        now_ms >= self.sends_due_ms()
    }

    /// Whether a step at `now_ms` is due the session's beacon by its cadence, whether it sends it or
    /// finds that a sender beside the steps did ([`GroupHost::dues_beside`]): once for each beacon. A
    /// JOIN owed at once ([`Self::ask_join`]) is none: one the socket has no room for is owed anew
    /// after each try, and stays owed over the steps that find another sender at the send path.
    pub fn owes_beacon(&self, now_ms: u64) -> bool {
        self.beacon_due_ms != 0 && now_ms >= self.beacon_due_ms
    }

    /// When the step's next send of its own is due: its beacon, or the end of its keep-alive tick.
    fn sends_due_ms(&self) -> u64 {
        self.beacon_due_ms
            .min(self.answer_due_ms)
            .min(self.alive_due_ms())
    }

    /// When each of the step's own sends is due.
    fn own_dues(&self) -> OwnDues {
        OwnDues {
            join_ms: self.beacon_due_ms,
            alive_ms: self.alive_due_ms(),
        }
    }

    /// When the keep-alive tick that runs ends, `u64::MAX` where none runs.
    fn alive_due_ms(&self) -> u64 {
        #[cfg(feature = "transport-keepalive")]
        {
            self.alive_due_ms
        }
        #[cfg(not(feature = "transport-keepalive"))]
        {
            u64::MAX
        }
    }

    /// The keep-alive tick of a group whose preset keeps one, at `now`: where the tick that runs
    /// ends, which the holder ends ([`OwnSends::end_tick`]), how long a tick lasts and when the
    /// one after it ends ([`next_due`]). The first step begins the first tick here and ends none:
    /// `begun_ms` is told how long a tick that begins lasts.
    /// A tick is the group's least lease, its own and its members'
    /// ([`MulticastDispatcher::least_member_lease_ms`]), divided as `params` states, read anew at
    /// each tick as zenoh-pico's keep-alive task reads it at each wake.
    #[cfg(feature = "transport-keepalive")]
    fn alive_tick<const MAX_PEERS: usize, G, W2>(
        &mut self,
        now: u64,
        params: &MulticastParams,
        table: &TableRef<'_, MAX_PEERS, G, W2>,
        held: Hold<'_>,
        begun_ms: &mut Option<u64>,
    ) -> Option<(u64, u64)>
    where
        G: TableGrowth,
        W2: MemberRow,
    {
        #[cfg(feature = "link-times")]
        let conf = params.keep_alive_of(self.keep_alives);
        #[cfg(not(feature = "link-times"))]
        let conf = params.keep_alive();
        let Some(conf) = conf else {
            self.alive_due_ms = u64::MAX;
            return None;
        };
        if now < self.alive_due_ms {
            return None;
        }
        let own_ms = params.lease_ms;
        let least_ms = table
            .get(held)
            .least_member_lease_ms()
            .map_or(own_ms, |member_ms| member_ms.min(own_ms));
        let interval_ms = conf.interval_ms(least_ms);
        let end_ms = next_due(self.alive_due_ms, now, interval_ms);
        *begun_ms = Some(interval_ms);
        if self.alive_due_ms == 0 {
            self.alive_due_ms = end_ms;
            return None;
        }
        Some((interval_ms, end_ms))
    }

    /// Whether the session ended before this step, read under the table's lock, `held` since: its
    /// link did not open, or its machine runs no more. The link of a session a member's JOIN ended
    /// in a read is released here, as the read held no link.
    fn over<L, const MAX_PEERS: usize, G, W2>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W2>,
        link: &mut L,
        held: Hold<'_>,
    ) -> Option<MulticastOutcome>
    where
        L: GroupLink + ?Sized,
        G: TableGrowth,
        W2: MemberRow,
    {
        if core::mem::take(&mut self.lost_at_open) {
            return Some(MulticastOutcome::LinkLost(LostCause::OsError(0)));
        }
        let dispatcher = table.exclusive(held);
        if dispatcher.is_running() {
            return None;
        }
        if MISMATCH_ENDS_TRANSPORT {
            let owed = dispatcher.take_owed_duties();
            perform_link_duties(dispatcher, link, owed);
        }
        Some(MulticastOutcome::Stopped)
    }

    /// Begin the walk of a step of the session at `now`, the session's reading of its clock, up
    /// to `most` datagrams: whether a read may stop inside a datagram `link` keeps, and whether
    /// the session is to `stop` at the step, which its begin makes instead of its sends and reads
    /// nothing after. Whether the step's due came is the step's begin's ([`Self::begin`]), made
    /// where the step's time came; a step whose time did not come reads what the socket holds and
    /// judges nothing. What the walk of the step before read is not carried.
    pub fn reading<L: GroupLink + ?Sized>(
        &mut self,
        now: u64,
        most: NonZeroUsize,
        link: &L,
        stop: bool,
    ) {
        self.walk = StepWalk::at(now, most, link.keeps_input(), stop);
    }

    /// Have the reads of the step [`Self::reading`] began run from the reading `since_us` of the
    /// session's clock, in microseconds, up to `deadline_us`: a run of waits in the socket's
    /// receive ([`GroupLink::await_input`]) for what is left of the time, up to the step's bound of
    /// datagrams read after each, stamped with the reading after the wait, as zenoh-pico's read task
    /// receives datagram after datagram with no look at its session's timers between them
    /// (`vendor/zenoh-pico/src/transport/multicast/read.c` @
    /// `ret = _z_transport_message_decode(&t_msg, &zbuf);`). The step's bookkeeping is made once
    /// around the whole run, and its members are judged at its begin, before its first wait, which
    /// may last to the deadline. With no time to wait, `deadline_us` at `since_us`, the reads read
    /// what the socket holds at the step's reading, as with no call.
    ///
    /// The run ends at a wait that kept nothing, inside a datagram the socket keeps, at a hand that
    /// takes no other (a closed session's) or reads on no further, at the deadline, at the time of a
    /// JOIN owed the members met ([`MulticastDispatcher::join_due_ms`]), and where the hand owes the
    /// session a turn (`EventSink::owes_turn`), however many more datagrams the group holds. The hand is told before each wait (`EventSink::waits`), and the clock is read through
    /// the reads' ([`Self::reads`]): reads with none wait for nothing.
    pub fn waits_until(&mut self, since_us: u64, deadline_us: u64) {
        let walk = &mut self.walk;
        walk.now_us = since_us;
        walk.deadline_us = deadline_us;
        walk.run = if deadline_us > since_us {
            StepRun::Waits
        } else {
            StepRun::Held
        };
    }

    /// Have the run [`Self::waits_until`] began make its first wait alone, for a reader that has
    /// something else to do once it read (a program's step of its session), where the run goes on
    /// for one that would only read again: what the socket holds after the wait is read as a run that
    /// [`Self::ends_by`] the same deadline reads it. A run of no wait is as it was.
    pub fn waits_once(&mut self) {
        if self.walk.run == StepRun::Waits {
            self.walk.run = StepRun::Wait;
        }
    }

    /// Have the run of no wait [`Self::waits_until`] began, up to the step's bound of datagrams, end
    /// sooner where one that waits does between two waits, the clock read before each datagram behind
    /// the first: at `deadline_us`, at the time of a JOIN owed, and where the hand owes the session a
    /// turn. What the socket holds then is left as at the bound ([`Self::read_to_bound`]).
    pub fn ends_by(&mut self, deadline_us: u64) {
        if self.walk.run == StepRun::Held {
            self.walk.run = StepRun::Timed;
            self.walk.deadline_us = deadline_us;
        }
    }

    /// Have the step [`Self::reading`] began read none of the socket's datagrams, its reads ended on
    /// their bound ([`Self::read_to_bound`]): the socket may hold more for the next step.
    pub fn leaves_input(&mut self) {
        self.walk.read = self.walk.most.get();
    }

    /// Begin the step [`Self::reading`] began, its time come, against `params`, over `parts`'
    /// table and link, with its holder's parts: the carrier, the holder's budget, what the socket
    /// refused, the beacon and what the holder sends of its own, each made before anything the step
    /// reads is handed out (`GroupHost::sent`), under the table's lock, `held` since. Whether the
    /// step's due came is left in the step's walk, which its end judges the members' leases by
    /// ([`Self::judge`]). The session's end where it ended, when nothing is read, left in the walk
    /// too.
    ///
    /// A step whose session is to stop makes the stop instead of those sends:
    /// what the holder holds back leaves, then the Close where the session tells its peers (its
    /// queue's `TxQueueConf::tells_its_end`), and its link goes; it ends the session, so nothing
    /// is read. A session that ended before answers its stop as it ended.
    // Out of line: the reads after it, which wait in the socket's receive, hold none of its frame.
    #[inline(never)]
    pub fn begin<L, H, Q, R, const MAX_PEERS: usize, G, W2>(
        &mut self,
        params: &MulticastParams,
        parts: &mut StepParts<'_, '_, L, H, Q, MAX_PEERS, G, W2>,
        stats: &R,
        held: Hold<'_>,
    ) -> Option<MulticastOutcome>
    where
        L: GroupLink + ?Sized,
        H: GroupHost<L>,
        R: MulticastStatsRecorder + ?Sized,
        G: TableGrowth,
        W2: MemberRow,
    {
        let ended = self.begun(params, parts, stats, held);
        self.walk.ended.clone_from(&ended);
        ended
    }

    /// The body of [`Self::begin`], whose end it answers.
    // Inlined whole: the begin is its one caller.
    #[inline(always)]
    fn begun<L, H, Q, R, const MAX_PEERS: usize, G, W2>(
        &mut self,
        params: &MulticastParams,
        parts: &mut StepParts<'_, '_, L, H, Q, MAX_PEERS, G, W2>,
        stats: &R,
        held: Hold<'_>,
    ) -> Option<MulticastOutcome>
    where
        L: GroupLink + ?Sized,
        H: GroupHost<L>,
        R: MulticastStatsRecorder + ?Sized,
        G: TableGrowth,
        W2: MemberRow,
    {
        let table = &mut *parts.table;
        let link = &mut *parts.link;
        let host = &mut *parts.host;
        if let Some(ended) = self.over(table, link, held) {
            return Some(ended);
        }
        let stop = self.walk.stop;
        if stop {
            // What the holder holds back leaves ahead of the Close, as zenoh-pico sends its batch
            // before a transport message, then the Close, before the machine lets the link go.
            host.flush_before_close(link, stats);
            // zenoh tells the group it leaves (`io/zenoh-transport/src/multicast/transport.rs` @
            // `pipeline.push_transport_message(msg, Priority::Background);`); zenoh-pico's close of
            // a group writes nothing, as nothing calls its `_z_multicast_send_close`. The link goes
            // either way.
            let mut dgram = [0u8; 2];
            let close = encode_multicast_close_into_slice(&mut dgram)
                .ok()
                .and_then(|len| dgram.get(..len))
                .filter(|_| params.tx_queue.tells_its_end);
            host.end_link(link, close, stats);
        } else if let Some(ended) = self.own_sends(params, table, link, host, stats, held) {
            return Some(ended);
        }
        host.sent();
        link.service();
        host.pass();
        if stop {
            let dispatcher = table.exclusive(held);
            let stopped = dispatcher.stop();
            perform_link_duties(dispatcher, link, stopped);
            return Some(MulticastOutcome::Stopped);
        }
        None
    }

    /// The sends of the step the walk reads at that runs on (`Self::begin`): the carrier, the
    /// holder's budget, what the socket refused, the beacon and what the holder sends of its own.
    /// The session's end where the carrier went or the budget was spent, when nothing is sent.
    // Out of line: a stop, whose Close leaves under the begin, holds none of its frame.
    #[inline(never)]
    fn own_sends<L, H, R, const MAX_PEERS: usize, G, W2>(
        &mut self,
        params: &MulticastParams,
        table: &mut TableRef<'_, MAX_PEERS, G, W2>,
        link: &mut L,
        host: &mut H,
        stats: &R,
        held: Hold<'_>,
    ) -> Option<MulticastOutcome>
    where
        L: GroupLink + ?Sized,
        H: GroupHost<L>,
        R: MulticastStatsRecorder + ?Sized,
        G: TableGrowth,
        W2: MemberRow,
    {
        let now = self.walk.now_ms;
        // A carrier that went is the session's link lost; no Close can leave over it.
        if !link.carrier_up() {
            let dispatcher = table.exclusive(held);
            let lost = dispatcher.notify_link_lost();
            perform_link_duties(dispatcher, link, lost);
            return Some(MulticastOutcome::LinkLost(LostCause::OsError(0)));
        }
        if host.spent() {
            return Some(MulticastOutcome::IterationLimit);
        }
        #[cfg(feature = "group-key-form")]
        if let Some(by_number) = (table.exclusive(held)).names_by_list(now, params.join_interval_ms)
        {
            host.names_by_list(by_number);
        }
        if let Some(to_all) = host.joined_beside() {
            let dispatcher = table.exclusive(held);
            dispatcher.note_joined(now, to_all);
            self.answer_due_ms = dispatcher.join_due_ms();
            // A beacon due by then is that JOIN, and the cadence goes on from it.
            if to_all && now >= self.beacon_due_ms {
                self.beacon_due_ms = next_due(0, now, params.join_interval_ms);
            }
            host.beacon_behind(&mut self.beacon_due_ms);
        }
        // The held due came: the deadlines are read anew at this step, the word marked as read so
        // a wait made meanwhile ends at no due already past. Before it nothing is read.
        let due_came = self.due.held().is_none_or(|due_ms| now >= due_ms);
        if due_came {
            self.due.begin_read();
        }
        self.walk.due_came = due_came;
        // What the socket refused goes first, and the beacon and the keep-alive wait behind it.
        let full = host.offer_held(link, stats);
        if due_came && !full {
            // The JOIN owed the members met is a beacon that leaves ahead of its time. Where none is, an
            // ask is due, which the step's end tells.
            if now >= self.answer_due_ms {
                let dispatcher = table.exclusive(held);
                if dispatcher.owes_join() {
                    self.beacon_due_ms = 0;
                } else {
                    self.answer_due_ms = u64::MAX;
                }
            }
            let dues = host.dues_beside(self.own_dues());
            self.beacon_due_ms = dues.join_ms;
            #[cfg(feature = "transport-keepalive")]
            {
                self.alive_due_ms = dues.alive_ms;
            }
            let mut begun_ms = None;
            #[cfg(feature = "transport-keepalive")]
            let mut tick = self.alive_tick(now, params, table, held, &mut begun_ms);
            // A KeepAlive tells a member that let go of this node nothing: a tick that ends that
            // late ends with a JOIN.
            #[cfg(feature = "transport-keepalive")]
            let let_go = (tick.as_ref()).is_some_and(|tick| {
                now >= host.let_go_ms(self.own_dues().let_go_ms(params, tick.0))
            });
            #[cfg(not(feature = "transport-keepalive"))]
            let let_go = false;
            let beacon_due = now >= self.beacon_due_ms;
            if beacon_due {
                self.beacon_due_ms = next_due(self.beacon_due_ms, now, params.join_interval_ms);
            }
            // The tick ends after the JOIN, which is speech in it, as zenoh-pico's JOIN task marks
            // its transport as having transmitted.
            let join = (beacon_due || let_go).then_some(params);
            if join.is_some() {
                table.exclusive(held).note_joined(now, true);
                self.answer_due_ms = u64::MAX;
            }
            #[cfg(feature = "transport-keepalive")]
            let end_tick = tick.as_mut().map(|(interval_ms, next_ms)| TickEnd {
                now_ms: now,
                interval_ms: *interval_ms,
                next_ms,
            });
            #[cfg(not(feature = "transport-keepalive"))]
            let end_tick = None;
            let reached = (join.is_some() || end_tick.is_some())
                && host.write_own(
                    link,
                    OwnSends {
                        join,
                        end_tick,
                        next_join_ms: &mut self.beacon_due_ms,
                    },
                    stats,
                );
            // A tick the holder could not end runs on, its end owed at the next step.
            #[cfg(feature = "transport-keepalive")]
            if let Some((_, next_ms)) = tick.filter(|_| reached) {
                self.alive_due_ms = next_ms;
            }
            #[cfg(not(feature = "transport-keepalive"))]
            let _ = (reached, &mut begun_ms);
            // The tick that runs says when the members may let go, and the beacon where none does.
            let dues = self.own_dues();
            let judged_ms = begun_ms.or((dues.alive_ms == u64::MAX).then_some(0));
            let let_go_ms = judged_ms.map(|interval_ms| dues.let_go_ms(params, interval_ms));
            host.dues_stand(dues, begun_ms, let_go_ms);
        }
        host.drain(link, full, stats);
        None
    }

    /// One read of the step the walk began, against `params`: the next datagram the socket holds
    /// walked into `events`, from where an earlier walk of it stopped, or kept where the walk stops
    /// inside it before a record `events` takes no other, each counted in the walk. One read behind
    /// another of the step is stamped by a reading of `clock` made as it is read, where the step
    /// has one: the callbacks of the one before may have run for long.
    pub fn read_one<L, H, Q, R, E, const MAX_PEERS: usize, G, W2>(
        &mut self,
        params: &MulticastParams,
        parts: &mut StepParts<'_, '_, L, H, Q, MAX_PEERS, G, W2>,
        events: &mut E,
        stats: &R,
        clock: Option<&StepClock<'_>>,
    ) -> ReadOne
    where
        L: GroupLink + ?Sized,
        H: GroupHost<L>,
        Q: GroupChains<MAX_PEERS, G, W2, Resume = P>,
        R: MulticastStatsRecorder + ?Sized,
        E: EventSink + ?Sized,
        G: TableGrowth,
        W2: MemberRow,
    {
        let table = &mut *parts.table;
        let link = &mut *parts.link;
        let host = &mut *parts.host;
        let chains = &mut *parts.chains;
        let resume = &mut self.resume;
        let (mut now_ms, may_stop) = (self.walk.now_ms, self.walk.may_stop);
        let behind = clock.filter(|_| self.walk.read != 0);
        // A run that ends by a time read the clock for this datagram (`StepReads::time_out`).
        let read_already = self.walk.run == StepRun::Timed;
        let mut stopped = None;
        let took = link.recv_with(&mut |bytes, src| {
            if let Some(clock) = behind {
                if !read_already {
                    now_ms = clock.call(ClockAsk::MsAt(clock.call(ClockAsk::NowUs)));
                }
                events.goes_on(Some(now_ms));
            }
            // Ahead of what the datagram says, which may answer the ask the holder made.
            tell_heeds::<L, H, E, MAX_PEERS, G, W2>(table, host, now_ms, events);
            let walked_from = resume.take();
            // A kept datagram walked on from where it stopped was counted at its first walk.
            if walked_from.is_none() {
                stats.datagram_received(bytes.len());
            }
            stopped = chains.walk(
                table,
                params,
                GroupRead {
                    datagram: GroupDatagram { bytes, src, now_ms },
                    resume: walked_from,
                    may_stop,
                },
                events,
                stats,
            );
        });
        if let Some(stopped) = stopped {
            link.keep();
            self.resume = Some(stopped);
            self.walk.kept = true;
            return ReadOne::Kept;
        }
        if took {
            self.walk.read = self.walk.read.saturating_add(1);
            ReadOne::Walked
        } else {
            ReadOne::Empty
        }
    }

    /// Judge the members' leases and the chains at `now_ms`, the step's time come, whatever the
    /// step read, departures told `events`: after the first datagram the step read, as a link's
    /// lease is judged after the first unit of its turn, so a member heard in it lapses later, and
    /// after the last the socket held where a lease ended by then (`StepReads`).
    // Out of line: what sweeps the members would stand under every record of the step's reads.
    #[inline(never)]
    pub fn judge<L, H, Q, E, const MAX_PEERS: usize, G, W2>(
        &mut self,
        now_ms: u64,
        parts: &mut StepParts<'_, '_, L, H, Q, MAX_PEERS, G, W2>,
        events: &mut E,
    ) where
        L: ?Sized,
        Q: GroupChains<MAX_PEERS, G, W2, Resume = P>,
        E: EventSink + ?Sized,
        G: TableGrowth,
        W2: MemberRow,
    {
        let mut events = Held::of(events);
        parts.chains.sweep(parts.table, now_ms, &mut events);
    }

    /// End the step, its reads made, `read_to_bound` where they ended on their bound: the first of
    /// what is left of the session's dues, and of what the reads brought, held as the next due. `own`
    /// is the session's id ([`MulticastDispatcher::takes_ask`]).
    pub fn settle<L, H, Q, E, const MAX_PEERS: usize, G, W2>(
        &mut self,
        read_to_bound: bool,
        own: &crate::session_zid::SessionZid,
        parts: &mut StepParts<'_, '_, L, H, Q, MAX_PEERS, G, W2>,
        events: &mut E,
    ) where
        L: GroupLink + ?Sized,
        H: GroupHost<L>,
        Q: GroupChains<MAX_PEERS, G, W2, Resume = P>,
        E: EventSink + ?Sized,
        G: TableGrowth,
        W2: MemberRow,
    {
        self.read_to_bound = read_to_bound;
        let table = &mut *parts.table;
        let chains = &mut *parts.chains;
        let now_ms = self.walk.now_ms;
        ask_due::<L, H, E, MAX_PEERS, G, W2>(table, parts.host, (now_ms, own), events);
        // The reads' records let the lock go, and the step's end reads the table, the chains and the
        // due under it.
        let events = Held::of(events);
        // A member met in the reads is answered with a JOIN at the next step, one for all of them,
        // where the hand of its arrival sent none (`MulticastDispatcher::take_owed_join`), or
        // one met again once the last is old enough, under a holder whose own sends do not lose
        // what they say by it.
        let members = table.get(events.hold());
        if members.tells_owed_join() {
            parts.host.join_awaited();
        }
        self.answer_due_ms = answer_due_ms::<L, H>(members.join_due_ms(), || members.owes_join());
        // What the reads brought, a member's lapse or a chain's deadline, may come before what was
        // held, as may the first of those the walk left. A datagram the socket keeps is read on at
        // once.
        // A session a member's JOIN ended in a read is stepped again at once, which releases its
        // link (`Self::over`).
        let due_ms = if self.resume.is_some()
            || (MISMATCH_ENDS_TRANSPORT && !table.get(events.hold()).is_running())
        {
            DUE_READ_ANEW
        } else {
            let lapse_ms = table.exclusive(events.hold()).first_lapse_ms();
            self.sends_due_ms().min(lapse_ms).min(chains.due_ms())
        };
        self.due.state(due_ms);
    }

    /// One step of the session over `parts`' table and link, with its holder's parts and its
    /// members' chains, stopped where `input` asks it (its begin's, [`Self::begin`]), walked as a
    /// face's read is walked where its time came (`FaceRead::walk`, `ReadInput::Due`) over its reads
    /// (`StepReads`): begun ([`Self::begin`]), the first datagram read into `events`, the members
    /// judged ([`Self::judge`]), up to `input.most` datagrams read while it takes another
    /// ([`Self::read_one`]), then ended at the walk's end ([`Self::settle`]). `Some(outcome)` once
    /// the session ended.
    pub fn step<L, H, Q, R, E, const MAX_PEERS: usize, G, W2>(
        &mut self,
        input: StepInput<'_>,
        mut parts: StepParts<'_, '_, L, H, Q, MAX_PEERS, G, W2>,
        events: &mut E,
        stats: &R,
    ) -> Option<MulticastOutcome>
    where
        L: GroupLink + ?Sized,
        H: GroupHost<L>,
        Q: GroupChains<MAX_PEERS, G, W2, Resume = P>,
        R: MulticastStatsRecorder + ?Sized,
        E: EventSink,
        G: TableGrowth,
        W2: MemberRow,
    {
        self.reading(input.now_ms, input.most, &*parts.link, input.stop);
        let mut reads = self.reads(input.params, &mut parts, stats, None);
        FaceRead::over(&mut reads).walk(ReadInput::Due, input.now_ms, events);
        reads.ended()
    }

    /// The reads of the step [`Self::reading`] began, against `params`, over `parts`, as a
    /// face's receive (`StepReads`), which a read walks as a face's and which the walk's end
    /// settles: `clock` the clock a run of waits reads ([`Self::waits_until`]).
    pub fn reads<'s, 'p, 't, L, H, Q, R, const MAX_PEERS: usize, G, W2>(
        &'s mut self,
        params: &'s MulticastParams,
        parts: &'s mut StepParts<'p, 't, L, H, Q, MAX_PEERS, G, W2>,
        stats: &'s R,
        clock: Option<StepClock<'s>>,
    ) -> StepReads<'s, 'p, 't, W, P, L, H, Q, R, MAX_PEERS, G, W2>
    where
        L: ?Sized,
        R: ?Sized,
        G: TableGrowth,
        W2: MemberRow,
    {
        StepReads {
            step: self,
            params,
            parts,
            stats,
            clock,
        }
    }
}

/// What one read of a step took ([`GroupStep::read_one`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOne {
    /// A datagram, walked whole.
    Walked,
    /// A datagram whose walk stopped inside it, kept by the socket for the next step.
    Kept,
    /// None: the socket held no datagram.
    Empty,
}

/// Tell `table` at `now_ms` that the holder heeds the tokens of the group's members, where it does so
/// since this was asked last ([`GroupHost::heeds_tokens`]), and `events` what is done with it.
#[inline(always)]
fn tell_heeds<L, H, E, const MAX_PEERS: usize, G, W2>(
    table: &mut TableRef<'_, MAX_PEERS, G, W2>,
    host: &mut H,
    now_ms: u64,
    events: &mut E,
) where
    L: GroupLink + ?Sized,
    H: GroupHost<L>,
    E: EventSink + ?Sized,
    G: TableGrowth,
    W2: MemberRow,
{
    if let Some(stand) = host.heeds_tokens() {
        tokens_heeded(table, stand, now_ms, events);
    }
}

/// Tell `table` at `now_ms` that the tokens of the group's members are heeded, where `stand` those
/// that stand too, and `events` what each node is done with for it.
// Apart from the gate: a step asks it ahead of each datagram, whose records are handed out of the same
// frame.
#[cold]
#[inline(never)]
fn tokens_heeded<E, const MAX_PEERS: usize, G, W2>(
    table: &mut TableRef<'_, MAX_PEERS, G, W2>,
    stand: bool,
    now_ms: u64,
    events: &mut E,
) where
    E: EventSink + ?Sized,
    G: TableGrowth,
    W2: MemberRow,
{
    let mut events = Held::of(events);
    let mut from = 0;
    while let Some((next, duties)) = table.get(events.hold()).tokens_heard(from, stand, now_ms) {
        tell_duties(&mut events, duties);
        from = next;
    }
}

/// Tell `events` that the group is to be asked at `now_ms`, behind the JOIN of the step where one left,
/// for the tokens too where the holder heeds them from here on. `own` is the session's id
/// ([`MulticastDispatcher::takes_ask`]).
#[inline(never)]
fn ask_due<L, H, E, const MAX_PEERS: usize, G, W2>(
    table: &mut TableRef<'_, MAX_PEERS, G, W2>,
    host: &mut H,
    (now_ms, own): (u64, &crate::session_zid::SessionZid),
    events: &mut E,
) where
    L: GroupLink + ?Sized,
    H: GroupHost<L>,
    E: EventSink + ?Sized,
    G: TableGrowth,
    W2: MemberRow,
{
    tell_heeds::<L, H, E, MAX_PEERS, G, W2>(table, host, now_ms, events);
    let mut events = Held::of(events);
    if table.exclusive(events.hold()).takes_ask(now_ms, own) {
        events.event(IterationEvent::MulticastAskDue);
    }
}

/// What a step's reads ask of their clock ([`StepClock`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockAsk {
    /// A reading of the clock, in microseconds.
    NowUs,
    /// The reading held, in microseconds, in the milliseconds of the session's epoch, which the
    /// datagrams read after a wait are stamped with.
    MsAt(u64),
}

crate::thin_fn! {
    /// The clock a run of a step's reads that waits in the socket's receive reads after each wait
    /// ([`GroupStep::waits_until`]).
    pub struct StepClock: Fn(ask: ClockAsk) -> u64;
}

/// The reads of one step of a group's session as a face's receive (`FaceRx`), so the walk every
/// face's reads are stepped by steps them (`FaceRead::walk`): each unit one datagram, read while
/// the step's bound is not reached, no datagram was kept and the hand takes another, and where the
/// step's reads wait ([`GroupStep::waits_until`]) a wait in the socket's receive between two runs
/// of those. Where the step's time came its sends leave before anything it reads is handed out
/// (`FaceRx::begin`, [`GroupStep::begin`]) and the members' leases are judged after the first
/// datagram (`FaceRx::serve`, [`GroupStep::judge`]), as a link's are, or before the first wait,
/// each put off while one's lease ended and the socket holds more to read (`Self::judge_owed`);
/// the walk serves nothing further between two units and reads the step's reading of the clock.
/// The walk's end settles the step (`FaceRx::end`, [`GroupStep::settle`]).
pub struct StepReads<
    's,
    'p,
    't,
    W: WordCell,
    P,
    L: ?Sized,
    H,
    Q,
    R: ?Sized,
    const MAX_PEERS: usize,
    G: TableGrowth,
    W2: MemberRow,
> {
    /// The step, which keeps where its walk stands.
    step: &'s mut GroupStep<W, P>,
    params: &'s MulticastParams,
    parts: &'s mut StepParts<'p, 't, L, H, Q, MAX_PEERS, G, W2>,
    stats: &'s R,
    clock: Option<StepClock<'s>>,
}

impl<W, P, L, H, Q, R, const MAX_PEERS: usize, G, W2>
    StepReads<'_, '_, '_, W, P, L, H, Q, R, MAX_PEERS, G, W2>
where
    W: WordCell,
    P: Copy,
    L: ?Sized,
    Q: GroupChains<MAX_PEERS, G, W2, Resume = P>,
    R: ?Sized,
    G: TableGrowth,
    W2: MemberRow,
{
    /// The session's end, where the step's begin found it ended.
    pub fn ended(&self) -> Option<MulticastOutcome> {
        self.step.ended()
    }
}

impl<W, P, L, H, Q, R, const MAX_PEERS: usize, G, W2>
    StepReads<'_, '_, '_, W, P, L, H, Q, R, MAX_PEERS, G, W2>
where
    W: WordCell,
    P: Copy,
    L: GroupLink + ?Sized,
    H: GroupHost<L>,
    Q: GroupChains<MAX_PEERS, G, W2, Resume = P>,
    R: MulticastStatsRecorder + ?Sized,
    G: TableGrowth,
    W2: MemberRow,
{
    /// Read the next datagram into `sink`: whether one was read.
    // Out of line: the walk's loop is unrolled around it, and each copy carried the socket's
    // receive.
    #[inline(never)]
    fn read<F: EventSink>(&mut self, sink: &mut F) -> bool {
        self.step.read_one(
            self.params,
            self.parts,
            sink,
            self.stats,
            self.clock.as_ref(),
        ) != ReadOne::Empty
    }

    /// Judge the members where the step's time came and they are not judged yet. A member whose
    /// lease ended by then is not judged while the socket holds a datagram this node has not read
    /// ([`Self::unread`]), as a link's peer is not (`crate::drive::hear_unread`): the silence may be
    /// this node's own, which was kept from its reads, and the datagram the member's. It is judged
    /// once the step's reads left the socket empty, or at the next step, which the lease has due.
    fn judge_owed<F: EventSink>(&mut self, sink: &mut F) {
        if !self.step.walk.due_came {
            return;
        }
        let now_ms = self.step.walk.now_ms;
        let first_lapse_ms = {
            let held = Held::of(&mut *sink);
            self.parts.table.get(held.hold()).first_lapse_ms()
        };
        if first_lapse_ms <= now_ms && self.unread(sink) {
            return;
        }
        self.step.walk.due_came = false;
        self.step.judge(now_ms, self.parts, sink);
    }

    /// Whether the socket holds a datagram not read yet, received here and kept for the next read:
    /// `false` of a socket that keeps none, whose next receive would lose it, and for a `sink` that
    /// takes no other, which may still hold what the last receive lent.
    fn unread<F: EventSink>(&mut self, sink: &mut F) -> bool {
        if self.step.walk.kept {
            return true;
        }
        let link = &mut *self.parts.link;
        let holds = link.keeps_input() && sink.takes_another() && link.recv_with(&mut |_, _| {});
        if holds {
            link.keep();
        }
        holds
    }

    /// Read the clock ahead of the next datagram of a run that ends by a time: whether the run ends
    /// before it, at its deadline, at the time of a JOIN owed or as `sink` owes the session a turn.
    fn time_out<F: EventSink>(&mut self, sink: &mut F) -> bool {
        let Some(clock) = self.clock else {
            return false;
        };
        let now_us = clock.call(ClockAsk::NowUs);
        let walk = &mut self.step.walk;
        walk.now_us = now_us;
        walk.now_ms = clock.call(ClockAsk::MsAt(now_us));
        let (now_ms, over) = (walk.now_ms, now_us >= walk.deadline_us);
        over || now_ms >= self.owed_due_ms(sink) || sink.owes_turn(now_us)
    }

    /// When the next step is to send what the members are owed: a JOIN, or the group's ask, which is made
    /// here, or its time drawn, where the reads or the members' times came to owe one. Left to the step's
    /// end it would end the run at once.
    fn owed_due_ms<F: EventSink>(&mut self, sink: &mut F) -> u64 {
        let asks = (self.step.walk.now_ms, &self.params.zid);
        let StepParts { table, host, .. } = &mut *self.parts;
        if table.join_due_ms() == 0 {
            ask_due::<L, H, F, MAX_PEERS, G, W2>(table, host, asks, sink);
        }
        answer_due_ms::<L, H>(table.join_due_ms(), || table.owes_join())
    }

    /// The next datagram the run's reads take into `sink` after a wait, waited for where the
    /// reads after the last ended and the run goes on: whether one was read.
    fn take_run<F: EventSink>(&mut self, sink: &mut F) -> bool {
        loop {
            match self.step.walk.run {
                StepRun::Held | StepRun::Reads => {
                    if self.step.holds_whole_unit() && sink.takes_another() && self.read(sink) {
                        return true;
                    }
                    let answer_due_ms = self.owed_due_ms(sink);
                    let walk = &mut self.step.walk;
                    if walk.run == StepRun::Held {
                        return false;
                    }
                    walk.run = if walk.kept
                        || !sink.takes_another()
                        || walk.now_us >= walk.deadline_us
                        || walk.now_ms >= answer_due_ms
                        || sink.owes_turn(walk.now_us)
                    {
                        StepRun::Over
                    } else {
                        StepRun::Waits
                    };
                }
                StepRun::Timed => {
                    let reads = self.step.holds_whole_unit();
                    let out = reads
                        && (!sink.takes_another()
                            || (self.step.walk.read != 0 && self.time_out(sink)));
                    if reads && !out && self.read(sink) {
                        return true;
                    }
                    if out {
                        self.step.leaves_input();
                    }
                    self.step.walk.run = StepRun::Over;
                    return false;
                }
                StepRun::Wait | StepRun::Waits => {
                    let Some(clock) = self.clock.filter(|_| self.step.walk.ended.is_none()) else {
                        self.step.walk.run = StepRun::Over;
                        return false;
                    };
                    // Before each wait, which may last to the run's deadline.
                    self.judge_owed(sink);
                    sink.waits();
                    // A JOIN the reads of the run came to owe later is sent by the next step, so no
                    // wait lasts past its time.
                    let answer_due_ms = self.owed_due_ms(sink);
                    let walk = &self.step.walk;
                    let answer_us =
                        (answer_due_ms.saturating_sub(walk.now_ms)).saturating_mul(1000);
                    let left_us = (walk.deadline_us.saturating_sub(walk.now_us)).min(answer_us);
                    let kept = self
                        .parts
                        .link
                        .await_input(left_us, walk.now_us, &mut || clock.call(ClockAsk::NowUs));
                    let now_us = clock.call(ClockAsk::NowUs);
                    // A run that ends at a wait that kept nothing goes on at its reading too: the
                    // step ends as one that found the socket empty.
                    let walk = &mut self.step.walk;
                    walk.now_us = now_us;
                    walk.now_ms = clock.call(ClockAsk::MsAt(now_us));
                    walk.read = 0;
                    walk.run = match walk.run {
                        _ if !kept => StepRun::Over,
                        StepRun::Wait => StepRun::Timed,
                        _ => StepRun::Reads,
                    };
                    // The callbacks of the datagram before the wait may have run for long, and the
                    // step's own sends were made as it began.
                    if kept {
                        sink.goes_on(Some(walk.now_ms));
                    }
                }
                StepRun::Over => return false,
            }
        }
    }
}

impl<W, P, L, H, Q, R, const MAX_PEERS: usize, G, W2> FaceRx
    for StepReads<'_, '_, '_, W, P, L, H, Q, R, MAX_PEERS, G, W2>
where
    W: WordCell,
    P: Copy,
    L: GroupLink + ?Sized,
    H: GroupHost<L>,
    Q: GroupChains<MAX_PEERS, G, W2, Resume = P>,
    R: MulticastStatsRecorder + ?Sized,
    G: TableGrowth,
    W2: MemberRow,
{
    // Bounded by the step's own reads (`input.most`), not by the walk's run.
    const RUN: usize = usize::MAX;

    // The begin of a step whose session ended reads nothing after it.
    fn begin<F: EventSink>(&mut self, _now_ms: u64, sink: &mut F) {
        let held = Held::of(&mut *sink);
        self.step
            .begin(self.params, self.parts, self.stats, held.hold());
    }

    // A datagram a take, bounded by the step's own reads.
    fn take<F: EventSink>(&mut self, _now_ms: u64, on: bool, sink: &mut F) -> TakeEnd {
        if (!on || sink.reads_on()) && self.take_run(sink) {
            TakeEnd::Unit
        } else {
            TakeEnd::Nothing
        }
    }

    // The members are judged once a step at most, where its time came, and nothing is served between
    // two units: the step reads one reading of the clock.
    fn serve<F: EventSink>(&mut self, _now_ms: u64, sink: &mut F) -> bool {
        if self.step.walk.ended.is_some() {
            return true;
        }
        self.judge_owed(sink);
        false
    }

    fn over(&mut self) -> bool {
        self.step.holds_whole_unit()
    }

    // A group's session is open from its join: what it reads is the session's from the first.
    fn established(&self) -> bool {
        true
    }

    // Nothing to settle for a step whose begin found the session ended.
    fn end<F: EventSink>(&mut self, sink: &mut F) {
        if self.step.walk.ended.is_none() {
            self.judge_owed(sink);
            let walk = &self.step.walk;
            // A run its hand read on no further of was not told of the socket's end.
            let read_to_bound = walk.read == walk.most.get() || walk.run == StepRun::Timed;
            self.step
                .settle(read_to_bound, &self.params.zid, self.parts, sink);
        }
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::multicast_dispatch::{MulticastConfig, JOIN_AGAIN_MS};
    use crate::multicast_join::encode_join;
    use crate::sn::{mask_from_res, MulticastTxConduits};
    use alloc::collections::VecDeque;
    use alloc::vec::Vec;
    use core::net::{IpAddr, Ipv4Addr};
    use wz_codecs::whatami::WhatAmI;

    fn params(zid: [u8; 4]) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::from_array(zid),
            lease_ms: 5_000,
            join_interval_ms: 1_000,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    fn join_of(zid: [u8; 4]) -> Vec<u8> {
        let p = params(zid);
        encode_join(&p, &MulticastTxConduits::new(mask_from_res(p.seq_num_res)))
    }

    /// An in-memory socket: what it was handed to read, what a wait in its receive keeps next,
    /// one a wait, what it sent, and the datagram it lent last, which it keeps for the next read
    /// where it keeps one its reader stopped inside, which it says it does where it `keeps`. It does
    /// not open where it `refuses`, and has no carrier where that is `gone`.
    #[derive(Default)]
    struct Wire {
        keeps: bool,
        refuses: bool,
        gone: bool,
        inbound: VecDeque<(Vec<u8>, SocketAddr)>,
        waiting: VecDeque<(Vec<u8>, SocketAddr)>,
        waits: Vec<(u64, u64)>,
        sent: Vec<Vec<u8>>,
        lent: Option<(Vec<u8>, SocketAddr)>,
        closes: usize,
    }

    impl GroupLink for Wire {
        fn open(&mut self) -> bool {
            !self.refuses
        }
        fn close(&mut self) {
            self.closes += 1;
        }
        fn service(&self) {}
        fn carrier_up(&self) -> bool {
            !self.gone
        }
        fn send_to_group(&mut self, datagram: &[u8]) {
            self.sent.push(datagram.to_vec());
        }
        fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            let Some((datagram, from)) = self.inbound.pop_front() else {
                return false;
            };
            f(&datagram, from);
            self.lent = Some((datagram, from));
            true
        }
        fn keeps_input(&self) -> bool {
            self.keeps
        }
        fn keep(&mut self) {
            if let Some(lent) = self.lent.take() {
                self.inbound.push_front(lent);
            }
        }
        fn await_input(
            &mut self,
            timeout_us: u64,
            since_us: u64,
            _now_us: &mut dyn FnMut() -> u64,
        ) -> bool {
            self.waits.push((timeout_us, since_us));
            if self.keeps && !self.inbound.is_empty() {
                return true;
            }
            let Some(next) = self.waiting.pop_front() else {
                return false;
            };
            self.inbound.push_back(next);
            true
        }
    }

    /// A holder that frames its own beacon and sends nothing else.
    struct Beacon;

    impl GroupHost<Wire> for Beacon {
        // It sends nothing of its own.
        const JOINS_AHEAD: bool = true;
        fn offer_held<R: MulticastStatsRecorder + ?Sized>(&mut self, _: &mut Wire, _: &R) -> bool {
            false
        }
        // It keeps no mark of what it sent: its ticks end with no KeepAlive.
        fn write_own<R: MulticastStatsRecorder + ?Sized>(
            &mut self,
            link: &mut Wire,
            sends: OwnSends<'_>,
            _: &R,
        ) -> bool {
            if let Some(params) = sends.join {
                link.send_to_group(&encode_join(
                    params,
                    &MulticastTxConduits::new(mask_from_res(params.seq_num_res)),
                ));
            }
            true
        }
    }

    fn at(port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), port)
    }

    /// One body steps a group: the first step beacons, and at a later due a member that fell silent
    /// goes on a step that reads another member's datagram,
    /// as a link's lease is judged at its due whatever arrives. The CONTROL is the step before the
    /// silent member's lease passed, which keeps both. Turned red by a step that judges the leases
    /// only when it read nothing, or that holds no due (`GroupStep::step`).
    #[test]
    fn one_body_beacons_at_its_due_and_judges_a_silent_members_lease_on_a_step_that_reads() {
        let mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let silent = join_of([0x11, 0x22, 0x33, 0x44]);
        let talking = join_of([0x55, 0x66, 0x77, 0x88]);
        let run = |dispatcher: &mut MulticastDispatcher<4>,
                   wire: &mut Wire,
                   step: &mut GroupStep<_, _>,
                   now_ms: u64| {
            step.step(
                StepInput {
                    params: &mine,
                    now_ms,
                    most: NonZeroUsize::MIN,
                    stop: false,
                },
                StepParts {
                    table: &mut TableRef::of(dispatcher),
                    link: wire,
                    host: &mut Beacon,
                    chains: &mut NoChains,
                },
                &mut |_: IterationEvent<'_, '_>| {},
                &(),
            )
        };
        wire.inbound.push_back((silent, at(7447)));
        assert!(run(&mut dispatcher, &mut wire, &mut step, 0).is_none());
        assert_eq!(wire.sent.len(), 1, "the first beacon");
        wire.inbound.push_back((talking.clone(), at(7448)));
        assert!(run(&mut dispatcher, &mut wire, &mut step, 0).is_none());
        assert_eq!(dispatcher.active_peers(), 2);
        wire.inbound.push_back((talking.clone(), at(7448)));
        assert!(run(&mut dispatcher, &mut wire, &mut step, 4_000).is_none());
        assert_eq!(dispatcher.active_peers(), 2, "CONTROL: no lease passed yet");
        wire.inbound.push_back((talking, at(7448)));
        assert!(run(&mut dispatcher, &mut wire, &mut step, 6_000).is_none());
        let left: Vec<SocketAddr> = dispatcher.members().map(|m| m.addr).collect();
        assert_eq!(
            left,
            [at(7448)],
            "the silent member's lease passed at 5,001"
        );
    }

    /// One step at `now_ms` of the session `step` keeps over `dispatcher` and `wire`, reading up to
    /// `most` datagrams into `events`.
    fn step_at<E: EventSink>(
        dispatcher: &mut MulticastDispatcher<4>,
        wire: &mut Wire,
        step: &mut GroupStep<core::cell::Cell<u64>, core::convert::Infallible>,
        now_ms: u64,
        most: usize,
        events: &mut E,
    ) -> Option<MulticastOutcome> {
        let mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
        step.step(
            StepInput {
                params: &mine,
                now_ms,
                most: NonZeroUsize::new(most).expect("a bound of one or more"),
                stop: false,
            },
            StepParts {
                table: &mut TableRef::of(dispatcher),
                link: wire,
                host: &mut Beacon,
                chains: &mut NoChains,
            },
            events,
            &(),
        )
    }

    /// A group whose link does not open is a lost link, answered by its first step: no beacon
    /// leaves on it, the JOIN it holds is not read, and it is let go of once. The CONTROL is the
    /// same group on a link that opens. Turned red by a step that runs a session whose link did
    /// not open (`GroupStep::lost_at_open` unread), or by one that keeps the link.
    #[test]
    fn a_group_whose_link_does_not_open_sends_no_beacon_and_ends_lost() {
        for refuses in [false, true] {
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire {
                refuses,
                ..Wire::default()
            };
            wire.inbound
                .push_back((join_of([0x11, 0x22, 0x33, 0x44]), at(7447)));
            let mut step = GroupStep::opened(&mut dispatcher, &mut wire, None);
            let mut events = |_: IterationEvent<'_, '_>| {};
            let ended = step_at(&mut dispatcher, &mut wire, &mut step, 0, 1, &mut events);
            let ran = usize::from(!refuses);
            assert_eq!(
                matches!(ended, Some(MulticastOutcome::LinkLost(_))),
                refuses,
                "{ended:?}"
            );
            assert_eq!(dispatcher.is_running(), !refuses);
            assert_eq!(wire.sent.len(), ran, "the beacon, where the link opened");
            assert_eq!(
                wire.inbound.len(),
                1 - ran,
                "the JOIN, read where it opened"
            );
            assert_eq!(dispatcher.active_peers(), ran);
            assert_eq!(
                wire.closes,
                1 - ran,
                "a link that did not open is let go of"
            );
        }
    }

    /// A group whose carrier went ends as a lost link at its next step: its members go with it,
    /// its link is let go of, and nothing is sent over a link that carries nothing, a beacon that
    /// is due included. The CONTROL is the step before, which admits the member and beacons.
    /// Turned red by a step that beacons before it asks for the carrier, or by an end that keeps
    /// the members or the link.
    #[test]
    fn a_group_whose_carrier_went_ends_lost_with_its_members_and_its_link() {
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step = GroupStep::opened(&mut dispatcher, &mut wire, None);
        wire.inbound
            .push_back((join_of([0x11, 0x22, 0x33, 0x44]), at(7447)));
        let mut events = |_: IterationEvent<'_, '_>| {};
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 0, 1, &mut events).is_none());
        assert_eq!(
            (dispatcher.active_peers(), wire.sent.len(), wire.closes),
            (1, 1, 0),
            "CONTROL: a member, a beacon, and the link held"
        );
        wire.gone = true;
        let ended = step_at(&mut dispatcher, &mut wire, &mut step, 2_000, 1, &mut events);
        assert!(
            matches!(ended, Some(MulticastOutcome::LinkLost(_))),
            "{ended:?}"
        );
        assert!(!dispatcher.is_running());
        assert_eq!(
            (dispatcher.active_peers(), wire.sent.len(), wire.closes),
            (0, 1, 1),
            "no member, no second beacon, and the link let go of"
        );
    }

    /// A member's JOIN that the group's `end-transport` meets ends the session in the read that
    /// met it, and the step after answers `Stopped` and closes the link once, as the read held
    /// none. The JOIN is the member's own of another batch size, which zenoh-pico's rule reads.
    /// Turned red by a release the step leaves owed, or a session that runs on.
    #[test]
    fn known_peer_mismatch_end_closes_the_link_at_the_next_step() {
        use crate::policy::KnownPeerMismatch;
        // A build whose domain holds `forget-peer` alone ends no session for a JOIN.
        if !MISMATCH_ENDS_TRANSPORT {
            return;
        }
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig {
            known_peer_mismatch: crate::policy_binding::Bound::select(
                KnownPeerMismatch::EndTransport,
            )
            .expect("inside the domain"),
            ..MulticastConfig::new(5_000)
        });
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let member = [0x11, 0x22, 0x33, 0x44];
        let mut changed = params(member);
        changed.batch_size = 1_024;
        wire.inbound.push_back((join_of(member), at(7447)));
        wire.inbound.push_back((
            encode_join(
                &changed,
                &MulticastTxConduits::new(mask_from_res(changed.seq_num_res)),
            ),
            at(7447),
        ));
        let mut events = |_: IterationEvent<'_, '_>| {};
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 0, 2, &mut events).is_none());
        assert!(!dispatcher.is_running(), "the read ended the session");
        assert_eq!(wire.closes, 0, "CONTROL: the read holds no link");
        assert_eq!(
            step_at(&mut dispatcher, &mut wire, &mut step, 0, 2, &mut events),
            Some(MulticastOutcome::Stopped)
        );
        assert_eq!(wire.closes, 1, "the step released the link");
        assert_eq!(
            step_at(&mut dispatcher, &mut wire, &mut step, 0, 2, &mut events),
            Some(MulticastOutcome::Stopped)
        );
        assert_eq!(wire.closes, 1, "once");
    }

    /// A step reads up to its bound of the datagrams the socket holds with its fixed part done once,
    /// one beacon for the burst, ends its reads at the first receive that finds none, and says
    /// whether they ended on the bound. The CONTROL is the step that reads one. Turned red by a step
    /// that beacons per datagram, reads past its bound or stops after the first, that marks a
    /// burst that ended on an empty socket as read to its bound, or that carries the reads of the
    /// step before into the next (`GroupStep::reading`).
    #[test]
    fn a_step_reads_up_to_its_bound_with_one_beacon_and_says_where_its_reads_ended() {
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let member = join_of([0x11, 0x22, 0x33, 0x44]);
        wire.inbound = core::iter::repeat_n((member, at(7447)), 6).collect();
        let mut quiet = |_: IterationEvent<'_, '_>| {};
        assert!(!step.read_to_bound(), "no step yet");

        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 0, 1, &mut quiet).is_none());
        assert_eq!(
            (wire.inbound.len(), wire.sent.len()),
            (5, 1),
            "CONTROL: one read, with the first beacon"
        );
        assert!(step.read_to_bound(), "CONTROL: the step read its one");

        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 1_000, 3, &mut quiet).is_none());
        assert_eq!(
            (wire.inbound.len(), wire.sent.len()),
            (2, 2),
            "three read in one step, with one beacon for the three"
        );
        assert!(step.read_to_bound(), "three of the five read");

        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 1_000, 3, &mut quiet).is_none());
        assert_eq!(
            (wire.inbound.len(), wire.sent.len()),
            (0, 2),
            "the two left read, and no beacon before its due"
        );
        assert!(
            !step.read_to_bound(),
            "the burst ended on a receive that found none"
        );
        assert_eq!(
            dispatcher.active_peers(),
            1,
            "every JOIN was the one member's"
        );
    }

    /// A hand a walk of a step's reads hands to: each event and record it is handed counted, and
    /// the room it counts down, a datagram or record asked, where it has one.
    #[cfg(feature = "session-unicast")]
    #[derive(Default)]
    struct Count {
        seen: usize,
        room: Option<usize>,
    }

    #[cfg(feature = "session-unicast")]
    impl Count {
        fn takes(&mut self) -> bool {
            let Some(room) = self.room.as_mut() else {
                return true;
            };
            let has = *room;
            *room = has.saturating_sub(1);
            has > 0
        }
    }

    #[cfg(feature = "session-unicast")]
    impl EventSink for Count {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {
            self.seen += 1;
        }

        fn takes_another(&mut self) -> bool {
            self.takes()
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// One step at `now_ms` of the session `step` keeps over `dispatcher` and `wire`, made of its
    /// parts as a read that walks its reads as a face's makes it: begun, its reads walked into
    /// `hand` by the face's walk, then settled, departures told `hand`.
    #[cfg(feature = "session-unicast")]
    fn walked_at(
        dispatcher: &mut MulticastDispatcher<4>,
        wire: &mut Wire,
        step: &mut GroupStep<core::cell::Cell<u64>, core::convert::Infallible>,
        now_ms: u64,
        most: usize,
        hand: &mut Count,
    ) -> Option<MulticastOutcome> {
        let mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
        let most = NonZeroUsize::new(most).expect("a bound of one or more");
        let mut table = TableRef::of(dispatcher);
        let mut parts = StepParts {
            table: &mut table,
            link: wire,
            host: &mut Beacon,
            chains: &mut NoChains,
        };
        step.reading(now_ms, most, &*parts.link, false);
        let mut reads = step.reads(&mine, &mut parts, &(), None);
        FaceRead::over(&mut reads).walk(ReadInput::Due, now_ms, hand);
        reads.ended()
    }

    /// What a session's socket and members are after a step: the datagrams it sent and still
    /// holds, whether its reads ended on their bound, its held due, and its members.
    #[cfg(feature = "session-unicast")]
    fn state_of(
        dispatcher: &MulticastDispatcher<4>,
        wire: &Wire,
        step: &GroupStep<core::cell::Cell<u64>, core::convert::Infallible>,
    ) -> (usize, usize, bool, Option<u64>, Vec<SocketAddr>) {
        (
            wire.sent.len(),
            wire.inbound.len(),
            step.read_to_bound(),
            step.held_due_ms(),
            dispatcher.members().map(|m| m.addr).collect(),
        )
    }

    /// The same socket and members stepped by `GroupStep::step` and by its parts walked as a face's
    /// reads (a walk of `StepReads` by `FaceRead::walk`, its end the step's settle) hand the same
    /// events, send the same beacons, read to the same bound, hold the same due and keep the same
    /// members, a silent member's lease judged at the due on a step that reads another's
    /// datagrams. The CONTROL is the step before that lease passed, which keeps both. Turned red by
    /// a walk of the reads that reads past the step's bound (`StepReads::holds_input`), or a walk
    /// whose step is not settled at its end, which leaves the lease unjudged and the due unheld
    /// (`StepReads::end`).
    #[cfg(feature = "session-unicast")]
    #[test]
    fn the_parts_of_a_step_walked_as_a_faces_reads_are_the_step() {
        let silent = join_of([0x11, 0x22, 0x33, 0x44]);
        let talking = join_of([0x55, 0x66, 0x77, 0x88]);
        type Handed = Vec<(Vec<u8>, SocketAddr)>;
        // Each step: when it is made, the datagrams handed in before it, and its bound.
        let steps: [(u64, Handed, usize); 4] = [
            (0, alloc::vec![(silent, at(7447))], 1),
            (0, alloc::vec![(talking.clone(), at(7448)); 3], 2),
            (4_000, alloc::vec![(talking.clone(), at(7448)); 2], 3),
            (6_000, alloc::vec![(talking, at(7448)); 3], 3),
        ];
        let mut one = (
            MulticastDispatcher::<4>::new(MulticastConfig::new(5_000)),
            Wire::default(),
        );
        let mut parts = (
            MulticastDispatcher::<4>::new(MulticastConfig::new(5_000)),
            Wire::default(),
        );
        let mut by_step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut one.0, &mut one.1, None);
        let mut by_walk: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut parts.0, &mut parts.1, None);
        let (mut stepped, mut walked) = (Count::default(), Count::default());
        for (at_step, (now_ms, inbound, most)) in steps.into_iter().enumerate() {
            one.1.inbound.extend(inbound.iter().cloned());
            parts.1.inbound.extend(inbound);
            assert!(step_at(
                &mut one.0,
                &mut one.1,
                &mut by_step,
                now_ms,
                most,
                &mut stepped
            )
            .is_none());
            assert!(walked_at(
                &mut parts.0,
                &mut parts.1,
                &mut by_walk,
                now_ms,
                most,
                &mut walked
            )
            .is_none());
            assert_eq!(
                state_of(&parts.0, &parts.1, &by_walk),
                state_of(&one.0, &one.1, &by_step),
                "step {at_step}: the parts walked are the step"
            );
            assert_eq!(walked.seen, stepped.seen, "step {at_step}: the same events");
            if at_step == 2 {
                assert_eq!(parts.0.active_peers(), 2, "CONTROL: no lease passed yet");
            }
        }
        let left: Vec<SocketAddr> = parts.0.members().map(|m| m.addr).collect();
        assert_eq!(
            left,
            [at(7448)],
            "the silent member's lease passed at 5,001"
        );
        assert_eq!(parts.1.inbound.len(), 0, "every datagram read");
    }

    /// A clock that reads its readings in order, in microseconds, and the milliseconds of an epoch
    /// at 0.
    #[cfg(feature = "session-unicast")]
    struct Readings(core::cell::RefCell<VecDeque<u64>>);

    #[cfg(feature = "session-unicast")]
    impl Readings {
        fn of(readings: &[u64]) -> Self {
            Self(core::cell::RefCell::new(readings.iter().copied().collect()))
        }

        fn ask(&self, ask: ClockAsk) -> u64 {
            match ask {
                ClockAsk::NowUs => {
                    let next = self.0.borrow_mut().pop_front();
                    next.expect("a reading for each the run makes")
                }
                ClockAsk::MsAt(now_us) => now_us / 1_000,
            }
        }
    }

    /// The hand of a run of a step's reads: what it counts (`Count`), the reading at and past which
    /// it owes a turn, and what it had seen at each wait it was told of.
    #[cfg(feature = "session-unicast")]
    struct RunHand {
        hand: Count,
        owed_at: u64,
        waits: Vec<usize>,
        goes_on: Vec<(usize, Option<u64>)>,
        /// Whether the run it is handed waits once at most and ends by its deadline
        /// ([`GroupStep::waits_once`], [`GroupStep::ends_by`]).
        once: bool,
        ends_us: u64,
    }

    #[cfg(feature = "session-unicast")]
    impl Default for RunHand {
        fn default() -> Self {
            Self {
                hand: Count::default(),
                owed_at: u64::MAX,
                waits: Vec::new(),
                goes_on: Vec::new(),
                once: false,
                ends_us: u64::MAX,
            }
        }
    }

    #[cfg(feature = "session-unicast")]
    impl EventSink for RunHand {
        fn event(&mut self, event: IterationEvent<'_, '_>) {
            self.hand.event(event);
        }

        fn takes_another(&mut self) -> bool {
            self.hand.takes()
        }

        fn waits(&mut self) {
            self.waits.push(self.hand.seen);
        }

        fn owes_turn(&mut self, now_us: u64) -> bool {
            now_us >= self.owed_at
        }

        fn goes_on(&mut self, now_ms: Option<u64>) {
            self.goes_on.push((self.hand.seen, now_ms));
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// Members that keep no chain, each JOIN owed at once to one met taken as it is met, as the hand
    /// of an arrival sends it.
    #[cfg(feature = "session-unicast")]
    struct AnsweredAsMet;

    #[cfg(feature = "session-unicast")]
    impl<const MAX_PEERS: usize, G: TableGrowth, W: MemberRow> GroupChains<MAX_PEERS, G, W>
        for AnsweredAsMet
    {
        type Resume = core::convert::Infallible;

        fn walk<E: EventSink + ?Sized, R: MulticastStatsRecorder + ?Sized>(
            &mut self,
            table: &mut TableRef<'_, MAX_PEERS, G, W>,
            params: &MulticastParams,
            read: GroupRead<'_, Self::Resume>,
            events: &mut E,
            stats: &R,
        ) -> Option<Self::Resume> {
            let resume = NoChains.walk(table, params, read, events, stats);
            let _ = table.get(Held::of(events).hold()).take_owed_join();
            resume
        }

        fn sweep<F: EventSink + ?Sized>(
            &mut self,
            table: &mut TableRef<'_, MAX_PEERS, G, W>,
            now_ms: u64,
            events: &mut Held<'_, F>,
        ) {
            NoChains.sweep(table, now_ms, events);
        }

        fn due_ms(&self) -> u64 {
            u64::MAX
        }

        fn let_go_every(&mut self) {}

        fn bound_messages(&mut self, _max_bytes: usize) {}
    }

    /// One step of a session at `since_us` whose reads are one run from there up to
    /// `deadline_us`, `most` datagrams after each wait, the clock read from `clock`: the
    /// datagrams it read.
    #[cfg(feature = "session-unicast")]
    #[allow(clippy::too_many_arguments)]
    fn run_at(
        dispatcher: &mut MulticastDispatcher<4>,
        wire: &mut Wire,
        step: &mut GroupStep<core::cell::Cell<u64>, core::convert::Infallible>,
        most: NonZeroUsize,
        since_us: u64,
        deadline_us: u64,
        clock: &Readings,
        hand: &mut RunHand,
    ) -> usize {
        let mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
        let mut table = TableRef::of(dispatcher);
        let mut parts = StepParts {
            table: &mut table,
            link: wire,
            host: &mut Beacon,
            chains: &mut AnsweredAsMet,
        };
        let now_ms = clock.ask(ClockAsk::MsAt(since_us));
        step.reading(now_ms, most, &*parts.link, false);
        step.waits_until(since_us, deadline_us);
        if hand.once {
            step.waits_once();
            step.ends_by(hand.ends_us);
        }
        let mut reads = step.reads(
            &mine,
            &mut parts,
            &(),
            Some(StepClock::over(clock, Readings::ask)),
        );
        let mut read = FaceRead::over(&mut reads);
        let walked = read.walk(ReadInput::Due, now_ms, hand);
        // A run of one wait ends on reads of what the socket holds, as a run of none does: below their
        // bound the socket is asked no more, and the next read is told it may hold some.
        let ends = [
            crate::face_read::Walked::Done,
            crate::face_read::Walked::Held,
        ];
        assert!(
            ends[..1 + usize::from(hand.once)].contains(&walked),
            "the step begins"
        );
        read.taken()
    }

    /// A step told to leave its input ([`GroupStep::leaves_input`]) makes its own sends and reads
    /// nothing, and says the socket may hold more, which the next step reads. Turned red by a step
    /// that reads all the same, or that answers as one that found the socket empty.
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_step_that_leaves_its_input_sends_what_it_owes_and_reads_nothing() {
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let join = join_of([0x11, 0x22, 0x33, 0x44]);
        wire.inbound = [(join, at(7447))].into_iter().collect();
        let mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
        for leaves in [true, false] {
            let mut table = TableRef::of(&mut dispatcher);
            let mut parts = StepParts {
                table: &mut table,
                link: &mut wire,
                host: &mut Beacon,
                chains: &mut NoChains,
            };
            step.reading(0, NonZeroUsize::MIN, &*parts.link, false);
            if leaves {
                step.leaves_input();
            }
            let taken = {
                let mut reads = step.reads(&mine, &mut parts, &(), None);
                let mut read = FaceRead::over(&mut reads);
                read.walk(ReadInput::Due, 0, &mut |_: IterationEvent<'_, '_>| {});
                read.taken()
            };
            assert_eq!(taken, usize::from(!leaves), "leaves its input: {leaves}");
            assert!(step.read_to_bound(), "the socket may hold more");
            assert_eq!(wire.inbound.len(), usize::from(leaves));
            assert_eq!(wire.sent.len(), 1, "one beacon, sent at the first step");
        }
    }

    /// A step's reads go on past each wait in the socket's receive that kept a datagram, a bound of
    /// one after each, every datagram stamped with the reading after its wait, and the step is
    /// begun and settled once for the whole run: one beacon, each wait asked for what is left of the
    /// time from the reading before it, and a run that ends at a wait that kept nothing reads as a
    /// step that found the socket empty. A member first heard at the run's first reading after a
    /// wait keeps its lease from there at a later step that judges the leases. Turned red by reads
    /// that go on unstamped (`StepReads::take_run` leaving the walk's reading), that stay at their
    /// bound (`read` not reset), by a wait asked for its whole time again, by a run that ends at
    /// its first datagram (`StepReads::holds_input` as the step's), or by a socket whose
    /// wait is not the link's (`GroupLink::await_input`).
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_steps_reads_go_on_past_each_wait_stamped_at_its_reading() {
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let early = join_of([0x11, 0x22, 0x33, 0x44]);
        let late = join_of([0x55, 0x66, 0x77, 0x88]);
        wire.waiting = [(early, at(7447)), (late, at(7448))].into_iter().collect();
        let clock = Readings::of(&[100_000, 1_000_000, 1_500_000]);
        let mut hand = RunHand::default();
        let read = run_at(
            &mut dispatcher,
            &mut wire,
            &mut step,
            NonZeroUsize::MIN,
            0,
            4_000_000,
            &clock,
            &mut hand,
        );
        assert_eq!(wire.sent.len(), 1, "one beacon for the whole run");
        assert!(wire.inbound.is_empty() && wire.waiting.is_empty());
        assert_eq!(
            wire.waits,
            [(4_000_000, 0), (3_900_000, 100_000), (3_000_000, 1_000_000)],
            "each wait for what is left, from the reading before it"
        );
        assert_eq!(hand.waits.len(), 3, "the hand told before each wait");
        assert_eq!(read, 2, "one read after each wait that kept one");
        assert!(clock.0.borrow().is_empty(), "one reading after each wait");
        assert!(
            !step.read_to_bound(),
            "the run ended on a wait that kept none"
        );
        assert_eq!(dispatcher.active_peers(), 2);
        let mut quiet = |_: IterationEvent<'_, '_>| {};
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 5_050, 1, &mut quiet).is_none());
        let left: Vec<SocketAddr> = dispatcher.members().map(|m| m.addr).collect();
        assert_eq!(
            left,
            [at(7447), at(7448)],
            "each heard at its own reading, the earlier at 100, so neither lapsed by 5,050"
        );
    }

    /// A run tells its hand, at the reading after each wait that kept a datagram and before that
    /// datagram is walked, that it goes on: what the hand's callbacks of the one before held back by
    /// the clock leaves ahead of the callbacks of the next, though the reads after each wait count
    /// from none. CONTROL: a wait that kept nothing tells it nothing. Turned red by a run that reads
    /// on past a wait untold (`StepReads::take_run` without its `goes_on`), or that tells it once
    /// the datagram is walked.
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_run_tells_its_hand_it_goes_on_before_each_datagram_a_wait_kept() {
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let early = join_of([0x11, 0x22, 0x33, 0x44]);
        let late = join_of([0x55, 0x66, 0x77, 0x88]);
        wire.waiting = [(early, at(7447)), (late, at(7448))].into_iter().collect();
        let mut hand = RunHand::default();
        let read = run_at(
            &mut dispatcher,
            &mut wire,
            &mut step,
            NonZeroUsize::MIN,
            0,
            4_000_000,
            &Readings::of(&[100_000, 1_000_000, 1_500_000]),
            &mut hand,
        );
        assert_eq!(read, 2, "one read after each wait that kept one");
        let [first, second, last] = hand.waits[..] else {
            panic!("CONTROL: a wait before each datagram and one that kept none");
        };
        assert!(
            first < second && second < last,
            "each datagram told the hand"
        );
        assert_eq!(
            hand.goes_on,
            [(first, Some(100)), (second, Some(1_000))],
            "told at the reading after its wait, before the datagram is walked"
        );
    }

    /// A run of one wait reads what the socket holds after it, up to the step's bound, and ends with
    /// time left: at its bound, which it says so the next step does not wait for what the socket
    /// still holds, and where the socket ran dry, with no second wait. Turned red by a run that goes
    /// on to another wait (`StepReads::take_run` leaving `StepRun::Wait` for `StepRun::Reads`),
    /// by one that reads past its bound, or by one that reads one datagram alone.
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_run_of_one_wait_reads_what_the_socket_holds_and_ends() {
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let from = |id: u8| (join_of([id; 4]), at(7_440 + u16::from(id)));
        wire.inbound = [from(1), from(2)].into_iter().collect();
        wire.waiting = [from(3), from(4)].into_iter().collect();
        for (most, since_us, reads, bound) in [(2, 0, 2, true), (4, 200_000, 2, false)] {
            let mut hand = RunHand {
                once: true,
                ..RunHand::default()
            };
            wire.waits.clear();
            let read = run_at(
                &mut dispatcher,
                &mut wire,
                &mut step,
                NonZeroUsize::new(most).expect("a bound"),
                since_us,
                4_000_000,
                // One reading after the wait and one for each look at the socket behind the first.
                &Readings::of(&[since_us + 1_000, since_us + 2_000, since_us + 3_000]),
                &mut hand,
            );
            assert_eq!(read, reads, "of a bound of {most}");
            assert_eq!(
                wire.waits,
                [(4_000_000 - since_us, since_us)],
                "one wait, of the whole time, though time is left"
            );
            assert_eq!(step.read_to_bound(), bound, "of a bound of {most}");
        }
        assert_eq!(dispatcher.active_peers(), 4, "CONTROL: each was heard");
    }

    /// A run that ends by a time, of one wait or of none, ends where the socket is dry, at the step's
    /// bound, and before the bound at the first reading at or past its deadline or at one where its hand
    /// owes a turn, a reading a datagram; it says that the socket may hold more in all but the first.
    /// Turned red by a run that reads up to its bound whatever its time (`GroupStep::ends_by`), by one
    /// that reads on past it (`StepReads::time_out`), or by one that ends so and says the socket is dry.
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_run_that_ends_by_a_time_reads_no_further() {
        const HELD: usize = 40;
        const LATE: u64 = 4_000_000;
        for waits in [false, true] {
            for (most, ends_us, owed_at, reads, more) in [
                (HELD + 1, LATE, u64::MAX, HELD, false),
                (2, LATE, u64::MAX, 2, true),
                // The readings are a millisecond apart, the first after the wait.
                (HELD, 10_000, u64::MAX, 9, true),
                (HELD, LATE, 5_000, 4, true),
            ] {
                // With no wait the first datagram is read at the step's reading.
                let reads = reads + usize::from(!waits && reads != HELD && most == HELD);
                let case =
                    alloc::format!("waits {waits}, of {most}, by {ends_us}, a turn at {owed_at}");
                let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
                let mut wire = Wire {
                    keeps: true,
                    ..Wire::default()
                };
                let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
                    GroupStep::opened(&mut dispatcher, &mut wire, None);
                wire.inbound = core::iter::repeat_with(|| (join_of([1; 4]), at(7_441)))
                    .take(HELD)
                    .collect();
                let mut hand = RunHand {
                    once: true,
                    ends_us,
                    owed_at,
                    ..RunHand::default()
                };
                let readings: Vec<u64> = (1..=50).map(|ms| ms * 1_000).collect();
                let read = run_at(
                    &mut dispatcher,
                    &mut wire,
                    &mut step,
                    NonZeroUsize::new(most).expect("a bound"),
                    0,
                    if waits { ends_us } else { 0 },
                    &Readings::of(&readings),
                    &mut hand,
                );
                assert_eq!(read, reads, "{case}");
                assert_eq!(wire.inbound.len(), HELD - reads, "{case}: left there");
                assert_eq!(wire.waits.len(), usize::from(waits), "{case}");
                assert_eq!(step.read_to_bound(), more, "{case}");
            }
        }
    }

    /// A run that waits judges the members at the step's reading, before its first wait: a member
    /// whose lease passed by then is told gone before the wait, which may last to the deadline. The
    /// CONTROL is the member heard at the step before. Turned red by a run whose members are judged
    /// after its first wait (`StepReads::begin` without its `serve`), or twice.
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_run_that_waits_judges_its_members_before_its_first_wait() {
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        wire.inbound
            .push_back((join_of([0x11, 0x22, 0x33, 0x44]), at(7447)));
        let mut quiet = |_: IterationEvent<'_, '_>| {};
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 0, 1, &mut quiet).is_none());
        assert_eq!(
            dispatcher.active_peers(),
            1,
            "CONTROL: the member heard at 0"
        );

        let clock = Readings::of(&[6_500_000]);
        let mut hand = RunHand::default();
        let read = run_at(
            &mut dispatcher,
            &mut wire,
            &mut step,
            NonZeroUsize::MIN,
            6_000_000,
            7_000_000,
            &clock,
            &mut hand,
        );
        assert_eq!(read, 0, "the one wait kept nothing");
        assert_eq!(dispatcher.active_peers(), 0, "its lease passed at 5,001");
        assert_eq!(hand.waits.len(), 1, "one wait");
        assert!(
            hand.hand.seen > 0 && hand.waits == [hand.hand.seen],
            "the member told gone before the wait, and nothing after it: {:?} of {}",
            hand.waits,
            hand.hand.seen
        );
    }

    /// Three members of a group heard at 0, and then a node kept from its reads until 20,000, whose
    /// socket holds what two of them sent meanwhile.
    fn held_past_three_leases() -> (
        MulticastDispatcher<4>,
        Wire,
        GroupStep<core::cell::Cell<u64>, core::convert::Infallible>,
    ) {
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire {
            keeps: true,
            ..Wire::default()
        };
        let mut step = GroupStep::opened(&mut dispatcher, &mut wire, None);
        let members = [
            (join_of([0x11, 0x22, 0x33, 0x44]), at(7447)),
            (join_of([0x55, 0x66, 0x77, 0x88]), at(7448)),
            (join_of([0x99, 0x9A, 0x9B, 0x9C]), at(7449)),
        ];
        wire.inbound = members.iter().cloned().collect();
        let mut quiet = |_: IterationEvent<'_, '_>| {};
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 0, 4, &mut quiet).is_none());
        assert_eq!(dispatcher.active_peers(), 3, "CONTROL: each heard at 0");
        wire.inbound = members.into_iter().skip(1).collect();
        (dispatcher, wire, step)
    }

    /// A node kept from its reads past the members' leases reads what they sent meanwhile before it
    /// judges them, however few datagrams a step of it reads: those heard stay, never told gone, and
    /// the one that sent nothing is told gone once, at the step that leaves the socket empty. The
    /// CONTROL is a socket that keeps no datagram it looked at, judged after the first. Turned red
    /// by a step that judges after its first datagram whatever the socket holds
    /// (`StepReads::judge_owed`), or whose judgement is lost at its bound (`StepReads::end`).
    #[test]
    fn a_node_held_past_the_leases_reads_what_waits_before_it_judges_its_members() {
        for (keeps, most, gone) in [(true, 1, 1), (true, 2, 1), (true, 4, 1), (false, 1, 2)] {
            let (mut dispatcher, mut wire, mut step) = held_past_three_leases();
            wire.keeps = keeps;
            let mut lost = 0;
            while !wire.inbound.is_empty() || step.read_to_bound() {
                let mut told = |event: IterationEvent<'_, '_>| {
                    lost += usize::from(matches!(event, IterationEvent::MulticastPeerLost(_)));
                };
                assert!(step_at(
                    &mut dispatcher,
                    &mut wire,
                    &mut step,
                    20_000,
                    most,
                    &mut told
                )
                .is_none());
            }
            assert_eq!(lost, gone, "the socket keeps {keeps}, {most} a step");
            assert_eq!(dispatcher.active_peers(), 2, "the two that spoke");
        }
    }

    /// The same of a run that waits in the socket's receive: what the socket holds is read before
    /// the members are judged, and they are judged before the wait that finds it empty. Turned red by
    /// a run that judges before its first wait whatever the socket holds (`StepReads::take_run`).
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_run_that_waits_reads_what_is_held_before_it_judges_its_members() {
        let (mut dispatcher, mut wire, mut step) = held_past_three_leases();
        let clock = Readings::of(&[20_010_000, 20_020_000, 21_000_000]);
        let mut hand = RunHand::default();
        let read = run_at(
            &mut dispatcher,
            &mut wire,
            &mut step,
            NonZeroUsize::MIN,
            20_000_000,
            21_000_000,
            &clock,
            &mut hand,
        );
        assert_eq!(read, 2, "both the socket held");
        let left: Vec<SocketAddr> = dispatcher.members().map(|m| m.addr).collect();
        assert_eq!(left, [at(7448), at(7449)], "the two that spoke");
        assert_eq!(
            hand.waits.len(),
            2,
            "one for both, and the one that ran out"
        );
        assert_eq!(
            hand.hand.seen, hand.waits[1],
            "the third told gone before the last wait"
        );
        assert!(hand.waits[1] > hand.waits[0], "and after the datagrams");
    }

    /// A run with no time to wait, the step of a read that does not wait in the socket's receive,
    /// reads once what the socket holds, up to the bound: it waits for nothing and tells its hand of
    /// no wait. Its first datagram is stamped with the step's reading and reads no clock, and the one
    /// behind it with a reading made as it is read, so the member it names keeps its lease from
    /// there. Turned red by a run that waits where it has no time to (`GroupStep::waits_until`), that
    /// reads past its bound, that reads a clock for a step of one datagram, or that stamps every
    /// datagram with the step's reading (`GroupStep::read_one` without its `behind`).
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_run_with_no_time_to_wait_reads_what_is_held_once_and_waits_for_nothing() {
        let first = (join_of([0x11, 0x22, 0x33, 0x44]), at(7447));
        let second = (join_of([0x55, 0x66, 0x77, 0x88]), at(7448));
        let one: (&[u64], &[SocketAddr]) = (&[], &[]);
        let two: (&[u64], &[SocketAddr]) = (&[3_000_000], &[at(7448)]);
        for (most, (readings, left)) in [(1, one), (2, two)] {
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire::default();
            let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
                GroupStep::opened(&mut dispatcher, &mut wire, None);
            wire.inbound = [first.clone(), second.clone(), first.clone()]
                .into_iter()
                .collect();
            wire.waiting.push_back(first.clone());
            let clock = Readings::of(readings);
            let mut hand = RunHand::default();
            let read = run_at(
                &mut dispatcher,
                &mut wire,
                &mut step,
                NonZeroUsize::new(most).expect("a bound of one or more"),
                0,
                0,
                &clock,
                &mut hand,
            );
            assert_eq!(read, most, "one walk, up to the bound");
            assert_eq!(
                wire.inbound.len(),
                3 - most,
                "what lies past the bound is left"
            );
            assert!(step.read_to_bound(), "and the step says so");
            assert!(wire.waits.is_empty() && hand.waits.is_empty(), "no wait");
            assert_eq!(wire.waiting.len(), 1, "CONTROL: a wait had one to keep");
            assert!(
                clock.0.borrow().is_empty(),
                "a reading for each datagram behind the first: {most}"
            );
            assert_eq!(dispatcher.active_peers(), most);

            wire.inbound.clear();
            let mut quiet = |_: IterationEvent<'_, '_>| {};
            assert!(step_at(&mut dispatcher, &mut wire, &mut step, 5_050, 1, &mut quiet).is_none());
            let stay: Vec<SocketAddr> = dispatcher.members().map(|m| m.addr).collect();
            assert_eq!(
                stay, left,
                "at 5,050 the member heard at 0 is gone, the one heard at 3,000 is not"
            );
        }
    }

    /// A run ends at its deadline, where its hand owes the session a turn, and at a hand that
    /// takes no other, each after the datagram the wait kept is read, however many more the group
    /// holds. The CONTROL is the deadline alone, read to its end. Turned red by a run that waits
    /// past its deadline, that leaves a turn owed to a later datagram, or that waits again for a
    /// hand that takes none (`StepReads::take_run` without one of its ends).
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_run_ends_at_its_deadline_at_a_turn_owed_and_at_a_hand_that_takes_no_other() {
        /// What a run up to 100 over a group whose waits always keep one read, in datagrams and in
        /// waits, its clock 10 later after each, its hand as `change` leaves it.
        fn read_by(change: impl FnOnce(&mut RunHand)) -> (usize, usize) {
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire::default();
            let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
                GroupStep::opened(&mut dispatcher, &mut wire, None);
            let member = (join_of([0x11, 0x22, 0x33, 0x44]), at(7447));
            wire.waiting = core::iter::repeat_n(member, 20).collect();
            let readings: Vec<u64> = (1..=20).map(|tick| tick * 10).collect();
            let mut hand = RunHand::default();
            change(&mut hand);
            let read = run_at(
                &mut dispatcher,
                &mut wire,
                &mut step,
                NonZeroUsize::MIN,
                0,
                100,
                &Readings::of(&readings),
                &mut hand,
            );
            (read, hand.waits.len())
        }
        assert_eq!(read_by(|_| {}), (10, 10), "CONTROL: to its deadline at 100");
        assert_eq!(
            read_by(|hand| hand.owed_at = 35),
            (4, 4),
            "the turn owed at 35 is taken after the datagram read at 40"
        );
        // One ask before the datagram and one after it: the hand has room for the first alone.
        assert_eq!(
            read_by(|hand| hand.hand.room = Some(1)),
            (1, 1),
            "no wait for a hand that takes no other"
        );
    }

    /// A JOIN a run's reads come to owe a member met again leaves at its time, however long the run
    /// may wait: the wait behind the datagram that owed it lasts no longer, and a run whose waits
    /// go on keeping datagrams ends there. The CONTROLs are the waits before it, each for what is
    /// left of the run's time, and the step after the run, which sends the JOIN. Turned red by a run
    /// that waits to its deadline (`StepReads::take_run` without the time of the JOIN owed).
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_run_waits_no_longer_than_a_join_it_came_to_owe() {
        for goes_on in [false, true] {
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire::default();
            let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
                GroupStep::opened(&mut dispatcher, &mut wire, None);
            let join = join_of([0x11, 0x22, 0x33, 0x44]);
            // Another node opens at the address the first had.
            let other = join_of([0x55, 0x66, 0x77, 0x88]);
            wire.waiting = [(join, at(7447)), (other.clone(), at(7447))].into();
            if goes_on {
                wire.waiting
                    .extend([(other.clone(), at(7447)), (other, at(7447))]);
            }
            let read = run_at(
                &mut dispatcher,
                &mut wire,
                &mut step,
                NonZeroUsize::MIN,
                1_000_000,
                1_100_000,
                &Readings::of(&[1_001_000, 1_002_000, 1_006_000]),
                &mut RunHand::default(),
            );
            assert_eq!(
                wire.waits,
                [
                    (100_000, 1_000_000),
                    (99_000, 1_001_000),
                    (4_000, 1_002_000)
                ],
                "{goes_on}"
            );
            assert_eq!(read, 2 + usize::from(goes_on));
            assert_eq!(wire.waiting.len(), usize::from(goes_on), "the next step's");
            let due_ms = 1_001 + JOIN_AGAIN_MS;
            assert_eq!(step.held_due_ms(), Some(due_ms), "{goes_on}");
            assert_eq!(wire.sent.len(), 1, "CONTROL: the open's");
            let mut quiet = |_: IterationEvent<'_, '_>| {};
            assert!(
                step_at(&mut dispatcher, &mut wire, &mut step, due_ms, 1, &mut quiet).is_none()
            );
            assert_eq!(wire.sent.len(), 2, "the JOIN at its time: {goes_on}");
        }
    }

    /// An ask of the group that a run's reads come to owe leaves at its time: it is drawn ahead of the wait
    /// behind the datagram that owed it, which lasts until then and is no wait of nothing. The CONTROL is
    /// the wait before it, for the whole of the run's time. Turned red by a time left to be drawn at the end
    /// of the run (`StepReads::owed_due_ms`).
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_run_waits_until_the_ask_it_came_to_owe() {
        let config = MulticastConfig::new(5_000).scoping_members();
        let mut dispatcher = MulticastDispatcher::<4>::new(config);
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        wire.waiting.push_back((spoke_unheard(), at(7447)));
        let read = run_at(
            &mut dispatcher,
            &mut wire,
            &mut step,
            NonZeroUsize::MIN,
            1_000_000,
            1_100_000,
            &Readings::of(&[1_001_000, 1_010_000]),
            &mut RunHand::default(),
        );
        assert_eq!(read, 1);
        assert_eq!(
            wire.waits,
            [(100_000, 1_000_000), (9_000, 1_001_000)],
            "those that stood are met by 10 ms after the open"
        );
    }

    /// The JOIN of a member that sent five frames no one here heard.
    #[cfg(feature = "session-unicast")]
    fn spoke_unheard() -> Vec<u8> {
        let spoke = params([0x11, 0x22, 0x33, 0x44]);
        let mut sent = MulticastTxConduits::new(mask_from_res(spoke.seq_num_res));
        for _ in 0..5 {
            let _ = sent.mint(crate::qos::Priority::DEFAULT, true);
        }
        encode_join(&spoke, &sent)
    }

    /// The time at which a member that did not answer its ask is asked again is drawn ahead of the wait of
    /// the run that finds so, which lasts to its deadline. The CONTROL is the first ask, drawn at the end
    /// of a step. Turned red as the test above is, or by an ask drawn ahead of the members' judgement.
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_run_draws_the_time_of_its_next_ask_ahead_of_its_wait() {
        let config = MulticastConfig::new(5_000).scoping_members();
        let mut dispatcher = MulticastDispatcher::<4>::new(config);
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        wire.inbound.push_back((spoke_unheard(), at(7447)));
        let asks_at = |dispatcher: &mut _, wire: &mut _, step: &mut _, now_ms: u64| {
            let mut asks = false;
            let mut told = |event: IterationEvent<'_, '_>| {
                asks |= matches!(event, IterationEvent::MulticastAskDue);
            };
            assert!(step_at(dispatcher, wire, step, now_ms, 1, &mut told).is_none());
            asks
        };
        let asked_ms =
            (0..1_000).find(|now_ms| asks_at(&mut dispatcher, &mut wire, &mut step, *now_ms));
        let asked_ms = asked_ms.expect("CONTROL: it spoke unheard, and is asked");
        assert!(dispatcher.asks_node(0, asked_ms).is_some(), "CONTROL");
        dispatcher.note_asked(asked_ms);
        let over_us = (asked_ms + 5_000 / 8) * 1_000;
        let mut hand = RunHand::default();
        let read = run_at(
            &mut dispatcher,
            &mut wire,
            &mut step,
            NonZeroUsize::MIN,
            over_us,
            over_us + 100_000,
            &Readings::of(&[over_us + 100_000]),
            &mut hand,
        );
        assert_eq!(read, 0);
        assert_eq!(wire.waits, [(100_000, over_us)]);
        let from_ms = over_us / 1_000;
        let again = (from_ms..from_ms + 3_000)
            .any(|now_ms| asks_at(&mut dispatcher, &mut wire, &mut step, now_ms));
        assert!(again, "at the time drawn ahead of the wait");
        assert_eq!(dispatcher.active_peers(), 1, "CONTROL: it stands");
    }

    /// Chains whose walk of a datagram stops inside it the first time where `stops`, and reads its
    /// rest the second.
    #[cfg(feature = "session-unicast")]
    struct StopsInside {
        stops: bool,
    }

    #[cfg(feature = "session-unicast")]
    impl<const MAX_PEERS: usize, G: TableGrowth, W: MemberRow> GroupChains<MAX_PEERS, G, W>
        for StopsInside
    {
        type Resume = ();

        fn walk<E: EventSink + ?Sized, R: MulticastStatsRecorder + ?Sized>(
            &mut self,
            _table: &mut TableRef<'_, MAX_PEERS, G, W>,
            _params: &MulticastParams,
            read: GroupRead<'_, ()>,
            _events: &mut E,
            _stats: &R,
        ) -> Option<()> {
            (self.stops && read.resume.is_none()).then_some(())
        }

        fn sweep<F: EventSink + ?Sized>(
            &mut self,
            table: &mut TableRef<'_, MAX_PEERS, G, W>,
            now_ms: u64,
            events: &mut Held<'_, F>,
        ) {
            NoChains.sweep(table, now_ms, events);
        }

        fn due_ms(&self) -> u64 {
            u64::MAX
        }

        fn let_go_every(&mut self) {}

        fn bound_messages(&mut self, _max_bytes: usize) {}
    }

    /// A run ends inside a datagram the socket keeps, whose rest the next step reads, with no wait
    /// for another, though the hand takes one, and that step is due at once, as no wait on the
    /// socket sees the rest. The CONTROL is the same run whose walks stop inside nothing, which
    /// waits on past each and holds its next due. Turned red by a run that waits again past a
    /// datagram its reads stopped inside (`StepReads::take_run` without its ask of `kept`), or an end
    /// that holds a due over a datagram kept (`GroupStep::settle`).
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_run_ends_inside_a_datagram_the_socket_keeps() {
        let mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
        for (stops, waits, left) in [(false, 3, 0), (true, 1, 1)] {
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire::default();
            let mut step: GroupStep<core::cell::Cell<u64>, ()> =
                GroupStep::opened(&mut dispatcher, &mut wire, None);
            let member = (join_of([0x11, 0x22, 0x33, 0x44]), at(7447));
            wire.waiting = core::iter::repeat_n(member, 2).collect();
            let clock = Readings::of(&[10, 20, 30]);
            let mut hand = RunHand::default();
            let mut table = TableRef::of(&mut dispatcher);
            let mut parts = StepParts {
                table: &mut table,
                link: &mut wire,
                host: &mut Beacon,
                chains: &mut StopsInside { stops },
            };
            step.reading(0, NonZeroUsize::MIN, &*parts.link, false);
            step.waits_until(0, 100);
            let mut reads = step.reads(
                &mine,
                &mut parts,
                &(),
                Some(StepClock::over(&clock, Readings::ask)),
            );
            FaceRead::over(&mut reads).walk(ReadInput::Due, 0, &mut hand);
            assert_eq!(reads.ended(), None, "the step begins");
            assert_eq!(hand.waits.len(), waits, "stops inside: {stops}");
            assert_eq!(wire.waits.len(), waits, "stops inside: {stops}");
            assert_eq!(wire.inbound.len(), left, "kept for the next step: {stops}");
            assert_eq!(step.held_due_ms().is_none(), stops, "due at once: {stops}");
        }
    }

    /// A walk of a step's reads reads no datagram past a hand that takes no other, and the step is
    /// settled all the same: its due is held. The CONTROL is the hand with room for one, which
    /// reads one. Turned red by a walk that reads without asking the hand
    /// (`StepReads::take_run` without its `takes_another`), or a step left unsettled where its
    /// walk read nothing.
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_steps_reads_stop_where_the_hand_takes_no_more() {
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let member = join_of([0x11, 0x22, 0x33, 0x44]);
        wire.inbound = core::iter::repeat_n((member, at(7447)), 2).collect();

        let mut none = Count {
            seen: 0,
            room: Some(0),
        };
        assert!(walked_at(&mut dispatcher, &mut wire, &mut step, 0, 4, &mut none).is_none());
        assert_eq!(
            wire.inbound.len(),
            2,
            "no datagram read for a hand that takes none"
        );
        assert_eq!(wire.sent.len(), 1, "the step began: its first beacon");
        assert!(
            step.held_due_ms().is_some(),
            "the step settled: its due held"
        );

        let mut one = Count {
            seen: 0,
            room: Some(1),
        };
        assert!(walked_at(&mut dispatcher, &mut wire, &mut step, 0, 4, &mut one).is_none());
        assert_eq!(wire.inbound.len(), 1, "CONTROL: room for one, one read");
    }

    /// A session whose step is to stop sends its Close where its queue tells its peers and nothing
    /// where it does not, no beacon either way, and reads nothing; one stopped again, or begun
    /// again, answers that it ended and sends nothing more. Turned red by a stop that beacons or
    /// reads (the begin's sends made beside the stop), by one that sends a second Close
    /// (`GroupStep::over` unread), or by one that sends a Close its queue says not to.
    #[test]
    fn a_stop_sends_its_close_alone_once_where_it_tells_peers_and_reads_nothing() {
        let mut mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
        for tells_peers in [false, true] {
            mine.tx_queue.tells_its_end = tells_peers;
            let closes = usize::from(tells_peers);
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire::default();
            let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
                GroupStep::opened(&mut dispatcher, &mut wire, None);
            wire.inbound
                .push_back((join_of([0x11, 0x22, 0x33, 0x44]), at(7447)));
            let mut table = TableRef::of(&mut dispatcher);
            let mut parts = StepParts {
                table: &mut table,
                link: &mut wire,
                host: &mut Beacon,
                chains: &mut NoChains,
            };
            let mut unread = crate::driver_loop::Unread;
            for ask in ["the stop", "a stop of a session that ended"] {
                step.reading(0, NonZeroUsize::MIN, &*parts.link, true);
                assert_eq!(
                    step.begin(&mine, &mut parts, &(), Held::of(&mut unread).hold()),
                    Some(MulticastOutcome::Stopped),
                    "{ask}"
                );
                assert_eq!(
                    parts.link.sent.len(),
                    closes,
                    "the Close where it tells peers, and no beacon: {ask}"
                );
            }
            step.reading(0, NonZeroUsize::MIN, &*parts.link, false);
            let ended = step.begin(&mine, &mut parts, &(), Held::of(&mut unread).hold());
            assert!(
                matches!(ended, Some(MulticastOutcome::Stopped)),
                "a step of a session that ended"
            );
            assert_eq!(wire.inbound.len(), 1, "nothing read");
            assert_eq!(wire.sent.len(), closes, "and nothing more sent");
            if let Some(close) = wire.sent.first() {
                assert!(close
                    .first()
                    .is_some_and(|header| header & 0x1f == crate::wire_const::T_MID_CLOSE));
            }
        }
    }

    /// A step owes a JOIN of its own at the first step, a beacon's interval after the last, and at
    /// once after one is asked, and a member's JOIN read between two beacons, which brings the due
    /// down to the member's lapse, owes none. The
    /// CONTROL is the due the member's JOIN left, and the beacon each step that owed one sent.
    /// Turned red by a JOIN owed wherever the due came (`GroupStep::owes_sends`), by a member's
    /// lapse not brought to the due, or by a due left to be read anew for it (`GroupStep::settle`).
    #[test]
    fn a_members_join_read_between_two_beacons_owes_no_beacon() {
        let interval_ms = params([0xAA, 0xBB, 0xCC, 0xDD]).join_interval_ms;
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let mut quiet = |_: IterationEvent<'_, '_>| {};

        assert!(step.owes_sends(0), "the first step beacons");
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 0, 1, &mut quiet).is_none());
        assert_eq!(wire.sent.len(), 1, "CONTROL: the first beacon");
        assert!(!step.owes_sends(0), "none until its interval");

        let member = MulticastParams {
            lease_ms: 400,
            ..params([0x11, 0x22, 0x33, 0x44])
        };
        let join = encode_join(
            &member,
            &MulticastTxConduits::new(mask_from_res(member.seq_num_res)),
        );
        wire.inbound.push_back((join.clone(), at(7447)));
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 100, 1, &mut quiet).is_none());
        assert_eq!(dispatcher.active_peers(), 1, "the member admitted");
        assert!(step.owes_sends(100), "one met is answered at once");
        assert_eq!(step.held_due_ms(), None, "and no step waits before");
        wire.inbound.push_back((join, at(7447)));
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 100, 1, &mut quiet).is_none());
        assert_eq!(wire.sent.len(), 2, "CONTROL: the JOIN it is answered with");
        assert_eq!(step.held_due_ms(), Some(501), "CONTROL: the member's lapse");
        assert!(
            !step.owes_sends(100) && !step.owes_sends(501),
            "a member's JOIN and its lapse owe the session's own beacon nothing"
        );
        assert!(
            step.owes_sends(100 + interval_ms),
            "the beacon at its interval after the last"
        );

        step.ask_join();
        assert!(step.owes_sends(100), "an asked JOIN at once");
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 100, 1, &mut quiet).is_none());
        assert_eq!(wire.sent.len(), 3, "CONTROL: the asked JOIN left");
    }

    /// A beacon is owed by its cadence at its time, and once: a JOIN owed at once, as one asked or one
    /// the socket refused is, is no beacon of it, at whatever step it leaves. The CONTROL is that the
    /// step owes that JOIN. Turned red by a JOIN owed at once read as a beacon that came due
    /// (`GroupStep::owes_beacon`), for which a holder asks its host for the group's interface.
    #[test]
    fn a_join_owed_at_once_is_no_beacon_that_came_due() {
        let interval_ms = params([0xAA, 0xBB, 0xCC, 0xDD]).join_interval_ms;
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let mut quiet = |_: IterationEvent<'_, '_>| {};
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 0, 1, &mut quiet).is_none());
        assert!(!step.owes_beacon(interval_ms - 1), "none before its time");
        assert!(step.owes_beacon(interval_ms), "one at it");
        assert!(step_at(
            &mut dispatcher,
            &mut wire,
            &mut step,
            interval_ms,
            1,
            &mut quiet
        )
        .is_none());
        assert!(!step.owes_beacon(interval_ms), "and once");
        step.ask_join();
        assert!(step.owes_sends(interval_ms), "CONTROL: a JOIN is owed");
        assert!(!step.owes_beacon(interval_ms), "and no beacon");
    }

    /// The members met in the reads of one step are answered with one JOIN at the next step, however
    /// lately the session's last left, and one met again waits until that is [`JOIN_AGAIN_MS`] old,
    /// the step due then. The CONTROL is the first beacon and both members admitted. Turned red by
    /// a step that leaves a member met to the next beacon, one that sends a JOIN for each
    /// (`MulticastDispatcher::take_owed_join`), or one that holds a new member back or answers one met
    /// again as soon (`JoinDebt::owe`).
    #[test]
    fn the_members_met_in_one_step_are_answered_with_one_join() {
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let mut takes = |now_ms, met: &[(u8, u16)]| {
            for (id, port) in met {
                wire.inbound.push_back((join_of([*id; 4]), at(*port)));
            }
            let mut quiet = |_: IterationEvent<'_, '_>| {};
            assert!(
                step_at(&mut dispatcher, &mut wire, &mut step, now_ms, 8, &mut quiet).is_none()
            );
            (wire.sent.len(), step.held_due_ms())
        };
        let two = [(0x11, 7447), (0x22, 7448)];
        assert_eq!(takes(0, &two), (1, None), "CONTROL: the beacon");
        assert_eq!(takes(1, &[]).0, 2, "one for the two, at once");
        assert_eq!(takes(2, &[]).0, 2);
        assert_eq!(takes(3, &[(0x33, 7449)]), (2, None), "one more is met");
        assert_eq!(takes(4, &[]).0, 3, "at once all the same");
        let due_ms = 4 + JOIN_AGAIN_MS;
        assert_eq!(
            takes(5, &[(0x44, 7449)]),
            (3, Some(due_ms)),
            "opened again there"
        );
        assert_eq!(takes(due_ms - 1, &[]).0, 3, "too soon for another");
        assert_eq!(takes(due_ms, &[]).0, 4);
        assert_eq!(takes(due_ms + 1, &[]).0, 4);
        assert_eq!(dispatcher.active_peers(), 3, "CONTROL: one took an address");
    }

    /// A node that opens its socket again is met at another port under the id it had, and heard
    /// nothing sent before: the step behind the one that met it says the session's JOIN, however
    /// lately the session answered it. The CONTROL is the session's opening JOIN. Turned red by a
    /// node known by its id held back at a port no member stood at
    /// (`MulticastDispatcher::meet_join_seated`).
    #[test]
    fn a_node_that_opens_its_socket_again_is_answered_by_the_next_step_each_time() {
        /// How far apart its openings lie, in ms: far under the widest interval between the JOINs
        /// that answer one node opening again at one address.
        const APART_MS: u64 = 20;
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let mut takes = |now_ms, port: Option<u16>| {
            if let Some(port) = port {
                // The port before the last is let go, so the table has room and the last one stands.
                let _ = dispatcher.close_by_src(at(port - 2), now_ms);
                wire.inbound.push_back((join_of([0x11; 4]), at(port)));
            }
            let mut quiet = |_: IterationEvent<'_, '_>| {};
            assert!(
                step_at(&mut dispatcher, &mut wire, &mut step, now_ms, 1, &mut quiet).is_none()
            );
            wire.sent.len()
        };
        assert_eq!(takes(0, None), 1, "CONTROL: the open's");
        for nth in 0..12u16 {
            let now_ms = 1_000 + u64::from(nth) * APART_MS;
            let before = takes(now_ms, Some(7_447 + nth));
            assert_eq!(takes(now_ms + 1, None), before + 1, "opening {nth}");
        }
    }

    /// A holder whose sends take a JOIN ahead where `AHEAD`, and that sent one as it says.
    struct Holder<const AHEAD: bool>(Option<bool>);

    impl<const AHEAD: bool> GroupHost<Wire> for Holder<AHEAD> {
        const JOINS_AHEAD: bool = AHEAD;
        fn joined_beside(&mut self) -> Option<bool> {
            self.0.take()
        }
        fn offer_held<R: MulticastStatsRecorder + ?Sized>(&mut self, _: &mut Wire, _: &R) -> bool {
            false
        }
        fn write_own<R: MulticastStatsRecorder + ?Sized>(
            &mut self,
            link: &mut Wire,
            sends: OwnSends<'_>,
            stats: &R,
        ) -> bool {
            Beacon.write_own(link, sends, stats)
        }
    }

    /// A member met right behind a beacon of a step, or behind the JOIN the session opened with, is
    /// answered by the next step, one met again too: a beacon answers none. The CONTROLs are the
    /// two beacons. Turned red by a beacon that holds back what is owed behind it
    /// (`JoinDebt::left`).
    #[test]
    fn a_member_met_right_behind_a_beacon_is_answered_by_the_next_step() {
        let mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
        let next_ms = 2 * mine.join_interval_ms;
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let mut takes = |now_ms, met: Option<u8>| {
            if let Some(id) = met {
                wire.inbound.push_back((join_of([id; 4]), at(7447)));
            }
            let mut quiet = |_: IterationEvent<'_, '_>| {};
            assert!(
                step_at(&mut dispatcher, &mut wire, &mut step, now_ms, 1, &mut quiet).is_none()
            );
            wire.sent.len()
        };
        assert_eq!(takes(0, Some(0x11)), 1, "CONTROL: the open's");
        assert_eq!(takes(0, None), 2, "the answer, the same instant");
        assert_eq!(takes(next_ms, Some(0x22)), 3, "CONTROL: the beacon");
        assert_eq!(takes(next_ms, None), 4, "one met again as well");
        assert_eq!(takes(next_ms + 1, None), 4);
    }

    /// A holder whose own sends take no JOIN ahead has one owed to a member met again leave at the
    /// next step, however lately the last left, and one a holder sent between two steps is no
    /// step's to send again: owed still where another member was met since. The CONTROL is the first
    /// step's count, the beacon and the JOIN that answered the member as it was new. Turned red by
    /// a JOIN kept from such a holder (`GroupStep::settle`), or by one that left unread
    /// (`GroupHost::joined_beside`).
    #[test]
    fn a_join_waits_for_no_holder_that_takes_none_ahead_and_is_sent_once() {
        /// How many JOINs left by the steps at 1, where a member is met again, at 2, before which the
        /// holder sent `beside`, and at `last_ms`.
        fn sent<const AHEAD: bool>(beside: Option<bool>, last_ms: u64) -> [usize; 3] {
            let mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire::default();
            let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
                GroupStep::opened(&mut dispatcher, &mut wire, None);
            let mut takes = |now_ms, met: Option<u8>, beside| {
                if let Some(id) = met {
                    wire.inbound.push_back((join_of([id; 4]), at(7447)));
                }
                let outcome = step.step(
                    StepInput {
                        params: &mine,
                        now_ms,
                        most: NonZeroUsize::MIN,
                        stop: false,
                    },
                    StepParts {
                        table: &mut TableRef::of(&mut dispatcher),
                        link: &mut wire,
                        host: &mut Holder::<AHEAD>(beside),
                        chains: &mut NoChains,
                    },
                    &mut |_: IterationEvent<'_, '_>| {},
                    &(),
                );
                assert!(outcome.is_none());
                wire.sent.len()
            };
            takes(0, Some(0x11), None);
            [
                takes(1, Some(0x22), None),
                takes(2, None, beside),
                takes(last_ms, None, None),
            ]
        }
        assert_eq!(sent::<false>(None, 3), [2, 3, 3], "at the next step");
        let due_ms = 1 + JOIN_AGAIN_MS;
        assert_eq!(sent::<true>(None, due_ms - 1), [2, 2, 2], "too soon");
        assert_eq!(sent::<true>(None, due_ms), [2, 2, 3], "at its time");
        assert_eq!(sent::<true>(Some(true), due_ms), [2, 2, 2], "sent beside");
        let next_ms = 2 + 2 * JOIN_AGAIN_MS;
        assert_eq!(
            sent::<true>(Some(false), next_ms - 1),
            [2, 2, 2],
            "one met since, whose own waits twice as long"
        );
        assert_eq!(sent::<true>(Some(false), next_ms), [2, 2, 3]);
    }

    /// A JOIN a holder sent beside the steps as a beacon was due is that beacon, whose cadence goes on
    /// from it: the step behind it sends none, and the next is due an interval on. One sent ahead of the
    /// beacon's time moves it nowhere. The CONTROL is the beacon where none was sent. Turned red by a
    /// step that sends the beacon behind that JOIN (`GroupHost::joined_beside`), or by one that takes
    /// every JOIN sent beside for it.
    #[test]
    fn a_join_sent_beside_as_a_beacon_is_due_is_that_beacon() {
        let mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
        let every_ms = mine.join_interval_ms;
        // How many JOINs left by the steps at `now_ms`, before which the holder sent one where told.
        let sent = |steps: &[(u64, bool)]| {
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire::default();
            let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
                GroupStep::opened(&mut dispatcher, &mut wire, None);
            for &(now_ms, beside) in steps {
                let outcome = step.step(
                    StepInput {
                        params: &mine,
                        now_ms,
                        most: NonZeroUsize::MIN,
                        stop: false,
                    },
                    StepParts {
                        table: &mut TableRef::of(&mut dispatcher),
                        link: &mut wire,
                        host: &mut Holder::<true>(beside.then_some(true)),
                        chains: &mut NoChains,
                    },
                    &mut |_: IterationEvent<'_, '_>| {},
                    &(),
                );
                assert!(outcome.is_none());
            }
            wire.sent.len()
        };
        let late_ms = every_ms + 7;
        assert_eq!(sent(&[(0, false), (late_ms, false)]), 2, "CONTROL");
        let beside = [(0, false), (late_ms, true), (late_ms + every_ms - 1, false)];
        assert_eq!(sent(&beside), 1, "the beacon was the holder's");
        let next = [(0, false), (late_ms, true), (late_ms + every_ms, false)];
        assert_eq!(sent(&next), 2, "the next, an interval on");
        let ahead = [(0, false), (every_ms - 1, true), (every_ms, false)];
        assert_eq!(sent(&ahead), 2, "none was due yet");
    }

    /// The session's sink is asked before each datagram of a burst: a sink with room for two ends
    /// the burst at the third, which waits in the socket for a later step. The CONTROL is the same
    /// burst once the sink has room again, which reads the rest. Turned red by a step that asks the
    /// sink once a burst, or not at all.
    #[test]
    fn a_burst_ends_where_the_sessions_sink_has_no_room() {
        /// A sink with the room it counts down, one a datagram or record asked.
        struct Room(usize);

        impl EventSink for Room {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn takes_another(&mut self) -> bool {
                let has = self.0;
                self.0 = has.saturating_sub(1);
                has > 0
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let member = join_of([0x11, 0x22, 0x33, 0x44]);
        wire.inbound = core::iter::repeat_n((member, at(7447)), 4).collect();
        let mut sink = Room(2);

        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 0, 8, &mut sink).is_none());
        assert_eq!(wire.inbound.len(), 2, "two read, the room the sink had");

        sink.0 = 8;
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 0, 8, &mut sink).is_none());
        assert_eq!(wire.inbound.len(), 0, "CONTROL: room again, the rest read");
    }

    /// A holder is told its own sends are made once they are, before the step reads anything, and
    /// on a stop once its Close left: a holder that holds its send path for those sends lets go of
    /// it there, before any record is handed out. The CONTROL is the order of the sends
    /// themselves, the socket's refusal offered before the beacon. Turned red by a step that tells
    /// the holder after its reads, or not at all (`GroupStep::step`).
    #[test]
    fn the_holder_is_told_its_sends_are_made_before_the_step_reads() {
        use core::cell::RefCell;

        /// A holder that logs each call the step makes of it.
        struct Told<'a>(&'a RefCell<Vec<&'static str>>);

        impl GroupHost<Wire> for Told<'_> {
            fn offer_held<R: MulticastStatsRecorder + ?Sized>(
                &mut self,
                _: &mut Wire,
                _: &R,
            ) -> bool {
                self.0.borrow_mut().push("offer");
                false
            }
            fn write_own<R: MulticastStatsRecorder + ?Sized>(
                &mut self,
                link: &mut Wire,
                sends: OwnSends<'_>,
                _: &R,
            ) -> bool {
                if let Some(params) = sends.join {
                    self.0.borrow_mut().push("join");
                    link.send_to_group(&encode_join(
                        params,
                        &MulticastTxConduits::new(mask_from_res(params.seq_num_res)),
                    ));
                }
                if sends.end_tick.is_some() {
                    self.0.borrow_mut().push("alive");
                }
                true
            }
            fn flush_before_close<R: MulticastStatsRecorder + ?Sized>(
                &mut self,
                _: &mut Wire,
                _: &R,
            ) {
                self.0.borrow_mut().push("flush");
            }
            fn sent(&mut self) {
                self.0.borrow_mut().push("sent");
            }
        }

        /// A sink that logs each record handed out.
        struct Heard<'a>(&'a RefCell<Vec<&'static str>>);

        impl EventSink for Heard<'_> {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {
                self.0.borrow_mut().push("record");
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let log = RefCell::new(Vec::new());
        let mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        wire.inbound
            .push_back((join_of([0x11, 0x22, 0x33, 0x44]), at(7447)));
        let mut run = |dispatcher: &mut MulticastDispatcher<4>, wire: &mut Wire, stop: bool| {
            step.step(
                StepInput {
                    params: &mine,
                    now_ms: 0,
                    most: NonZeroUsize::MIN,
                    stop,
                },
                StepParts {
                    table: &mut TableRef::of(dispatcher),
                    link: wire,
                    host: &mut Told(&log),
                    chains: &mut NoChains,
                },
                &mut Heard(&log),
                &(),
            )
        };
        assert!(run(&mut dispatcher, &mut wire, false).is_none());
        let first: Vec<&str> = log.borrow().clone();
        assert_eq!(
            first.get(..2),
            Some(&["offer", "join"][..]),
            "CONTROL: the refused frames offered, then the beacon"
        );
        assert_eq!(
            first.get(2),
            Some(&"sent"),
            "told once its sends were made, before the member's record"
        );
        assert!(
            first
                .get(3..)
                .is_some_and(|rest| !rest.is_empty() && rest.iter().all(|call| *call == "record")),
            "the member's JOIN handed out after the holder was told: {first:?}"
        );

        log.borrow_mut().clear();
        let before = wire.sent.len();
        assert_eq!(
            run(&mut dispatcher, &mut wire, true),
            Some(MulticastOutcome::Stopped)
        );
        assert_eq!(*log.borrow(), ["flush", "sent"]);
        let tells_peers = mine.tx_queue.tells_its_end;
        assert_eq!(
            wire.sent.len() - before,
            usize::from(tells_peers),
            "the Close where the session tells its peers"
        );
        assert!(
            !tells_peers
                || wire
                    .sent
                    .last()
                    .and_then(|close| close.first())
                    .is_some_and(|header| header & 0x1f == crate::wire_const::T_MID_CLOSE),
            "the Close left before the holder was told"
        );
    }

    /// A stop's Close leaves through the holder, after what it held back and before it is told
    /// its sends are made, so a holder whose link's sends are not the step's sends it through its
    /// own path, and a holder whose session tells its peers nothing is told to end its link all the
    /// same. The CONTROL is a holder of the provided form, whose Close leaves on the link. Turned
    /// red by a step that writes the Close onto the link itself, or that ends a silent holder's
    /// link not at all (`GroupStep::step`, `GroupHost::end_link`).
    #[test]
    fn a_stops_close_leaves_through_its_holder() {
        use core::cell::RefCell;

        /// A holder that keeps the Close it is handed and sends nothing onto the link.
        struct Keeps<'a>(&'a RefCell<Vec<&'static str>>);

        impl GroupHost<Wire> for Keeps<'_> {
            fn offer_held<R: MulticastStatsRecorder + ?Sized>(
                &mut self,
                _: &mut Wire,
                _: &R,
            ) -> bool {
                false
            }
            fn write_own<R: MulticastStatsRecorder + ?Sized>(
                &mut self,
                _: &mut Wire,
                _: OwnSends<'_>,
                _: &R,
            ) -> bool {
                true
            }
            fn flush_before_close<R: MulticastStatsRecorder + ?Sized>(
                &mut self,
                _: &mut Wire,
                _: &R,
            ) {
                self.0.borrow_mut().push("flush");
            }
            fn end_link<R: MulticastStatsRecorder + ?Sized>(
                &mut self,
                _: &mut Wire,
                close: Option<&[u8]>,
                _: &R,
            ) {
                match close {
                    Some(close) => {
                        assert!(close
                            .first()
                            .is_some_and(|header| header & 0x1f == crate::wire_const::T_MID_CLOSE));
                        self.0.borrow_mut().push("close");
                    }
                    None => self.0.borrow_mut().push("end"),
                }
            }
            fn sent(&mut self) {
                self.0.borrow_mut().push("sent");
            }
        }

        /// A stopped step of a session over a socket of its own, its holder `host`.
        fn stopped<H: GroupHost<Wire>>(host: &mut H) -> (Option<MulticastOutcome>, Wire) {
            let mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire::default();
            let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
                GroupStep::opened(&mut dispatcher, &mut wire, None);
            let outcome = step.step(
                StepInput {
                    params: &mine,
                    now_ms: 0,
                    most: NonZeroUsize::MIN,
                    stop: true,
                },
                StepParts {
                    table: &mut TableRef::of(&mut dispatcher),
                    link: &mut wire,
                    host,
                    chains: &mut NoChains,
                },
                &mut |_: IterationEvent<'_, '_>| {},
                &(),
            );
            (outcome, wire)
        }

        let tells_peers = params([0xAA, 0xBB, 0xCC, 0xDD]).tx_queue.tells_its_end;
        let log = RefCell::new(Vec::new());
        let (outcome, wire) = stopped(&mut Keeps(&log));
        assert_eq!(outcome, Some(MulticastOutcome::Stopped));
        let told: &[&str] = if tells_peers {
            &["flush", "close", "sent"]
        } else {
            &["flush", "end", "sent"]
        };
        assert_eq!(*log.borrow(), told);
        assert!(wire.sent.is_empty(), "nothing written onto the link");

        let (outcome, wire) = stopped(&mut Beacon);
        assert_eq!(outcome, Some(MulticastOutcome::Stopped));
        assert_eq!(
            wire.sent.len(),
            usize::from(tells_peers),
            "CONTROL: the provided form writes the Close where the session tells its peers"
        );
    }

    /// A holder that keeps the mark of what it sends, as a group's transmit state does: its JOIN
    /// and what it is told to say mark the tick, and its tick ends by the one rule a link's does.
    #[cfg(feature = "transport-keepalive")]
    #[derive(Default)]
    struct Alive {
        line: crate::transmitted::Transmitted<core::cell::Cell<bool>>,
        /// The send path is another sender's: the holder cannot reach it.
        away: bool,
        /// How many times the step asked the holder for its own sends.
        reaches: usize,
        /// When the holder's own sends beside the steps left the group's due next.
        beside: Option<OwnDues>,
        /// What the steps told the holder of their dues, and of the tick each began.
        told: Vec<(OwnDues, Option<u64>)>,
        /// When the steps told it the members may let go of the node.
        let_go: Vec<Option<u64>>,
        /// Until when a JOIN the holder sent beside the steps keeps the node known.
        joined_until: u64,
    }

    #[cfg(feature = "transport-keepalive")]
    impl Alive {
        /// The group sends a datagram of its own messages.
        fn say(&self, wire: &mut Wire) {
            wire.send_to_group(&[0x5d]);
            self.line.mark();
        }
    }

    #[cfg(feature = "transport-keepalive")]
    impl GroupHost<Wire> for Alive {
        fn offer_held<R: MulticastStatsRecorder + ?Sized>(&mut self, _: &mut Wire, _: &R) -> bool {
            false
        }
        fn write_own<R: MulticastStatsRecorder + ?Sized>(
            &mut self,
            link: &mut Wire,
            sends: OwnSends<'_>,
            _: &R,
        ) -> bool {
            self.reaches += 1;
            if self.away {
                return false;
            }
            if let Some(params) = sends.join {
                link.send_to_group(&encode_join(
                    params,
                    &MulticastTxConduits::new(mask_from_res(params.seq_num_res)),
                ));
                self.line.mark();
            }
            if sends.end_tick.is_some() {
                let line = &self.line;
                line.end_tick(|| {
                    link.send_to_group(&[crate::wire_const::T_MID_KEEP_ALIVE]);
                    line.mark();
                });
            }
            true
        }
        fn dues_beside(&mut self, dues: OwnDues) -> OwnDues {
            self.beside.take().unwrap_or(dues)
        }
        fn let_go_ms(&mut self, dues_ms: u64) -> u64 {
            dues_ms.max(self.joined_until)
        }
        fn dues_stand(&mut self, dues: OwnDues, interval_ms: Option<u64>, let_go_ms: Option<u64>) {
            self.told.push((dues, interval_ms));
            self.let_go.push(let_go_ms);
        }
    }

    /// How many KeepAlives `wire` sent.
    #[cfg(feature = "transport-keepalive")]
    fn keep_alives(wire: &Wire) -> usize {
        wire.sent
            .iter()
            .filter(|datagram| datagram.as_slice() == [crate::wire_const::T_MID_KEEP_ALIVE])
            .count()
    }

    /// One step at `now_ms` of the group `mine` over `dispatcher` and `wire`, its holder `host`.
    #[cfg(feature = "transport-keepalive")]
    fn alive_at(
        mine: &MulticastParams,
        dispatcher: &mut MulticastDispatcher<4>,
        wire: &mut Wire,
        step: &mut GroupStep<core::cell::Cell<u64>, core::convert::Infallible>,
        host: &mut Alive,
        now_ms: u64,
    ) {
        let outcome = step.step(
            StepInput {
                params: mine,
                now_ms,
                most: NonZeroUsize::MIN,
                stop: false,
            },
            StepParts {
                table: &mut TableRef::of(dispatcher),
                link: wire,
                host,
                chains: &mut NoChains,
            },
            &mut |_: IterationEvent<'_, '_>| {},
            &(),
        );
        assert!(outcome.is_none(), "the session runs");
    }

    /// A pico group that sent nothing in a keep-alive tick sends a KeepAlive at its end, every
    /// tick it stays quiet, and none for a tick it spoke in, its JOIN or its messages; a step
    /// before a tick's end sends none, and the tick's end is a send the step owes. The CONTROL is
    /// the first tick, which the first JOIN spoke in. Turned red by a step that ends no tick
    /// (`GroupStep::alive_tick` not reached from `begin`), by a due held past a tick's end
    /// (`GroupStep::sends_due_ms` reading the beacon alone), or by a tick end that sends whatever
    /// the tick carried (`Transmitted::end_tick`).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_quiet_group_keeps_alive_each_tick_and_one_that_spoke_does_not() {
        let mine = MulticastParams {
            lease_ms: 3_000,
            join_interval_ms: 60_000,
            ..params([0xAA, 0xBB, 0xCC, 0xDD])
        };
        let conf = mine.keep_alive().expect("a pico group keeps alive");
        let tick = conf.interval_ms(mine.lease_ms);
        assert!(
            tick < mine.join_interval_ms,
            "the ticks fall between two JOINs"
        );
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let mut host = Alive::default();

        alive_at(&mine, &mut dispatcher, &mut wire, &mut step, &mut host, 0);
        assert_eq!(
            (wire.sent.len(), keep_alives(&wire)),
            (1, 0),
            "the first JOIN"
        );
        assert_eq!(step.held_due_ms(), Some(tick), "the due is the tick's end");
        assert!(!step.owes_sends(tick - 1));
        assert!(step.owes_sends(tick), "the tick's end is owed");
        alive_at(
            &mine,
            &mut dispatcher,
            &mut wire,
            &mut step,
            &mut host,
            tick,
        );
        assert_eq!(
            keep_alives(&wire),
            0,
            "CONTROL: the JOIN spoke in the first tick"
        );

        alive_at(
            &mine,
            &mut dispatcher,
            &mut wire,
            &mut step,
            &mut host,
            2 * tick - 1,
        );
        assert_eq!(keep_alives(&wire), 0, "none before the tick's end");
        alive_at(
            &mine,
            &mut dispatcher,
            &mut wire,
            &mut step,
            &mut host,
            2 * tick,
        );
        assert_eq!(keep_alives(&wire), 1, "a quiet tick ends with a KeepAlive");
        alive_at(
            &mine,
            &mut dispatcher,
            &mut wire,
            &mut step,
            &mut host,
            3 * tick,
        );
        assert_eq!(keep_alives(&wire), 2, "and so does the next quiet one");

        host.say(&mut wire);
        alive_at(
            &mine,
            &mut dispatcher,
            &mut wire,
            &mut step,
            &mut host,
            4 * tick,
        );
        assert_eq!(
            keep_alives(&wire),
            2,
            "a tick the group spoke in ends with none"
        );
        alive_at(
            &mine,
            &mut dispatcher,
            &mut wire,
            &mut step,
            &mut host,
            5 * tick,
        );
        assert_eq!(keep_alives(&wire), 3, "the speech was that tick's alone");
    }

    /// A tick is the group's least lease divided as its preset states: a member that states a
    /// shorter lease than the group's own shortens the ticks that begin after it is read. The
    /// CONTROL is the first tick, begun before the member was read, which the group's own lease
    /// sizes. Turned red by a tick that divides the group's own lease alone
    /// (`MulticastDispatcher::least_member_lease_ms` not read).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_member_with_a_shorter_lease_shortens_the_groups_ticks() {
        let mine = MulticastParams {
            lease_ms: 9_000,
            join_interval_ms: 60_000,
            ..params([0xAA, 0xBB, 0xCC, 0xDD])
        };
        let member = MulticastParams {
            lease_ms: 3_000,
            ..params([0x11, 0x22, 0x33, 0x44])
        };
        let member_join = encode_join(
            &member,
            &MulticastTxConduits::new(mask_from_res(member.seq_num_res)),
        );
        let conf = mine.keep_alive().expect("a pico group keeps alive");
        let own_tick = conf.interval_ms(mine.lease_ms);
        let short_tick = conf.interval_ms(member.lease_ms);
        assert!(short_tick < own_tick);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(10_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let mut host = Alive::default();

        wire.inbound.push_back((member_join.clone(), at(7447)));
        alive_at(&mine, &mut dispatcher, &mut wire, &mut step, &mut host, 0);
        assert_eq!(dispatcher.least_member_lease_ms(), Some(member.lease_ms));
        // The JOIN the member met is answered with.
        alive_at(&mine, &mut dispatcher, &mut wire, &mut step, &mut host, 1);
        assert!(
            !step.owes_sends(own_tick - 1) && step.owes_sends(own_tick),
            "CONTROL: the first tick was begun on the group's own lease"
        );
        wire.inbound.push_back((member_join, at(7447)));
        alive_at(
            &mine,
            &mut dispatcher,
            &mut wire,
            &mut step,
            &mut host,
            own_tick,
        );
        let next_end = own_tick + short_tick;
        assert!(
            !step.owes_sends(next_end - 1) && step.owes_sends(next_end),
            "the next tick is the member's lease divided"
        );
    }

    /// A beacon and a tick's end due at one step are one reach of the holder's send path, the JOIN
    /// first, so it is speech in the tick that ends; a step owing neither reaches nothing. The
    /// CONTROL is the step before the two dues, which reaches nothing. Turned red by a step that
    /// asks the holder once for each send, or for none (`GroupStep::begin` calling
    /// `GroupHost::write_own` whatever is due), and by a tick that ends before the JOIN.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_beacon_and_a_tick_end_due_together_are_one_reach() {
        let pico = MulticastParams {
            lease_ms: 3_000,
            ..params([0xAA, 0xBB, 0xCC, 0xDD])
        };
        let conf = pico.keep_alive().expect("a pico group keeps alive");
        let tick = conf.interval_ms(pico.lease_ms);
        let mine = MulticastParams {
            join_interval_ms: 2 * tick,
            ..pico
        };
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let mut host = Alive::default();

        alive_at(&mine, &mut dispatcher, &mut wire, &mut step, &mut host, 0);
        alive_at(
            &mine,
            &mut dispatcher,
            &mut wire,
            &mut step,
            &mut host,
            tick,
        );
        assert_eq!(host.reaches, 2, "the first JOIN, then the first tick's end");
        alive_at(
            &mine,
            &mut dispatcher,
            &mut wire,
            &mut step,
            &mut host,
            2 * tick - 1,
        );
        assert_eq!(host.reaches, 2, "CONTROL: nothing due, nothing reached");
        alive_at(
            &mine,
            &mut dispatcher,
            &mut wire,
            &mut step,
            &mut host,
            2 * tick,
        );
        assert_eq!(
            host.reaches, 3,
            "the beacon and the tick's end in one reach"
        );
        assert_eq!(
            (wire.sent.len(), keep_alives(&wire)),
            (2, 0),
            "the second JOIN spoke in the tick it ended"
        );
    }

    /// A tick's end the holder cannot reach its send path for runs on: the step after owes it
    /// still, and the tick after begins only once it ended. The CONTROL is the reach the step
    /// made. Turned red by a tick begun whether or not its end was reached (`GroupStep::begin`
    /// renewing `alive_due_ms` on a `false` from `GroupHost::write_own`).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_tick_end_its_holder_cannot_reach_is_owed_at_the_next_step() {
        let mine = MulticastParams {
            lease_ms: 3_000,
            join_interval_ms: 60_000,
            ..params([0xAA, 0xBB, 0xCC, 0xDD])
        };
        let conf = mine.keep_alive().expect("a pico group keeps alive");
        let tick = conf.interval_ms(mine.lease_ms);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let mut host = Alive::default();

        alive_at(&mine, &mut dispatcher, &mut wire, &mut step, &mut host, 0);
        host.away = true;
        alive_at(
            &mine,
            &mut dispatcher,
            &mut wire,
            &mut step,
            &mut host,
            tick,
        );
        assert_eq!(host.reaches, 2, "CONTROL: the tick's end was asked");
        assert_eq!(step.held_due_ms(), Some(tick), "its end is still the due");
        assert!(step.owes_sends(tick + 1), "and owed at the next step");

        host.away = false;
        alive_at(
            &mine,
            &mut dispatcher,
            &mut wire,
            &mut step,
            &mut host,
            tick + 1,
        );
        assert_eq!(host.reaches, 3);
        assert!(
            !step.owes_sends(2 * tick - 1) && step.owes_sends(2 * tick),
            "the next tick begins where the one before was due"
        );
    }

    /// What the holder sent of the group between two steps is not sent again: the step whose tick
    /// would have ended reaches nothing where the holder says it ended meanwhile, and the next is
    /// due where the holder left it. The holder is told of the dues each due step leaves, and how
    /// long a tick it began lasts. The CONTROL is the step at the due the holder left, whose tick
    /// ends with a KeepAlive. Turned red by a step that judges its own dues alone, or that tells
    /// its holder none (`GroupStep::own_sends`).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_send_its_holder_made_beside_the_steps_is_not_made_again() {
        let mine = MulticastParams {
            lease_ms: 3_000,
            join_interval_ms: 60_000,
            ..params([0xAA, 0xBB, 0xCC, 0xDD])
        };
        let conf = mine.keep_alive().expect("a pico group keeps alive");
        let tick = conf.interval_ms(mine.lease_ms);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let mut host = Alive::default();
        let mut at = |host: &mut Alive, wire: &mut Wire, now_ms| {
            alive_at(&mine, &mut dispatcher, wire, &mut step, host, now_ms);
        };
        let dues = |alive_ms| OwnDues {
            join_ms: mine.join_interval_ms,
            alive_ms,
        };

        at(&mut host, &mut wire, 0);
        assert_eq!(host.told, [(dues(tick), Some(tick))], "the first tick");

        host.beside = Some(dues(2 * tick));
        at(&mut host, &mut wire, tick);
        assert_eq!(host.reaches, 1, "the first JOIN's reach alone");
        assert_eq!(host.told[1..], [(dues(2 * tick), None)]);

        // The JOIN's speech was in the tick the holder ended.
        host.line.clear();
        at(&mut host, &mut wire, 2 * tick);
        assert_eq!(keep_alives(&wire), 1, "CONTROL: the tick the step ended");
        assert_eq!(host.told[2..], [(dues(3 * tick), Some(tick))]);
    }

    /// A tick that ends so late that a member may have let go of this node meanwhile ends with a
    /// JOIN, which the member meets it by again, and with no KeepAlive, which it would drop. The
    /// CONTROL is the tick that ends a millisecond sooner, with its KeepAlive alone. Turned red by a
    /// step that beacons at its beacon's due alone (`GroupStep::own_sends` without `let_go`), or by
    /// a tick counted late from another instant (`OwnDues::let_go_ms`).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_tick_that_ends_past_what_the_lease_leaves_ends_with_a_join() {
        let mine = MulticastParams {
            lease_ms: 3_000,
            join_interval_ms: 60_000,
            ..params([0xAA, 0xBB, 0xCC, 0xDD])
        };
        let conf = mine.keep_alive().expect("a pico group keeps alive");
        let tick = conf.interval_ms(mine.lease_ms);
        let pace = mine.policy.keep_alive_pace();
        let left = crate::lease::lease_left_us(mine.lease_ms, tick, pace) / 1_000;
        for (late, sent) in [(left - 1, (2, 1)), (left, (2, 0))] {
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire::default();
            let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
                GroupStep::opened(&mut dispatcher, &mut wire, None);
            let mut host = Alive::default();
            for now_ms in [0, tick, 2 * tick + late] {
                alive_at(
                    &mine,
                    &mut dispatcher,
                    &mut wire,
                    &mut step,
                    &mut host,
                    now_ms,
                );
            }
            assert_eq!(
                (wire.sent.len(), keep_alives(&wire)),
                sent,
                "the first JOIN, and what a tick {late} ms late ended with"
            );
            assert_eq!(
                step.own_dues().join_ms,
                mine.join_interval_ms,
                "the beacon stays due where it was"
            );
        }
    }

    /// The step tells its holder when the members may let go of the node as each tick begins, and a
    /// JOIN the holder sent since is not sent again by the step that ends the tick late. The CONTROL
    /// is the same step where the holder sent none. Turned red by a step that judges by its own dues
    /// alone (`GroupHost::let_go_ms`), or that tells its holder none (`GroupHost::dues_stand`).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_join_its_holder_sent_after_a_silence_is_not_sent_again() {
        let mine = MulticastParams {
            lease_ms: 3_000,
            join_interval_ms: 60_000,
            ..params([0xAA, 0xBB, 0xCC, 0xDD])
        };
        let conf = mine.keep_alive().expect("a pico group keeps alive");
        let tick = conf.interval_ms(mine.lease_ms);
        let pace = mine.policy.keep_alive_pace();
        let left = crate::lease::lease_left_us(mine.lease_ms, tick, pace) / 1_000;
        for (joined, sent) in [(false, 2), (true, 1)] {
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire::default();
            let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
                GroupStep::opened(&mut dispatcher, &mut wire, None);
            let mut host = Alive::default();
            alive_at(&mine, &mut dispatcher, &mut wire, &mut step, &mut host, 0);
            assert_eq!(host.let_go, [Some(tick + left)]);
            let late_ms = tick + left;
            if joined {
                host.joined_until = late_ms + mine.lease_ms;
                host.line.mark();
            }
            alive_at(
                &mine,
                &mut dispatcher,
                &mut wire,
                &mut step,
                &mut host,
                late_ms,
            );
            assert_eq!(wire.sent.len(), sent, "its own JOINs, one beside: {joined}");
        }
    }

    /// A group that keeps no tick is judged by its beacon: its members may have let go of it once
    /// the lease leaves nothing past the beacon it owes. The CONTROL is a group that left, which owes nothing for good. Turned red by a judgement that reads the
    /// tick alone, which never comes in such a group (`OwnDues::let_go_ms`).
    #[test]
    fn a_group_that_keeps_no_tick_is_let_go_of_by_its_overdue_beacon() {
        let mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
        let pace = mine.policy.keep_alive_pace();
        let left = crate::lease::lease_left_us(mine.lease_ms, mine.join_interval_ms, pace) / 1_000;
        let dues = |join_ms| OwnDues {
            join_ms,
            alive_ms: u64::MAX,
        };
        assert_eq!(dues(7_000).let_go_ms(&mine, 0), 7_000 + left);
        assert_eq!(dues(u64::MAX).let_go_ms(&mine, 0), u64::MAX);
    }

    /// A tick of a group that keeps one tells of the lease no later than a member may let go of the
    /// node: a lease past the send that began the longest silence its pace allows before the tick
    /// ends, in every number of keep-alives a lease the pace takes. Turned red by a judgement that
    /// waits longer than what the lease leaves past that silence (`OwnDues::let_go_ms`).
    #[test]
    fn a_group_that_keeps_a_tick_is_judged_let_go_of_no_later_than_its_lease_ends() {
        use crate::policy::KeepAlivePace;
        const LEASE_MS: u64 = 12_000;
        let mut judged = 0;
        for (pace, per_lease, silent) in [
            (KeepAlivePace::Tick, 3, 2),
            (KeepAlivePace::Tick, 4, 2),
            (KeepAlivePace::AfterLastSend, 2, 1),
            (KeepAlivePace::AfterLastSend, 4, 1),
        ] {
            let mut mine = params([0xAA, 0xBB, 0xCC, 0xDD]);
            mine.lease_ms = LEASE_MS;
            // A pace the build leaves out is no group's.
            if mine.policy.select_keep_alive_pace(pace).is_err() {
                continue;
            }
            judged += 1;
            let interval_ms = LEASE_MS / per_lease;
            let spoke_ms = 7_000;
            let dues = OwnDues {
                join_ms: 1_000_000,
                alive_ms: spoke_ms + silent * interval_ms,
            };
            let ends_ms = spoke_ms + LEASE_MS;
            assert_eq!(dues.let_go_ms(&mine, interval_ms), ends_ms);
        }
        assert!(judged >= 2, "CONTROL: the build's pace was judged");
    }

    /// A group whose steps come late, each by less than a tick, beacons and ends its ticks where one
    /// stepped on time does, so each of its leases holds as many KeepAlives as the lease is divided
    /// by: a member that counts whole leases finds none short. The leases are counted from the
    /// first step; the first, whose first tick the JOIN spoke in, is not judged. The CONTROL is the
    /// group never late. Turned red by a tick, or a beacon, counted from the step that judged the
    /// one before (`GroupStep::alive_tick`, `GroupStep::begin`).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_group_stepped_late_beacons_and_ends_its_ticks_where_one_on_time_does() {
        const LEASES: usize = 12;
        let quiet = MulticastParams {
            lease_ms: 3_000,
            join_interval_ms: 1_000_000,
            ..params([0xAA, 0xBB, 0xCC, 0xDD])
        };
        let conf = quiet.keep_alive().expect("a pico group keeps alive");
        let tick = conf.interval_ms(quiet.lease_ms);
        for late in (0..tick).step_by(37).chain([tick - 1]) {
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire::default();
            let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
                GroupStep::opened(&mut dispatcher, &mut wire, None);
            let mut host = Alive::default();
            alive_at(&quiet, &mut dispatcher, &mut wire, &mut step, &mut host, 0);
            let mut held = [0usize; LEASES];
            loop {
                let now_ms = step.sends_due_ms() + late;
                let Some(lease) = held.get_mut(((now_ms - 1) / quiet.lease_ms) as usize) else {
                    break;
                };
                let before = keep_alives(&wire);
                alive_at(
                    &quiet,
                    &mut dispatcher,
                    &mut wire,
                    &mut step,
                    &mut host,
                    now_ms,
                );
                *lease += keep_alives(&wire) - before;
            }
            assert!(
                held[1..]
                    .iter()
                    .all(|&held| held >= conf.per_lease as usize),
                "stepped {late} ms late: {held:?}"
            );
        }

        let beacons = MulticastParams {
            lease_ms: 1_000_000,
            join_interval_ms: 2_500,
            ..quiet
        };
        for late in [0, 1, 900, 2_499] {
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire::default();
            let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
                GroupStep::opened(&mut dispatcher, &mut wire, None);
            let mut host = Alive::default();
            alive_at(
                &beacons,
                &mut dispatcher,
                &mut wire,
                &mut step,
                &mut host,
                0,
            );
            for beacon in 1..=20 {
                let due_ms = step.sends_due_ms();
                assert_eq!(
                    due_ms,
                    beacon * beacons.join_interval_ms,
                    "beacon {beacon}, each stepped {late} ms late"
                );
                alive_at(
                    &beacons,
                    &mut dispatcher,
                    &mut wire,
                    &mut step,
                    &mut host,
                    due_ms + late,
                );
            }
            assert_eq!(wire.sent.len(), 21, "a JOIN each and nothing else");
        }
    }

    /// A zenoh group keeps no tick: it sends its JOINs and nothing between them, however long it is
    /// quiet, and a pico group's tick divides its lease by the build's factor. The CONTROL is the
    /// pico group's conf. Turned red by a zenoh preset given a keep-alive
    /// (`MulticastParams::keep_alive`).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_zenoh_group_keeps_no_tick() {
        use crate::multicast_params::GroupJoinRule;
        let pico = params([0xAA, 0xBB, 0xCC, 0xDD]);
        assert_eq!(
            pico.keep_alive().map(|conf| conf.per_lease as usize),
            Some(pico.limits.pico_keepalives_per_lease()),
            "CONTROL: a pico group divides by the build's factor"
        );
        // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
        let Some(mine) = MulticastParams {
            lease_ms: 3_000,
            join_interval_ms: 60_000,
            ..pico
        }
        .under_rule(GroupJoinRule::Zenoh) else {
            return;
        };
        assert_eq!(mine.keep_alive(), None);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let mut host = Alive::default();
        for now_ms in [0, 1_000, 2_000, 30_000] {
            alive_at(
                &mine,
                &mut dispatcher,
                &mut wire,
                &mut step,
                &mut host,
                now_ms,
            );
        }
        assert_eq!(
            (wire.sent.len(), keep_alives(&wire)),
            (1, 0),
            "the one JOIN"
        );
        assert_eq!(
            step.held_due_ms(),
            Some(mine.join_interval_ms),
            "the due is the next JOIN, and no tick's end"
        );
    }

    /// A group whose endpoint states how many keepalives it sends in a lease sends that many in
    /// one quiet lease, in either preset, the zenoh one, which sends none of its own, among them.
    /// The CONTROL is each preset with nothing stated. Turned red by a step that reads the preset's
    /// count alone (`GroupStep::alive_tick`).
    #[cfg(all(feature = "link-times", feature = "transport-keepalive"))]
    #[test]
    fn a_group_sends_as_many_keepalives_in_a_lease_as_its_endpoint_states() {
        use crate::multicast_params::GroupJoinRule;
        let lease_ms = 3_000;
        let pico = u32::try_from(
            params([0xAA, 0xBB, 0xCC, 0xDD])
                .limits
                .pico_keepalives_per_lease(),
        )
        .expect("a count of a build");
        for (join_rule, stated, sent) in [
            (GroupJoinRule::Pico, Some(5), 5),
            (GroupJoinRule::Zenoh, Some(5), 5),
            (GroupJoinRule::Pico, None, pico),
            (GroupJoinRule::Zenoh, None, 0),
        ] {
            let Some(mine) = MulticastParams {
                lease_ms,
                join_interval_ms: 60_000,
                ..params([0xAA, 0xBB, 0xCC, 0xDD])
            }
            .under_rule(join_rule) else {
                continue;
            };
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let mut wire = Wire::default();
            let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
                GroupStep::opened(&mut dispatcher, &mut wire, None);
            step.state_keep_alives(stated);
            let mut host = Alive::default();
            // The first tick begins at the first step and the JOIN is its speech, so the quiet
            // lease counted is the one after it.
            for now_ms in (0..=2 * lease_ms).step_by(100) {
                if now_ms == lease_ms + 100 {
                    wire.sent.clear();
                }
                alive_at(
                    &mine,
                    &mut dispatcher,
                    &mut wire,
                    &mut step,
                    &mut host,
                    now_ms,
                );
            }
            assert_eq!(
                keep_alives(&wire),
                sent as usize,
                "{join_rule:?} {stated:?}"
            );
        }
    }
}
