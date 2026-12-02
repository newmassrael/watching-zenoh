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
use crate::due_word::{DueLend, DueWord};
use crate::handshake_encode::encode_multicast_close_into_slice;
use crate::link::LostCause;
use crate::multicast_dispatch::{
    LapseWalk, MulticastDispatcher, MulticastLinkDuties, TableGrowth, TableRef,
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
}

/// What the holder of a group's session sends and runs beside the session's own messages, which
/// the step asks at its fixed points.
pub trait GroupHost<L: GroupLink + ?Sized> {
    /// Offer the socket what it refused at an earlier step: whether it still holds some back, which
    /// the beacon waits behind (it advertises the numbers those datagrams carry).
    fn offer_held<R: MulticastStatsRecorder + ?Sized>(&mut self, link: &mut L, stats: &R) -> bool;
    /// Write the JOIN beacon onto `link`.
    fn write_join<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        link: &mut L,
        params: &MulticastParams,
        stats: &R,
    );
    /// Send what the holder sends of its own after the beacon (an image's pull seam), the socket
    /// `full` as the offer found it.
    fn drain<R: MulticastStatsRecorder + ?Sized>(&mut self, link: &mut L, full: bool, stats: &R) {
        let _ = (link, full, stats);
    }
    /// Send the session's Close, `close`, after what the holder held back: onto `link`, as the
    /// provided form does, or through the holder's own send path where the link's sends are not
    /// the step's to make.
    fn write_close<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        link: &mut L,
        close: &[u8],
        stats: &R,
    ) {
        link.send_to_group(close);
        stats.datagram_sent(close.len(), 1);
    }
    /// Write what the holder holds back (a batch window's open frames) ahead of the session's
    /// Close.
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
/// that reassembles ([`crate::reassembly_dispatch::ReassemblyDispatcher`]), or [`NoChains`].
pub trait GroupChains<const MAX_PEERS: usize, G: TableGrowth, W: WordCell> {
    /// Where a walk of a datagram the socket keeps stopped, to go on from.
    type Resume: Copy;
    /// Walk `read`'s datagram into `events` from where an earlier walk of it stopped, stopping
    /// before a record `events` takes no other where the read may stop: where it stopped, for the
    /// socket to keep the datagram.
    fn walk<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        params: &MulticastParams,
        read: GroupRead<'_, Self::Resume>,
        events: &mut dyn EventSink,
        stats: &R,
    ) -> Option<Self::Resume>;
    /// At the group's due: let go of the members whose lease lapsed at `now_ms` and the chains
    /// past their deadline, each told `events`, and answer the first instant one of those left is
    /// due, `u64::MAX` for none.
    fn sweep(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        now_ms: u64,
        events: &mut dyn EventSink,
    ) -> u64;
    /// The first deadline of a chain, `u64::MAX` for none.
    fn due_ms(&self) -> u64;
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

impl<const MAX_PEERS: usize, G: TableGrowth, W: WordCell> GroupChains<MAX_PEERS, G, W>
    for NoChains
{
    type Resume = core::convert::Infallible;

    fn walk<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        params: &MulticastParams,
        read: GroupRead<'_, Self::Resume>,
        events: &mut dyn EventSink,
        stats: &R,
    ) -> Option<Self::Resume> {
        let GroupDatagram { bytes, src, now_ms } = read.datagram;
        let next = dispatch_multicast_inbound_held(
            table,
            params,
            bytes,
            src,
            now_ms,
            &mut |event: IterationEvent<'_, '_>| events.event(event),
            stats,
        );
        if let MulticastRxNext::Close = next {
            let mut closed = None;
            // SAFETY: the member is let go of before its departure is handed out.
            unsafe { table.exclusive() }.close_by_src_with(src, |lost| closed = Some(lost));
            if let Some(lost) = closed {
                events.event(IterationEvent::MulticastPeerLost(lost));
            }
        }
        None
    }

    fn sweep(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        now_ms: u64,
        events: &mut dyn EventSink,
    ) -> u64 {
        let mut walk = LapseWalk::new();
        // SAFETY: each expired member is let go of before its departure is handed out.
        while let Some(departed) =
            unsafe { table.exclusive() }.sweep_one(now_ms, &mut walk, &mut |_| {})
        {
            if let Some(lost) = departed {
                events.event(IterationEvent::MulticastPeerLost(lost));
            }
        }
        walk.next_due_ms()
    }

    fn due_ms(&self) -> u64 {
        u64::MAX
    }
}

/// The members' fragment chains in a Router of a build that reassembles, keyed by each member's
/// row: a datagram the socket keeps is walked from where it stopped.
#[cfg(feature = "reassembly")]
impl<const MAX_PEERS: usize, G, W, const SLOTS: usize, const CAP: usize, S, P>
    GroupChains<MAX_PEERS, G, W>
    for crate::reassembly_dispatch::ReassemblyDispatcher<SLOTS, CAP, S, P>
where
    G: TableGrowth,
    W: WordCell,
    S: crate::chain_staging::ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers<Peer = crate::reassembly_dispatch::PeerKey>,
{
    type Resume = crate::multicast_rx::GroupResume;

    fn walk<R: MulticastStatsRecorder + ?Sized>(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        params: &MulticastParams,
        read: GroupRead<'_, Self::Resume>,
        events: &mut dyn EventSink,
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

    fn sweep(
        &mut self,
        table: &mut TableRef<'_, MAX_PEERS, G, W>,
        now_ms: u64,
        events: &mut dyn EventSink,
    ) -> u64 {
        let lapse_ms = crate::multicast_rx::sweep_multicast_kept(
            table,
            self,
            now_ms,
            &mut |event: IterationEvent<'_, '_>| events.event(event),
        );
        lapse_ms.min(self.due_ms())
    }

    fn due_ms(&self) -> u64 {
        crate::reassembly_dispatch::ReassemblyDispatcher::due_ms(self)
    }
}

/// Perform the link duties one lifecycle call of `dispatcher` returned on `link`: a release
/// closes it, an open opens it and tells the machine whether it came up, as often as the machine
/// asks. Whether every open asked for opened.
pub fn perform_link_duties<L, const MAX_PEERS: usize, G, W>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, G, W>,
    link: &mut L,
    mut duties: MulticastLinkDuties,
) -> bool
where
    L: GroupLink + ?Sized,
    G: TableGrowth,
    W: WordCell,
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
pub struct StepParts<'p, 't, L: ?Sized, H, Q, const MAX_PEERS: usize, G: TableGrowth, W: WordCell> {
    /// The member table, read shared while a record is handed out.
    pub table: &'p mut TableRef<'t, MAX_PEERS, G, W>,
    /// The socket.
    pub link: &'p mut L,
    /// What the holder sends and runs beside the session's messages.
    pub host: &'p mut H,
    /// The members' fragment chains.
    pub chains: &'p mut Q,
}

/// When a group's beacon is due, on the session's epoch: a `join_interval_ms` after the last JOIN
/// left at `beaconed_ms`, and at once while none left since one was owed.
fn beacon_due_ms(beaconed_ms: Option<u64>, join_interval_ms: u64) -> u64 {
    beaconed_ms.map_or(0, |at| at.saturating_add(join_interval_ms))
}

/// What a group's session keeps between its steps: when its last JOIN left, its one due, where the
/// walk of a datagram the socket keeps stopped, whether its last reads ended on their bound, and
/// whether its link did not open.
pub struct GroupStep<W: WordCell, P> {
    /// When the last JOIN left, on the session's epoch: the beacon is due a `join_interval_ms`
    /// after it, as a link's keep-alive is due after what it last sent. `None` while a JOIN is
    /// owed at once.
    beaconed_ms: Option<u64>,
    /// The session's one due, as its last reading of its deadlines held it: the first of its
    /// beacon, its members' first lapse and its chains' first deadline. A receipt moves a lapse
    /// only later and writes nothing here; what may bring a deadline earlier (a member admitted or
    /// restating its lease, a JOIN asked, a chain begun, a datagram kept) re-arms it.
    due: DueWord<W>,
    /// Where the walk of the datagram the socket keeps stopped.
    resume: Option<P>,
    /// Whether the last step's reads ended on their bound, where the socket may hold more.
    read_to_bound: bool,
    /// The link did not open: the first step reports the loss.
    lost_at_open: bool,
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
        W2: WordCell,
    {
        let created = dispatcher.create();
        let lost_at_open = !perform_link_duties(dispatcher, link, created);
        Self {
            beaconed_ms: None,
            due: DueWord::of(due),
            resume: None,
            read_to_bound: false,
            lost_at_open,
        }
    }

    /// Owe a JOIN at the next step, as one the group's holder asks between two beacons.
    pub fn ask_join(&mut self) {
        self.beaconed_ms = None;
        self.due.rearm();
    }

    /// Whether the last step's reads ended on their bound.
    pub fn read_to_bound(&self) -> bool {
        self.read_to_bound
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

    /// Whether a step at `now_ms` sends a JOIN of its own, its beacon a `join_interval_ms` after
    /// the last, as [`Self::step`] decides it: what a holder that holds its send path for a
    /// step's own sends holds it for. A due re-armed by what can only bring a lapse or a chain
    /// earlier (a member admitted or restating its lease, a chain begun, a datagram kept) owes no
    /// JOIN: a member's beacon read between two of the session's owes the session's own nothing.
    pub fn owes_beacon(&self, now_ms: u64, join_interval_ms: u64) -> bool {
        self.due.held().is_none_or(|due_ms| now_ms >= due_ms)
            && now_ms >= beacon_due_ms(self.beaconed_ms, join_interval_ms)
    }

    /// One step of the session over `parts`' table and link, with its holder's parts and its
    /// members' chains: the stop, the carrier, the holder's budget, what the socket refused, the
    /// beacon, what the holder sends of its own, up to `input.most` datagrams walked into `events`
    /// while it takes another, and, at the due, the members' leases and the chains judged, whatever
    /// the step read. `Some(outcome)` once the session ended.
    pub fn step<L, H, Q, R, const MAX_PEERS: usize, G, W2>(
        &mut self,
        input: StepInput<'_>,
        parts: StepParts<'_, '_, L, H, Q, MAX_PEERS, G, W2>,
        events: &mut dyn EventSink,
        stats: &R,
    ) -> Option<MulticastOutcome>
    where
        L: GroupLink + ?Sized,
        H: GroupHost<L>,
        Q: GroupChains<MAX_PEERS, G, W2, Resume = P>,
        R: MulticastStatsRecorder + ?Sized,
        G: TableGrowth,
        W2: WordCell,
    {
        let StepInput {
            params,
            now_ms: now,
            most,
            stop,
        } = input;
        let StepParts {
            table,
            link,
            host,
            chains,
        } = parts;
        if core::mem::take(&mut self.lost_at_open) {
            return Some(MulticastOutcome::LinkLost(LostCause::OsError(0)));
        }
        if !table.get().is_running() {
            return Some(MulticastOutcome::Stopped);
        }
        if stop {
            // What the holder holds back leaves ahead of the Close, as zenoh-pico sends its batch
            // before a transport message, then the Close, before the machine lets the link go.
            host.flush_before_close(link, stats);
            let mut dgram = [0u8; 2];
            if let Some(close) = encode_multicast_close_into_slice(&mut dgram)
                .ok()
                .and_then(|len| dgram.get(..len))
            {
                host.write_close(link, close, stats);
            }
            host.sent();
            link.service();
            host.pass();
            // SAFETY: nothing is handed out while the session is stopped.
            let dispatcher = unsafe { table.exclusive() };
            let stopped = dispatcher.stop();
            perform_link_duties(dispatcher, link, stopped);
            return Some(MulticastOutcome::Stopped);
        }
        // A carrier that went is the session's link lost; no Close can leave over it.
        if !link.carrier_up() {
            // SAFETY: nothing is handed out while the session is let go of.
            let dispatcher = unsafe { table.exclusive() };
            let lost = dispatcher.notify_link_lost();
            perform_link_duties(dispatcher, link, lost);
            return Some(MulticastOutcome::LinkLost(LostCause::OsError(0)));
        }
        if host.spent() {
            return Some(MulticastOutcome::IterationLimit);
        }
        // The held due came: the deadlines are read anew at this step, the word marked as read so
        // a re-arm meanwhile is not lost to the hold. Before it nothing is read.
        let due_came = self.due.held().is_none_or(|due_ms| now >= due_ms);
        if due_came {
            self.due.begin_read();
        }
        let interval_ms = params.join_interval_ms;
        let beacon_due = move |beaconed: Option<u64>| beacon_due_ms(beaconed, interval_ms);
        // What the socket refused goes first, and the beacon waits behind it.
        let full = host.offer_held(link, stats);
        if due_came && now >= beacon_due(self.beaconed_ms) && !full {
            host.write_join(link, params, stats);
            self.beaconed_ms = Some(now);
        }
        host.drain(link, full, stats);
        host.sent();
        link.service();
        host.pass();

        let may_stop = link.keeps_input();
        let mut read: usize = 0;
        while read < most.get() {
            // Asked before each datagram, and before each further message and record of one the
            // socket keeps, in the walk.
            if !events.takes_another() {
                break;
            }
            let resume = &mut self.resume;
            let mut stopped = None;
            let took = link.recv_with(&mut |bytes, src| {
                let walked_from = resume.take();
                // A kept datagram walked on from where it stopped was counted at its first walk.
                if walked_from.is_none() {
                    stats.datagram_received(bytes.len());
                }
                stopped = chains.walk(
                    table,
                    params,
                    GroupRead {
                        datagram: GroupDatagram {
                            bytes,
                            src,
                            now_ms: now,
                        },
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
                break;
            }
            if !took {
                break;
            }
            read = read.saturating_add(1);
        }
        self.read_to_bound = read == most.get();
        // A member admitted, or one that restated its lease, may lapse before the held due.
        // SAFETY: the datagrams' records are all handed out by now.
        if unsafe { table.exclusive() }.take_lapse_rearm() {
            self.due.rearm();
        }
        // The members' leases and the chains are judged at the due, whatever this step read, as a
        // link's lease is: a member heard since its lease was read lapses later, and the walk finds
        // it so. What is left is held as the next due.
        if due_came {
            let lapse_ms = chains.sweep(table, now, events);
            self.due.hold(beacon_due(self.beaconed_ms).min(lapse_ms));
        }
        // A datagram the socket keeps is read on at once, and a chain a member began before the
        // held due may come first: either has the due read anew.
        if self.resume.is_some()
            || self
                .due
                .held()
                .is_some_and(|due_ms| chains.due_ms() < due_ms)
        {
            self.due.rearm();
        }
        None
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::multicast_dispatch::MulticastConfig;
    use crate::multicast_join::encode_join;
    use crate::multicast_params::GroupJoinRule;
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
            join_rule: GroupJoinRule::Pico,
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    fn join_of(zid: [u8; 4]) -> Vec<u8> {
        let p = params(zid);
        encode_join(&p, &MulticastTxConduits::new(mask_from_res(p.seq_num_res)))
    }

    /// An in-memory socket: what it was handed to read, and what it sent.
    #[derive(Default)]
    struct Wire {
        inbound: VecDeque<(Vec<u8>, SocketAddr)>,
        sent: Vec<Vec<u8>>,
    }

    impl GroupLink for Wire {
        fn open(&mut self) -> bool {
            true
        }
        fn close(&mut self) {}
        fn service(&self) {}
        fn carrier_up(&self) -> bool {
            true
        }
        fn send_to_group(&mut self, datagram: &[u8]) {
            self.sent.push(datagram.to_vec());
        }
        fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            let Some((datagram, from)) = self.inbound.pop_front() else {
                return false;
            };
            f(&datagram, from);
            true
        }
    }

    /// A holder that frames its own beacon and sends nothing else.
    struct Beacon;

    impl GroupHost<Wire> for Beacon {
        fn offer_held<R: MulticastStatsRecorder + ?Sized>(&mut self, _: &mut Wire, _: &R) -> bool {
            false
        }
        fn write_join<R: MulticastStatsRecorder + ?Sized>(
            &mut self,
            link: &mut Wire,
            params: &MulticastParams,
            _: &R,
        ) {
            link.send_to_group(&encode_join(
                params,
                &MulticastTxConduits::new(mask_from_res(params.seq_num_res)),
            ));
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
        let left: Vec<SocketAddr> = dispatcher.members().map(|m| m.locator).collect();
        assert_eq!(
            left,
            [at(7448)],
            "the silent member's lease passed at 5,001"
        );
    }

    /// One step at `now_ms` of the session `step` keeps over `dispatcher` and `wire`, reading up to
    /// `most` datagrams into `events`.
    fn step_at(
        dispatcher: &mut MulticastDispatcher<4>,
        wire: &mut Wire,
        step: &mut GroupStep<core::cell::Cell<u64>, core::convert::Infallible>,
        now_ms: u64,
        most: usize,
        events: &mut dyn EventSink,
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

    /// A step reads up to its bound of the datagrams the socket holds with its fixed part done once,
    /// one beacon for the burst, ends its reads at the first receive that finds none, and says
    /// whether they ended on the bound. The CONTROL is the step that reads one. Turned red by a step
    /// that beacons per datagram, reads past its bound or stops after the first, or that marks a
    /// burst that ended on an empty socket as read to its bound.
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

    /// A step owes a JOIN of its own at the first step, a beacon's interval after the last, and at
    /// once after one is asked, and a member's JOIN read between two beacons, which re-arms the due
    /// for the member's lease, owes none. The CONTROL is the due the member's JOIN left to be read
    /// anew, and the beacon each step that owed one sent. Turned red by a JOIN owed wherever the
    /// due is to be read anew (`GroupStep::owes_beacon`).
    #[test]
    fn a_members_join_read_between_two_beacons_owes_no_beacon() {
        let interval_ms = params([0xAA, 0xBB, 0xCC, 0xDD]).join_interval_ms;
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut wire = Wire::default();
        let mut step: GroupStep<core::cell::Cell<u64>, core::convert::Infallible> =
            GroupStep::opened(&mut dispatcher, &mut wire, None);
        let mut quiet = |_: IterationEvent<'_, '_>| {};

        assert!(step.owes_beacon(0, interval_ms), "the first step beacons");
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 0, 1, &mut quiet).is_none());
        assert_eq!(wire.sent.len(), 1, "CONTROL: the first beacon");
        assert!(!step.owes_beacon(0, interval_ms), "none until its interval");

        wire.inbound
            .push_back((join_of([0x11, 0x22, 0x33, 0x44]), at(7447)));
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 100, 1, &mut quiet).is_none());
        assert_eq!(dispatcher.active_peers(), 1, "the member admitted");
        assert_eq!(
            step.held_due_ms(),
            None,
            "CONTROL: the member's JOIN left the due to be read anew"
        );
        assert!(
            !step.owes_beacon(100, interval_ms),
            "a member's JOIN owes the session's own beacon nothing"
        );
        assert!(
            step.owes_beacon(interval_ms, interval_ms),
            "the beacon at its interval after the last"
        );

        step.ask_join();
        assert!(step.owes_beacon(100, interval_ms), "an asked JOIN at once");
        assert!(step_at(&mut dispatcher, &mut wire, &mut step, 100, 1, &mut quiet).is_none());
        assert_eq!(wire.sent.len(), 2, "CONTROL: the asked JOIN left");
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
            fn write_join<R: MulticastStatsRecorder + ?Sized>(
                &mut self,
                link: &mut Wire,
                params: &MulticastParams,
                _: &R,
            ) {
                self.0.borrow_mut().push("join");
                link.send_to_group(&encode_join(
                    params,
                    &MulticastTxConduits::new(mask_from_res(params.seq_num_res)),
                ));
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
        assert_eq!(
            run(&mut dispatcher, &mut wire, true),
            Some(MulticastOutcome::Stopped)
        );
        assert_eq!(*log.borrow(), ["flush", "sent"]);
        assert!(
            wire.sent
                .last()
                .and_then(|close| close.first())
                .is_some_and(|header| header & 0x1f == crate::wire_const::T_MID_CLOSE),
            "the Close left before the holder was told"
        );
    }

    /// A stop's Close leaves through the holder, after what it held back and before it is told
    /// its sends are made, so a holder whose link's sends are not the step's sends it through its
    /// own path. The CONTROL is a holder of the provided form, whose Close leaves on the link.
    /// Turned red by a step that writes the Close onto the link itself (`GroupStep::step`).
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
            fn write_join<R: MulticastStatsRecorder + ?Sized>(
                &mut self,
                _: &mut Wire,
                _: &MulticastParams,
                _: &R,
            ) {
            }
            fn flush_before_close<R: MulticastStatsRecorder + ?Sized>(
                &mut self,
                _: &mut Wire,
                _: &R,
            ) {
                self.0.borrow_mut().push("flush");
            }
            fn write_close<R: MulticastStatsRecorder + ?Sized>(
                &mut self,
                _: &mut Wire,
                close: &[u8],
                _: &R,
            ) {
                assert!(close
                    .first()
                    .is_some_and(|header| header & 0x1f == crate::wire_const::T_MID_CLOSE));
                self.0.borrow_mut().push("close");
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

        let log = RefCell::new(Vec::new());
        let (outcome, wire) = stopped(&mut Keeps(&log));
        assert_eq!(outcome, Some(MulticastOutcome::Stopped));
        assert_eq!(*log.borrow(), ["flush", "close", "sent"]);
        assert!(wire.sent.is_empty(), "nothing written onto the link");

        let (outcome, wire) = stopped(&mut Beacon);
        assert_eq!(outcome, Some(MulticastOutcome::Stopped));
        assert_eq!(
            wire.sent.len(),
            1,
            "CONTROL: the provided form writes the Close"
        );
    }
}
