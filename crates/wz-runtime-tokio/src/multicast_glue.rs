// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Round C — multicast transport <-> multicast-link drive loop.
//!
//! The AP host loop that drives the engine-free
//! [`MulticastDispatcher`]
//! (the session-fsm §3.1 session-level FSM + the §3.2 per-peer table,
//! landed in wz-session-core) against a real UDP-multicast link. This is
//! the multicast sibling of [`crate::scouting_glue`]; the same engine-free
//! split applies — the dispatcher owns the protocol FSMs + the peer-table
//! arithmetic, and this loop owns the socket IO + the clock.
//!
//! ## What the loop owns (the §3.1 Running parallel concerns)
//!
//! §3.1 describes Running as three parallel regions. SCE has `<parallel>` (a
//! core construct of the pinned SCE's accepted subset, and the engine-free
//! Rust runtime carries the parallel procedures), but
//! `session_fsm_multicast.scxml` keeps Running a leaf and this host loop
//! realises the three regions (as the dispatcher's module docs record).
//! Moving them into the document is row 47 of slice S5 of
//! `docs/zenoh-logic-as-sce-kinds.md`. The JOIN wire functions themselves (encode / decode /
//! validate) are NOT here — R311kt hoisted them to
//! [`wz_session_core::multicast_join`] (pure, shared with the MCU
//! profile, the multicast sibling of `handshake_encode`); this loop owns
//! only the IO and the clock around them:
//! - **JoinEmit** — multicasts a periodic JOIN beacon every
//!   [`MulticastParams::join_interval_ms`]. JOIN is the handshake-free
//!   transport's self-advertisement (the multicast analogue of INIT+OPEN);
//!   there is no separate keepalive, so the periodic JOIN IS the liveness
//!   beacon.
//! - **RxDispatch** — classifies each inbound datagram by its transport MID
//!   and attributes it by the datagram SOURCE ADDRESS (carried on the
//!   [`RxFrame`](wz_session_core::link::RxFrame), populated by the multicast
//!   `UdpDriver`): JOIN -> validate (§3.2 rejection rules) +
//!   [`ingest_join`](MulticastDispatcher::ingest_join) (admit / refresh by
//!   addr, record zid, seed the RX SN baselines); Frame -> the A1b DATA
//!   plane (below); Fragment -> the R311kn reassembly arm
//!   (`reassembly`-gated:
//!   the group's fragment ingest SN-gates per peer, reassembles per (slot, channel)
//!   chain, and lends the completed message's records as the Frame arm lends
//!   a frame's; without the feature the MID is dropped — pico "Fragment
//!   dropped because fragmentation feature is deactivated"); KeepAlive ->
//!   [`refresh_by_src`](MulticastDispatcher::refresh_by_src); Close ->
//!   [`close_by_src`](MulticastDispatcher::close_by_src) (chains aborted
//!   first — pico's per-entry dbufs die with the peer entry).
//! - **PeerSweep** — evicts peers past their hold window via
//!   [`MulticastDispatcher::sweep`] (R311ks: each peer is held for the
//!   lease ITS JOIN advertised, capped by the local config bound —
//!   zenoh-pico `entry->_lease`, multicast/rx.c:393).
//!
//! ## A1b — the multicast DATA plane (§3.1 `Frame -> per-peer RxDispatch`)
//!
//! An inbound `T_MID_FRAME` from a live peer is decoded
//! (`parse_inbound`), admitted against that peer's per-channel SN gate
//! ([`admit_member_head`](MulticastDispatcher::admit_member_head) — the
//! §2.3 half-window rule, zenoh-pico `_z_multicast_handle_frame`), and its
//! NetworkMessage batch (`parse_frame_payload`) is fanned to the caller's
//! `on_event` observer callback as an
//! [`IterationEvent::Poll`]`(``DriverLoopOutcome::FramePayload``)` — the
//! SAME event shape the unicast
//! [`drive_session_until_terminal`](crate::session_glue::drive_session_until_terminal)
//! loop fans, so one
//! [`ApplicationLayerObserver`](wz_session_core::observer::ApplicationLayerObserver)
//! routes both transports' data into the subscriber / queryable / reply
//! registries (zenoh-pico parity: multicast frames reach the same
//! `_z_handle_network_message` the unicast transport calls). A frame from
//! an address that never JOINed is dropped (pico "Dropping _Z_FRAME from
//! unknown peer"); a malformed frame is dropped without touching the
//! session FSM (one bad peer must not tear down the group — unlike the
//! unicast loop's `FramingError`).
//!
//! ## RX attribution: by source address (zenoh-pico parity)
//!
//! Frame / KeepAlive / Close carry NO sender zid on the wire, so — exactly
//! like zenoh-pico (`_z_find_peer_entry(addr)`) — every inbound message is
//! attributed to a peer by its datagram source address. JOIN additionally
//! carries the announcer's zid, recorded as the peer's protocol identity.
//! The `RxFrame.src` field carries the address; a non-multicast link leaves
//! it `None` and such messages are ignored here.
//!
//! ## The link is the session machine's to open and release
//!
//! The loop does not take a bound socket. It takes a
//! [`MulticastLink`], which holds the
//! BIND, and the session machine decides when it runs: entering LinkOpening
//! (`open_multicast_link`) binds and opens the link, and the loop answers the
//! machine with `link.ready` or `link.lost`; entering Stopped
//! (`release_multicast_link`, on a stop or a lost link) closes it. A link that
//! cannot be bound therefore ends the session as
//! [`MulticastOutcome::LinkLost`]
//! before anything is sent. A host that needs the bound link before the loop
//! runs (a group face labels its counters and its member view by it) brings
//! the session up with
//! [`open_multicast_session`]
//! first.
//!
//! ## Stop
//!
//! Three ways out: the link is lost (`LinkEvent::Lost` ->
//! [`MulticastOutcome::LinkLost`]),
//! the test iteration budget is reached
//! ([`MulticastOutcome::IterationLimit`]),
//! or the caller asks for a graceful `multicast.stop` — the §3.1 Running ->
//! Stopped event —
//! ([`MulticastOutcome::Stopped`]).
//!
//! R311y772 built that third door. The FSM half already existed
//! (`MulticastDispatcher::stop`, which clears the peer table); what was
//! deferred was the signal, and this header carried the deferral as its own
//! residual. It is a `tokio::sync::watch::Receiver<bool>` handed to
//! [`drive_multicast_session_with_shutdown`] — the two older entry points
//! delegate with no signal and behave exactly as before. Dropping every sender
//! also stops the loop; see the `select!` arm for why that is the only
//! non-spinning reading of a closed channel.
//!
//! R311y782 gave that door a WIRE half. Stopping used to be silent — wz
//! decoded a peer's Close but never emitted one, so a departing wz member left
//! a stale entry in every peer's table until its lease expired. The stop arm
//! now multicasts
//! [`encode_multicast_close`](wz_session_core::handshake_encode::encode_multicast_close)
//! before driving the transition, which is where the reason byte and the
//! S-flag choice (and the zenoh/pico disagreement behind them) are recorded.
//! The link-loss door deliberately stays silent: there is no link left to
//! announce on.
//!
//! R2375 closed the MCU half this header carried as its last open clause. The
//! sync loop (`wz_session_lwip::multicast_drive::run_multicast_session_with_shutdown`)
//! takes a `FnMut() -> bool` — a predicate rather than a `watch::Receiver`,
//! because a busy-poll `no_std` loop has nothing to await on — and its stop arm
//! sends the SAME `encode_multicast_close` datagram this one does before driving
//! the transition. So a departing wz member announces itself on either profile,
//! and `wz-mcu-multicast-e2e` drives it on-target under QEMU.

use wz_session_core::driver_loop::IterationEvent;
// R311md — the declarer-side liveliness reply builders (build_*_reply) moved into
// the shared `wz_session_core::multicast_reply_sink::MulticastReplySink<Q>` SSOT
// along with the ResponseSink / DeclareReplySink construction, so this loop no
// longer names them (it contributes only the `TokioReplyBacking`). The Frame
// encoders + the egress splitter likewise live in the shared
// `wz_session_core::multicast_tx` SSOT (R311lx).
use wz_session_core::link::{LinkEvent, LostCause};
use wz_session_core::multicast_dispatch::MulticastLinkDuties;
/// Open-debt item 900 — the group session's own state, re-exported so a host
/// that reaches wz only through this crate (the demo's `--sessions` group
/// session is one) can build the dispatcher and the profile that
/// [`drive_multicast_session_with_shutdown`] takes.
pub use wz_session_core::multicast_dispatch::{
    FixedTable, GrowingTable, MulticastConfig, MulticastDispatcher, TableGrowth,
};
use wz_session_core::multicast_join::encode_join;
/// Open-debt item 900 — the group profile a member advertises; see the
/// re-export of [`MulticastDispatcher`] above for why it is public here.
pub use wz_session_core::multicast_params::{GroupJoinRule, MulticastParams};
// R311mh — the RX dispatch SSOTs: a reassembly build drives the reassembly-aware
// dispatch + sweep (the tail wiring lives in `multicast_rx`, not hand-mirrored
// here); a non-reassembly build calls the bare classify + acts on Close only.
#[cfg(not(feature = "reassembly"))]
use wz_session_core::multicast_rx::{dispatch_multicast_inbound_in, MulticastRxNext};
#[cfg(feature = "reassembly")]
use wz_session_core::multicast_rx::{
    dispatch_multicast_inbound_reassembling_in, sweep_multicast_reassembling,
};
// R2848 — where the loop and the RX dispatch report this transport's counts.
pub use wz_session_core::multicast_stats::MulticastStatsRecorder;
// R311lx — the owned message a group sends, as a link's owned send takes it, and the
// `multicast_put_literal` builder, re-exported for the loop's public TX API.
#[cfg(feature = "codec-push")]
pub use wz_session_core::multicast_tx::multicast_put_literal;
pub use wz_session_core::owned_send::OwnedSend;
#[cfg(test)]
use wz_session_core::sn::{self, MulticastTxConduits};

use crate::multicast_pipeline::MulticastTxPlane;
pub use crate::multicast_pipeline::{MulticastTxProducer, MulticastTxRefused, MulticastTxTap};

use wz_runtime_core::TimeSource;

// R2370 — gated to match its two uses. Both the egress and ingress pumps sit
// behind `all(transport-multicast, transport-link-udp)`, and this import did
// not, so a feature set that keeps the module but drops those pumps left it
// unused and `-D warnings` made that an error. Pre-push gate 6 could not see
// it: it checks the CHANGED crates, and `wz-runtime-tokio` passes when built
// directly -- the combination only arises when `wz-runtime-tokio-multicast-
// tests` pulls this crate with its own reduced feature set, which is a crate
// R2366's push never changed. Hosted C1cf (the whole-workspace sweep) and C1s
// found it, as one defect reported by two lanes.
#[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
use crate::runtime_pool::WzRuntime;
use crate::LinkDriver;

/// R311md — the AP loop's `MulticastReplyEnqueue` backing for the shared
/// observer-drain reply sink. The shared
/// [`MulticastReplySink<Q>`](wz_session_core::multicast_reply_sink::MulticastReplySink)
/// constructs each owned reply ([`OwnedSend`]) and calls this backing's `enqueue`, which
/// R2937 pushes through the group's [`MulticastTxProducer`], on the caller's
/// thread — the multicast mirror of the unicast `SessionLinkActions`. `Clone`
/// so the `on_event` closure can hold one. Fire-and-forget: a reply that finds
/// no room, or no link, is dropped exactly as a dead link would drop it.
#[derive(Clone)]
pub struct TokioReplyBacking {
    producer: MulticastTxProducer,
    /// How many replies could not be built for their own bytes, shared by every clone
    /// ([`Self::unwritable_replies`]).
    unwritable: std::sync::Arc<std::sync::atomic::AtomicU32>,
    /// The group's §5.16 egress verdict, asked of each answer before it is pushed
    /// ([`Self::gated`]). `None` for a backing no session's policy can govern.
    #[cfg(feature = "access-acl-multicast")]
    gate: Option<GroupReplyGate>,
}

/// The §5.16 egress verdict a group session hands its reply backing: `true` admits the message.
///
/// Every other message a group session sends is judged by the session's own send, before it is
/// pushed; an answer (a query's `Response`, or the `Declare` that answers a member's Interest)
/// is staged by the observer and drained through the reply sink, which holds no session, so the
/// backing is where it is judged. It reads the session's live chain and link, so a policy set
/// later governs without the backing being built again.
#[cfg(feature = "access-acl-multicast")]
pub(crate) type GroupReplyGate =
    std::sync::Arc<dyn Fn(&wz_session_core::network_message::NetworkMessage) -> bool + Send + Sync>;

impl TokioReplyBacking {
    /// A reply backing that pushes through `producer`.
    pub fn new(producer: MulticastTxProducer) -> Self {
        Self {
            producer,
            unwritable: std::sync::Arc::default(),
            #[cfg(feature = "access-acl-multicast")]
            gate: None,
        }
    }

    /// A reply backing that asks `gate` of every answer before it pushes it through `producer`,
    /// as a unicast session's bundle asks its reply gate (`SessionLinkActions::answer_refused`).
    /// Built where the session has either kind of answer to send (`Session::new_multicast`).
    #[cfg(all(
        feature = "access-acl-multicast",
        feature = "codec-push",
        any(
            feature = "liveliness-token",
            feature = "declare-subscriber",
            all(feature = "query-queryable", feature = "codec-response-final")
        )
    ))]
    pub(crate) fn gated(producer: MulticastTxProducer, gate: GroupReplyGate) -> Self {
        Self {
            producer,
            unwritable: std::sync::Arc::default(),
            gate: Some(gate),
        }
    }

    /// Whether the gate admits `send`. Only an answer is asked (`NetworkMessage::is_reply`): every
    /// other message a group session sends is judged by the session's own send. Of the answers, a
    /// withdrawal by id is not asked, as the unicast session's is not: it carries no key for an
    /// egress rule to judge, and an egress rule refuses a governed message with no key, so asking
    /// would keep a peer holding a declaration the session has let go; nor is the final of a
    /// query's replies, which no rule governs. A `DeclareFinal` is asked and admitted, since no
    /// rule governs it: it ends the member's Interest.
    #[cfg(feature = "access-acl-multicast")]
    fn admitted(&self, send: &mut OwnedSend) -> bool {
        use wz_session_core::network_message::NetworkMessage;
        let Some(gate) = &self.gate else {
            return true;
        };
        // The gate reads a message held whole: a reply queued as the bytes its writer wrote is read
        // back first, and sent as that message. Bytes that do not read back are no message the
        // gate could admit.
        let Ok(message) = send.message_mut() else {
            return false;
        };
        let message = &*message;
        if !message.is_reply() {
            return true;
        }
        #[cfg(feature = "codec-response-final")]
        if let NetworkMessage::ResponseFinal(_) = message {
            return true;
        }
        #[cfg(feature = "codec-declare")]
        if let NetworkMessage::Declare(declare) = message {
            use wz_codecs::declare::DeclareOwnedVariant as Body;
            if matches!(
                declare.body,
                Body::CodecZenohUndeclKexpr(_)
                    | Body::CodecZenohUndeclSubscriber(_)
                    | Body::CodecZenohUndeclQueryable(_)
                    | Body::CodecZenohUndeclToken(_)
            ) {
                return true;
            }
        }
        gate(message)
    }
}

impl TokioReplyBacking {
    /// How many replies this backing and its clones could not build for their own bytes, each
    /// answered by the Err in its place where that Err could be.
    pub fn unwritable_replies(&self) -> u32 {
        self.unwritable.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Push `send` through the producer, once the gate admits it.
    fn send(&self, send: OwnedSend) {
        #[cfg(feature = "access-acl-multicast")]
        let mut send = send;
        #[cfg(feature = "access-acl-multicast")]
        if !self.admitted(&mut send) {
            return;
        }
        let _ = self.producer.push(send);
    }
}

impl wz_session_core::multicast_reply_sink::MulticastReplyEnqueue for TokioReplyBacking {
    fn enqueue(&self, send: OwnedSend) {
        self.send(send);
    }

    // The producer carries sends its pipeline frames later: a reply lent for the call is pushed as
    // the send its writer wrote, and one the wire cannot carry is not pushed, and is the sink's to
    // answer.
    #[inline(always)]
    fn enqueue_reply(
        &self,
        reply: wz_session_core::multicast_reply_sink::MulticastReply<'_>,
    ) -> wz_session_core::multicast_reply_sink::Enqueued {
        use wz_session_core::multicast_reply_sink::Enqueued;
        match reply.written() {
            Some(send) => {
                self.send(send);
                Enqueued::Taken
            }
            None => Enqueued::Unwritable,
        }
    }

    fn count_unwritable_reply(&self) {
        self.unwritable
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// R311lq/R311lr/R311md — the AP multicast observer-drain reply sink: the shared
/// [`MulticastReplySink<Q>`](wz_session_core::multicast_reply_sink::MulticastReplySink)
/// over the AP [`TokioReplyBacking`]. The application's `on_event` closure hands it
/// to its observer's dispatch, which writes each queryable `Response` into it as the
/// queryable makes it and the terminating `ResponseFinal` after them
/// (`dispatch_event_replying`), and the answers to a member's Interests (a held
/// token's `Declare(DeclToken)` plus terminating `DeclFinal`) — and each
/// constructed owned reply rides the outbound channel
/// [`drive_multicast_session`] frames + multicasts.
///
/// R311md folded the per-variant `ResponseSink` / `DeclareReplySink` construction
/// into the shared sink (one home for the AP + MCU loops; it was a duplicated
/// impl before). The R311lq segregation — exactly the two drained concerns, NOT
/// `LivelinessGetPrune` (connectionless multicast has no reconnect cache) — now
/// lives in the shared sink.
pub type MulticastReplySink =
    wz_session_core::multicast_reply_sink::MulticastReplySink<TokioReplyBacking>;

// R311lt — `MulticastOutcome` moved to the shared SSOT
// `wz_session_core::multicast_params` (consumed by both the AP and MCU
// multicast loops); re-exported so existing `multicast_glue::MulticastOutcome`
// import paths still resolve.
pub use wz_session_core::multicast_params::MulticastOutcome;

// R311lt — `MulticastDriveConfig` moved to the shared SSOT
// `wz_session_core::multicast_params` (consumed by both this AP loop and the
// MCU `wz_session_lwip::multicast_drive::run_multicast_session`); re-exported
// here so existing `multicast_glue::MulticastDriveConfig` import paths still
// resolve.
pub use wz_session_core::multicast_params::MulticastDriveConfig;

/// R2848 (`transport-stats`) — the counts of ONE multicast transport, as a
/// handle the drive loop records into and the node's registry reads from.
///
/// The partition itself is [`MulticastMetrics`](wz_session_core::stats_registry::MulticastMetrics),
/// whose attribution R2847 proved against the pin's own registry; this is the
/// shared place it lives while a group face runs. A mutex rather than
/// per-counter atomics because one received network message touches two
/// partitions (the sender's count and the group's payload), and a reader
/// between the two would see half a message.
///
/// The group's own partition has one home at a time. While a link of the group
/// runs, the link's transmit state holds it, lent at the link's making
/// ([`MulticastTxProducer::count_into`]): the walk counts there each frame it
/// hands the link, at the hand-over, as it counts a unicast session's, and the
/// push each message it sends or drops; what the loop receives is counted there
/// through this handle. The last holder of the link hands it back, and the next
/// link of the transport goes on from it.
///
/// A peer that leaves hands its partition back with its link closed; it is
/// kept here, in departure order, for the registry to mark disconnected
/// ([`Self::take_departed`]), since upstream keeps a departed peer's counts
/// until its registry collects them.
#[cfg(feature = "transport-stats")]
#[derive(Clone, Debug)]
pub struct MulticastTransportStats {
    inner: std::sync::Arc<MulticastTransportCounts>,
}

#[cfg(feature = "transport-stats")]
#[derive(Debug)]
struct MulticastTransportCounts {
    state: std::sync::Mutex<MulticastTransportStatsInner>,
    /// Told each time a link hands the group's partition back.
    returned: std::sync::Condvar,
}

#[cfg(feature = "transport-stats")]
#[derive(Debug)]
struct MulticastTransportStatsInner {
    metrics: wz_session_core::stats_registry::MulticastMetrics,
    departed: Vec<(
        Vec<u8>,
        wz_session_core::stats_registry::MulticastPeerMetrics,
    )>,
    /// The link whose transmit state holds the group's partition, while one does.
    lent: Option<std::sync::Weak<crate::multicast_pipeline::Link>>,
}

#[cfg(feature = "transport-stats")]
impl MulticastTransportStats {
    /// The counts of a transport on the group `group`, received through the
    /// local endpoint `src` — both as locators, the labels upstream gives the
    /// transport and its one link.
    pub fn new(src: &str, group: &str) -> Self {
        MulticastTransportStats {
            inner: std::sync::Arc::new(MulticastTransportCounts {
                state: std::sync::Mutex::new(MulticastTransportStatsInner {
                    metrics: wz_session_core::stats_registry::MulticastMetrics::new(src, group),
                    departed: Vec::new(),
                    lent: None,
                }),
                returned: std::sync::Condvar::new(),
            }),
        }
    }

    /// R2852 — the counts of the transport a group face runs on `link`,
    /// labelled as upstream labels its multicast transport and link: the
    /// transport by the link's destination, the group
    /// (`io/zenoh-transport/src/multicast/transport.rs` @ `.multicast_transport_stats(config.link.link.get_dst().to_string());`),
    /// and the link by its source, the address its datagrams leave from
    /// ([`MulticastLinkDriver::group_locators`]).
    ///
    /// Refuses a driver with no group to send to: it is not a multicast link.
    pub fn for_link<D: MulticastLinkDriver>(link: &D) -> std::io::Result<Self> {
        let (src, group) = link.group_locators()?;
        Ok(Self::new(&src, &group))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MulticastTransportStatsInner> {
        // A poisoned lock means a panic mid-record; the counts are still the
        // best this transport has, so they are kept rather than lost.
        self.inner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Wait on `state` until a link hands the group's partition back.
    fn wait_returned<'a>(
        &self,
        state: std::sync::MutexGuard<'a, MulticastTransportStatsInner>,
    ) -> std::sync::MutexGuard<'a, MulticastTransportStatsInner> {
        self.inner
            .returned
            .wait(state)
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What does not touch the group's own partition: the peers and the departed.
    fn with<T>(&self, f: impl FnOnce(&mut MulticastTransportStatsInner) -> T) -> T {
        f(&mut self.lock())
    }

    /// `f` with the record and the link whose transmit state holds the group's partition, or
    /// `None` while the record holds it. A link that has let go and is handing the partition
    /// back is waited for, so its counts are read whole.
    fn with_group<T>(
        &self,
        f: impl FnOnce(&mut MulticastTransportStatsInner, Option<&crate::multicast_pipeline::Link>) -> T,
    ) -> T {
        let mut state = self.lock();
        loop {
            let lent = state.lent.as_ref().map(std::sync::Weak::upgrade);
            let link = match lent {
                None => None,
                Some(Some(link)) => Some(link),
                Some(None) => {
                    state = self.wait_returned(state);
                    continue;
                }
            };
            let out = f(&mut state, link.as_deref());
            // The lock goes first: the link may be held by nothing else now, and its drop hands
            // the partition back under this lock.
            drop(state);
            drop(link);
            return out;
        }
    }

    /// Count into the group's own cells, wherever its partition is.
    fn on_group<T>(
        &self,
        count: impl FnOnce(&mut wz_session_core::stats_registry::GroupCells<'_>) -> T,
    ) -> T {
        self.with_group(|state, link| group_cells(state, link, count))
    }

    /// Lend the group's partition to the link `make` makes of it and its group link's cells:
    /// the link's transmit state counts there until the link's last holder hands it back
    /// ([`Self::returned`]). A link still handing it back is waited for first, so the
    /// partition is never in two places.
    pub(crate) fn lend(
        &self,
        make: impl FnOnce(
            wz_session_core::stats_registry::TransportMetrics,
            wz_session_core::stats_registry::LinkSlot,
        ) -> std::sync::Arc<crate::multicast_pipeline::Link>,
    ) -> std::sync::Arc<crate::multicast_pipeline::Link> {
        let mut state = self.lock();
        while state.lent.is_some() {
            state = self.wait_returned(state);
        }
        let slot = state.metrics.slot();
        let link = make(state.metrics.lend_transport(), slot);
        state.lent = Some(std::sync::Arc::downgrade(&link));
        link
    }

    /// The group's partition, handed back by the last holder of the link it was lent to.
    pub(crate) fn returned(&self, transport: wz_session_core::stats_registry::TransportMetrics) {
        let mut state = self.lock();
        state.metrics.return_transport(transport);
        state.lent = None;
        drop(state);
        self.inner.returned.notify_all();
    }

    /// A copy of the transport's counts as of now: the group's partition,
    /// wherever it is held, and the peers on the group.
    pub fn metrics(&self) -> wz_session_core::stats_registry::MulticastMetrics {
        self.with_group(|state, link| {
            let mut copy = state.metrics.clone();
            if let Some(link) = link {
                copy.return_transport(link.partition(|partition| partition.clone()));
            }
            copy
        })
    }

    /// The partitions of the peers that left since the last call, by zid, in
    /// the order they left.
    pub fn take_departed(
        &self,
    ) -> Vec<(
        Vec<u8>,
        wz_session_core::stats_registry::MulticastPeerMetrics,
    )> {
        self.with(|inner| std::mem::take(&mut inner.departed))
    }
}

/// The group's own cells, counted by `count`: in the partition `link`'s transmit state holds,
/// or in the record's while no link holds it.
#[cfg(feature = "transport-stats")]
fn group_cells<T>(
    state: &mut MulticastTransportStatsInner,
    link: Option<&crate::multicast_pipeline::Link>,
    count: impl FnOnce(&mut wz_session_core::stats_registry::GroupCells<'_>) -> T,
) -> T {
    match link {
        Some(link) => {
            let slot = state.metrics.slot();
            link.partition(|partition| {
                count(&mut wz_session_core::stats_registry::GroupCells::new(
                    partition, slot,
                ))
            })
        }
        None => count(&mut state.metrics.cells()),
    }
}

/// What a group's loop receives and who comes and goes. What the group sends is not reported here:
/// the link's transmit state counts it where it is handed over, into the partition this transport
/// lent it.
#[cfg(feature = "transport-stats")]
impl MulticastStatsRecorder for MulticastTransportStats {
    fn datagram_received(&self, bytes: usize) {
        self.on_group(|cells| cells.received_bytes(bytes as u64));
    }

    fn transport_message_received(&self) {
        self.on_group(|cells| cells.received_transport_messages(1));
    }

    /// Classified as the unicast receive seam classifies: by the message's own
    /// band, with no alias table — a peer's ids name ITS space, and the
    /// dispatch has already resolved the ones it declared on the group.
    fn network_message_received(
        &self,
        zid: &[u8],
        msg: &wz_session_core::network_message::NetworkMessage,
    ) {
        let class = wz_session_core::network_message::stats_class(msg, |_| None);
        let priority = wz_session_core::network_message::network_message_priority(msg);
        self.network_record_received(zid, priority, &class);
    }

    /// A record the group's walk lent, classified off the record by the rules the owned message
    /// above is classified by: counted on its sender, its payload observed on the group.
    fn network_record_received(
        &self,
        zid: &[u8],
        priority: wz_session_core::qos::Priority,
        class: &wz_session_core::stats::NetworkStatsClass,
    ) {
        self.with_group(|state, link| {
            if state.metrics.received_from_peer(zid, priority, class) {
                group_cells(state, link, |cells| cells.received_payload(priority, class));
            }
        });
    }

    /// A member that arrived opens its partition, under the role its JOIN stated.
    fn peer_arrived(
        &self,
        arrived: &wz_session_core::multicast_peer_arrived::MulticastPeerArrived,
    ) {
        self.with(|inner| {
            inner
                .metrics
                .peer_joined(arrived.peer.as_slice(), arrived.whatami)
        });
    }

    fn peer_lost(&self, lost: &wz_session_core::multicast_peer_lost::MulticastPeerLost) {
        let zid = lost.peer.as_slice();
        self.with(|inner| {
            if let Some(peer) = inner.metrics.peer_left(zid) {
                inner.departed.push((zid.to_vec(), peer));
            }
        });
    }
}

/// R2929 — a multicast link whose send half can leave it for a transmit task.
///
/// Upstream's multicast link reads on its RX task and writes from a TX task of
/// its own, which drains the link's transmission pipeline
/// (`io/zenoh-transport/src/multicast/link.rs` @ `let handle = zenoh_runtime::ZRuntime::TX.spawn(async move {`).
/// The drive loop takes the same shape: it keeps the link for receiving, and
/// a transmit task writes what the loop queues through this send half. One
/// task doing both would make a message queued FROM the loop — a reply its own
/// receive produced — wait for room only that same task can free.
pub trait MulticastLinkDriver: LinkDriver {
    /// The send half.
    type Sender: MulticastDatagramSender;

    /// This link's send half: the address its datagrams leave from and the
    /// group they go to. An error means the link cannot send, and every
    /// datagram queued on it is lost, as a failed send always was.
    fn datagram_sender(&self) -> std::io::Result<Self::Sender>;

    /// R2859 — this link as upstream labels a multicast link, `(src, group)`:
    /// the address this node's datagrams leave from, and the group they go to
    /// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `fn get_src(&self) -> &Locator {`
    /// and `fn get_dst`). The one labelling both the stats registry and the
    /// member view use, so the two name a group the same way.
    ///
    /// Required rather than defaulted (open-debt item 913): a group face opens
    /// its member view only for a link that names itself, and a query on the
    /// group counts its remote finals from that view, so a link that could
    /// answer with an error by default would end every one of its queries at
    /// once. An error is a link with no group to send to, which is not a
    /// multicast link.
    fn group_locators(&self) -> std::io::Result<(String, String)>;

    /// The most a datagram this link sends may hold. The transmit side frames to the lesser of it
    /// and the group's batch,
    /// and fragments past it, while the JOIN goes on advertising the group's batch, as
    /// zenoh-pico sizes its multicast write buffer by `min(link MTU, Z_BATCH_MULTICAST_SIZE)`
    /// (`vendor/zenoh-pico/src/transport/multicast/transport.c` @
    /// `uint16_t mtu = (zl->_mtu < Z_BATCH_MULTICAST_SIZE) ? zl->_mtu : Z_BATCH_MULTICAST_SIZE;`)
    /// and advertises the batch alone. The provided answer is a UDP link's, the unicast ones'.
    fn frame_budget(&self) -> u16 {
        wz_session_core::link::UDP_LINK_MTU as u16
    }

    /// A way for a producer to write one datagram to the group from its own thread, without
    /// waiting and without the transmit task ([`InlineWrite`](crate::writer_queue::InlineWrite),
    /// answering `true` to `datagrams`), or `None` for a link that writes only from its
    /// transmit task. The transmit side wraps it so that a datagram written through it is noted
    /// as the transmit task notes each one it writes. The default is a link with none: every
    /// datagram is the transmit task's, as it always was.
    fn inline_sender(&self) -> Option<std::sync::Arc<dyn crate::writer_queue::InlineWrite>> {
        None
    }
}

/// R2929 — the send half of a [`MulticastLinkDriver`], owned by the transmit
/// task.
pub trait MulticastDatagramSender: Send + Sync + 'static {
    /// Write one datagram to the group.
    fn send(
        &self,
        datagram: &[u8],
    ) -> impl core::future::Future<Output = std::io::Result<()>> + Send;
}

#[cfg(feature = "transport-link-udp")]
impl MulticastLinkDriver for crate::UdpDriver {
    type Sender = crate::UdpGroupSender;

    fn datagram_sender(&self) -> std::io::Result<crate::UdpGroupSender> {
        self.group_sender()
    }

    fn group_locators(&self) -> std::io::Result<(String, String)> {
        let group = self.peer_addr().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotConnected, "no group to send to")
        })?;
        let src = self.source_addr()?;
        Ok((format!("udp/{src}"), format!("udp/{group}")))
    }

    // A duplicate of the socket the group's datagrams leave from, addressed to the group, as
    // the send half the transmit task writes through is.
    #[cfg(unix)]
    fn inline_sender(&self) -> Option<std::sync::Arc<dyn crate::writer_queue::InlineWrite>> {
        self.group_inline_socket()
    }
}

#[cfg(feature = "transport-link-udp")]
impl MulticastDatagramSender for crate::UdpGroupSender {
    fn send(
        &self,
        datagram: &[u8],
    ) -> impl core::future::Future<Output = std::io::Result<()>> + Send {
        crate::UdpGroupSender::send(self, datagram)
    }
}

/// The group link one multicast session runs over, and the bind that makes it.
///
/// The session machine opens and releases it: entering LinkOpening
/// (`open_multicast_link`) calls `bind` and opens what it returns
/// ([`LinkDriver::open`]); entering Stopped (`release_multicast_link`, on a
/// stop or a lost link) closes it ([`LinkDriver::close`]) and lets it go.
/// Between the two it is the link the drive loop reads and the transmit task
/// writes. A link released and opened again binds again, which is what a
/// re-join is.
///
/// `bind` returns the link bound and joined to the group: for UDP,
/// [`UdpDriver::bind_multicast_link`](crate::UdpDriver::bind_multicast_link) or
/// one of its siblings. The transmit task holds its own handle on the socket
/// datagrams leave from, so a departing Close queued before the release still
/// leaves after it.
pub struct MulticastLink<D, B> {
    bind: B,
    open: Option<D>,
}

impl<D, B, Fut> MulticastLink<D, B>
where
    D: MulticastLinkDriver,
    B: FnMut() -> Fut,
    Fut: core::future::Future<Output = std::io::Result<D>>,
{
    /// A link no session has opened yet, bound by `bind` when one does.
    pub fn new(bind: B) -> Self {
        Self { bind, open: None }
    }

    /// The open link: `None` before a session opened it and after a session
    /// released it.
    pub fn driver(&self) -> Option<&D> {
        self.open.as_ref()
    }

    /// `open_multicast_link`: bind, then open what the bind returned.
    async fn open(&mut self) -> std::io::Result<()> {
        let mut driver = (self.bind)().await?;
        driver.open().await?;
        self.open = Some(driver);
        Ok(())
    }

    /// `release_multicast_link`: close the open link and let it go.
    async fn release(&mut self) {
        if let Some(mut driver) = self.open.take() {
            // The link is let go whether or not the close reports an error:
            // there is nothing a session being released could do about one.
            let _ = driver.close().await;
        }
    }

    /// The next event of the open link. A link that is not open reads as a
    /// closed one, as a UDP link whose socket is gone does.
    async fn poll_event(&mut self) -> LinkEvent {
        match self.open.as_mut() {
            Some(driver) => driver.poll_event().await,
            None => LinkEvent::Lost {
                cause: LostCause::PeerClosed,
            },
        }
    }
}

/// Perform the link duties one lifecycle call of `dispatcher` returned: a
/// release closes `link`, and an open binds and opens it and answers the
/// machine with `link.ready` or `link.lost`, whose own duties are performed in
/// turn. An open's failure is returned after the machine has heard
/// `link.lost`.
async fn perform_link_duties<D, B, Fut, Grow: TableGrowth, const MAX_PEERS: usize>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow>,
    link: &mut MulticastLink<D, B>,
    mut duties: MulticastLinkDuties,
) -> std::io::Result<()>
where
    D: MulticastLinkDriver,
    B: FnMut() -> Fut,
    Fut: core::future::Future<Output = std::io::Result<D>>,
{
    let mut failure = None;
    loop {
        if duties.release() {
            link.release().await;
        }
        if !duties.open() {
            return match failure {
                Some(e) => Err(e),
                None => Ok(()),
            };
        }
        duties = match link.open().await {
            Ok(()) => dispatcher.notify_link_ready(),
            Err(e) => {
                failure = Some(e);
                dispatcher.notify_link_lost()
            }
        };
    }
}

/// Bring `dispatcher`'s session up over `link` without running it: drive
/// `multicast.create`, whose `open_multicast_link` binds and opens the link,
/// and tell the machine whether it came up. Returns the open link.
///
/// What a host calls when it needs the bound link before the session runs: a
/// group face labels its counters and its member view by it. The drive loops
/// then run the session they find Running over the link they find open. A
/// session already brought up asks for nothing, and the link it holds is
/// returned as it is.
///
/// # Errors
///
/// The bind's or the open's error, after the machine has heard `link.lost`
/// (the session is then Stopped and admits nothing); `NotConnected` when the
/// session asked for no link and `link` holds none; `InvalidInput`, naming
/// `transport/multicast/max_sessions`, when the dispatcher's config states a cap
/// on the members that its table does not grow to hold
/// ([`MulticastDispatcher::stated_cap_fits`]), before anything is bound and with
/// the session left Idle.
pub async fn open_multicast_session<'l, D, B, Fut, Grow: TableGrowth, const MAX_PEERS: usize>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow>,
    link: &'l mut MulticastLink<D, B>,
) -> std::io::Result<&'l D>
where
    D: MulticastLinkDriver,
    B: FnMut() -> Fut,
    Fut: core::future::Future<Output = std::io::Result<D>>,
{
    dispatcher
        .stated_cap_fits()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e.to_string()))?;
    let created = dispatcher.create();
    perform_link_duties(dispatcher, link, created).await?;
    link.driver().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotConnected,
            "the session holds no open group link",
        )
    })
}

/// Drive a multicast session: bring the link up, then own the §3.1 Running
/// concerns (periodic JOIN emit, RX classify -> dispatch + the A1b data
/// plane, lease sweep) until the link is lost or `cfg.max_iters` is reached.
///
/// `link` is the session's [`MulticastLink`]: an Idle session's
/// `multicast.create` binds and opens it, and a bind that fails ends the
/// session as [`MulticastOutcome::LinkLost`] with nothing sent. A session
/// already Running is driven over the link it holds open.
///
/// `cfg` ([`MulticastDriveConfig`]) bundles the loop's static configuration
/// — the protocol `params`, the scheduler `tick_ms` cadence, and the
/// test-only `max_iters` budget — separated from the runtime handles below.
/// `max_iters` bounds the select loop for tests; production passes `None`.
/// `tick_ms` is the scheduler cadence (the JOIN interval + lease are
/// spec-sourced from `params` / the dispatcher config, not duplicated
/// here). The loop owns the monotonic clock (the engine-free FSMs bind
/// `NoOpHal` and arm no timer — same split as [`crate::scouting_glue`]).
///
/// `on_event` is the per-iteration observer callback (the multicast mirror
/// of `drive_session_until_terminal`'s): each SN-admitted data Frame fans
/// one [`IterationEvent::Poll`]`(``DriverLoopOutcome::FramePayload``)`
/// carrying the decoded NetworkMessage batch. Wire it to
/// `ApplicationLayerObserver::dispatch` (exactly as the unicast loop does)
/// to route multicast pub/sub data into the registered subscriber /
/// queryable registries.
///
/// `producer` is the A1c TX seam (R2937): while the loop runs, the link's
/// pipeline is attached to it, and every clone of it pushes onto that pipeline
/// on its own thread — a message is framed with an SN minted on its conduit,
/// multicast to the group, and a frame past the group batch budget leaves as a
/// `T_MID_FRAGMENT` chain (R311ko). A publish-free caller passes a producer
/// nobody else holds.
pub async fn drive_multicast_session<D, B, Fut, T, F, Grow: TableGrowth, const MAX_PEERS: usize>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow>,
    cfg: MulticastDriveConfig<'_>,
    link: &mut MulticastLink<D, B>,
    clock: &T,
    on_event: F,
    producer: &MulticastTxProducer,
) -> MulticastOutcome
where
    D: MulticastLinkDriver,
    B: FnMut() -> Fut,
    Fut: core::future::Future<Output = std::io::Result<D>>,
    T: TimeSource,
    F: FnMut(IterationEvent<'_, '_>),
{
    // §5.21 router-multicast-faces (I3b) — the base drive with NO membership
    // relay (the common case: egress-only loops, peer loops, every test). Only
    // the router INGRESS host needs the on-group router set, via
    // [`drive_multicast_session_with_membership`].
    drive_multicast_session_with_membership(
        dispatcher,
        cfg,
        link,
        clock,
        on_event,
        producer,
        |_members: &[Vec<u8>]| {},
        |_subs: &[String]| {},
        None,
        &(),
        None,
    )
    .await
}

/// R311y772 — [`drive_multicast_session`] plus the GRACEFUL STOP signal: the
/// §3.1 `multicast.stop` event (Running -> Stopped), which the loop had no way
/// to receive until this round.
///
/// Any change on `shutdown` stops the loop — the value is not read, only the
/// change. `watch` rather than `oneshot` for two reasons: one sender can stop
/// SEVERAL group loops (a host driving more than one multicast face shares the
/// handle), and `changed()` takes `&mut self` on a receiver the caller keeps,
/// so a stopped loop can be restarted against the same channel without
/// rebuilding it.
///
/// DROPPING EVERY SENDER ALSO STOPS THE LOOP. That is not a fallback but the
/// only non-spinning reading: `changed()` errors immediately and forever once
/// the last sender is gone, so a loop that ignored the error would busy-wait.
/// It also makes the sender an RAII stop handle, which is what a caller who
/// dropped it meant.
///
/// On stop the dispatcher's `stop()` runs before the return, so the peer table
/// is cleared and the link closed exactly as on the link-loss path — a
/// `Stopped` outcome never leaves peers or an open link behind.
pub async fn drive_multicast_session_with_shutdown<
    D,
    B,
    Fut,
    T,
    F,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow>,
    cfg: MulticastDriveConfig<'_>,
    link: &mut MulticastLink<D, B>,
    clock: &T,
    on_event: F,
    producer: &MulticastTxProducer,
    shutdown: &mut tokio::sync::watch::Receiver<bool>,
) -> MulticastOutcome
where
    D: MulticastLinkDriver,
    B: FnMut() -> Fut,
    Fut: core::future::Future<Output = std::io::Result<D>>,
    T: TimeSource,
    F: FnMut(IterationEvent<'_, '_>),
{
    drive_multicast_session_inner(
        dispatcher,
        cfg,
        link,
        clock,
        on_event,
        producer,
        |_members: &[Vec<u8>]| {},
        |_subs: &[String]| {},
        Some(shutdown),
        &(),
        None,
    )
    .await
}

/// R2333 (open-debt item 15, `transport-multicast`) — the RAII stop handle a
/// long-lived host holds for ONE multicast group face.
///
/// The library grew its graceful stop at R311y772 and its WIRE half (the
/// departing `Close` multicast to the group) at R311y782, but every shipped
/// host still drove the no-signal entry point, so an in-tree router could not
/// stop its group face short of link loss or process exit — the residual this
/// type closes. A router that exits without announcing leaves a stale entry in
/// every group member's peer table until the lease expires.
///
/// Two ways to use it, and the difference is whether the departure is
/// OBSERVABLE:
///
/// * [`stop`](Self::stop) signals and AWAITS the loop, so the group `Close` is
///   provably on the wire before the caller proceeds. This is what a graceful
///   host teardown wants.
/// * Dropping the handle signals and does NOT wait. That is the documented
///   `watch`-sender RAII contract of
///   [`drive_multicast_session_with_shutdown`] — the loop still stops, but a
///   process exiting immediately afterwards may outrun the announcement.
///
/// The `JoinHandle` rides along rather than being detached because "the face
/// stopped" and "the face announced that it stopped" are different claims, and
/// only awaiting the task can witness the second.
#[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
pub struct McastFaceStop {
    /// Held, never read: dropping it closes the channel, which the drive loop
    /// reads as a stop (see [`drive_multicast_session_with_shutdown`] for why a
    /// closed channel cannot be ignored without busy-waiting).
    signal: tokio::sync::watch::Sender<bool>,
    /// `None` once [`stop`](Self::stop) has taken it.
    task: tokio::task::JoinHandle<Option<MulticastOutcome>>,
}

#[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
impl McastFaceStop {
    /// Ask the group face to stop, and wait for it to finish announcing.
    ///
    /// Returns what the drive loop returned: `Some(`[`MulticastOutcome::Stopped`]`)`
    /// on the graceful path, `Some(`[`MulticastOutcome::LinkLost`]`)` if the link
    /// had already gone, and `None` when the face never ran at all because its
    /// bind failed (the helpers log that and exit the task; a host must not
    /// mistake it for a graceful departure).
    ///
    /// A task that panicked reports `None` too — the join error is logged here
    /// rather than propagated, because a teardown path that returned `Err` for a
    /// face it was already abandoning would give the host nothing to do with it.
    pub async fn stop(self) -> Option<MulticastOutcome> {
        // Ignoring the send error is deliberate: it means the loop is already
        // gone (link loss, or a bind that failed), and the await below is what
        // establishes that rather than this line.
        let _ = self.signal.send(true);
        match self.task.await {
            Ok(outcome) => outcome,
            Err(e) => {
                log::error!("multicast group face task did not join cleanly: {e}");
                None
            }
        }
    }
}

/// The membership-aware variant of [`drive_multicast_session`]: the identical
/// drive loop, plus — after each iteration — a snapshot-diff of the dispatcher's
/// on-group ROUTER member set. On a real change it calls `on_members`; the router
/// group face (`spawn_router_mcast_group`) uses this to relay the
/// Designated-Router election candidate set to its `RouterForwarder`. Without
/// `multicast-declarations` the membership accessor does not exist, so the
/// snapshot block is elided and `on_members` is never called (the base
/// [`drive_multicast_session`] passes a no-op closure).
///
/// Convergence note (I3b loop-safety): the relayed set is this node's CURRENT
/// view of the group's routers. In the brief window after a router JOINs/leaves
/// (bounded by the JOIN interval / lease) two on-group routers can transiently
/// disagree on the member set and thus on the elected DR — a bounded,
/// self-healing double-bridge, the SAME convergence exposure zenoh's own
/// `shared_nodes` master election carries (recomputed at every topology event).
/// Startup damping (promote-slow / demote-fast) is a named follow-up.
#[allow(clippy::too_many_arguments)]
pub async fn drive_multicast_session_with_membership<
    D,
    B,
    Fut,
    T,
    F,
    G,
    H,
    R,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow>,
    cfg: MulticastDriveConfig<'_>,
    link: &mut MulticastLink<D, B>,
    clock: &T,
    on_event: F,
    producer: &MulticastTxProducer,
    on_members: G,
    on_group_subs: H,
    shutdown: Option<&mut tokio::sync::watch::Receiver<bool>>,
    stats: &R,
    membership: Option<&McastGroupMembership>,
) -> MulticastOutcome
where
    D: MulticastLinkDriver,
    B: FnMut() -> Fut,
    Fut: core::future::Future<Output = std::io::Result<D>>,
    T: TimeSource,
    F: FnMut(IterationEvent<'_, '_>),
    G: FnMut(&[Vec<u8>]),
    H: FnMut(&[String]),
    R: MulticastStatsRecorder + Sync + ?Sized,
{
    // R2848 — and the transport's STATS recorder, the third optional concern,
    // passed the same way: `&()` records nothing, which is what the two
    // conveniences pass.
    //
    // R2859 — and the fourth, the member view a node's adminspace reads.
    // `None` keeps no view, which is what the conveniences pass; a group face
    // passes the handle its host holds.
    //
    // R2333 — this is the GENERAL entry point: membership relay AND the optional
    // graceful stop. It took no signal until this round, which is why the router
    // INGRESS face — the one host that needs membership — was structurally
    // unable to stop even after R311y772 built the door.
    //
    // The alternative was a fourth name for the fourth corner of a 2x2 (membership
    // x shutdown); the shapes that combine are a parameter, not a name. So the
    // surface stays three: this general one, plus `drive_multicast_session` and
    // `drive_multicast_session_with_shutdown` as the no-membership conveniences.
    drive_multicast_session_inner(
        dispatcher,
        cfg,
        link,
        clock,
        on_event,
        producer,
        on_members,
        on_group_subs,
        shutdown,
        stats,
        membership,
    )
    .await
}

/// The one drive loop all three entry points above run. `shutdown` is the only
/// thing that varies between them, and it is an `Option` rather than three
/// copies of the body: a duplicated select loop is exactly the shape this
/// module already collapsed once (the `_with_membership` split kept ONE body on
/// purpose), and a second copy would drift at the first arm anyone touches.
///
/// R2929 — the link's transmission side ([`MulticastTxPlane`]) opens before
/// the loop runs and is finished after it returns, whichever way it returns,
/// so what the loop queued — a departing Close included — is written before
/// the outcome is reported.
#[allow(clippy::too_many_arguments)]
async fn drive_multicast_session_inner<
    D,
    B,
    Fut,
    T,
    F,
    G,
    H,
    R,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow>,
    cfg: MulticastDriveConfig<'_>,
    link: &mut MulticastLink<D, B>,
    clock: &T,
    on_event: F,
    producer: &MulticastTxProducer,
    on_members: G,
    on_group_subs: H,
    shutdown: Option<&mut tokio::sync::watch::Receiver<bool>>,
    stats: &R,
    membership: Option<&McastGroupMembership>,
) -> MulticastOutcome
where
    D: MulticastLinkDriver,
    B: FnMut() -> Fut,
    Fut: core::future::Future<Output = std::io::Result<D>>,
    T: TimeSource,
    F: FnMut(IterationEvent<'_, '_>),
    G: FnMut(&[Vec<u8>]),
    H: FnMut(&[String]),
    R: MulticastStatsRecorder + Sync + ?Sized,
{
    // Idle -> LinkOpening: the session machine's `open_multicast_link` binds
    // and opens the link here, so a link that cannot be bound ends the session
    // before anything is sent. A session already brought up (by
    // `open_multicast_session`, or by an earlier drive) asks for nothing.
    // A table that cannot hold the cap its config states is never brought up
    // (`MulticastDispatcher::create`); the loop says why rather than end quietly.
    if let Err(refusal) = dispatcher.stated_cap_fits() {
        log::error!("multicast group not opened: {refusal}");
        return MulticastOutcome::Stopped;
    }
    let created = dispatcher.create();
    if perform_link_duties(dispatcher, link, created)
        .await
        .is_err()
    {
        return MulticastOutcome::LinkLost(LostCause::OsError(0));
    }
    if !dispatcher.is_running() {
        return MulticastOutcome::Stopped;
    }
    let Some(driver) = link.driver() else {
        // A Running session handed a link it never opened has no link: read
        // as a closed one reads, and released like any lost link.
        let lost = dispatcher.notify_link_lost();
        let _ = perform_link_duties(dispatcher, link, lost).await;
        return MulticastOutcome::LinkLost(LostCause::PeerClosed);
    };
    // R2937 — the pipeline is attached to `producer` for as long as the link
    // runs; the egress namespace is the dispatcher's, installed before
    // bring-up, so egress and ingress still come from one value.
    let mut tx = MulticastTxPlane::open(
        producer,
        driver,
        cfg.params,
        #[cfg(feature = "routing-namespace")]
        dispatcher.namespace(),
    );
    let outcome = drive_multicast_session_running(
        dispatcher,
        cfg,
        link,
        clock,
        on_event,
        on_members,
        on_group_subs,
        shutdown,
        stats,
        membership,
        &mut tx,
    )
    .await;
    tx.finish().await;
    outcome
}

/// The reassembly of a group's drive loop: the AP pool's quota, what a full pool does as the
/// group's snapshot says (`reassembly-pool-overflow`), and its chains bounded by the group's
/// `transport/link/rx/max_message_size`, as one `defrag_buff_size` bounds every upstream
/// multicast peer's.
#[cfg(feature = "reassembly")]
fn group_reassembly_config(
    params: &MulticastParams,
) -> wz_session_core::reassembly_dispatch::ReassemblyConfig {
    crate::reassembly::reassembly_config(&params.policy)
        .with_max_message_bytes(params.link_rx.max_message_size)
}

/// The loop itself: receive, beacon, sweep, and queue what goes out on `tx`.
#[allow(clippy::too_many_arguments)]
async fn drive_multicast_session_running<
    D,
    B,
    Fut,
    T,
    F,
    G,
    H,
    R,
    Grow: TableGrowth,
    const MAX_PEERS: usize,
>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow>,
    cfg: MulticastDriveConfig<'_>,
    link: &mut MulticastLink<D, B>,
    clock: &T,
    on_event: F,
    #[cfg_attr(
        not(feature = "multicast-declarations"),
        allow(unused_mut, unused_variables)
    )]
    mut on_members: G,
    // §5.21 router-multicast-faces (sub plane, S2) — the group-subscription twin of
    // `on_members`: relay the DEDUPED union of on-group subscriber keyexprs to the
    // forwarder on each change, so it advertises them into the unicast mesh (a
    // mesh-side publisher then routes toward this router — cross-router
    // reachability). Elided (never called) without `multicast-declarations`.
    #[cfg_attr(
        not(feature = "multicast-declarations"),
        allow(unused_mut, unused_variables)
    )]
    mut on_group_subs: H,
    // `None` on the two historical entry points, so their behaviour is
    // bit-for-bit what it was: the `select!` arm this feeds is a
    // never-completing `pending()` when absent.
    mut shutdown: Option<&mut tokio::sync::watch::Receiver<bool>>,
    // R2848 — where this transport's counts go: each datagram and its
    // transport messages both ways, each network message sent, each one
    // received (counted by the RX dispatch against its sender), and each peer
    // that arrives or leaves. `&()` on every entry point but the general one.
    stats: &R,
    // R2859 — the member view, refreshed from the peer table at the loop tail
    // whenever the table changes. `None` on every entry point but the general
    // one.
    membership: Option<&McastGroupMembership>,
    // R2929 — where everything this loop sends is queued.
    tx: &mut MulticastTxPlane,
) -> MulticastOutcome
where
    D: MulticastLinkDriver,
    B: FnMut() -> Fut,
    Fut: core::future::Future<Output = std::io::Result<D>>,
    T: TimeSource,
    F: FnMut(IterationEvent<'_, '_>),
    G: FnMut(&[Vec<u8>]),
    H: FnMut(&[String]),
    R: MulticastStatsRecorder + Sync + ?Sized,
{
    // R2848 — a peer's partition opens and closes with the membership events
    // the dispatch already announces, so they are recorded HERE, where every
    // one of them passes: the RX dispatch, both sweeps and the non-reassembly
    // Close arm all report through this one callback. Wrapping it rather than
    // teaching each producer to record keeps a later producer from being able
    // to announce a peer the counts never hear of.
    let mut observe = on_event;
    let mut on_event = move |event: IterationEvent<'_, '_>| {
        match event {
            IterationEvent::MulticastPeerArrived(arrived) => stats.peer_arrived(&arrived),
            IterationEvent::MulticastPeerLost(lost) => stats.peer_lost(&lost),
            _ => {}
        }
        observe(event);
    };
    // Destructure into the same local names the loop body uses, so the body
    // is unchanged by the Introduce-Parameter-Object refactor.
    let MulticastDriveConfig {
        params,
        tick_ms,
        max_iters,
    } = cfg;

    // Emit the first JOIN beacon immediately, then every join_interval_ms.
    let mut next_join_ms = clock.now_monotonic_ms();

    // R2937 — the TX mint state is no longer the loop's: each conduit's SNs
    // live in the pipeline's stage for that conduit, minted by whichever
    // producer holds it (`crate::multicast_pipeline`).
    // R311kn — the loop owns the multicast reassembly Router: per-peer
    // fragment chains keyed by the peer's pool-slot index (zenoh-pico's
    // per-entry dbuf pair, generalised to the bounded §5.M slot pool).
    // Same SCE-sourced AP pool dims/knobs as the unicast loop — one
    // buffer-pool policy SSOT, two transports. The group's
    // `transport/link/rx/max_message_size` bounds its chains, as one
    // `defrag_buff_size` bounds every upstream multicast peer's.
    #[cfg(feature = "reassembly")]
    let mut reasm = crate::reassembly::TokioReassembly::new(group_reassembly_config(params));

    // §5.21 router-multicast-faces (I3b) — last relayed on-group ROUTER member
    // set, for the snapshot-diff at the loop tail (relay to the forwarder only
    // when the set actually changes).
    #[cfg(feature = "multicast-declarations")]
    let mut last_members: Vec<Vec<u8>> = Vec::new();
    // §5.21 router-multicast-faces (sub plane, S2) — last relayed group-subscriber
    // keyexpr set, for the snapshot-diff at the loop tail (relay to the forwarder
    // only when the aggregate actually changes). Kept SORTED before comparison so a
    // reorder of the deduped `group_sub_keyexprs()` union is not a spurious change.
    #[cfg(feature = "multicast-declarations")]
    let mut last_group_subs: Vec<String> = Vec::new();
    // R2859 — the member view last written to `membership`, for the same
    // snapshot-diff: the view is written only when the table moved. `None`
    // until the first write, so the first loop tail always publishes: this
    // loop cannot know what the view held before it started, and a dispatcher
    // it inherits may already have members, or may have none where the view
    // still lists some.
    let mut last_view: Option<Vec<wz_session_core::multicast_dispatch::MulticastMember>> = None;

    let mut iter: usize = 0;
    loop {
        if !dispatcher.is_running() {
            // A member's JOIN that ended the session in a read leaves its link's release owed.
            if wz_session_core::multicast_dispatch::MISMATCH_ENDS_TRANSPORT {
                let owed = dispatcher.take_owed_duties();
                let _ = perform_link_duties(dispatcher, link, owed).await;
            }
            return MulticastOutcome::Stopped;
        }
        if let Some(limit) = max_iters {
            if iter >= limit {
                return MulticastOutcome::IterationLimit;
            }
            iter += 1;
        }

        // JoinEmit: multicast the self-advertising JOIN beacon when due.
        let now = clock.now_monotonic_ms();
        if now >= next_join_ms {
            // R311y227 — the non-qos JOIN advertises the DEFAULT conduit's live
            // SNs (the single-conduit beacon); a qos group additionally carries
            // the per-priority `ext_qos` advertisement (C2). `advertise_default`
            // is the DEFAULT (Data) conduit either way.
            // From the numbers the transmit state handed the lanes, fenced so the JOIN
            // passes no frame below them: a receiver re-seeds from it
            // ([`MulticastTxPlane`]).
            // Best-effort: a failed multicast send is non-fatal (the next
            // cadence retries), so unlike the scout path there is no
            // tx-failed transition to drive.
            // R2848 — one transport message, counted where it is handed to the
            // link, as every frame the group sends is.
            tx.enqueue_control(|advertised| encode_join(params, advertised));
            next_join_ms = now.saturating_add(params.join_interval_ms);
            // What must leave after a JOIN (a member's answer to an interest) goes now, behind
            // it on the wire.
            tx.after_join();
        }

        tokio::select! {
            // R2937 — there is no outbound arm: producers push onto the
            // attached pipeline themselves (`MulticastTxProducer::push`), and
            // the transmit task writes it, so nothing a producer sends waits
            // on this loop's turn.
            event = link.poll_event() => match event {
                LinkEvent::Rx(rx) => {
                    // R2848 — the link received these bytes whether or not
                    // anything in them can be attributed, so they are counted
                    // before the source is looked at.
                    stats.datagram_received(rx.bytes.len());
                    // RxDispatch: every multicast message is attributed by its
                    // datagram SOURCE ADDRESS (the peer key — Frame / KeepAlive
                    // / Close carry no zid on the wire). A multicast UdpDriver
                    // always carries the src; without it (a non-multicast link)
                    // nothing can be attributed, so the message is ignored.
                    if let Some(src) = rx.src {
                        let now = clock.now_monotonic_ms();
                        // R311lv/R311mh — the JOIN admit / Frame admit-and-fan /
                        // KeepAlive refresh AND the reassembly-divergent tail
                        // (FrameOutOfOrder chain abort / Fragment reassembly /
                        // pre-Close peer-chain abort) are the shared
                        // `wz_session_core` RX dispatch SSOTs — one home for both
                        // the AP + MCU loops, so this loop owns only the IO +
                        // clock structure. A reassembly build calls the
                        // reassembly-aware variant (the Router is the loop's);
                        // a non-reassembly build calls the bare classify and acts
                        // only on Close (FrameOutOfOrder / Fragment are no-ops
                        // without a Router).
                        //
                        // The datagram is made shareable ONCE, before anything is
                        // decoded out of it: a data frame's payload and the messages
                        // walked from it are then ranges of the buffer the link
                        // read, so a sample from the group is a reference to it and
                        // not a copy (the unicast drive loop does the same).
                        let unit = rx.bytes.into_lent();
                        #[cfg(feature = "reassembly")]
                        dispatch_multicast_inbound_reassembling_in(
                            dispatcher,
                            &mut reasm,
                            params,
                            wz_session_core::multicast_rx::GroupDatagram {
                                bytes: &unit,
                                src,
                                now_ms: now,
                            },
                            &mut on_event,
                            stats,
                        );
                        #[cfg(not(feature = "reassembly"))]
                        if let MulticastRxNext::Close = dispatch_multicast_inbound_in(
                            dispatcher,
                            params,
                            &unit,
                            src,
                            now,
                            &mut on_event,
                            stats,
                        ) {
                            // R311y784 — the non-reassembly twin of the
                            // `multicast_rx` Close arm: same announced
                            // departure, same event, so an application sees
                            // the identical stream whichever build it runs.
                            dispatcher.close_by_src_with(src, |lost| {
                                on_event(IterationEvent::MulticastPeerLost(lost));
                            });
                        }
                    }
                }
                LinkEvent::Lost { cause } => {
                    // `release_multicast_link` empties the peer table and
                    // closes the link that was lost.
                    let lost = dispatcher.notify_link_lost();
                    let _ = perform_link_duties(dispatcher, link, lost).await;
                    // Open-debt item 913 — the members went with the link, and what they
                    // declared with them.
                    on_event(IterationEvent::MulticastLinkLost);
                    return MulticastOutcome::LinkLost(cause);
                }
                LinkEvent::Ready => {}
            },
            // R311y772 — GRACEFUL STOP: the §3.1 Running -> Stopped event, which
            // until this round had no way in. The FSM half was already built
            // (`MulticastDispatcher::stop`, which clears the peer table via
            // `release_multicast_link`); what was missing was purely a signal
            // threaded into this `select!`, and the module header said so.
            //
            // `pending()` on the None arm rather than an `if` guard: a disarmed
            // arm that never completes is what `select!` already does with a
            // never-ready future, and it keeps the borrow of `shutdown` inside
            // the arm instead of spreading a guard expression across the macro.
            //
            // A CLOSED CHANNEL STOPS THE LOOP, and that is deliberate rather than
            // incidental: `changed()` errors only when every sender is dropped,
            // which means nobody can ever signal again. Treating that as "keep
            // running" would spin this arm hot forever (the error is returned
            // immediately, every iteration); treating it as a stop makes dropping
            // the handle an RAII shutdown, which is what a caller that dropped it
            // meant.
            _ = async {
                match shutdown.as_mut() {
                    Some(rx) => {
                        let _ = rx.changed().await;
                    }
                    None => core::future::pending::<()>().await,
                }
            } => {
                // R311y782 — ANNOUNCE the departure before taking it. Until this
                // round wz only ever DECODED a multicast Close (`multicast_rx`
                // classifies the MID and the loop calls `close_by_src`); it never
                // emitted one, so a wz member that stopped went silent and every
                // group peer held it until its lease expired — a stale route for
                // up to `lease_ms` where both upstreams free it at once.
                //
                // Sent BEFORE `stop()`, in zenoh's order: zenoh pushes the Close
                // onto the link pipeline and only then runs `delete()`
                // (`io/zenoh-transport/src/multicast/transport.rs` @
                // `pipeline.push_transport_message(msg, Priority::Background);`).
                // After `stop()` the session is Stopped and the link is released,
                // so a send there would be an emission from a torn-down transport.
                // Only where the session tells its peers (`TxQueueConf::tells_its_end`):
                // zenoh-pico's close of a group writes nothing, as nothing calls
                // its `_z_multicast_send_close`.
                //
                // Best-effort like the JOIN beacon: UDP multicast has no
                // acknowledgement, and a failed send has no recovery that a node
                // already leaving could take — the peers fall back to the lease
                // sweep, which is exactly the pre-round behaviour. So the result
                // is dropped rather than turned into a different outcome.
                // R2929 — queued on the Control lane; the transmission side
                // is finished before the outcome is reported, so the Close is
                // written first. A compressing group's Close leaves in a batch,
                // as its JOIN does: its members drop a datagram without one.
                if params.tx_queue.tells_its_end {
                    tx.enqueue_control(|_| {
                        params.unframed_datagram(
                            wz_session_core::handshake_encode::encode_multicast_close(),
                        )
                    });
                }
                // Drive the transition rather than just returning: its
                // `release_multicast_link` clears the peer table and closes the
                // link on the way out, exactly as the link-loss arm above does.
                // Returning the outcome without it would leave a Stopped
                // session still holding peers and its socket. The Close queued
                // above still leaves: the transmit task writes through a handle
                // of its own on the sending socket.
                let stopped = dispatcher.stop();
                let _ = perform_link_duties(dispatcher, link, stopped).await;
                return MulticastOutcome::Stopped;
            }
            _ = clock.sleep(tick_ms) => {
                // PeerSweep: evict peers past their lease. Swept every tick
                // (>= the §3.1 lease/3 cadence; sweeping more often only
                // sharpens eviction, and sweep is idempotent). R311kn — an
                // evicted peer's chains are aborted before its slot index
                // recycles, and the reassembly deadline sweep runs on the
                // same tick (the unicast loop's per-iteration twin).
                let now = clock.now_monotonic_ms();
                // R311mh — the reassembly sweep tail (deadline reclaim + report,
                // then evict-with-chain-abort) is the shared multicast_rx SSOT;
                // a non-reassembly loop calls the bare sweep.
                #[cfg(feature = "reassembly")]
                sweep_multicast_reassembling(dispatcher, &mut reasm, now, &mut on_event);
                // R311y784 — was a bare `sweep`, which discarded the departure.
                // A non-reassembly build has no chains to abort, so the slot
                // index is genuinely unused here (`|_|`) -- but the peer that
                // fell silent is exactly as reportable as in the reassembly
                // build, and reporting it in only one of the two would make the
                // observer stream depend on a feature that has nothing to do
                // with membership.
                #[cfg(not(feature = "reassembly"))]
                dispatcher.sweep_with(
                    now,
                    |_| {},
                    |lost| on_event(IterationEvent::MulticastPeerLost(lost)),
                );
            }
            // A JOIN asked for by a producer's holder (`MulticastTxProducer::request_join`):
            // the beacon is due now, and the top of the loop sends it and restarts the cadence.
            () = tx.join_requested() => {
                next_join_ms = clock.now_monotonic_ms();
            }
        }
        // §5.21 router-multicast-faces (I3b) — relay the on-group ROUTER member
        // set to the forwarder when it changes (a JOIN admit in the RX arm or a
        // lease evict in the sweep arm above can move it). Snapshot-diff so the
        // forwarder is touched only on a real membership change. No-op without
        // `multicast-declarations` (no accessor; the base drive passes a no-op).
        #[cfg(feature = "multicast-declarations")]
        {
            let members = dispatcher.router_member_zids();
            if members != last_members {
                on_members(&members);
                last_members = members;
            }
        }
        // §5.21 router-multicast-faces (sub plane, S2) — relay the group-subscriber
        // keyexpr aggregate to the forwarder when it changes (a DeclareSubscriber /
        // UndeclareSubscriber in the RX arm or a lease evict in the sweep arm can
        // move it). SORTED before the diff so a reordered dedup union is not a
        // spurious relay. No-op without `multicast-declarations` (no accessor; the
        // base drive passes a no-op closure).
        #[cfg(feature = "multicast-declarations")]
        {
            let mut subs = dispatcher.group_sub_keyexprs();
            subs.sort_unstable();
            if subs != last_group_subs {
                on_group_subs(&subs);
                last_group_subs = subs;
            }
        }
        // R2859 (§5.23 `adminspace-core`) — refresh the member view when the
        // peer table moved: an admission or a same-address zid change in the
        // RX arm, a lease evict in the sweep, a departing Close. Compared
        // without collecting, so an unchanged table allocates nothing.
        if let Some(membership) = membership {
            let moved = last_view
                .as_ref()
                .is_none_or(|last| !dispatcher.members().eq(last.iter().copied()));
            if moved {
                let now: Vec<_> = dispatcher.members().collect();
                membership.set_members(&now);
                last_view = Some(now);
            }
        }
    }
}

/// R311y188 — router-multicast-faces slice 3: spawn the EGRESS-only multicast
/// group drive loop for a router run-mode and return its producer.
///
/// The wz analog of zenoh `Router::new_transport_multicast` (`router.rs:181`): a
/// router that forwards over a multicast group holds a `McastMux` egress face
/// whose outbound is the group. Here the caller hands the returned
/// [`MulticastTxProducer`] to
#[cfg_attr(
    feature = "router-multicast-faces",
    doc = " [`attach_mcast_group`](crate::router_forward::RouterForwarder::attach_mcast_group);"
)]
#[cfg_attr(
    not(feature = "router-multicast-faces"),
    doc = " `attach_mcast_group`;"
)]
/// a routed `Push` is then pushed onto the group's pipeline on the forwarder's
/// own thread (R2937), minting the group channel SN (the `multicast_tx` SSOT).
/// The loop runs on a SEPARATE `tokio::spawn` task — only the producer, which is
/// `Send` and `Clone`, crosses to the `!Send` `RouterForwarder`, so the router
/// needs no single-task fold (the INGRESS `mcast_faces` plane is the deferred
/// milestone; this loop's `on_event` is a no-op — a router egress face consumes
/// no group ingress).
///
/// TX-only egress shape: an ephemeral-bound socket TARGETING the group (the
/// publisher shape — joining for INGRESS would need `SO_REUSEADDR` + the ingress
/// plane). The bind runs INSIDE the spawned task so this helper stays synchronous
/// and returns the wired sender immediately; a bind failure logs and the task
/// exits (the egress plane is simply absent — a dropped receiver is the
/// fire-and-forget contract the forwarder's group sink already carries).
///
/// Gated on `transport-link-udp` in ADDITION to `transport-multicast`: this
/// helper builds a CONCRETE [`UdpDriver`](crate::UdpDriver) (itself
/// `transport-link-udp`-gated), unlike [`drive_multicast_session`] which is
/// generic over [`LinkDriver`]. So a `transport-multicast`-WITHOUT-`transport-link-udp`
/// build (the "multicast-join-only" transport-axis subset) keeps compiling the
/// generic multicast plane while this concrete-UDP run-mode host is elided.
#[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
/// R311y454 — `iface` is the group locator's `#iface=<name>`, pinning which
/// interface the beacon and the group Pushes LEAVE by (`IP_MULTICAST_IF`). Owned
/// rather than borrowed because it crosses into the spawned task. `None` leaves
/// egress on the kernel's default multicast route, the pre-R311y454 behaviour.
///
/// R311y832 — `iface` became one field of [`McastGroupOptions`](crate::McastGroupOptions),
/// which carries the other two keys of the same zenoh config module (`ttl`,
/// `join`). Only `ttl` reaches this SEND-only half; a sender installs no
/// membership, so `joins` is inert here by construction rather than by omission.
///
/// R2333 (open-debt item 15) — returns a [`McastFaceStop`] beside the sender.
/// The loop this helper spawns runs with `max_iters: None`, i.e. for the node's
/// life, and until this round nothing could ask it to stop: the graceful-stop
/// door built at R311y772 had no production caller, so a router leaving the
/// group never announced its departure and every member held a stale peer entry
/// until the lease expired. The handle is what a host teardown drives.
///
/// R2584 — `group` is either family. It was `Ipv4Addr`, which kept an IPv6
/// `--multicast-locator` from reaching the socket at all.
///
/// R2852 — `node_stats` is the node's registry, when it keeps one: the face is
/// a multicast transport in it, as every group face is (see `spawn_group_face`).
pub fn spawn_router_mcast_egress(
    group: impl Into<core::net::IpAddr>,
    port: u16,
    profile: RouterGroupProfile,
    opts: crate::McastGroupOptions,
    node_stats: Option<crate::node_stats::NodeStats>,
) -> (MulticastTxProducer, McastFaceStop) {
    // Converted before the spawn: the task needs an owned `Copy` address.
    let group: core::net::IpAddr = group.into();
    let producer = MulticastTxProducer::new();
    // R311y454 — `bind_multicast_tx` is the ephemeral bind plus the
    // `IP_MULTICAST_IF` pin when `#iface=` names one, so an unnarrowed egress
    // is unchanged and a narrowed one fails LOUDLY rather than sending out an
    // interface the deploy did not name. It installs no membership: this face
    // SENDS and never reads the group, which is why R2850 keeps it for a host
    // that only forwards INTO a group and gives a router that also reads the
    // group [`spawn_router_mcast_group`] instead of this plus a second face.
    //
    // The TRANSMIT subsystem, as upstream puts its multicast transmit task
    // (`io/zenoh-transport/src/multicast/link.rs` @ `ZRuntime::TX.spawn(async move {`):
    // a face that only sends has nothing else to do.
    let stop = spawn_group_face(
        WzRuntime::Tx.handle(),
        "router multicast egress",
        router_group_params(profile),
        opts,
        node_stats,
        // No host reads this face's members: the egress helper hands back only
        // its sender and its stop handle.
        None,
        // Nor does it deliver any message to count: it consumes no group ingress.
        GroupMessages::default(),
        move |opts| {
            Box::pin(crate::UdpDriver::bind_multicast_tx(
                group,
                port,
                opts.as_socket_config(),
            ))
        },
        // Egress-only: this face consumes no group ingress.
        |_: IterationEvent<'_, '_>| {},
        producer.clone(),
        |_: &[Vec<u8>]| {},
        |_: &[String]| {},
    );
    (producer, stop)
}

/// R2850 — the group profile a router's face advertises: the beacon the node's
/// configuration states (lease, beacon interval, resolutions, batch size),
/// `WhatAmI::Router` in the beacon so members attribute the source tier, and
/// the router's own zid, so the RX self-zid gate drops the face's own
/// looped-back traffic.
///
/// `qos` is the group's per-priority offer (R311y232), the wz seam for zenoh
/// `transport.multicast.qos.enabled` — default FALSE and DISTINCT from the
/// unicast `transport.unicast.qos.enabled` (default TRUE): zenoh's multicast
/// manager reads `config.multicast.is_qos` on its own, so the offer does NOT
/// reuse the unicast `WzConfig.qos`. `false` keeps the group pico-faithful
/// 2-channel.
#[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
fn router_group_params(
    profile: RouterGroupProfile,
) -> wz_session_core::multicast_params::MulticastParams {
    let RouterGroupProfile {
        zid,
        qos,
        compression,
        tx_queue,
        link_rx,
        beacon:
            GroupBeacon {
                lease_ms,
                join_interval_ms,
                seq_num_res,
                req_id_res,
                batch_size,
            },
        max_sessions,
        policy,
        limits,
    } = profile;
    wz_session_core::multicast_params::MulticastParams {
        whatami: wz_session_core::WhatAmI::Router,
        zid,
        lease_ms,
        join_interval_ms,
        seq_num_res,
        req_id_res,
        batch_size,
        is_qos: qos,
        compression,
        tx_queue,
        link_rx,
        max_sessions,
        policy,
        limits,
    }
}

/// What a router's group face states in its beacon besides its identity, from the node's
/// configuration. A member compares these with its own and ignores the beacon of a router
/// whose resolutions or batch size differ, upstream's member among them
/// (`io/zenoh-transport/src/multicast/rx.rs` @ `if join.batch_size != batch_size {`), so a
/// router that states other values than its group is never heard there.
#[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupBeacon {
    /// How long the members hold the router alive after each beacon, in milliseconds.
    pub lease_ms: u64,
    /// How often the router beacons, in milliseconds.
    pub join_interval_ms: u64,
    /// The 2-bit wire code of the sequence number resolution: the node's
    /// `transport/link/tx/sequence_number_resolution`, the one its unicast sessions offer, as
    /// upstream's multicast transport states its manager's one resolution. A member whose JOIN
    /// states another is ignored
    /// (`io/zenoh-transport/src/multicast/rx.rs` @ `if join.resolution != self.manager.config.resolution {`).
    pub seq_num_res: u8,
    /// The 2-bit wire code of the request id resolution.
    pub req_id_res: u8,
    /// The largest batch the router sends on the group.
    pub batch_size: u16,
}

/// R2938 — what a router's group face takes from the node's configuration.
///
/// `qos` is the group's per-priority offer, `transport.multicast.qos.enabled`
/// (see `router_group_params` for why it is not the unicast knob).
/// `tx_queue` is the operator's `transport/link/tx/queue` block, the SAME one
/// the node's unicast sessions take: upstream keeps one set of queue sizes and
/// congestion waits in its transport manager and builds a multicast link's
/// pipeline from it as it builds a unicast one's
/// (`io/zenoh-transport/src/multicast/link.rs` @ `let tpc = TransmissionPipelineConf {`).
/// Before this round the faces took the defaults whatever the operator set.
#[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
#[derive(Debug, Clone)]
pub struct RouterGroupProfile {
    /// The router's zid, which its beacon carries and its RX gate drops.
    pub zid: wz_session_core::session_zid::SessionZid,
    /// Whether the group offers per-priority conduits.
    pub qos: bool,
    /// Whether the group's datagrams are batches with the one-byte `BatchHeader`, compressed
    /// when that pays (`transport/multicast/compression/enabled`). Group-agreed.
    pub compression: bool,
    /// The node's transmission queue: lane sizes and congestion waits.
    pub tx_queue: wz_session_core::session_init_params::TxQueueConf,
    /// The node's `transport/link/rx`: the largest message the group rejoins
    /// from fragments, the bound its unicast sessions take too.
    pub link_rx: wz_session_core::session_init_params::LinkRxConf,
    /// What the router's beacon states besides its identity.
    pub beacon: GroupBeacon,
    /// How many members the router holds on the group at once
    /// (`transport/multicast/max_sessions`), or `None` for no cap of the node's own
    /// ([`MulticastParams::max_sessions`]).
    pub max_sessions: Option<usize>,
    /// The node's snapshot of its policies, which the face's drive loop, its writer and its
    /// session read ([`MulticastParams::policy`]).
    pub policy: wz_session_core::policy::SessionPolicy,
    /// The node's snapshot of its limits, which the face's machines read and its queue is made
    /// from ([`MulticastParams::limits`]).
    pub limits: wz_session_core::limits::SessionLimits,
}

/// The future a group face's bind returns, borrowing the face's options.
#[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
type GroupBind<'a> = core::pin::Pin<
    Box<dyn core::future::Future<Output = std::io::Result<crate::UdpDriver>> + Send + 'a>,
>;

/// R2850 (open-debt item 821) — ONE group face: one socket, one dispatcher,
/// one drive loop, re-joined on link loss, stoppable by the returned handle.
///
/// # Why a face is one loop
///
/// A router used to join a group as TWO faces, an egress loop on a send-only
/// socket and an ingress loop on the joined one, each with its own dispatcher,
/// its own SN state and its own JOIN beacon. From outside that is two members
/// under one zid: the beacons leave from two source addresses, and upstream
/// keys a multicast peer by its locator
/// (`io/zenoh-transport/src/multicast/transport.rs` @ `pub(super) fn new_peer(&self, locator: &Locator, join: Join) -> ZResult<()> {`),
/// so a zenoh member admitted the router twice. Upstream's own two tasks share
/// ONE transport and send from ONE socket
/// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `.unicast_socket`).
/// The face is therefore the unit here: whatever a host needs from a group —
/// sending, receiving, membership — rides the one loop the face runs.
///
/// `bind` is the face's socket, taken as a function of the options so a
/// re-join rebinds exactly as the first join did. `on_event`, `producer`,
/// `on_members` and `on_group_subs` are the drive loop's own seams, carried
/// across re-joins (each join attaches its own link's pipeline to the same
/// producer, R2937); a fresh DISPATCHER is made per join (pico clears the
/// transport before its reopen task re-enters `_z_open`, for the same reason:
/// the peer table describes members reached over the link that just died).
///
/// `node_stats` is the node's registry, when it keeps one (R2852): each join
/// opens ONE multicast transport in it, labelled by the bound link
/// (`MulticastTransportStats::for_link`), the loop records into it, and the
/// transport is closed when that join's loop ends. A re-join is a new
/// transport, because upstream deletes a multicast transport whose link fails
/// and a reconnect creates another. Every group face runs [`serve_group_face`],
/// so that is the one place a face's traffic can reach the registry — and the
/// one place it can fail to. This spawns it on `pool`; a host that must run the
/// loop on an executor of its own calls it directly (open-debt item 913).
///
/// The bind runs when a join's session asks for its link
/// ([`open_multicast_session`]), before the join's loop, because the counters
/// and the member view are labelled by the bound link.
///
/// Returns the stop handle. The task yields `None` when the FIRST bind fails —
/// no loop ran, so no departure was announced and a host must not report one —
/// and the loop's outcome otherwise.
#[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
#[allow(clippy::too_many_arguments)]
fn spawn_group_face<B, F, G, H>(
    // R2859 — the caller's subsystem HANDLE, not a `WzRuntime` value: the
    // caller names it (`WzRuntime::Rx.handle()`), which is where the
    // subsystem-spawn gate reads the choice. A `WzRuntime` parameter spawned as
    // `pool.spawn(..)` named no subsystem at either end, and the gate counted
    // Rx as reached by nothing (hosted C0 on 36086732537 / 36088995113).
    pool: &'static tokio::runtime::Handle,
    label: &'static str,
    params: wz_session_core::multicast_params::MulticastParams,
    opts: crate::McastGroupOptions,
    node_stats: Option<crate::node_stats::NodeStats>,
    membership: Option<McastGroupMembership>,
    messages: GroupMessages,
    bind: B,
    on_event: F,
    producer: MulticastTxProducer,
    on_members: G,
    on_group_subs: H,
) -> McastFaceStop
where
    B: for<'a> Fn(&'a crate::McastGroupOptions) -> GroupBind<'a> + Send + Sync + 'static,
    F: FnMut(IterationEvent<'_, '_>) + Send + 'static,
    G: FnMut(&[Vec<u8>]) + Send + 'static,
    H: FnMut(&[String]) + Send + 'static,
{
    // R2333 — the stop channel. `false` is the resting value; the loop watches for
    // a CHANGE, so the initial value is never mistaken for a stop.
    let (signal, mut shutdown) = tokio::sync::watch::channel(false);
    let task = pool.spawn(crate::runtime_pool::in_caller_span(async move {
        serve_group_face(
            GroupFaceSpec {
                label,
                params: &params,
                tick_ms: 50,
                node_stats: node_stats.as_ref(),
                membership: membership.as_ref(),
                // A node's group face hands what its members declare on to its router.
                scope_members: false,
                messages: messages.as_deref(),
            },
            || bind(&opts),
            GroupFaceSeams {
                on_event,
                on_members,
                on_group_subs,
            },
            &producer,
            &mut shutdown,
            |_| {},
        )
        .await
    }));
    McastFaceStop { signal, task }
}

/// What a host hands a group face for counting the messages it delivers: the host's meter, shared
/// with the face's task, under `resource-snapshot`; `None` without it, so a call names the
/// argument in every build and one `cfg` stays out of the argument list.
#[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
type GroupMessages = Option<std::sync::Arc<wz_session_core::interval_meter::BuildIntervalMeter>>;

/// What a group face is, apart from its link and the seams its loop calls: how it
/// names itself, the profile its beacon advertises, the cadence of its loop, and
/// where its counts and its members go.
#[derive(Clone, Copy)]
pub struct GroupFaceSpec<'a> {
    /// The face's name in the lines it logs.
    pub label: &'static str,
    /// The profile the face's beacon advertises: its identity and role, its
    /// intervals and its batch.
    pub params: &'a MulticastParams,
    /// The loop's scheduler tick (see [`MulticastDriveConfig::tick_ms`]).
    pub tick_ms: u64,
    /// The node's stats registry, when it keeps one (R2852): each join is one
    /// multicast transport in it, labelled by the bound link.
    pub node_stats: Option<&'a crate::node_stats::NodeStats>,
    /// Who is on the group (R2859): each join opens a view in it, labelled by the
    /// bound link, and the loop keeps the view current. A query on the group counts
    /// its remote finals from it (open-debt item 913).
    pub membership: Option<&'a McastGroupMembership>,
    /// Open-debt item 913 — whether the events keep each member's declarations apart
    /// (`MulticastConfig::scope_members`): what a face whose events feed one
    /// session's observer wants, and a face that hands the ids on must not.
    pub scope_members: bool,
    /// `resource-snapshot` — the meter that spaces the transport messages the group delivers,
    /// held by the host that holds the face: the same meter across the re-joins of one face,
    /// which the host reads for the node's snapshot and retires when it leaves the group
    /// ([`wz_session_core::resource_snapshot::ReceiveLedger`]). `None` counts nothing, and a build
    /// without `resource-snapshot` counts nothing whatever it is handed. The field is in every
    /// build so a crate whose own `resource-snapshot` is off still names it when another crate of
    /// the graph turned this crate's on.
    pub messages: Option<&'a wz_session_core::interval_meter::BuildIntervalMeter>,
}

/// The seams a group face's loop calls, carried across re-joins: each received
/// event, the on-group router set on change, and the group-subscriber keys on
/// change (see [`drive_multicast_session_with_membership`]).
pub struct GroupFaceSeams<F, G, H> {
    /// Each event the loop hears.
    pub on_event: F,
    /// The on-group ROUTER member set, on change.
    pub on_members: G,
    /// The deduped group-subscriber key expressions, on change.
    pub on_group_subs: H,
}

/// The fixed rows of a group face's member table: how many members a face holds without
/// allocating, and every member it holds when its profile states no cap.
///
/// The second half is a decision and not a cost. zenoh-pico states no cap on a group's members:
/// its list grows while its allocator gives (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
/// `ztm->_peers = _z_transport_peer_multicast_slist_push_empty(ztm->_peers);`), so a pico preset,
/// which states none, would grow without bound if the face grew to whatever it heard. A group
/// admits a member on an unauthenticated Join, and one host on the segment can send Joins from as
/// many source addresses as it likes, each a row of a kilobyte and more. So a face grows only to
/// a cap a configuration states (`transport/multicast/max_sessions`, which zenoh states as 1000 by
/// default), and a face that is given none holds these rows. `docs/upstream-parity.md` records
/// the divergence, section 7.
pub const GROUP_FACE_ROWS: usize = 32;

/// The dispatcher of one join of a group face of `params`: a table of [`GROUP_FACE_ROWS`] rows
/// that grows ([`GrowingTable`]) to the cap the profile states, and holds those rows when it
/// states none; each member's declarations kept apart when `scope_members` says so. Its config
/// is the session core's for a group (`MulticastConfig::of_group`), the cooperative engine's too,
/// and its index of the members hashes under `member_keys`, drawn of the runtime's source
/// ([`member_keys`]).
pub fn group_face_dispatcher(
    params: &MulticastParams,
    scope_members: bool,
    member_keys: wz_session_core::table_hasher::TableHasher,
) -> MulticastDispatcher<GROUP_FACE_ROWS, GrowingTable> {
    MulticastDispatcher::new_keyed(
        MulticastConfig::of_group(params, scope_members),
        member_keys,
    )
}

/// The keys a group face's index of its members hashes under, drawn once for the face of the
/// runtime's one source (`OsEntropy`), which every dispatcher of its joins is built with.
pub fn member_keys() -> Result<wz_session_core::table_hasher::TableHasher, std::io::Error> {
    wz_session_core::table_hasher::TableHasher::draw(&mut crate::runtime_impl::OsEntropy).map_err(
        |_| std::io::Error::other("the system gave no entropy for the group's member index"),
    )
}

/// R2850 / open-debt item 913 — run ONE group face on the caller's executor until
/// it is stopped or its link is lost for good: bind and open, drive, re-join on
/// a lost link (see `spawn_group_face` for why a face is one loop, and
/// [`GroupRejoin`] for when it re-joins).
///
/// The loop every group face runs, whoever spawns it. A router spawns it on a
/// subsystem pool; a C session runs it on the thread that runs its callbacks,
/// because what the loop hears is dispatched into the session's subscribers and
/// queryables from `on_event`, and a C callback runs on that thread alone.
///
/// `bind` makes each join's link and runs when that join's session asks for it.
/// Generic over the link, so a host whose group runs over something other than
/// the UDP group link (a test's in-memory link) runs the same loop.
///
/// `on_open` hears the FIRST bring-up once, before anything else: `Ok` when the
/// face came up and its loop is about to run, the bind's or the open's error when
/// it did not. A host that must report the open of the session that holds the
/// face (a C `z_open`) waits on it. A face that never came up returns `None`, no
/// loop having run, so no departure was announced and a host must not report one;
/// otherwise it returns the outcome of the loop that ended it.
pub async fn serve_group_face<D, B, Fut, F, G, H, O>(
    spec: GroupFaceSpec<'_>,
    bind: B,
    seams: GroupFaceSeams<F, G, H>,
    producer: &MulticastTxProducer,
    shutdown: &mut tokio::sync::watch::Receiver<bool>,
    on_open: O,
) -> Option<MulticastOutcome>
where
    D: MulticastLinkDriver,
    B: FnMut() -> Fut,
    Fut: core::future::Future<Output = std::io::Result<D>>,
    F: FnMut(IterationEvent<'_, '_>),
    G: FnMut(&[Vec<u8>]),
    H: FnMut(&[String]),
    O: FnOnce(Result<(), &std::io::Error>),
{
    use crate::runtime_impl::TokioTime;

    let GroupFaceSpec {
        label,
        params,
        tick_ms,
        node_stats,
        membership,
        scope_members,
        messages,
    } = spec;
    #[cfg(not(feature = "resource-snapshot"))]
    let _ = messages;
    let GroupFaceSeams {
        mut on_event,
        mut on_members,
        mut on_group_subs,
    } = seams;
    // The one place every group face starts, whoever spawns it: a width the build's domain leaves
    // out has no word to run its ring in, so the face never comes up, as one whose bind failed.
    if let Err(refused) = wz_session_core::sn::sn_resolution_admitted(
        wz_session_core::policy::SnResolution::from_wire_code(params.seq_num_res),
    ) {
        let refused = std::io::Error::new(std::io::ErrorKind::InvalidInput, refused);
        log::error!("{label}: {refused}; face absent");
        on_open(Err(&refused));
        return None;
    }
    // A face whose transmit task would pace its fragments on a number nobody stated never comes
    // up either.
    if let Err(refused) = wz_session_core::fragment_pacing::admit(&params.policy, &params.limits) {
        let refused = std::io::Error::new(std::io::ErrorKind::InvalidInput, refused);
        log::error!("{label}: {refused}; face absent");
        on_open(Err(&refused));
        return None;
    }
    let clock = TokioTime::new();
    let member_keys = match member_keys() {
        Ok(keys) => keys,
        Err(refused) => {
            log::error!("{label}: {refused}; face absent");
            on_open(Err(&refused));
            return None;
        }
    };
    let new_dispatcher = || group_face_dispatcher(params, scope_members, member_keys.clone());
    let mut rejoin = GroupRejoin::new();
    let mut link = MulticastLink::new(bind);
    let mut dispatcher = new_dispatcher();
    let mut on_open = Some(on_open);
    loop {
        // R2376 — the FIRST open is the host's own bring-up and its failure is
        // reported as it always was; every LATER one is a re-join, which
        // `rejoin_group_session` has already opened, and this finds it open. A
        // face that never came up is a deploy error the operator must see, while
        // a face that came up and lost its link is the transient this loop rides
        // out.
        let driver = match open_multicast_session(&mut dispatcher, &mut link).await {
            Ok(driver) => driver,
            Err(e) => {
                log::error!("{label}: group bind failed ({e}); face absent");
                if let Some(on_open) = on_open.take() {
                    on_open(Err(&e));
                }
                return None;
            }
        };
        let recorder = GroupFaceRecorder::open(node_stats, driver, label, producer);
        // `resource-snapshot` — the recorder the loop reports into also spaces each transport
        // message on the loop's own clock, so a node's snapshot counts a group's messages as it
        // counts a unicast session's. Without the feature it is the recorder itself.
        #[cfg(feature = "resource-snapshot")]
        let tap = wz_session_core::multicast_stats::IntervalTap::new(
            recorder.recorder(),
            messages,
            || clock.now_monotonic_us() as u32,
        );
        #[cfg(feature = "resource-snapshot")]
        let drive_recorder = &tap;
        #[cfg(not(feature = "resource-snapshot"))]
        let drive_recorder = recorder.recorder();
        // R2859 — this join's member view, labelled by the bound link as upstream
        // labels a multicast transport's link. A link whose addresses cannot be
        // read keeps no view, and says so, rather than listing members under a
        // group it cannot name.
        let membership_join = membership.and_then(|membership| match driver.group_locators() {
            Ok((src, group)) => Some(membership.open(src, group)),
            Err(e) => {
                log::warn!("{label}: group link has no locators ({e}); its members are not listed");
                None
            }
        });
        let drive = drive_multicast_session_with_membership(
            &mut dispatcher,
            MulticastDriveConfig {
                params,
                tick_ms,
                // production: no iteration budget — the loop runs until the host
                // stops it (R2333) or the link is lost.
                max_iters: None,
            },
            &mut link,
            &clock,
            &mut on_event,
            producer,
            &mut on_members,
            &mut on_group_subs,
            Some(&mut *shutdown),
            drive_recorder,
            membership_join.as_ref().map(|join| &join.membership),
        );
        // The face is reported open once the loop has attached the group's pipeline to
        // `producer`, not when the link is bound: what the host sends the moment it hears the
        // face is up (open-debt item 913 — zenoh-pico's open-time Interest, a put right after
        // the session opens) would otherwise be dropped as unlinked. A loop that ends before it
        // attaches reports the open as it ends, as the bound link did open.
        let outcome = match on_open.take() {
            None => drive.await,
            Some(on_open) => {
                let mut drive = core::pin::pin!(drive);
                let ended = tokio::select! {
                    biased;
                    outcome = &mut drive => Some(outcome),
                    () = producer.linked() => None,
                };
                on_open(Ok(()));
                match ended {
                    Some(outcome) => outcome,
                    None => drive.await,
                }
            }
        };
        // This join's transport ends with its loop, before any re-join opens the
        // next one — and its members with it.
        recorder.close();
        drop(membership_join);
        let Some(delay) = rejoin.wait_for(&outcome) else {
            return Some(outcome);
        };
        log::warn!("{label}: group face lost ({outcome:?}); re-joining in {delay}ms");
        let rejoined = rejoin_group_session(
            &mut dispatcher,
            &new_dispatcher,
            &mut link,
            &clock,
            &mut rejoin,
            shutdown,
            delay,
            |err, retry| log::warn!("{label}: group re-join failed ({err}); retrying in {retry}ms"),
        )
        .await;
        if !rejoined {
            // The host stopped the face while it was down. Report the loss that
            // took it down, not a synthetic stop: nothing re-joined, so no
            // departure was announced on the wire.
            return Some(outcome);
        }
        log::info!("{label}: group face re-joined");
    }
}

/// R2852 — one join's multicast transport in the node registry: opened when the
/// join's loop starts, closed when it ends.
///
/// Closed on DROP rather than only by [`Self::close`], so a face task that is
/// cancelled mid-loop (its stop handle aborting it, or the runtime shutting
/// down) still marks its transport disconnected. Otherwise the registry would
/// report a group this node has left as open for the rest of its life.
#[cfg(feature = "transport-stats")]
struct GroupFaceRecorder {
    stats: Option<MulticastTransportStats>,
    registration: Option<(crate::node_stats::NodeStats, u64)>,
}

#[cfg(feature = "transport-stats")]
impl GroupFaceRecorder {
    /// Open this join's transport in `node_stats`, labelled by `link`. A node
    /// without a registry records nothing; a link whose addresses cannot be
    /// read is not registered, and says so, rather than being counted under a
    /// label that names no link.
    fn open(
        node_stats: Option<&crate::node_stats::NodeStats>,
        link: &impl MulticastLinkDriver,
        label: &'static str,
        producer: &MulticastTxProducer,
    ) -> Self {
        let opened = Self::registered(node_stats, link, label);
        // The group's sends count into this join's transport, or into none: a re-join is a new
        // transport, which counts from zero, and not the one the last join closed.
        producer.count_into(opened.stats.as_ref());
        opened
    }

    fn registered(
        node_stats: Option<&crate::node_stats::NodeStats>,
        link: &impl MulticastLinkDriver,
        label: &'static str,
    ) -> Self {
        let Some(node_stats) = node_stats else {
            return Self {
                stats: None,
                registration: None,
            };
        };
        match MulticastTransportStats::for_link(link) {
            Ok(stats) => {
                let key = node_stats.multicast_opened(&stats);
                Self {
                    stats: Some(stats),
                    registration: Some((node_stats.clone(), key)),
                }
            }
            Err(e) => {
                log::warn!("{label}: group link has no locators ({e}); its traffic is not counted");
                Self {
                    stats: None,
                    registration: None,
                }
            }
        }
    }

    /// What the drive loop records into.
    fn recorder(&self) -> &Option<MulticastTransportStats> {
        &self.stats
    }

    /// Close this join's transport now.
    fn close(self) {}
}

#[cfg(feature = "transport-stats")]
impl Drop for GroupFaceRecorder {
    fn drop(&mut self) {
        if let Some((node_stats, key)) = self.registration.take() {
            node_stats.multicast_closed(key);
        }
    }
}

/// R2852 — without `transport-stats` a face has no counters to register.
#[cfg(not(feature = "transport-stats"))]
struct GroupFaceRecorder;

#[cfg(not(feature = "transport-stats"))]
impl GroupFaceRecorder {
    fn open(
        _node_stats: Option<&crate::node_stats::NodeStats>,
        _link: &impl MulticastLinkDriver,
        _label: &'static str,
        _producer: &MulticastTxProducer,
    ) -> Self {
        GroupFaceRecorder
    }

    fn recorder(&self) -> &() {
        &()
    }

    fn close(self) {}
}

/// R2859 (§5.23 `adminspace-core`) — who is on a group face's group, as the
/// face's own peer table holds it: the handle a node's adminspace reads to list
/// each member in `sessions[]`, the way upstream walks each multicast
/// transport's peers (`zenoh/src/net/runtime/adminspace.rs` @
/// `for mcast_transport in transport_mgr.get_transports_multicast().await {`).
///
/// The drive loop refreshes it from the dispatcher
/// ([`MulticastDispatcher::members`]) whenever the table changes, and a host
/// reads it per GET. Empty while no join is live: upstream deletes a multicast
/// transport whose link fails, so a face that is down between re-joins has no
/// members to report, and a face that never came up has none either.
///
/// Shared by clone. The loop writes from the receive task and a host reads from
/// its own, hence the mutex; one lock covers the member list and the two link
/// locators, so a reader never pairs one join's members with another join's
/// labels.
#[derive(Clone, Default)]
pub struct McastGroupMembership {
    inner: std::sync::Arc<std::sync::Mutex<Option<McastGroupView>>>,
    /// Who hears each change of the members ([`Self::observe`]).
    observer: std::sync::Arc<std::sync::Mutex<Option<McastMembersObserver>>>,
}

/// What a host hears each time a group's members change: the members the live join holds
/// now, the empty list when the join ends. Called on the thread that runs the group's loop,
/// with no lock of the membership held, so it may read the membership back.
pub type McastMembersObserver = std::sync::Arc<dyn Fn(&[MulticastMember]) + Send + Sync>;

/// One member of a group, as a [`McastGroupMembership`] lists it; re-exported so a host
/// reads the list without a dependency of its own on the session core.
pub use wz_session_core::multicast_dispatch::MulticastMember;
/// The zid a [`MulticastMember`] carries, re-exported for the same reason.
pub use wz_session_core::multicast_peer_lost::MulticastPeerId;

impl std::fmt::Debug for McastGroupMembership {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McastGroupMembership")
            .field("view", &self.inner)
            .finish_non_exhaustive()
    }
}

/// One join's view: the group's link, labelled as upstream labels it, and the
/// members its peer table holds.
#[derive(Debug)]
struct McastGroupView {
    /// This node's locator on the group, the address its datagrams leave from
    /// (upstream's multicast link `src`).
    src: String,
    /// The group's locator (upstream's multicast link `dst`, and the row's
    /// `group`).
    group: String,
    members: Vec<wz_session_core::multicast_dispatch::MulticastMember>,
}

impl McastGroupMembership {
    /// A membership with no join live yet.
    pub fn new() -> Self {
        Self::default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut Option<McastGroupView>) -> T) -> T {
        // A poisoned lock means a panic mid-update; the view is still the
        // best this face has, so it is kept, as the stats handle keeps its
        // counts.
        let mut guard = match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        f(&mut guard)
    }

    /// Start a join's view on the link labelled `src` / `group`, with no
    /// member yet. The returned guard ends it.
    ///
    /// Public because a membership with no open join lists nobody, whatever
    /// the loop writes: a host that drives
    /// [`drive_multicast_session_with_membership`] itself, rather than through
    /// a group face, opens the view for its link here. The group face labels
    /// it off the bound UDP link.
    pub fn open(&self, src: String, group: String) -> McastGroupMembershipJoin {
        self.with(|view| {
            *view = Some(McastGroupView {
                src,
                group,
                members: Vec::new(),
            })
        });
        McastGroupMembershipJoin {
            membership: self.clone(),
        }
    }

    /// Replace the members of the live join. No-op while none is live. Crate-visible for the
    /// session tests, which stand in for the drive loop that writes it.
    pub(crate) fn set_members(
        &self,
        members: &[wz_session_core::multicast_dispatch::MulticastMember],
    ) {
        let live = self.with(|view| match view.as_mut() {
            Some(view) => {
                view.members.clear();
                view.members.extend_from_slice(members);
                true
            }
            None => false,
        });
        if live {
            self.announce(members);
        }
    }

    /// Hear every change of the members from now on, in place of any observer heard before:
    /// a membership has one host. Each change is reported with the members the join holds
    /// after it, and the end of the join with none; a host that wants arrivals and departures
    /// compares each list with the one before (zenoh announces a member as a transport of its
    /// own, `zenoh/src/api/connectivity.rs` @
    /// `.broadcast_transport_event(SampleKind::Put, &peer, true);`).
    pub fn observe(&self, observer: McastMembersObserver) {
        *self
            .observer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(observer);
    }

    /// Tell the observer, cloned out of its lock first, so the observer may read this
    /// membership or replace itself.
    fn announce(&self, members: &[wz_session_core::multicast_dispatch::MulticastMember]) {
        let observer = self
            .observer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(observer) = observer {
            observer(members);
        }
    }

    /// The members of the live join, in peer-table order.
    pub fn members(&self) -> Vec<wz_session_core::multicast_dispatch::MulticastMember> {
        self.with(|view| view.as_ref().map(|v| v.members.clone()).unwrap_or_default())
    }

    /// How many members the live join holds: zero while none is live. What a query on the group
    /// counts its remote finals from.
    pub fn member_count(&self) -> usize {
        self.with(|view| view.as_ref().map_or(0, |v| v.members.len()))
    }

    /// The live join's link as `(src, group)` locators, or `None` while no
    /// join is live.
    pub fn link(&self) -> Option<(String, String)> {
        self.with(|view| view.as_ref().map(|v| (v.src.clone(), v.group.clone())))
    }

    /// The live join's members as adminspace `sessions[]` rows, the shape of
    /// upstream's `transport_multicast_peer_to_json`: the member's zid and
    /// role, the group, and one link from this node's locator on the group to
    /// the member's (`io/zenoh-transport/src/multicast/transport.rs` @
    /// `link.dst = p.locator.clone();`).
    #[cfg(feature = "adminspace-core")]
    pub fn admin_peers(&self) -> Vec<wz_admin::adminspace::AdminMulticastPeer> {
        self.with(|view| {
            let Some(view) = view.as_ref() else {
                return Vec::new();
            };
            view.members
                .iter()
                .map(|m| wz_admin::adminspace::AdminMulticastPeer {
                    peer_zid_hex: wz_session_core::zid_hex::zid_to_zenoh_hex(m.peer.as_slice()),
                    whatami: String::from(m.whatami.to_str()),
                    group: Some(view.group.clone()),
                    links: vec![wz_admin::adminspace::AdminLink {
                        src: view.src.clone(),
                        dst: format!("udp/{}", m.locator),
                    }],
                })
                .collect()
        })
    }
}

/// One join's hold on a [`McastGroupMembership`]: ending it (on drop, so a
/// cancelled face task ends it too) empties the view, since the transport that
/// held those members is gone.
#[derive(Debug)]
pub struct McastGroupMembershipJoin {
    membership: McastGroupMembership,
}

impl McastGroupMembershipJoin {
    /// The membership this join writes, which is what the drive loop is
    /// given.
    pub fn membership(&self) -> &McastGroupMembership {
        &self.membership
    }
}

impl Drop for McastGroupMembershipJoin {
    fn drop(&mut self) {
        let had_members = self.membership.with(|view| {
            let had = view.as_ref().is_some_and(|v| !v.members.is_empty());
            *view = None;
            had
        });
        // The members left with the transport that held them; a join that held none changed
        // nothing an observer was told.
        if had_members {
            self.membership.announce(&[]);
        }
    }
}

/// R2376 (open-debt item 15, `session-reconnect`) — the group face's REJOIN
/// pacing, which every group face's loop (`spawn_group_face`) follows.
///
/// # What was missing
///
/// Both group faces bound their socket ONCE, outside their drive loop, and
/// returned the loop's [`MulticastOutcome`] straight to the host. So a
/// `LinkLost` — an interface going down and coming back, the ordinary case this
/// exists for — ended the face for the lifetime of the process. Nothing
/// re-joined, and nothing said so beyond one log line from a task that was
/// already gone.
///
/// pico does the opposite at the same point: `_zp_multicast_failed_result`
/// (`vendor/zenoh-pico/src/transport/multicast/lease.c`) clears the transport
/// and arms `_z_client_reopen_task_fn` — the SAME reopen task its unicast lease
/// failure arms — which re-enters `_z_open` and rebuilds the multicast
/// transport. The retry is the identical 1s re-arm.
///
/// # Why a struct beside the loop
///
/// What it holds is the DECISION — is this outcome worth re-joining for, and
/// how long should the face wait first — apart from the loop that acts on it.
/// R2850 made the loop itself one (`spawn_group_face`, which every group face
/// now runs); the decision stays its own type because the WHICH half is shared
/// further still, with the MCU profile (see [`Self::wait_for`]).
///
/// # Why it is public, and why it does not log
///
/// A host that drives its OWN group loop rather than a router face — the AP
/// demo's `--sessions` group session is one — has the same obligation to
/// re-join, and a private copy of this schedule there would be the second
/// transcription R311y786 exists to prevent. So the type and its wait
/// ([`rejoin_group_session`]) are public, and neither reports anything: a face
/// writes `log` lines, a demo session writes the lines a harness waits on,
/// and the schedule must not choose between them.
#[derive(Debug)]
pub struct GroupRejoin {
    period: crate::retry_period::RetryPeriod,
}

impl Default for GroupRejoin {
    fn default() -> Self {
        Self::new()
    }
}

impl GroupRejoin {
    /// The face's retry schedule. zenoh's own shipped default — 1000 / 4000 /
    /// x2 — rather than pico's flat 1s, and the divergence is deliberate: a
    /// multicast face re-joins by re-binding a SOCKET, so a down interface
    /// makes every attempt fail at the same syscall. pico's flat re-arm is a
    /// per-session task on a device with one link; a router holding a group
    /// face on a flapping NIC would spin at 1 Hz for as long as the outage
    /// lasts. Growth bounded by the same 4s ceiling upstream uses keeps the
    /// worst-case rejoin latency inside the 5s group lease.
    pub fn new() -> Self {
        Self {
            period: crate::retry_period::RetryPolicy::ZENOH_DEFAULT.period(),
        }
    }

    /// Whether `outcome` is worth re-joining for, and the wait before trying.
    ///
    /// R2560 — the WHICH half is no longer decided here. It is
    /// [`MulticastOutcome::warrants_rejoin`], beside the enum, because the MCU
    /// profile produces the same terminals and could not reach this crate to
    /// ask. What stays here is the WAIT, which is this runtime's own: a tokio
    /// sleep paced by [`crate::retry_period::RetryPeriod`], against the coop
    /// loop's very different answer. Splitting it that way is what makes "the
    /// two loops cannot drift" true of all THREE consumers rather than of the
    /// two that happen to live in this crate.
    pub fn wait_for(&mut self, outcome: &MulticastOutcome) -> Option<u64> {
        if !outcome.warrants_rejoin() {
            return None;
        }
        Some(self.period.next_ms())
    }

    /// The wait after a failed re-BIND, which is the same schedule: a join that
    /// cannot be installed is the same outage as a link that dropped, and
    /// giving up here would leave the face permanently absent for a transient
    /// `ENETDOWN` — precisely the defect this type removes, one syscall over.
    pub fn wait_for_bind_failure(&mut self) -> u64 {
        self.period.next_ms()
    }
}

/// R2376 — wait out `first_delay`, then bring a FRESH session of the group face
/// up over `link`, retrying until it comes back or the host stops it.
///
/// Each attempt replaces `dispatcher` with `new_dispatcher()` and opens it as
/// the first join was opened ([`open_multicast_session`]): its
/// `multicast.create` asks for the link, `link` binds again, and the machine
/// hears whether it came up. A fresh session because the previous one is in
/// its final Stopped state, and its peer table described members reached over
/// the link that died. The bind is the CALLER's own, carried by `link`: the
/// faces bind differently (RX installs the group membership, TX takes an
/// ephemeral port and pins `IP_MULTICAST_IF`), and a third kind of face needs
/// no arm added here.
///
/// Returns `false` when the host stopped the face while it was down, which is
/// the caller's signal to report the ORIGINAL loss rather than a re-join it
/// never made; `true` when `dispatcher` is a Running session over the open
/// `link`. Sleeping is RACED against the stop signal rather than serialized
/// after it, so a shutdown during a long outage is observed at the signal
/// instead of one backoff later — a face that ignores its stop until its next
/// retry is a host that cannot shut down promptly, and the delay grows. The
/// re-open is raced the same way: the wait is the long half, but a stop that a
/// slow bind could hold off is still a stop the host asked for and did not get.
///
/// The link type is the caller's (`D`), so a host whose group runs over
/// something other than the UDP group link — a test's in-memory link, for one
/// — re-joins through this same wait. `on_open_failure` hears each failed
/// re-open with the wait before the next try; it is where a caller reports it.
#[allow(clippy::too_many_arguments)]
pub async fn rejoin_group_session<D, B, Fut, N, T, R, Grow: TableGrowth, const MAX_PEERS: usize>(
    dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow>,
    mut new_dispatcher: N,
    link: &mut MulticastLink<D, B>,
    clock: &T,
    rejoin: &mut GroupRejoin,
    shutdown: &mut tokio::sync::watch::Receiver<bool>,
    first_delay: u64,
    mut on_open_failure: R,
) -> bool
where
    D: MulticastLinkDriver,
    B: FnMut() -> Fut,
    Fut: core::future::Future<Output = std::io::Result<D>>,
    N: FnMut() -> MulticastDispatcher<MAX_PEERS, Grow>,
    T: TimeSource,
    R: FnMut(&std::io::Error, u64),
{
    let mut delay = first_delay;
    loop {
        tokio::select! {
            _ = clock.sleep(delay) => {}
            // `changed()` errors only when every sender is gone, which is the
            // host dropping the face's stop handle — the RAII half of
            // `McastFaceStop`, and just as much a stop as a signalled one.
            _ = shutdown.changed() => return false,
        }
        *dispatcher = new_dispatcher();
        let opened = tokio::select! {
            opened = open_multicast_session(dispatcher, link) => opened.map(|_| ()),
            _ = shutdown.changed() => return false,
        };
        match opened {
            Ok(()) => return true,
            Err(e) => {
                delay = rejoin.wait_for_bind_failure();
                on_open_failure(&e, delay);
            }
        }
    }
}

/// R2850 (open-debt item 821) — a router's face on a multicast group, BOTH
/// directions: what the router forwards into the group, and what the group's
/// members send it, over ONE socket and ONE drive loop.
///
/// It replaces the pair `spawn_router_mcast_egress` + `spawn_router_mcast_ingress`
/// a router used to spawn for one group. Those were two members under one zid —
/// two sockets, so two source addresses; two dispatchers, so two SN states; two
/// JOIN beacons, the ingress one advertising an SN it never sent from — and
/// upstream, which keys a multicast peer by its locator, admitted the router
/// twice. See `spawn_group_face` for the pin.
///
/// The link is upstream's shape ([`UdpDriver::bind_multicast_link`](crate::UdpDriver::bind_multicast_link)):
/// the group is read on a joined socket carrying every `#join=` membership,
/// and everything the face sends — beacons and forwarded data — leaves from
/// one send socket, which keeps the egress interface pin, `#bind=`, the hop
/// limit and the DSCP mark the old egress face honoured. One sending socket is
/// one source address, which is what makes the face one member.
///
/// What the fields carry:
///
/// - `outbound` — the group's producer, what the caller hands to
#[cfg_attr(
    feature = "router-multicast-faces",
    doc = "   [`attach_mcast_group`](crate::router_forward::RouterForwarder::attach_mcast_group);"
)]
#[cfg_attr(
    not(feature = "router-multicast-faces"),
    doc = "   `attach_mcast_group`;"
)]
///   a routed `Push` is pushed onto the group's pipeline through it, minting the
///   group SN (the `multicast_tx` SSOT, R2937).
/// - `ingress` — each admitted `Push` and `Request` a member sent (R2734 says why
///   those two of the seven kinds), for the accept loop to fold into the `!Send`
///   forwarder.
/// - `members` — the on-group ROUTER member set, on change (I3b, the
///   Designated-Router election candidates).
/// - `group_subs` — the deduped group-subscriber key expressions, on change (sub
///   plane, S2 — advertised into the unicast mesh).
/// - `membership` — every member on the group, read on demand (R2859 — the
///   adminspace `sessions[]` rows).
/// - `stop` — the face's stop handle (R2333).
///
/// SELF-ECHO is handled by construction: the face's own traffic loops back with
/// its own zid and the RX self-zid gate drops it, so the router never admits
/// itself and never self-delivers.
#[cfg(all(
    feature = "transport-multicast",
    feature = "transport-link-udp",
    feature = "routing-accept",
    feature = "codec-push"
))]
pub struct RouterMcastGroup {
    /// The group's producer.
    pub outbound: MulticastTxProducer,
    /// What the group's members sent this router.
    pub ingress: tokio::sync::mpsc::UnboundedReceiver<crate::accept_loop::McastIngressItem>,
    /// The on-group router member set, on change.
    pub members: tokio::sync::mpsc::UnboundedReceiver<Vec<Vec<u8>>>,
    /// The group-subscriber key expressions, on change.
    pub group_subs: tokio::sync::mpsc::UnboundedReceiver<Vec<String>>,
    /// R2859 — every member on the group, of any role, as the face's peer
    /// table holds them: what the node's adminspace lists in `sessions[]`.
    /// Unlike `members`, a view read on demand rather than a stream of changes.
    pub membership: McastGroupMembership,
    /// `resource-snapshot` — the meter of the transport messages the group delivers, which the
    /// face's task feeds across its re-joins. The router reads it for its snapshot
    /// ([`Self::message_reading`]) and retires it into the node's
    /// [`ReceiveLedger`](wz_session_core::resource_snapshot::ReceiveLedger) when it leaves the
    /// group.
    #[cfg(feature = "resource-snapshot")]
    pub messages: std::sync::Arc<wz_session_core::interval_meter::BuildIntervalMeter>,
    /// The face's stop handle.
    pub stop: McastFaceStop,
}

#[cfg(all(
    feature = "transport-multicast",
    feature = "transport-link-udp",
    feature = "routing-accept",
    feature = "codec-push",
    feature = "resource-snapshot"
))]
impl RouterMcastGroup {
    /// What the group's face has counted of the messages its members sent, cumulative.
    pub fn message_reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        self.messages.reading()
    }
}

/// R2850 (open-debt item 821) — spawn a router's [`RouterMcastGroup`] face.
///
/// Gated on `routing-accept` and `codec-push` beside the multicast link: the
/// ingress channel is the accept loop's
/// [`FaceSources::mcast_ingress`](crate::accept_loop::FaceSources) item, and the
/// fold matches `NetworkMessage::Push`. A build without them still has
/// [`spawn_router_mcast_egress`] for a host that only forwards into a group.
///
/// `opts` is the group locator's `#iface=`, `ttl`, `join`, `bind` and `dscp`
/// (R311y454 / R311y832 / R2791): on this one socket `iface` selects both the
/// membership's interface and the egress interface, and each extra `join` is a
/// further membership on it, so one bound port serves several groups. `group`
/// is either family (R2584).
///
/// The loop runs on the RECEIVE subsystem: it reads, decodes and dispatches
/// every member's traffic, which is where a group face spends its time, and
/// sends only what the router forwards
/// (`io/zenoh-transport/src/multicast/link.rs` @ `ZRuntime::RX.spawn(async move {`).
///
/// R2852 — `node_stats` is the node's registry, when it keeps one: the face is
/// ONE multicast transport in it per join, with a partition per member, which
/// is what a zenoh router's registry holds for its group.
#[cfg(all(
    feature = "transport-multicast",
    feature = "transport-link-udp",
    feature = "routing-accept",
    feature = "codec-push"
))]
pub fn spawn_router_mcast_group(
    group: impl Into<core::net::IpAddr>,
    port: u16,
    profile: RouterGroupProfile,
    opts: crate::McastGroupOptions,
    node_stats: Option<crate::node_stats::NodeStats>,
) -> RouterMcastGroup {
    use wz_session_core::network_message::NetworkMessage;

    use crate::accept_loop::{McastIngressBody, McastIngressItem};

    /// What the forwarder is handed of a message a member sent: a Push or a Query, and nothing of
    /// any other kind.
    fn ingress_body(msg: &NetworkMessage) -> Option<McastIngressBody> {
        match msg {
            NetworkMessage::Push(push) => Some(McastIngressBody::Push((**push).clone())),
            NetworkMessage::Request(request) => {
                Some(McastIngressBody::Request((**request).clone()))
            }
            _ => None,
        }
    }

    let group: core::net::IpAddr = group.into();
    let membership = McastGroupMembership::new();
    let outbound = MulticastTxProducer::new();
    let (ingress_tx, ingress) = tokio::sync::mpsc::unbounded_channel::<McastIngressItem>();
    // Item 751 — see the fold below: the member the next `Poll` is from.
    let mut source: Option<wz_session_core::driver_loop::MulticastPeerId> = None;
    let (members_tx, members) = tokio::sync::mpsc::unbounded_channel::<Vec<Vec<u8>>>();
    let (group_subs_tx, group_subs) = tokio::sync::mpsc::unbounded_channel::<Vec<String>>();
    // The meter of what this group delivers: the face's task feeds it, and the router that holds
    // the group reads it for the node's snapshot and retires it when the group is left.
    #[cfg(feature = "resource-snapshot")]
    let messages = std::sync::Arc::new(wz_session_core::interval_meter::BuildIntervalMeter::new());
    #[cfg(feature = "resource-snapshot")]
    let messages_for_face: GroupMessages = Some(std::sync::Arc::clone(&messages));
    #[cfg(not(feature = "resource-snapshot"))]
    let messages_for_face: GroupMessages = None;
    let stop = spawn_group_face(
        WzRuntime::Rx.handle(),
        "router multicast group",
        router_group_params(profile),
        opts,
        node_stats,
        Some(membership.clone()),
        messages_for_face,
        move |opts| {
            Box::pin(crate::UdpDriver::bind_multicast_link(
                group,
                port,
                opts.as_socket_config(),
            ))
        },
        // Fold each admitted Push — and, since R2734, each admitted Query —
        // to the peer-loop task. A closed receiver (peer loop gone) drops
        // the item: fire-and-forget, matching the egress helper's group-sink
        // contract.
        //
        // R2734 — THE QUERY ARM, AND WHY IT IS NOT ALL SEVEN KINDS.
        // Upstream's multicast transport filters no kind on the way to the
        // per-peer face, so the count here used to be 2 of 7 against its 7.
        // But measuring what each kind would REACH showed the router
        // declines a source-only face at every other entry point, each for
        // a stated reason: a group peer's subscriptions already travel by
        // `MulticastDispatcher` (and are advertised through
        // `set_mcast_group_subs`), its Interests would be answered into a
        // face with no send seam, and its Responses can match no pending
        // query because no Request was ever sent to that face. Forwarding
        // those would be wiring that dies one call later.
        // A Query is the one kind with an effect wz was missing -- it runs
        // a local queryable -- and Oam is out of scope, feeding upstream's
        // linkstate machinery, which this plane does not own.
        // Declarations are still not folded: they are handled per peer
        // upstream of here, in the dispatcher.
        move |event: IterationEvent<'_, '_>| {
            // Item 751 — the member the next frame's records are from, named by the RX
            // dispatch just before them, so a frame can never be attributed to the member
            // before it.
            if let IterationEvent::MulticastSource(member) = event {
                source = Some(member);
                return;
            }
            // A Push or a Query the group lent where its frame lies, made its owned message for
            // the forwarder. The member named before the frame sent each of its records, so the
            // name is read and not taken.
            if let IterationEvent::InPlace(record) = event {
                use wz_session_core::driver_loop::RecordKind;
                if !matches!(record.kind(), RecordKind::Push | RecordKind::Request) {
                    return;
                }
                if let Some(body) = record.to_message().as_ref().and_then(ingress_body) {
                    let _ = ingress_tx.send(McastIngressItem {
                        body,
                        reliable: record.reliable(),
                        priority: record.priority(),
                        from: source,
                    });
                }
            }
        },
        outbound.clone(),
        // §5.21 router-multicast-faces (I3b) — on a membership change, relay the
        // raw on-group ROUTER zid bytes to the forwarder (via the accept loop).
        // The forwarder's `set_mcast_group_members` converts to `Zid`, keeping
        // the routing-graph type off the accept-loop channel so a
        // `routing-accept` build (which does not link `wz-routing-graph`) still
        // compiles. A closed receiver (accept loop gone) is fire-and-forget.
        move |members: &[Vec<u8>]| {
            let _ = members_tx.send(members.to_vec());
        },
        // §5.21 router-multicast-faces (sub plane, S2) — on a group-subscriber
        // change, relay the deduped keyexpr aggregate to the forwarder (via the
        // accept loop). `set_mcast_group_subs` diffs it and advertises/withdraws
        // the group's interest into the unicast mesh. Fire-and-forget on a closed
        // receiver (accept loop gone), matching the member relay.
        move |subs: &[String]| {
            let _ = group_subs_tx.send(subs.to_vec());
        },
    );
    RouterMcastGroup {
        outbound,
        ingress,
        members,
        group_subs,
        membership,
        #[cfg(feature = "resource-snapshot")]
        messages,
        stop,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::collections::VecDeque;

    // R311mn (B2) — the inbound frame-parse helpers are consumed only by the
    // wire-codec-gated round-trip tests (the queryable-reply, liveliness-token,
    // queued-push, and fragment tests). A bare `transport-multicast` test build
    // (no `codec-push` / reply / token plane) compiles none of those, so gate
    // the imports to the union of feature subsets that actually use them to
    // keep that subset unused-import clean.
    #[cfg(any(
        feature = "codec-push",
        all(feature = "query-queryable", feature = "codec-response-final"),
        feature = "liveliness-token"
    ))]
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    use wz_session_core::link::{LostCause, RxFrame, TxFrame};
    use wz_session_core::multicast_dispatch::MulticastConfig;
    use wz_session_core::reliability::Reliability;
    use wz_session_core::session_fsm_multicast::SessionFsmMulticastState;
    // `decode_join` is asserted only in the `codec-push`-gated next-SN test and
    // the fragment-TX block (which also requires `codec-push`).
    #[cfg(feature = "codec-push")]
    use wz_session_core::multicast_join::decode_join;
    use wz_session_core::multicast_params::MulticastParams;
    use wz_session_core::multicast_peer::MulticastPeerState;
    #[cfg(any(
        feature = "codec-push",
        all(feature = "query-queryable", feature = "codec-response-final"),
        feature = "liveliness-token"
    ))]
    use wz_session_core::network_message::parse_frame_payload;
    use wz_session_core::wire_const;
    use wz_session_core::WhatAmI;

    use crate::runtime_impl::TokioTime;

    /// A distinct peer source address (the addr-keyed peer-table primary key).
    fn src(port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), port)
    }

    fn params(zid: &[u8]) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: wz_session_core::session_zid::SessionZid::new(zid)
                .expect("a 1 to 16 byte zid, not all zero"),
            lease_ms: 5_000,
            join_interval_ms: 1,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: wz_session_core::policy::SessionPolicy::of_original(
                wz_session_core::policy::Original::Zenoh,
            ),
            limits: wz_session_core::limits::SessionLimits::BUILD,
        }
        .under_rule(GroupJoinRule::Pico)
        .expect("zenoh-pico's rule of the JOIN, which every build holds")
    }

    /// A fresh announcer's JOIN datagram (both advertised next SNs = 0) —
    /// the membership fixtures only need SOME valid beacon.
    fn join0(p: &MulticastParams) -> Vec<u8> {
        encode_join(
            p,
            &MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res)),
        )
    }

    /// A fake in-memory link driver: replays queued inbound datagrams,
    /// captures sent frames, and (once drained) parks so the loop falls to
    /// the sweep tick. Lets the async drive loop be exercised deterministically
    /// without a real multicast socket (mirrors how the scouting unit tests
    /// cover the deterministic logic; the real-socket path is Layer M).
    struct FakeDriver {
        /// Queued inbound datagrams, each with its source address (the
        /// multicast peer key).
        inbound: VecDeque<(Vec<u8>, SocketAddr)>,
        /// R2929 — every datagram written, by the driver or by its send half
        /// on the loop's transmit task.
        log: SentLog,
        lost: bool,
        /// Refuse [`LinkDriver::open`]: a link that was bound but cannot be
        /// brought up.
        refuses_open: bool,
    }

    /// The written datagrams, shared between a [`FakeDriver`] and its send
    /// half.
    #[derive(Clone, Default)]
    struct SentLog {
        written: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
        /// R2929 — when set, the send half writes nothing until the gate
        /// opens: a link whose writes do not complete, so its lanes fill.
        gate: Option<std::sync::Arc<tokio::sync::Semaphore>>,
    }

    impl SentLog {
        /// A log whose send half is held shut until `gate` has permits. Its
        /// one user is the congestion fixture, which pushes Puts.
        #[cfg(feature = "codec-push")]
        fn gated(gate: std::sync::Arc<tokio::sync::Semaphore>) -> Self {
            Self {
                written: Default::default(),
                gate: Some(gate),
            }
        }

        fn push(&self, datagram: &[u8]) {
            self.written
                .lock()
                .expect("sent log")
                .push(datagram.to_vec());
        }

        /// What has been written so far, in the order it was written.
        fn sent(&self) -> Vec<Vec<u8>> {
            self.written.lock().expect("sent log").clone()
        }
    }

    impl MulticastDatagramSender for SentLog {
        fn send(
            &self,
            datagram: &[u8],
        ) -> impl core::future::Future<Output = std::io::Result<()>> + Send {
            let log = self.clone();
            let datagram = datagram.to_vec();
            async move {
                if let Some(gate) = &log.gate {
                    let _open = gate.acquire().await.expect("gate never closes");
                }
                log.push(&datagram);
                Ok(())
            }
        }
    }

    impl FakeDriver {
        fn with(inbound: impl IntoIterator<Item = (Vec<u8>, SocketAddr)>) -> Self {
            Self {
                inbound: inbound.into_iter().collect(),
                log: SentLog::default(),
                lost: false,
                refuses_open: false,
            }
        }

        /// This fake as a session's [`MulticastLink`], and the log of what it
        /// writes, which outlives the link's release. Its bind yields this
        /// driver to the first open and refuses every later one, as a port
        /// already bound would.
        fn into_link(self) -> (FakeLink, SentLog) {
            let log = self.log.clone();
            let mut unbound = Some(self);
            let bind: FakeBind = Box::new(move || {
                core::future::ready(unbound.take().ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::AddrInUse, "a fake link binds once")
                }))
            });
            (MulticastLink::new(bind), log)
        }

        /// [`Self::with`] as a session's link, for a test that reads nothing
        /// of what the link writes.
        fn link_with(inbound: impl IntoIterator<Item = (Vec<u8>, SocketAddr)>) -> FakeLink {
            Self::with(inbound).into_link().0
        }
    }

    /// The bind of a fake link, boxed so the link's type has a name.
    type FakeBind = Box<dyn FnMut() -> core::future::Ready<std::io::Result<FakeDriver>> + Send>;

    /// A session's link over a [`FakeDriver`].
    type FakeLink = MulticastLink<FakeDriver, FakeBind>;

    impl MulticastLinkDriver for FakeDriver {
        type Sender = SentLog;

        fn datagram_sender(&self) -> std::io::Result<SentLog> {
            Ok(self.log.clone())
        }

        /// A fake has no socket, so it names the loopback member and group the
        /// Layer M witnesses use.
        fn group_locators(&self) -> std::io::Result<(String, String)> {
            Ok((
                "udp/127.0.0.1:7449".to_string(),
                "udp/224.0.0.224:7449".to_string(),
            ))
        }
    }

    impl LinkDriver for FakeDriver {
        async fn open(&mut self) -> std::io::Result<()> {
            if self.refuses_open {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AddrNotAvailable,
                    "the group cannot be joined",
                ));
            }
            Ok(())
        }
        async fn send(
            &mut self,
            frame: &TxFrame<'_>,
            _reliability: Reliability,
        ) -> std::io::Result<()> {
            self.log.push(frame.bytes);
            Ok(())
        }
        async fn close(&mut self) -> std::io::Result<()> {
            Ok(())
        }
        async fn poll_event(&mut self) -> LinkEvent {
            if self.lost {
                return LinkEvent::Lost {
                    cause: LostCause::PeerClosed,
                };
            }
            if let Some((dg, src)) = self.inbound.pop_front() {
                // A multicast datagram carries its source address.
                return LinkEvent::Rx(RxFrame::with_src(dg, src));
            }
            // Drained: never resolve so `select!` always takes the sweep
            // tick, advancing the loop to its iteration budget.
            core::future::pending().await
        }
    }

    /// R2938 — a router's group face builds its pipeline from the operator's
    /// transmission queue, lane sizes and both congestion waits, as upstream's
    /// multicast link builds its pipeline from the transport manager's one
    /// configuration. Every field differs from the default, so a face that
    /// took the defaults cannot pass.
    #[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
    #[test]
    fn a_router_group_face_takes_the_operators_transmission_queue() {
        use wz_session_core::session_init_params::TxQueueConf;
        let operator = TxQueueConf {
            sizes: [3; wz_session_core::qos::Priority::NUM],
            wait_before_drop_us: 7,
            max_wait_before_drop_fragments_us: 13,
            wait_before_close_us: 11,
            ..TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            )
        };
        assert_ne!(
            operator,
            TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD
            )
        );
        let group = router_group_params(RouterGroupProfile {
            zid: [0x0A].into(),
            qos: true,
            compression: true,
            tx_queue: operator,
            link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
            beacon: GroupBeacon {
                lease_ms: 5_000,
                join_interval_ms: 100,
                seq_num_res: 0x02,
                req_id_res: 0x02,
                batch_size: 2_048,
            },
            max_sessions: None,
            policy: wz_session_core::policy::SessionPolicy::of_original(
                wz_session_core::policy::Original::Zenoh,
            ),
            limits: wz_session_core::limits::SessionLimits::BUILD,
        });
        assert_eq!(group.tx_queue, operator);
        assert!(group.is_qos);
        assert!(group.compression);
        assert_eq!(group.zid, [0x0A]);
    }

    /// The beacon of a router's group face is the one the node's configuration states, every
    /// field of it: a member compares the resolutions and the batch size with its own and ignores
    /// a beacon whose differ, so a face that stated fixed values was never heard by a member
    /// configured otherwise, upstream's peer with its 8,192-byte multicast batch among them.
    #[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
    #[test]
    fn a_router_group_face_beacons_what_the_node_states() {
        let beacon = GroupBeacon {
            lease_ms: 10_000,
            join_interval_ms: 2_500,
            seq_num_res: 0x01,
            req_id_res: 0x03,
            batch_size: 8_192,
        };
        let group = router_group_params(RouterGroupProfile {
            zid: [0x0B].into(),
            qos: false,
            compression: false,
            tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
            beacon,
            max_sessions: Some(9),
            policy: wz_session_core::policy::SessionPolicy::of_original(
                wz_session_core::policy::Original::Zenoh,
            ),
            limits: wz_session_core::limits::SessionLimits::BUILD,
        });
        // The rule is the snapshot's, zenoh's own where the build's domain holds it.
        let rule = if wz_session_core::multicast_dispatch::ZENOH_JOIN_RULE_BUILT {
            GroupJoinRule::Zenoh
        } else {
            GroupJoinRule::Pico
        };
        assert_eq!(group.join_rule(), rule);
        assert_eq!(group.max_sessions, Some(9), "the node's member cap");
        assert_eq!(
            (
                group.lease_ms,
                group.join_interval_ms,
                group.seq_num_res,
                group.req_id_res,
                group.batch_size
            ),
            (10_000, 2_500, 0x01, 0x03, 8_192)
        );
    }

    /// A router's group face carries the node's snapshot to its drive loop, its writer and its
    /// session, not the build's: each value of `multicast-loopback` that sets the socket, and so
    /// is not upstream's, is selected into the profile where the domain allows it and read back
    /// from the group's parameters.
    #[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
    #[test]
    fn a_router_group_face_carries_the_nodes_snapshot() {
        use wz_session_core::policy::{MulticastLoopback, SessionPolicy};
        for value in [MulticastLoopback::On, MulticastLoopback::Off] {
            let mut policy = SessionPolicy::defaults();
            if policy.select_multicast_loopback(value).is_err() {
                continue;
            }
            let group = router_group_params(RouterGroupProfile {
                zid: [0x0C].into(),
                qos: false,
                compression: false,
                tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                    &policy,
                    &wz_session_core::limits::SessionLimits::BUILD,
                ),
                link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
                beacon: GroupBeacon {
                    lease_ms: 5_000,
                    join_interval_ms: 100,
                    seq_num_res: 0x02,
                    req_id_res: 0x02,
                    batch_size: 2_048,
                },
                max_sessions: None,
                policy,
                limits: wz_session_core::limits::SessionLimits::BUILD,
            });
            assert_eq!(group.policy, policy, "{value:?}");
            assert_eq!(group.policy.multicast_loopback(), value);
        }
    }

    /// A group's drive loop builds its reassembly from the snapshot its parameters carry, not
    /// from the build: each value of `reassembly-pool-overflow` the domain allows is selected
    /// into the parameters and is what a full pool does, and the group's
    /// `transport/link/rx/max_message_size` bounds its chains.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_group_reassembles_as_its_snapshot_says() {
        use wz_session_core::policy::ReassemblyPoolOverflow;
        use wz_session_core::reassembly_dispatch::PoolOverflow;
        for value in [
            ReassemblyPoolOverflow::Reject,
            ReassemblyPoolOverflow::DiagnosticEvent,
            ReassemblyPoolOverflow::OldestWins,
        ] {
            let mut group = params(&[0xAA, 0xBB]);
            if group.policy.select_reassembly_pool_overflow(value).is_err() {
                continue;
            }
            group.link_rx.max_message_size = 4_096;
            let cfg = group_reassembly_config(&group);
            assert_eq!(
                cfg.pool_overflow,
                PoolOverflow::of_policy(value),
                "{value:?}"
            );
            assert_eq!(cfg.max_message_bytes, 4_096);
        }
    }

    /// R2376 — a LOST group face is worth re-joining, and the wait grows.
    ///
    /// The GROWTH is asserted, not just the presence of a wait: a schedule that
    /// returned its initial period forever would satisfy "there is a delay"
    /// while re-binding at 1 Hz through an outage, which is the behaviour the
    /// zenoh-default schedule was chosen over pico's flat re-arm to avoid.
    #[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
    #[test]
    fn a_lost_group_face_is_rejoined_on_a_growing_schedule() {
        let mut rejoin = GroupRejoin::new();
        let first = rejoin
            .wait_for(&MulticastOutcome::LinkLost(LostCause::PeerClosed))
            .expect("a lost link is re-joined");
        let second = rejoin
            .wait_for(&MulticastOutcome::LinkLost(LostCause::OsError(0)))
            .expect("a second loss is re-joined too");
        assert_eq!(first, 1000, "zenoh's shipped period_init_ms");
        assert!(
            second > first,
            "the wait must GROW across consecutive losses ({first}ms then \
             {second}ms); a flat schedule re-binds at 1 Hz for the whole outage"
        );
    }

    /// R2376 — the two outcomes that are NOT link failures must not re-join.
    ///
    /// This is the arm that makes the face stoppable at all: `Stopped` is the
    /// host's own signal (R2333 wired it), and a re-join on it would produce a
    /// face that cannot be shut down — a strictly worse defect than the one the
    /// re-join fixes. `IterationLimit` is the test guard, which production never
    /// arms; honouring it would make a bounded test loop unbounded.
    #[cfg(all(feature = "transport-multicast", feature = "transport-link-udp"))]
    #[test]
    fn a_stopped_or_bounded_face_is_not_rejoined() {
        let mut rejoin = GroupRejoin::new();
        assert_eq!(
            rejoin.wait_for(&MulticastOutcome::Stopped),
            None,
            "the host asked this face to stop; re-joining would make it unstoppable"
        );
        assert_eq!(
            rejoin.wait_for(&MulticastOutcome::IterationLimit),
            None,
            "the bounded test guard ended the loop; re-joining would unbound it"
        );
    }

    /// A group face whose width of sequence numbers the build's `sn-resolution` domain leaves out
    /// never comes up: nothing is bound, its host hears the refusal as an invalid input, and no
    /// loop runs. A width the domain holds goes on to the bind.
    #[tokio::test]
    async fn a_group_face_of_a_width_outside_the_domain_is_never_bound() {
        use wz_session_core::policy::SnResolution;
        use wz_session_core::policy_binding::PolicyValue;

        for width in SnResolution::WIDTHS {
            let mut group = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
            group.seq_num_res = width.wire_code();
            let mut binds = 0u32;
            let mut opened = None;
            let (_signal, mut shutdown) = tokio::sync::watch::channel(false);
            let outcome = serve_group_face(
                GroupFaceSpec {
                    label: "width",
                    params: &group,
                    tick_ms: 5,
                    node_stats: None,
                    membership: None,
                    scope_members: false,
                    messages: None,
                },
                || {
                    binds += 1;
                    async { Err::<FakeDriver, _>(std::io::Error::other("no link in this test")) }
                },
                GroupFaceSeams {
                    on_event: |_: IterationEvent<'_, '_>| {},
                    on_members: |_: &[Vec<u8>]| {},
                    on_group_subs: |_: &[String]| {},
                },
                &MulticastTxProducer::new(),
                &mut shutdown,
                |result: Result<(), &std::io::Error>| {
                    opened = Some(result.map_err(std::io::Error::kind));
                },
            )
            .await;
            assert!(outcome.is_none(), "{}: no loop ran", width.id());
            if <SnResolution as PolicyValue>::DOMAIN.contains(width) {
                assert!(binds > 0, "{}: a held width is bound", width.id());
                assert!(
                    matches!(opened, Some(Err(kind)) if kind != std::io::ErrorKind::InvalidInput),
                    "{}: the host hears the bind's failure",
                    width.id()
                );
            } else {
                assert_eq!(binds, 0, "{}: nothing is bound", width.id());
                assert_eq!(
                    opened,
                    Some(Err(std::io::ErrorKind::InvalidInput)),
                    "{}: the host hears the refusal",
                    width.id()
                );
            }
        }
    }

    /// A group face whose `datagram-fragment-pacing` policy is on and whose limits leave the burst
    /// or the gap at 0, which states none, never comes up: nothing is bound and its host hears the
    /// refusal as an invalid input. With both stated it goes on to the bind (the CONTROL). Turned
    /// red by a face that starts without asking `fragment_pacing::admit` (`serve_group_face`),
    /// whose transmit task would pace on a number nobody stated. A build whose domains leave a
    /// value out skips it.
    #[tokio::test]
    async fn a_group_face_under_pacing_that_states_no_burst_or_gap_is_never_bound() {
        use wz_session_core::policy::DatagramFragmentPacing;

        for (burst, gap_us, stated) in [(4, 1_000, true), (0, 1_000, false), (4, 0, false)] {
            let mut group = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
            if group
                .policy
                .select_datagram_fragment_pacing(DatagramFragmentPacing::On)
                .is_err()
                || group.limits.select_datagram_fragment_burst(burst).is_err()
                || group
                    .limits
                    .select_datagram_fragment_gap_us(gap_us)
                    .is_err()
            {
                return;
            }
            let mut binds = 0u32;
            let mut opened = None;
            let (_signal, mut shutdown) = tokio::sync::watch::channel(false);
            let outcome = serve_group_face(
                GroupFaceSpec {
                    label: "pacing",
                    params: &group,
                    tick_ms: 5,
                    node_stats: None,
                    membership: None,
                    scope_members: false,
                    messages: None,
                },
                || {
                    binds += 1;
                    async { Err::<FakeDriver, _>(std::io::Error::other("no link in this test")) }
                },
                GroupFaceSeams {
                    on_event: |_: IterationEvent<'_, '_>| {},
                    on_members: |_: &[Vec<u8>]| {},
                    on_group_subs: |_: &[String]| {},
                },
                &MulticastTxProducer::new(),
                &mut shutdown,
                |result: Result<(), &std::io::Error>| {
                    opened = Some(result.map_err(std::io::Error::kind));
                },
            )
            .await;
            assert!(outcome.is_none(), "{burst}/{gap_us}: no loop ran");
            if stated {
                assert!(binds > 0, "CONTROL: a face that states both is bound");
                assert!(
                    matches!(opened, Some(Err(kind)) if kind != std::io::ErrorKind::InvalidInput),
                    "CONTROL: the host hears the bind's failure"
                );
            } else {
                assert_eq!(binds, 0, "{burst}/{gap_us}: nothing is bound");
                assert_eq!(
                    opened,
                    Some(Err(std::io::ErrorKind::InvalidInput)),
                    "{burst}/{gap_us}: the host hears the refusal"
                );
            }
        }
    }

    /// The drive loop admits a peer from an inbound JOIN (keyed by its source
    /// address) and emits its own JOIN beacon.
    #[tokio::test]
    async fn drive_loop_admits_join_peer_and_emits_beacon() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let (mut link, sent) = FakeDriver::with([(join0(&params(&peer_b)), src(2))]).into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(5),
            },
            // self
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
        )
        .await;

        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        // The inbound JOIN admitted peer B (queryable by zid and by src).
        assert_eq!(dispatcher.active_peers(), 1);
        assert_eq!(
            dispatcher.peer_state(&peer_b),
            Some(MulticastPeerState::Active)
        );
        assert_eq!(
            dispatcher.peer_state_by_src(src(2)),
            Some(MulticastPeerState::Active)
        );
        // At least one self JOIN beacon was multicast, MID-framed correctly
        // (the non-default fixture batch advertises S=1, masked out here).
        assert!(!sent.sent().is_empty(), "expected >= 1 JOIN beacon");
        assert_eq!(sent.sent()[0][0] & 0x1f, wire_const::T_MID_JOIN);
        assert!(
            link.driver().is_some(),
            "a session that is still Running keeps its link open"
        );
    }

    /// An inbound Close (attributed by source address) evicts the peer.
    #[tokio::test]
    async fn drive_loop_evicts_peer_on_close() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        // First a JOIN from peer B's address admits it, then a Close from the
        // SAME address evicts it — the Close carries no zid, so it is keyed
        // by source address.
        let (mut link, _sent) = FakeDriver::with([
            (join0(&params(&peer_b)), src(2)),
            (std::vec![wire_const::T_MID_CLOSE, 0x00], src(2)),
        ])
        .into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(8),
            },
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
        )
        .await;

        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(dispatcher.active_peers(), 0, "Close must evict the peer");
    }

    /// A lost link returns `LinkLost`, clears the peer table and releases the
    /// link (§3.1 `release_multicast_link`).
    #[tokio::test]
    async fn drive_loop_returns_link_lost() {
        let (mut link, _sent) = FakeDriver {
            inbound: VecDeque::new(),
            log: SentLog::default(),
            lost: true,
            refuses_open: false,
        }
        .into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(5),
            },
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
        )
        .await;

        assert!(matches!(outcome, MulticastOutcome::LinkLost(_)));
        assert_eq!(
            dispatcher.session_state(),
            SessionFsmMulticastState::Stopped
        );
        assert_eq!(dispatcher.active_peers(), 0);
        assert!(
            link.driver().is_none(),
            "the session released the link it lost"
        );
    }

    /// The session machine's `open_multicast_link` is what binds and opens the
    /// link: a link that is bound but cannot be opened ends the session as a
    /// lost link before anything is sent, the machine is Stopped, so it admits
    /// nothing, and the link it could not open is not kept.
    ///
    /// The beacon assertion is the discriminator. A loop that ran a session it
    /// had not opened would reach Running and multicast its first JOIN at once
    /// on the link it was given, which writes into the same log this reads.
    #[tokio::test]
    async fn a_link_that_cannot_open_sends_no_join_and_ends_lost() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let (mut link, sent) = FakeDriver {
            inbound: [(join0(&params(&peer_b)), src(2))].into_iter().collect(),
            log: SentLog::default(),
            lost: false,
            refuses_open: true,
        }
        .into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(5),
            },
            &mut link,
            &TokioTime::new(),
            |_| {},
            &MulticastTxProducer::new(),
        )
        .await;

        assert_eq!(
            outcome,
            MulticastOutcome::LinkLost(LostCause::OsError(0)),
            "a link that never came up is a lost link, not a stop or a budget"
        );
        assert!(
            sent.sent().is_empty(),
            "a session whose link never opened sends nothing, not even a JOIN"
        );
        assert_eq!(
            dispatcher.session_state(),
            SessionFsmMulticastState::Stopped
        );
        assert!(
            !dispatcher.is_running(),
            "a session never opened admits nothing"
        );
        assert_eq!(
            dispatcher.active_peers(),
            0,
            "the queued JOIN was never read"
        );
        assert!(
            link.driver().is_none(),
            "a link that did not open is not kept"
        );
    }

    /// A session already Running that is handed a link it never opened has
    /// no link to run over: it ends as a lost link, the way a closed socket
    /// reads, and the machine hears `link.lost` and releases.
    #[tokio::test]
    async fn a_running_session_without_an_open_link_ends_lost() {
        let (mut opened, _sent) = FakeDriver::with([]).into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        open_multicast_session(&mut dispatcher, &mut opened)
            .await
            .expect("the fake link opens");
        assert!(dispatcher.is_running());

        let (mut never_opened, _other) = FakeDriver::with([]).into_link();
        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(5),
            },
            &mut never_opened,
            &TokioTime::new(),
            |_| {},
            &MulticastTxProducer::new(),
        )
        .await;

        assert_eq!(outcome, MulticastOutcome::LinkLost(LostCause::PeerClosed));
        assert_eq!(
            dispatcher.session_state(),
            SessionFsmMulticastState::Stopped
        );
        assert!(
            never_opened.driver().is_none(),
            "a Running session asks for no open, so nothing bound it"
        );
    }

    // ── R311y772 — the graceful stop the module header carried as a residual ──

    /// Admit a peer, THEN stop: the loop returns [`MulticastOutcome::Stopped`]
    /// and the peer table is cleared, exactly as the link-loss path does.
    ///
    /// Two phases rather than one racing drive, deliberately: `select!` picks
    /// among ready arms, so a test that armed the signal and the JOIN together
    /// would prove whichever the scheduler happened to take. Phase one admits
    /// the peer with no signal at all; phase two re-enters the SAME dispatcher
    /// with the signal already fired, so the only thing that can end it is the
    /// stop arm — and the peer it must clear is provably there when it starts.
    #[tokio::test]
    async fn a_shutdown_signal_stops_the_loop_and_clears_the_peer_table() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let (mut link, _sent) = FakeDriver::with([(join0(&params(&peer_b)), src(2))]).into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();
        let self_params = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        let cfg = || MulticastDriveConfig {
            params: &self_params,
            tick_ms: 5,
            max_iters: Some(5),
        };

        // Phase 1 — no signal: the pre-round entry point, pre-round behaviour.
        let admitted = drive_multicast_session(
            &mut dispatcher,
            cfg(),
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
        )
        .await;
        assert_eq!(admitted, MulticastOutcome::IterationLimit);
        assert_eq!(
            dispatcher.active_peers(),
            1,
            "the peer the stop must clear has to be there first",
        );

        // Phase 2 — signal already fired before the loop is entered.
        let (tx, mut rx) = tokio::sync::watch::channel(false);
        tx.send(true).expect("receiver alive");
        let stopped = drive_multicast_session_with_shutdown(
            &mut dispatcher,
            cfg(),
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
            &mut rx,
        )
        .await;

        assert_eq!(
            stopped,
            MulticastOutcome::Stopped,
            "a fired shutdown signal must end the loop as Stopped, not by budget",
        );
        assert_eq!(
            dispatcher.session_state(),
            SessionFsmMulticastState::Stopped,
        );
        assert_eq!(
            dispatcher.active_peers(),
            0,
            "stop() must run on the way out -- a Stopped session holding peers \
             is the defect the link-loss arm already avoids",
        );
        assert!(
            link.driver().is_none(),
            "and its release must close the link the session held"
        );
    }

    /// ANTI-VACUITY. The identical fixture WITHOUT a signal runs to its budget
    /// and keeps the peer. Without this the test above proves only that some
    /// drive returned Stopped, which an unconditional `return` would also do.
    #[tokio::test]
    async fn the_same_fixture_without_a_signal_still_runs_to_its_budget() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let (mut link, _sent) = FakeDriver::with([(join0(&params(&peer_b)), src(2))]).into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        // A channel exists but is NEVER fired, and is handed to the shutdown
        // entry point -- so the difference from the test above is the SIGNAL
        // and not the entry point.
        let (_tx, mut rx) = tokio::sync::watch::channel(false);
        let outcome = drive_multicast_session_with_shutdown(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(5),
            },
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
            &mut rx,
        )
        .await;

        assert_eq!(
            outcome,
            MulticastOutcome::IterationLimit,
            "an un-fired signal must not stop the loop",
        );
        assert_eq!(
            dispatcher.active_peers(),
            1,
            "and must not clear the peer table",
        );
    }

    /// R2333 (open-debt item 15) — the MEMBERSHIP entry point honours the signal
    /// too. This is not a duplicate of the two tests above: until this round
    /// `drive_multicast_session_with_membership` took no signal at all, which is
    /// precisely why the router INGRESS face — the one shipped host that needs
    /// the membership relay — could not be stopped even though the door had
    /// existed since R311y772. A shutdown that reaches only the no-membership
    /// entry point leaves half the production population unstoppable.
    ///
    /// Same two-phase shape as the base test, and for the same reason: the peer
    /// the stop must clear has to be provably present before the signal fires.
    #[tokio::test]
    async fn the_membership_entry_point_also_stops_on_a_signal() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let (mut link, _sent) = FakeDriver::with([(join0(&params(&peer_b)), src(2))]).into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();
        let self_params = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        let cfg = || MulticastDriveConfig {
            params: &self_params,
            tick_ms: 5,
            max_iters: Some(5),
        };

        // Phase 1 — the membership entry point with NO signal: unchanged
        // behaviour, and it admits the peer the stop must later clear.
        let admitted = drive_multicast_session_with_membership(
            &mut dispatcher,
            cfg(),
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
            |_members: &[Vec<u8>]| {},
            |_subs: &[String]| {},
            None,
            &(),
            None,
        )
        .await;
        assert_eq!(admitted, MulticastOutcome::IterationLimit);
        assert_eq!(
            dispatcher.active_peers(),
            1,
            "the peer the stop must clear has to be there first",
        );

        // Phase 2 — the SAME entry point with the signal already fired.
        let (tx, mut rx) = tokio::sync::watch::channel(false);
        tx.send(true).expect("receiver alive");
        let stopped = drive_multicast_session_with_membership(
            &mut dispatcher,
            cfg(),
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
            |_members: &[Vec<u8>]| {},
            |_subs: &[String]| {},
            Some(&mut rx),
            &(),
            None,
        )
        .await;

        assert_eq!(
            stopped,
            MulticastOutcome::Stopped,
            "the membership entry point must honour the signal, not only the \
             no-membership one",
        );
        assert_eq!(
            dispatcher.active_peers(),
            0,
            "and must clear the peer table on the way out, like its twin",
        );
    }

    /// R2859 (§5.23 `adminspace-core`) — the drive loop keeps a group face's
    /// member view in step with its peer table, and the view renders the rows
    /// a node's adminspace lists: a member's JOIN puts its row in, with the
    /// group and a link from this node's locator to the member's address, and
    /// the member's departing Close takes it out. Ending the join empties the
    /// view, as upstream's deleted transport lists no peer.
    ///
    /// The control is the first assertion: without the loop tail's refresh the
    /// view stays empty however many members the table admits. The second run
    /// starts on the table the first one filled, which is the case that found
    /// the diff's baseline had to be "nothing written yet" rather than "empty":
    /// with an empty baseline, the emptied table matched it and the departed
    /// member stayed listed.
    #[cfg(feature = "adminspace-core")]
    #[tokio::test]
    async fn the_drive_loop_keeps_the_member_view_the_admin_rows_come_from() {
        use wz_admin::adminspace::{AdminLink, AdminMulticastPeer};

        let peer = [0x01, 0x02, 0x03, 0x04];
        let group = "udp/224.0.0.224:7446";
        let membership = McastGroupMembership::new();
        let join = membership.open("udp/127.0.0.1:41000".to_string(), group.to_string());
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();
        let self_params = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        let cfg = || MulticastDriveConfig {
            params: &self_params,
            tick_ms: 5,
            max_iters: Some(5),
        };

        let (mut link, _sent) = FakeDriver::with([(join0(&params(&peer)), src(2))]).into_link();
        drive_multicast_session_with_membership(
            &mut dispatcher,
            cfg(),
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
            |_members: &[Vec<u8>]| {},
            |_subs: &[String]| {},
            None,
            &(),
            Some(&membership),
        )
        .await;
        assert_eq!(
            membership.admin_peers(),
            vec![AdminMulticastPeer {
                peer_zid_hex: wz_session_core::zid_hex::zid_to_zenoh_hex(&peer),
                whatami: "peer".to_string(),
                group: Some(group.to_string()),
                links: vec![AdminLink {
                    src: "udp/127.0.0.1:41000".to_string(),
                    dst: "udp/127.0.0.1:2".to_string(),
                }],
            }],
            "the admitted member is a row"
        );

        // The second run is the same session over the link it still holds open,
        // which now carries the member's departing Close.
        link.open
            .as_mut()
            .expect("a Running session keeps its link open")
            .inbound
            .push_back((
                wz_session_core::handshake_encode::encode_multicast_close(),
                src(2),
            ));
        drive_multicast_session_with_membership(
            &mut dispatcher,
            cfg(),
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
            |_members: &[Vec<u8>]| {},
            |_subs: &[String]| {},
            None,
            &(),
            Some(&membership),
        )
        .await;
        assert_eq!(dispatcher.active_peers(), 0, "the Close evicted the member");
        assert!(
            membership.admin_peers().is_empty(),
            "a departed member is no longer a row"
        );

        // A view with a member in it, then the join ends.
        membership.set_members(&[wz_session_core::multicast_dispatch::MulticastMember {
            peer: wz_session_core::multicast_peer_lost::MulticastPeerId::from_wire(&peer),
            whatami: wz_session_core::WhatAmI::Peer,
            locator: src(2),
        }]);
        assert_eq!(membership.members().len(), 1);
        assert_eq!(
            membership.link(),
            Some(("udp/127.0.0.1:41000".to_string(), group.to_string()))
        );
        drop(join);
        assert_eq!(membership.link(), None);
        assert!(
            membership.admin_peers().is_empty(),
            "a face whose join ended is on no group"
        );
    }

    /// Dropping every sender stops the loop. Pinned because the alternative
    /// reading of a closed channel -- ignore the error and keep going -- is a
    /// BUSY LOOP: `changed()` then returns immediately on every iteration
    /// forever. A regression to that would still pass the two tests above and
    /// would only show up as a pegged core.
    #[tokio::test]
    async fn dropping_every_sender_stops_the_loop() {
        // No inbound traffic at all: the loop parks on the sweep tick, so the
        // ONLY thing that can end it early is the stop arm.
        let (mut link, _sent) = FakeDriver::with([]).into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        let (tx, mut rx) = tokio::sync::watch::channel(false);
        drop(tx);
        let outcome = drive_multicast_session_with_shutdown(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(5),
            },
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
            &mut rx,
        )
        .await;

        assert_eq!(
            outcome,
            MulticastOutcome::Stopped,
            "a closed channel can never signal again, so the only non-spinning \
             reading is a stop",
        );
    }

    // ── R311y784 — the §3.2 `emit_peer_lost` effect, finally realised ──

    /// Every departure the loop reported, in order. A `Vec` rather than a
    /// count because WHO left and WHY are the content of the event; a test
    /// that only counted them would pass with the wrong peer named.
    fn departures(
        events: &std::sync::Arc<
            std::sync::Mutex<Vec<wz_session_core::driver_loop::MulticastPeerLost>>,
        >,
    ) -> Vec<wz_session_core::driver_loop::MulticastPeerLost> {
        events.lock().expect("no panic in the observer").clone()
    }

    /// A collecting observer. Shared through `Arc<Mutex<..>>` because the
    /// drive loop takes the closure by value and the assertions outlive it.
    fn departure_sink() -> (
        std::sync::Arc<std::sync::Mutex<Vec<wz_session_core::driver_loop::MulticastPeerLost>>>,
        impl FnMut(IterationEvent<'_, '_>),
    ) {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = seen.clone();
        (seen, move |ev: IterationEvent<'_, '_>| {
            if let IterationEvent::MulticastPeerLost(lost) = ev {
                sink.lock().expect("no panic in the observer").push(lost);
            }
        })
    }

    /// R2379 — a JOIN with a batch size this node does not speak, from an
    /// address whose peer is ALREADY ADMITTED, DROPS that peer.
    ///
    /// pico's existing-peer branch (`src/transport/multicast/rx.c`) is the
    /// upstream: it compares `_seq_num_res` / `_req_id_res` / `_batch_size`
    /// against its own constants and removes the peer from the list when any
    /// differs, updating SNs and lease only when they all match. This is the
    /// node of zenoh-pico's rule (`params` states it); under zenoh's rule the
    /// member keeps its slot (the twin below).
    ///
    /// The reason is asserted, not just the eviction: `CapabilitiesChanged` is
    /// a third cause, and an implementation that reused `Closed` here would
    /// tell an application the peer announced a clean departure it never made.
    #[tokio::test]
    async fn a_rejoin_with_unspeakable_capabilities_drops_the_admitted_peer() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let good = params(&peer_b);
        // Same peer, same address, one capability changed mid-session.
        let mut changed = params(&peer_b);
        changed.batch_size = good.batch_size / 2;

        let mut link = FakeDriver::link_with([(join0(&good), src(2)), (join0(&changed), src(2))]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();
        let (seen, sink) = departure_sink();

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(8),
            },
            &mut link,
            &clock,
            sink,
            &MulticastTxProducer::new(),
        )
        .await;
        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(
            dispatcher.active_peers(),
            0,
            "the inconsistent re-JOIN must DROP the peer (pico), not be ignored \
             while the peer keeps its slot to lease expiry (zenoh)",
        );

        let lost = departures(&seen);
        assert_eq!(lost.len(), 1, "one departure, once; got {lost:?}");
        assert_eq!(
            lost[0].peer.as_slice(),
            &peer_b,
            "the event must name the peer that was dropped",
        );
        assert_eq!(
            lost[0].reason,
            wz_session_core::driver_loop::MulticastPeerLostReason::CapabilitiesChanged,
            "the peer neither announced a departure nor went silent — it \
             changed the terms, which is its own cause",
        );
    }

    /// An admitted peer whose re-JOIN announces another protocol version keeps its slot under
    /// zenoh-pico's rule, which ignores such a Join before it looks the member up
    /// (`src/transport/multicast/rx.c` @ `if (msg->_version != Z_PROTO_VERSION) {`), and the Join
    /// is counted as refused. A changed batch size, above, is the case pico drops.
    #[tokio::test]
    async fn a_rejoin_announcing_another_version_is_ignored_under_picos_rule() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let good = params(&peer_b);
        let mut link = FakeDriver::link_with([
            (join0(&good), src(2)),
            (join_of_version(&good, 0x08), src(2)),
        ]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();
        let (seen, sink) = departure_sink();

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(8),
            },
            &mut link,
            &clock,
            sink,
            &MulticastTxProducer::new(),
        )
        .await;
        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(dispatcher.active_peers(), 1, "the member keeps its slot");
        assert!(departures(&seen).is_empty(), "and nobody is told it left");
        assert_eq!(dispatcher.incompatible_joins(), 1, "the Join was refused");
    }

    /// Under zenoh's rule a member whose re-JOIN changes its batch size is heard: zenoh reads a
    /// batch size at a node's admission alone (`io/zenoh-transport/src/multicast/rx.rs` @
    /// `fn handle_join_from_peer(`, which compares no batch size). The same Join under
    /// zenoh-pico's rule drops the member (the test above). Turned red by a refused or counted
    /// Join, or a member let go.
    #[tokio::test]
    async fn a_rejoin_with_another_batch_size_is_heard_under_zenohs_rule() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let good = params(&peer_b);
        let mut changed = params(&peer_b);
        changed.batch_size = good.batch_size / 2;
        let mut link = FakeDriver::link_with([(join0(&good), src(2)), (join0(&changed), src(2))]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();
        let (seen, sink) = departure_sink();
        let mut ours = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
        if ours
            .policy
            .select_group_join_rule(GroupJoinRule::Zenoh)
            .is_err()
        {
            return;
        }

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &ours,
                tick_ms: 5,
                max_iters: Some(8),
            },
            &mut link,
            &clock,
            sink,
            &MulticastTxProducer::new(),
        )
        .await;
        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(dispatcher.active_peers(), 1, "the member keeps its slot");
        assert!(departures(&seen).is_empty(), "and nobody is told it left");
        assert_eq!(dispatcher.incompatible_joins(), 0, "the Join was heard");
    }

    /// Under `known-peer-mismatch` = `end-transport` a member's re-JOIN of another lease ends
    /// the group's session in the read that met it: the loop answers `Stopped`, the link is
    /// released, and no member's departure is told, as zenoh deletes the transport whose reader
    /// failed (`io/zenoh-transport/src/multicast/link.rs` @
    /// `zenoh_runtime::ZRuntime::Net.spawn(async move { c_transport.delete().await });`).
    /// Turned red by a loop that runs on, or one that ends with its link still open.
    #[tokio::test]
    async fn known_peer_mismatch_end_transport_ends_the_group_loop() {
        use wz_session_core::policy::KnownPeerMismatch;
        // A build whose domain holds `forget-peer` alone ends no session for a JOIN.
        if !wz_session_core::multicast_dispatch::MISMATCH_ENDS_TRANSPORT {
            return;
        }
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let good = params(&peer_b);
        let mut changed = params(&peer_b);
        changed.lease_ms = good.lease_ms + 1_000;
        let mut link = FakeDriver::link_with([(join0(&good), src(2)), (join0(&changed), src(2))]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig {
            known_peer_mismatch: wz_session_core::policy_binding::Bound::select(
                KnownPeerMismatch::EndTransport,
            )
            .expect("inside the domain"),
            ..MulticastConfig::new(5_000)
        });
        let clock = TokioTime::new();
        let (seen, sink) = departure_sink();
        let mut ours = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
        if ours
            .policy
            .select_group_join_rule(GroupJoinRule::Zenoh)
            .is_err()
        {
            return;
        }

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &ours,
                tick_ms: 5,
                max_iters: Some(8),
            },
            &mut link,
            &clock,
            sink,
            &MulticastTxProducer::new(),
        )
        .await;
        assert_eq!(outcome, MulticastOutcome::Stopped);
        assert!(!dispatcher.is_running());
        assert_eq!(dispatcher.active_peers(), 0, "every member released");
        assert!(departures(&seen).is_empty(), "and none told");
        assert!(link.driver().is_none(), "the session released its link");
    }

    /// A member that announces a batch size not the node's own is never admitted, under either
    /// rule, and its Join is counted: zenoh's 8,192-byte multicast batch and zenoh-pico's 2,048 are
    /// not read by each other's members, which is the upstreams' own fact.
    #[tokio::test]
    async fn a_member_of_another_batch_size_is_not_admitted_under_either_rule() {
        for rule in [GroupJoinRule::Zenoh, GroupJoinRule::Pico] {
            let mut theirs = params(&[0x01, 0x02, 0x03, 0x04]);
            theirs.batch_size = 8_192;
            let mut link = FakeDriver::link_with([(join0(&theirs), src(2))]);
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let clock = TokioTime::new();
            let (_seen, sink) = departure_sink();
            let mut ours = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
            if ours.policy.select_group_join_rule(rule).is_err() {
                continue;
            }
            let outcome = drive_multicast_session(
                &mut dispatcher,
                MulticastDriveConfig {
                    params: &ours,
                    tick_ms: 5,
                    max_iters: Some(4),
                },
                &mut link,
                &clock,
                sink,
                &MulticastTxProducer::new(),
            )
            .await;
            assert_eq!(outcome, MulticastOutcome::IterationLimit, "{rule:?}");
            assert_eq!(dispatcher.active_peers(), 0, "{rule:?}: not admitted");
            assert_eq!(dispatcher.incompatible_joins(), 1, "{rule:?}: counted");
        }
    }

    /// zenoh asks whether its table has room for a new member before it reads the Join's terms
    /// (`io/zenoh-transport/src/multicast/rx.rs` @
    /// `if zread!(self.peers).len() >= self.manager.config.multicast.max_sessions {`), so a Join of
    /// another batch size that meets a full table is turned away as a refusal under its rule.
    /// zenoh-pico reads the terms first, and counts the same Join incompatible.
    #[tokio::test]
    async fn a_full_table_turns_a_join_away_before_its_terms_under_zenohs_rule_only() {
        for (rule, refusals, incompatible) in
            [(GroupJoinRule::Zenoh, 1, 0), (GroupJoinRule::Pico, 0, 1)]
        {
            let member = params(&[0x01, 0x02, 0x03, 0x04]);
            let mut other_batch = params(&[0x05, 0x06, 0x07, 0x08]);
            other_batch.batch_size = 8_192;
            let mut link =
                FakeDriver::link_with([(join0(&member), src(2)), (join0(&other_batch), src(3))]);
            let mut dispatcher = MulticastDispatcher::<4>::new(
                MulticastConfig::new(5_000).with_max_sessions(Some(1)),
            );
            let clock = TokioTime::new();
            let (_seen, sink) = departure_sink();
            let mut ours = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
            if ours.policy.select_group_join_rule(rule).is_err() {
                continue;
            }
            let outcome = drive_multicast_session(
                &mut dispatcher,
                MulticastDriveConfig {
                    params: &ours,
                    tick_ms: 5,
                    max_iters: Some(8),
                },
                &mut link,
                &clock,
                sink,
                &MulticastTxProducer::new(),
            )
            .await;
            assert_eq!(outcome, MulticastOutcome::IterationLimit, "{rule:?}");
            assert_eq!(
                dispatcher.active_peers(),
                1,
                "{rule:?}: the first member holds the one place"
            );
            assert_eq!(dispatcher.join_refusals(), refusals, "{rule:?}: refusals");
            assert_eq!(
                dispatcher.incompatible_joins(),
                incompatible,
                "{rule:?}: incompatible Joins"
            );
        }
    }

    /// A dispatcher whose table does not grow and whose config states more members than it has
    /// rows is not opened: the error names the key, nothing is bound, and the session stays Idle.
    #[tokio::test]
    async fn an_open_refuses_a_stated_cap_its_table_cannot_hold() {
        let (mut link, _sent) = FakeDriver::with([]).into_link();
        let mut dispatcher =
            MulticastDispatcher::<4>::new(MulticastConfig::new(5_000).with_max_sessions(Some(5)));
        let err = match open_multicast_session(&mut dispatcher, &mut link).await {
            Ok(_) => panic!("a cap of five on a table of four rows is not opened"),
            Err(e) => e,
        };
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        assert!(
            err.to_string().contains("transport/multicast/max_sessions"),
            "{err}"
        );
        assert_eq!(dispatcher.session_state(), SessionFsmMulticastState::Idle);
        assert!(link.driver().is_none(), "nothing was bound");

        // The control: the same table under a cap it holds opens.
        let (mut link, _sent) = FakeDriver::with([]).into_link();
        let mut dispatcher =
            MulticastDispatcher::<4>::new(MulticastConfig::new(5_000).with_max_sessions(Some(4)));
        assert!(open_multicast_session(&mut dispatcher, &mut link)
            .await
            .is_ok());
        assert!(dispatcher.is_running());
    }

    /// The decision `GROUP_FACE_ROWS` records, held: a face whose profile states no cap, as a pico
    /// preset's states none, admits as many members as it has rows and refuses the next, though
    /// its table grows, where zenoh-pico would admit that member; a face whose profile states a
    /// cap grows past the rows to it.
    #[test]
    fn a_face_with_no_stated_cap_holds_its_rows_where_pico_would_grow() {
        use wz_session_core::multicast_dispatch::{JoinBaseline, JoinOutcome, JoinRefuse};
        let baseline = JoinBaseline {
            sn_res: 0x02,
            next_sn_reliable: 0,
            next_sn_best_effort: 0,
            lease_ms: 5_000,
            whatami: wz_session_core::WhatAmI::Peer,
        };
        let member = |n: usize| {
            let n = u16::try_from(n).expect("a few members");
            // One more than the index: member 0's zid would otherwise be zero, which no node has.
            (
                wz_session_core::session_zid::SessionZid::from((n + 1).to_le_bytes()),
                src(1_000 + n),
            )
        };
        let joined = |cap: Option<usize>| {
            let profile = MulticastParams {
                max_sessions: cap,
                ..params(&[0xAA, 0xBB, 0xCC, 0xDD])
            };
            let mut dispatcher = group_face_dispatcher(
                &profile,
                false,
                wz_session_core::table_hasher::TableHasher::from_seeds(1, 2),
            );
            assert!(dispatcher.create().open());
            let _ = dispatcher.notify_link_ready();
            assert!(dispatcher.is_running());
            dispatcher
        };
        assert_eq!(
            GROUP_FACE_ROWS, 32,
            "the number docs/upstream-parity.md section 7 states"
        );

        let mut unstated = joined(None);
        for n in 0..GROUP_FACE_ROWS {
            let (zid, at) = member(n);
            assert_eq!(
                unstated.ingest_join(zid, at, baseline, 0),
                JoinOutcome::Admitted
            );
        }
        let (zid, at) = member(GROUP_FACE_ROWS);
        assert_eq!(
            unstated.ingest_join(zid, at, baseline, 0),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull),
            "no cap is stated, so the rows are the bound"
        );

        let cap = GROUP_FACE_ROWS + 8;
        let mut stated = joined(Some(cap));
        for n in 0..cap {
            let (zid, at) = member(n);
            assert_eq!(
                stated.ingest_join(zid, at, baseline, 0),
                JoinOutcome::Admitted,
                "member {n} of a stated cap of {cap}"
            );
        }
        let (zid, at) = member(cap);
        assert_eq!(
            stated.ingest_join(zid, at, baseline, 0),
            JoinOutcome::Refused(JoinRefuse::PeerTableFull)
        );
        assert_eq!(stated.active_peers(), cap);
    }

    /// R2379 ANTI-VACUITY twin: a re-JOIN whose capabilities MATCH keeps the
    /// peer and reports nothing.
    ///
    /// Without this, the test above passes just as well against an
    /// implementation that dropped the peer on EVERY re-JOIN — which would
    /// evict every peer at its first periodic beacon and take the whole group
    /// down. It is also the branch `rejoin_updates_advertised_lease` covers one
    /// layer down, asserted here at the drive loop.
    #[tokio::test]
    async fn a_matching_rejoin_keeps_the_peer_and_reports_nothing() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let good = params(&peer_b);
        let mut link = FakeDriver::link_with([(join0(&good), src(2)), (join0(&good), src(2))]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();
        let (seen, sink) = departure_sink();

        let _ = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(8),
            },
            &mut link,
            &clock,
            sink,
            &MulticastTxProducer::new(),
        )
        .await;
        assert_eq!(
            dispatcher.active_peers(),
            1,
            "a periodic beacon from a live peer must not evict it",
        );
        assert!(
            departures(&seen).is_empty(),
            "a matching re-JOIN is not a departure; got {:?}",
            departures(&seen),
        );
    }

    /// R2379 — an unspeakable JOIN from an address with NO admitted peer
    /// reports nothing.
    ///
    /// The refusal itself is old behaviour (`judge_join` has always dropped
    /// it); what is new is that the refusal path now reaches the dispatcher, so
    /// this pins that it cannot MANUFACTURE a departure for a peer that never
    /// existed — the same invariant `close_by_src_with` states for an
    /// unattributable Close.
    #[tokio::test]
    async fn an_unspeakable_join_from_an_unknown_peer_reports_nothing() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let mut changed = params(&peer_b);
        changed.batch_size /= 2;

        let mut link = FakeDriver::link_with([(join0(&changed), src(2))]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();
        let (seen, sink) = departure_sink();

        let _ = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(8),
            },
            &mut link,
            &clock,
            sink,
            &MulticastTxProducer::new(),
        )
        .await;
        assert_eq!(dispatcher.active_peers(), 0, "it was never admitted");
        assert!(
            departures(&seen).is_empty(),
            "a peer that never joined cannot depart; got {:?}",
            departures(&seen),
        );
    }

    /// An inbound Close reports the departing peer BY ZID, as an ANNOUNCED
    /// departure.
    ///
    /// The zid is the point. The Close carries none — it is attributed by
    /// source address — so reporting the right peer means the dispatcher read
    /// the identity out of the slot before recycling it. An event that fired
    /// with an empty or wrong zid would tell an application nothing, and is
    /// exactly what a naive "fire after evict()" ordering produces.
    #[tokio::test]
    async fn an_inbound_close_reports_the_departing_peer_by_zid() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let mut link = FakeDriver::link_with([
            (join0(&params(&peer_b)), src(2)),
            (std::vec![wire_const::T_MID_CLOSE, 0x00], src(2)),
        ]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();
        let (seen, sink) = departure_sink();

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(8),
            },
            &mut link,
            &clock,
            sink,
            &MulticastTxProducer::new(),
        )
        .await;
        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(dispatcher.active_peers(), 0, "the Close must evict");

        let lost = departures(&seen);
        assert_eq!(lost.len(), 1, "one departure, once; got {lost:?}");
        assert_eq!(
            lost[0].peer.as_slice(),
            &peer_b,
            "the event must name the peer that left, learned from its JOIN",
        );
        assert_eq!(
            lost[0].reason,
            wz_session_core::driver_loop::MulticastPeerLostReason::Closed,
            "a peer that said it was leaving is not an inference from silence",
        );
    }

    /// A lease expiry reports the same peer with the OTHER reason. Both arms
    /// are pinned because collapsing them is the defect an application would
    /// feel: it could not tell a clean shutdown from a dead link.
    #[tokio::test]
    async fn a_lease_expiry_reports_the_departing_peer_as_inferred() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        // Nothing but the JOIN: the peer goes silent immediately, so only the
        // sweep can end it. A 1 ms config cap bounds the hold window whatever
        // the JOIN advertised (`min(advertised, cap)`).
        let mut link = FakeDriver::link_with([(join0(&params(&peer_b)), src(2))]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(1));
        let clock = TokioTime::new();
        let (seen, sink) = departure_sink();

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(12),
            },
            &mut link,
            &clock,
            sink,
            &MulticastTxProducer::new(),
        )
        .await;
        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(dispatcher.active_peers(), 0, "the lease must expire");

        let lost = departures(&seen);
        assert_eq!(lost.len(), 1, "one departure, once; got {lost:?}");
        assert_eq!(lost[0].peer.as_slice(), &peer_b);
        assert_eq!(
            lost[0].reason,
            wz_session_core::driver_loop::MulticastPeerLostReason::LeaseExpired,
            "silence is an INFERENCE -- reporting it as Closed would claim the \
             peer announced something it never sent",
        );
    }

    /// ANTI-VACUITY. A peer that stays inside its lease is never reported
    /// lost, while the same fixture DOES admit it -- so the discriminator is
    /// the departure and not "the observer never ran".
    #[tokio::test]
    async fn a_live_peer_is_never_reported_lost() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let mut link = FakeDriver::link_with([(join0(&params(&peer_b)), src(2))]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(60_000));
        let clock = TokioTime::new();
        let (seen, sink) = departure_sink();

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(12),
            },
            &mut link,
            &clock,
            sink,
            &MulticastTxProducer::new(),
        )
        .await;
        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(
            dispatcher.active_peers(),
            1,
            "the peer must still be there, or the empty departure list below \
             proves nothing",
        );
        assert!(departures(&seen).is_empty(), "a live peer has not left");
    }

    /// With TWO peers on the group, a Close from one names THAT one. Without
    /// this, every assertion above is satisfied by a dispatcher that reports
    /// whichever peer it happens to find first.
    #[tokio::test]
    async fn only_the_peer_that_left_is_named() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let peer_c = [0x0A, 0x0B, 0x0C, 0x0D];
        let mut link = FakeDriver::link_with([
            (join0(&params(&peer_b)), src(2)),
            (join0(&params(&peer_c)), src(3)),
            // Only C leaves.
            (std::vec![wire_const::T_MID_CLOSE, 0x00], src(3)),
        ]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(60_000));
        let clock = TokioTime::new();
        let (seen, sink) = departure_sink();

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(10),
            },
            &mut link,
            &clock,
            sink,
            &MulticastTxProducer::new(),
        )
        .await;
        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(dispatcher.active_peers(), 1, "B must survive C's Close");

        let lost = departures(&seen);
        assert_eq!(lost.len(), 1, "only one peer left; got {lost:?}");
        assert_eq!(
            lost[0].peer.as_slice(),
            &peer_c,
            "the departure must name C, not whichever slot came first",
        );
    }

    // ── R311y782 — the wire half of the graceful stop: announce the departure ──

    /// Every datagram this loop multicast that is a `T_MID_CLOSE`. The MID is
    /// the discriminator on purpose: the loop also beacons JOINs, so "the
    /// driver sent something" is true on EVERY run and would make the test
    /// below pass without an emit.
    fn closes_sent(sent: &SentLog) -> Vec<Vec<u8>> {
        sent.sent()
            .into_iter()
            .filter(|dg| dg.first().map(|h| h & 0x1f) == Some(wire_const::T_MID_CLOSE))
            .collect()
    }

    /// A graceful stop puts a Close on the GROUP, byte-exact, where the session tells its peers
    /// (`TxQueueConf::tells_its_end`), and nothing where it does not.
    ///
    /// Asserted as whole bytes rather than "a Close went out" because the two
    /// fields are the whole content of the decision: the reason byte
    /// (GENERIC = 0) and the S flag, which zenoh CLEARS for a multicast close
    /// and pico SETS — see `encode_multicast_close` for why wz follows zenoh.
    /// A test that only counted Closes would let either upstream's shape pass
    /// and would not notice the day someone flipped it to the other one.
    #[tokio::test]
    async fn a_graceful_stop_multicasts_a_close_to_the_group() {
        let (mut link, sent) = FakeDriver::with([]).into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        let (tx, mut rx) = tokio::sync::watch::channel(false);
        tx.send(true).expect("receiver alive");
        let outcome = drive_multicast_session_with_shutdown(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(5),
            },
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
            &mut rx,
        )
        .await;
        assert_eq!(outcome, MulticastOutcome::Stopped);
        assert!(
            link.driver().is_none(),
            "the stop released the link, and the Close below still left"
        );

        let closes = closes_sent(&sent);
        if !params(&[0xAA, 0xBB, 0xCC, 0xDD]).tx_queue.tells_its_end {
            assert!(
                closes.is_empty(),
                "a session that does not tell its peers leaves its group silently; sent = {:?}",
                sent.sent(),
            );
            return;
        }
        assert_eq!(
            closes.len(),
            1,
            "a departing member announces itself exactly once; sent = {:?}",
            sent.sent(),
        );
        assert_eq!(
            closes[0].as_slice(),
            // Header: T_MID_CLOSE with NO flags -- S clear (link-only, zenoh's
            // multicast choice) and Z clear (no ext chain). Body: reason
            // GENERIC.
            &[wire_const::T_MID_CLOSE, 0x00],
            "the departure Close must be reason GENERIC with the S flag CLEAR",
        );
        assert_eq!(
            closes[0][0] & wire_const::FLAG_T_CLOSE_S,
            0,
            "S set would be pico's shape, which is dead code upstream",
        );
    }

    /// R2929 — the messages pushed onto a group, by what each push answered: pushed, or dropped
    /// (no room, dropped behind another push, a body refused).
    #[cfg(feature = "codec-push")]
    #[derive(Default)]
    struct OutcomeCount {
        sent: std::sync::atomic::AtomicUsize,
        dropped: std::sync::atomic::AtomicUsize,
    }

    #[cfg(feature = "codec-push")]
    impl OutcomeCount {
        fn read(&self) -> (usize, usize) {
            use std::sync::atomic::Ordering::SeqCst;
            (self.sent.load(SeqCst), self.dropped.load(SeqCst))
        }

        fn note(
            &self,
            answer: Result<wz_session_core::tx_deadline::PushOutcome, MulticastTxRefused>,
        ) {
            use std::sync::atomic::Ordering::SeqCst;
            match answer {
                Ok(wz_session_core::tx_deadline::PushOutcome::Pushed) => {
                    self.sent.fetch_add(1, SeqCst);
                }
                Ok(_) => {
                    self.dropped.fetch_add(1, SeqCst);
                }
                Err(_) => {}
            }
        }
    }

    /// R2937 — run the loop `drive` and publish `items` through `producer` once
    /// it has attached its pipeline: a push made before then is dropped, as
    /// upstream drops one while its transport has no link. A loop that ends
    /// before it attaches (a link that never opened) would leave the publish
    /// waiting for good, so that is the failure, not a wait.
    #[cfg(feature = "codec-push")]
    async fn drive_publishing(
        drive: impl std::future::Future<Output = MulticastOutcome>,
        producer: &MulticastTxProducer,
        items: Vec<OwnedSend>,
    ) -> MulticastOutcome {
        let mut drive = std::pin::pin!(drive);
        tokio::select! {
            biased;
            () = producer.linked() => {}
            outcome = &mut drive => panic!("the loop ended before it attached its pipeline: {outcome:?}"),
        }
        for item in items {
            assert_eq!(
                producer.push(item),
                Ok(wz_session_core::tx_deadline::PushOutcome::Pushed),
                "an idle group has room"
            );
        }
        drive.await
    }

    /// R2929 / R2937 — run the loop over a link whose writes are held shut
    /// (`gated`) or not, and push through `producer` once the loop has
    /// attached its pipeline. The loop runs until `stop` is signalled, so the
    /// test decides when it ends rather than an iteration budget racing the
    /// pushes.
    #[cfg(feature = "codec-push")]
    struct GatedGroup {
        producer: MulticastTxProducer,
        count: std::sync::Arc<OutcomeCount>,
        gate: std::sync::Arc<tokio::sync::Semaphore>,
        log: SentLog,
        stop: tokio::sync::watch::Sender<bool>,
        task: tokio::task::JoinHandle<MulticastOutcome>,
    }

    #[cfg(feature = "codec-push")]
    impl GatedGroup {
        async fn start(gated: bool, params: MulticastParams) -> Self {
            let gate = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
            let log = if gated {
                SentLog::gated(gate.clone())
            } else {
                SentLog::default()
            };
            let (mut link, _sent) = FakeDriver {
                inbound: VecDeque::new(),
                log: log.clone(),
                lost: false,
                refuses_open: false,
            }
            .into_link();
            let producer = MulticastTxProducer::new();
            let count = std::sync::Arc::new(OutcomeCount::default());
            let (stop, mut shutdown) = tokio::sync::watch::channel(false);
            let loop_producer = producer.clone();
            let mut task = tokio::spawn(async move {
                let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
                let clock = TokioTime::new();
                drive_multicast_session_with_membership(
                    &mut dispatcher,
                    MulticastDriveConfig {
                        params: &params,
                        tick_ms: 1,
                        max_iters: None,
                    },
                    &mut link,
                    &clock,
                    |_| {},
                    &loop_producer,
                    |_: &[Vec<u8>]| {},
                    |_: &[String]| {},
                    Some(&mut shutdown),
                    &(),
                    None,
                )
                .await
            });
            // A loop that ends before it attaches its pipeline (a link that
            // never opened) would leave `linked` waiting for good; its
            // outcome is the failure.
            tokio::select! {
                () = producer.linked() => {}
                outcome = &mut task => panic!("the loop ended before it attached its pipeline: {outcome:?}"),
            }
            Self {
                producer,
                count,
                gate,
                log,
                stop,
                task,
            }
        }

        /// Push `items` from a thread of their own, as an application's
        /// publishes are made: a push that waits for room blocks its caller.
        /// Each push's answer is noted once it returns.
        async fn push(&self, items: Vec<OwnedSend>) {
            let producer = self.producer.clone();
            let count = self.count.clone();
            tokio::task::spawn_blocking(move || {
                for item in items {
                    count.note(producer.push(item));
                }
            })
            .await
            .expect("pushing thread");
        }

        /// Open the link, stop the loop, and return the counts and every
        /// datagram written.
        async fn finish(self) -> (usize, usize, Vec<Vec<u8>>) {
            self.gate
                .add_permits(tokio::sync::Semaphore::MAX_PERMITS / 2);
            let _ = self.stop.send(true);
            self.task.await.expect("loop task");
            let (sent, dropped) = self.count.read();
            let written = self.log.written.lock().expect("sent log").clone();
            (sent, dropped, written)
        }
    }

    /// R2929 — push `N` droppable 1000-byte puts through the group over a
    /// link whose writes are held shut (`gated`) or not. Returns the sent and
    /// dropped counts and every datagram written.
    #[cfg(feature = "codec-push")]
    async fn push_puts_through_the_loop(gated: bool) -> (usize, usize, Vec<Vec<u8>>) {
        const N: usize = 16;
        let mut params = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        // One JOIN, then none: the lanes hold the puts and nothing else.
        params.join_interval_ms = 60_000;
        // Long enough that a link which is writing always frees room in time;
        // the first drop on a stalled one raises the lane's mark, and every
        // later droppable message is dropped without waiting.
        params.tx_queue.wait_before_drop_us = 200_000;
        let group = GatedGroup::start(gated, params).await;
        group
            .push(
                (0..N)
                    .map(|i| multicast_put_literal("k", &[i as u8; 1_000]).expect("put"))
                    .collect(),
            )
            .await;
        group.finish().await
    }

    /// R2929 — a group whose link stops writing fills its lanes, and a
    /// droppable message that finds no room is a congestion drop: counted as
    /// dropped, not sent, and holding no sequence number, so the frames that
    /// did go out are gapless.
    #[cfg(feature = "codec-push")]
    #[tokio::test]
    async fn a_stalled_group_link_drops_what_finds_no_room_and_spends_no_sn() {
        let (sent, dropped, written) = push_puts_through_the_loop(true).await;
        assert!(sent > 0, "the lanes took some before they filled");
        assert!(dropped > 0, "a full lane drops a droppable message");
        let sns: Vec<u64> = written
            .iter()
            .filter_map(|d| match parse_inbound(d) {
                Ok(InboundFrame::Frame { sn, .. }) => Some(sn),
                _ => None,
            })
            .collect();
        assert_eq!(
            sns,
            (0..sent as u64).collect::<Vec<_>>(),
            "every pushed message is written, on consecutive SNs"
        );
    }

    /// The number a QoS group's JOIN advertises for the DEFAULT priority's reliable conduit.
    #[cfg(all(feature = "codec-push", feature = "transport-qos"))]
    fn data_conduit_advertised(join: &[u8]) -> u64 {
        // A QoS JOIN's base `next_sn` is a decoy; its SNs ride the `ext_qos`.
        wz_session_core::sn::to_wire(
            wz_session_core::multicast_join::decode_join_qos(join)
                .expect("a QoS group's JOIN carries its per-priority SNs")
                [wz_session_core::qos::Priority::DEFAULT as usize]
                .reliable,
        )
    }

    /// R2929 — a JOIN queued behind data leaves behind it. A put is numbered SN 0 and held in the
    /// lanes behind a stalled link while the loop queues a JOIN every millisecond on the Control
    /// lane, which the lanes serve first. Each JOIN reads the numbers handed to the lanes and fences
    /// them, so one queued after the put advertises 1 and holds every JOIN still queued behind the
    /// put: a JOIN written before the put advertises 0, and those after it advertise 0 and then 1,
    /// in the order they were queued. A member re-seeds from every JOIN, and a JOIN that passed the
    /// put while advertising past it would have the put dropped as stale. Turned red by a JOIN
    /// queued without the fence, which passes the put advertising 1, or one encoded from numbers
    /// read before the put was handed over, which never advertises 1.
    ///
    /// A QoS group: its lanes are per priority, the only shape in which a Control datagram could
    /// pass data. A group without QoS has one lane, first in first out.
    #[cfg(all(feature = "codec-push", feature = "transport-qos"))]
    #[tokio::test]
    async fn a_join_passing_queued_data_advertises_what_was_written() {
        let mut params = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        params.is_qos = true;
        let group = GatedGroup::start(true, params).await;
        group
            .push(vec![multicast_put_literal("k", b"v").expect("put")])
            .await;
        // Let the loop queue JOINs behind the put the stalled write holds.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let (_, _, written) = group.finish().await;

        let frame_at = written
            .iter()
            .position(|d| d[0] & 0x1f == wire_const::T_MID_FRAME)
            .expect("the put is written");
        let before: Vec<u64> = written[..frame_at]
            .iter()
            .filter(|d| d[0] & 0x1f == wire_const::T_MID_JOIN)
            .map(|d| data_conduit_advertised(d))
            .collect();
        assert!(
            before.iter().all(|&next| next == 0),
            "a JOIN written before SN 0 must not advertise past it: {before:?}"
        );
        let after: Vec<u64> = written[frame_at..]
            .iter()
            .filter(|d| d[0] & 0x1f == wire_const::T_MID_JOIN)
            .map(|d| data_conduit_advertised(d))
            .collect();
        assert!(
            after.windows(2).all(|pair| pair[0] <= pair[1]) && after.iter().all(|&next| next <= 1),
            "the JOINs behind the put advertise 0 and then 1, as they were queued: {after:?}"
        );
        assert_eq!(
            after.last(),
            Some(&1),
            "a JOIN queued after SN 0 was handed over advertises past it: {after:?}"
        );
    }

    /// Open-debt item 913 — a JOIN asked for through the producer (pico's
    /// `zp_send_join`) is written at once, between two turns of a beacon that
    /// would not send another for a minute.
    ///
    /// # Control
    ///
    /// With the loop's `join_requested` arm removed the request is never heard and
    /// the second wait times out with one JOIN written.
    #[cfg(feature = "codec-push")]
    #[tokio::test]
    async fn a_requested_join_is_written_ahead_of_the_beacon() {
        let mut params = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        params.join_interval_ms = 60_000;
        fn joins(group: &GatedGroup) -> usize {
            group
                .log
                .written
                .lock()
                .expect("sent log")
                .iter()
                .filter(|d| d[0] & 0x1f == wire_const::T_MID_JOIN)
                .count()
        }
        async fn until(group: &GatedGroup, want: usize) -> bool {
            tokio::time::timeout(std::time::Duration::from_secs(2), async {
                while joins(group) < want {
                    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                }
            })
            .await
            .is_ok()
        }
        let group = GatedGroup::start(false, params).await;
        assert!(until(&group, 1).await, "the beacon's first JOIN");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert_eq!(
            joins(&group),
            1,
            "the beacon waits a minute after its first JOIN"
        );
        group.producer.request_join();
        assert!(
            until(&group, 2).await,
            "the requested JOIN was written within two seconds"
        );
        group.finish().await;
    }

    /// R2929 — the control: the same puts over a link that keeps writing are
    /// all pushed and none is dropped.
    #[cfg(feature = "codec-push")]
    #[tokio::test]
    async fn a_writing_group_link_pushes_every_message() {
        let (sent, dropped, written) = push_puts_through_the_loop(false).await;
        assert_eq!((sent, dropped), (16, 0));
        let frames = written
            .iter()
            .filter(|d| d[0] & 0x1f == wire_const::T_MID_FRAME)
            .count();
        assert_eq!(frames, 16);
    }

    /// ANTI-VACUITY. The identical fixture WITHOUT a signal sends no Close at
    /// all -- while still sending JOIN beacons, so the discriminator is proven
    /// to be the Close and not "the driver was used".
    #[tokio::test]
    async fn the_same_fixture_without_a_signal_announces_nothing() {
        let (mut link, sent) = FakeDriver::with([]).into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        let (_tx, mut rx) = tokio::sync::watch::channel(false);
        let outcome = drive_multicast_session_with_shutdown(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(5),
            },
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
            &mut rx,
        )
        .await;
        assert_eq!(outcome, MulticastOutcome::IterationLimit);

        assert!(
            !sent.sent().is_empty(),
            "the fixture must have EXERCISED the send path (JOIN beacons), or \
             the empty Close set below proves nothing",
        );
        assert_eq!(
            closes_sent(&sent).len(),
            0,
            "only a stop announces a departure; sent = {:?}",
            sent.sent(),
        );
    }

    /// A LOST LINK stays silent, and that is a decision rather than an
    /// oversight: there is no link left to announce on, and both upstreams
    /// agree (zenoh emits the Close from `close()`, never from the link's own
    /// teardown; pico's send-close path is unreachable entirely). Pinned so a
    /// later round that moves the emit "somewhere all the exits share" has to
    /// confront this case rather than silently start writing to a dead socket.
    #[tokio::test]
    async fn a_lost_link_announces_nothing() {
        let (mut link, sent) = FakeDriver {
            inbound: VecDeque::new(),
            log: SentLog::default(),
            lost: true,
            refuses_open: false,
        }
        .into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        let (_tx, mut rx) = tokio::sync::watch::channel(false);
        let outcome = drive_multicast_session_with_shutdown(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(5),
            },
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
            &mut rx,
        )
        .await;
        assert!(
            matches!(outcome, MulticastOutcome::LinkLost(_)),
            "fixture must exit through the link-loss door, not the stop door",
        );
        assert_eq!(
            closes_sent(&sent).len(),
            0,
            "a dead link is not a departure announcement channel",
        );
    }

    /// The emitted Close is one wz's OWN receiver accepts as a departure --
    /// the round-trip the two byte assertions above cannot make on their own.
    /// Without this, `encode_multicast_close` could emit a shape no wz peer
    /// classifies as a Close and every test here would still pass.
    #[test]
    fn the_emitted_close_is_classified_as_a_close_by_wz_s_own_receiver() {
        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let self_params = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        // The RX SSOT admits only into a RUNNING session; the drive loop does
        // this pair at its top, opening the link `create` asks for. Driven here
        // explicitly because this test calls the dispatch SSOT directly rather
        // than through the loop, with no link to open.
        assert!(dispatcher.create().open());
        assert!(!dispatcher.notify_link_ready().release());
        assert_eq!(
            dispatcher.session_state(),
            SessionFsmMulticastState::Running,
        );

        // Admit peer B by its JOIN, so there is a peer for the Close to end.
        let next = dispatch_multicast_inbound_under_test(
            &mut dispatcher,
            &self_params,
            &join0(&params(&peer_b)),
            src(2),
            0,
        );
        assert_eq!(
            next,
            wz_session_core::multicast_rx::MulticastRxNext::Done,
            "the JOIN must admit",
        );
        assert_eq!(dispatcher.active_peers(), 1);

        // Now feed it the very bytes the stop arm multicasts.
        let dgram = wz_session_core::handshake_encode::encode_multicast_close();
        let next =
            dispatch_multicast_inbound_under_test(&mut dispatcher, &self_params, &dgram, src(2), 0);
        assert_eq!(
            next,
            wz_session_core::multicast_rx::MulticastRxNext::Close,
            "wz's own receiver must classify the departure datagram as a Close",
        );
        dispatcher.close_by_src(src(2));
        assert_eq!(
            dispatcher.active_peers(),
            0,
            "and acting on that classification must free the departing peer",
        );
    }

    /// A member of a compressing group reads another's departure from its Close, before any lease
    /// runs out, as a member of a plain group does (CONTROL): the stop arm's Close leaves in a
    /// batch, as the group's JOIN does. Turned red by a Close a compressing group sends bare,
    /// which its members drop.
    #[cfg(feature = "transport-compression")]
    #[tokio::test]
    async fn a_compressing_groups_member_reads_a_departure_from_its_close() {
        // A group whose session tells its peers nothing sends no Close to read.
        if !params(&[0xAA, 0xBB, 0xCC, 0xDD]).tx_queue.tells_its_end {
            return;
        }
        for compression in [false, true] {
            let leaving = MulticastParams {
                compression,
                ..params(&[0xAA, 0xBB, 0xCC, 0xDD])
            };
            let (mut link, sent) = FakeDriver::with([]).into_link();
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let (tx, mut rx) = tokio::sync::watch::channel(false);
            tx.send(true).expect("receiver alive");
            let outcome = drive_multicast_session_with_shutdown(
                &mut dispatcher,
                MulticastDriveConfig {
                    params: &leaving,
                    tick_ms: 5,
                    max_iters: Some(5),
                },
                &mut link,
                &TokioTime::new(),
                |_| {},
                &MulticastTxProducer::new(),
                &mut rx,
            )
            .await;
            assert_eq!(outcome, MulticastOutcome::Stopped);

            let member = MulticastParams {
                compression,
                ..params(&[0x01, 0x02, 0x03, 0x04])
            };
            let mut reader = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            assert!(reader.create().open());
            assert!(!reader.notify_link_ready().release());
            let sent = sent.sent();
            let Some((close, beacons)) = sent.split_last() else {
                panic!("compression {compression}: the stop sent nothing");
            };
            for beacon in beacons {
                dispatch_multicast_inbound_under_test(&mut reader, &member, beacon, src(2), 0);
            }
            assert_eq!(
                reader.active_peers(),
                1,
                "compression {compression}: the member is admitted from its JOIN"
            );
            assert_eq!(
                dispatch_multicast_inbound_under_test(&mut reader, &member, close, src(2), 0),
                wz_session_core::multicast_rx::MulticastRxNext::Close,
                "compression {compression}: the departure is read as a Close, at once"
            );
        }
    }

    /// A compressing group's put leaves as the batch the session core's other form of a group
    /// writes and reads, the one that sends by a send place and reads a datagram its transport
    /// keeps, as the cooperative engine runs one: the frame a plain group's link is handed
    /// (CONTROL), wrapped as `compress_batch` wraps it, which is what a send place offers for it
    /// (`SendPlace::offer_batch`); and what the group wrote, its JOIN and that batch, read by
    /// `dispatch_multicast_inbound_kept` admits the member and hands the put. The CONTROL of the
    /// read is that walk as a plain group's member, which is handed nothing. Turned red by a link
    /// that wraps a frame otherwise, or a kept walk that reads a compressing group's datagram as
    /// it lies.
    #[cfg(all(
        feature = "codec-push",
        feature = "transport-compression",
        feature = "reassembly"
    ))]
    #[tokio::test]
    async fn a_compressing_groups_put_is_the_batch_the_kept_walk_reads() {
        use wz_session_core::compression::{compress_batch, BATCH_HEADER_COMPRESSION};
        use wz_session_core::driver_loop::IterationEvent;
        use wz_session_core::judged::{DataArm, JudgedFacts, JudgedKey, JudgedKind};
        use wz_session_core::multicast_dispatch::TableRef;
        use wz_session_core::multicast_rx::{
            dispatch_multicast_inbound_kept, GroupDatagram, GroupWalk,
        };
        use wz_session_core::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};

        const KEY: &str = "demo/crossed/out";

        /// Every datagram a group of `compression` writes for one put of `payload`, its JOIN
        /// written before the put is pushed, so the JOIN states the put's own number.
        async fn written(compression: bool, payload: &[u8]) -> Vec<Vec<u8>> {
            let mut params = MulticastParams {
                compression,
                ..params(&[0xAA, 0xBB, 0xCC, 0xDD])
            };
            params.join_interval_ms = 60_000;
            let group = GatedGroup::start(false, params).await;
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                while group.log.sent().is_empty() {
                    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                }
            })
            .await
            .expect("the beacon's first JOIN is written");
            group
                .push(vec![multicast_put_literal(KEY, payload).expect("put")])
                .await;
            let (sent, dropped, written) = group.finish().await;
            assert_eq!((sent, dropped), (1, 0), "an idle group takes the put");
            written
        }

        /// The puts the kept walk is handed out of `written`, as a member of a group of
        /// `compression`, and whether it admitted the member that wrote them.
        fn read_by_the_kept_walk(
            written: &[Vec<u8>],
            compression: bool,
        ) -> (bool, Vec<(String, usize)>) {
            let member = MulticastParams {
                compression,
                ..params(&[0x01, 0x02, 0x03, 0x04])
            };
            let mut reader = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            assert!(reader.create().open());
            assert!(!reader.notify_link_ready().release());
            let mut reasm: ReassemblyDispatcher<4, 4096> =
                ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
            let (mut admitted, mut puts) = (false, Vec::new());
            for datagram in written {
                let stopped = dispatch_multicast_inbound_kept(
                    &mut TableRef::of(&mut reader),
                    &mut reasm,
                    &member,
                    GroupDatagram {
                        bytes: datagram.as_slice(),
                        src: src(2),
                        now_ms: 0,
                    },
                    GroupWalk {
                        resume: None,
                        may_stop: false,
                    },
                    &mut |event: IterationEvent<'_, '_>| {
                        if let IterationEvent::InPlace(record) = event {
                            let facts = JudgedFacts::of_record(&record);
                            if let (
                                JudgedKind::Push(DataArm::Put),
                                Some(JudgedKey::Wire {
                                    suffix: Some(key), ..
                                }),
                            ) = (facts.kind(), facts.key())
                            {
                                puts.push((key.to_owned(), facts.payload_len()));
                            }
                        }
                    },
                    &(),
                );
                assert!(
                    stopped.is_none(),
                    "a walk that may not stop reads to the end"
                );
                // Asked after each datagram: the Close the group wrote as it stopped is among them.
                admitted |= reader.active_peers() == 1;
            }
            (admitted, puts)
        }

        let payload = b"from the link, ".repeat(32);
        let plain = written(false, &payload).await;
        let compressing = written(true, &payload).await;
        let frame = plain
            .iter()
            .find(|datagram| datagram[0] & 0x1f == wire_const::T_MID_FRAME)
            .expect("CONTROL: a plain group's link is handed the put's frame");
        let batch = compress_batch(frame);
        assert_ne!(
            batch[0] & BATCH_HEADER_COMPRESSION,
            0,
            "CONTROL: lz4 shortens this frame"
        );
        assert!(
            compressing.contains(&batch),
            "the compressing group's link wrote that frame as its batch: {compressing:02x?}"
        );

        let (admitted, puts) = read_by_the_kept_walk(&compressing, true);
        assert!(admitted, "the kept walk admits the member from its JOIN");
        assert_eq!(puts, [(KEY.to_owned(), payload.len())]);
        let (_, puts) = read_by_the_kept_walk(&compressing, false);
        assert!(
            puts.is_empty(),
            "CONTROL: read as a plain group's, they hold no put: {puts:?}"
        );
    }

    /// The bare classify, whichever RX SSOT this build compiles. The
    /// reassembly-aware wrapper takes a caller-owned Router this test has no
    /// use for (no fragments are involved), so the non-reassembly entry point
    /// is called directly in both builds.
    fn dispatch_multicast_inbound_under_test<Grow: TableGrowth, const MAX_PEERS: usize>(
        dispatcher: &mut MulticastDispatcher<MAX_PEERS, Grow>,
        params: &MulticastParams,
        bytes: &[u8],
        src: SocketAddr,
        now_ms: u64,
    ) -> wz_session_core::multicast_rx::MulticastRxNext {
        wz_session_core::multicast_rx::dispatch_multicast_inbound(
            dispatcher,
            params,
            bytes,
            src,
            now_ms,
            &mut |_| {},
            &(),
        )
    }

    // ── A1b — data plane: Frame payload -> observer registries ──

    /// A JOIN announcing a version other than the protocol's, with that byte
    /// written on the wire.
    fn join_of_version(p: &MulticastParams, version: u8) -> Vec<u8> {
        let mut wire = join0(p);
        assert_eq!(
            wire[1],
            wz_codecs::wire_const::PROTOCOL_VERSION,
            "a JOIN's second byte is its version"
        );
        wire[1] = version;
        wire
    }

    /// A JOIN whose version differs from the protocol's is ignored (§3.2
    /// rejection rules / zenoh-pico proto-version guard): no peer is admitted.
    /// The version is not a parameter, so the foreign one is written on the
    /// wire, as a peer of another revision would send it.
    #[tokio::test]
    async fn drive_loop_ignores_join_with_version_mismatch() {
        let peer = params(&[0x01, 0x02, 0x03, 0x04]);
        let mut link = FakeDriver::link_with([(join_of_version(&peer, 0x08), src(2))]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(5),
            },
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
        )
        .await;

        assert_eq!(dispatcher.active_peers(), 0, "version mismatch must drop");
    }

    /// A JOIN advertising a different SN resolution is ignored (§3.2
    /// incompatible-config refuse — multicast has no negotiation).
    #[tokio::test]
    async fn drive_loop_ignores_join_with_mismatched_sn_res() {
        use wz_codecs::join::{Join, JoinS};
        let zid = [0x01, 0x02, 0x03, 0x04];
        let mut join = Join::new();
        join.version = 0x09;
        join.set_whatami(WhatAmI::Peer.to_wire());
        join.set_zid_len_m1((zid.len() - 1) as u8);
        join.zid = wz_codecs::Bytes::try_from(&zid[..]).unwrap();
        join.s = Some(JoinS {
            sn_res: 0x01, // 14-bit ring, ours is 0x02 (28-bit)
            batch_size: 0xFFFF,
        });
        join.lease = 5_000;
        let body = join.encode_to_vec();
        let mut dgram = std::vec![wire_const::T_MID_JOIN | wire_const::FLAG_T_JOIN_S];
        dgram.extend_from_slice(&body);

        let mut link = FakeDriver::link_with([(dgram, src(2))]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(5),
            },
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
        )
        .await;

        assert_eq!(dispatcher.active_peers(), 0, "sn_res mismatch must drop");
    }

    /// The data plane end-to-end inside the loop: a peer JOINs, then its
    /// Frame (at the JOIN-advertised next SN) carrying a Push reaches a
    /// registered subscriber through the SAME `ApplicationLayerObserver`
    /// fan the unicast loop uses. A replay of the same frame is dropped by
    /// the SN gate (the callback fires exactly once), mirroring zenoh-pico
    /// `_z_multicast_handle_frame` -> `_z_handle_network_message`.
    #[cfg(all(feature = "codec-push", feature = "pubsub-put"))]
    #[tokio::test]
    async fn drive_loop_delivers_frame_push_to_subscriber_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use wz_session_core::frame_encode::encode_frame_with_push;
        use wz_session_core::observer::ApplicationLayerObserver;
        use wz_session_core::push_build::build_push_literal;

        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let join = join0(&params(&peer_b)); // next_sn_reliable = 0
        let push = build_push_literal("demo/mc", b"over-multicast").expect("push fixture");
        let frame = encode_frame_with_push(/*sn=*/ 0, push, /*reliable=*/ true);

        // JOIN admits the peer, the first frame is delivered, the replayed
        // frame is SN-stale and dropped.
        let mut link =
            FakeDriver::link_with([(join, src(2)), (frame.clone(), src(2)), (frame, src(2))]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        let fired = Arc::new(AtomicUsize::new(0));
        let mut observer = ApplicationLayerObserver::new();
        {
            let fired = fired.clone();
            observer
                .subscribe("demo/mc", move |sample| {
                    assert_eq!(sample.keyexpr, "demo/mc");
                    assert_eq!(sample.payload, b"over-multicast");
                    fired.fetch_add(1, Ordering::SeqCst);
                })
                .expect("no quota is stated on this table");
        }

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(8),
            },
            &mut link,
            &clock,
            |event| {
                observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
            },
            &MulticastTxProducer::new(),
        )
        .await;

        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(dispatcher.active_peers(), 1);
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "the Push must reach the subscriber exactly once (replay SN-dropped)"
        );
    }

    /// R2848 — the one sample of `family` whose labels contain every one of
    /// `labels`, as the number it reports. A family written twice for the
    /// same labels, or not at all, fails the test by name.
    #[cfg(all(feature = "transport-stats", feature = "codec-push"))]
    fn sample(doc: &str, family: &str, labels: &[&str]) -> u64 {
        let found: Vec<&str> = doc
            .lines()
            .filter(|line| line.starts_with(&format!("{family}{{")))
            .filter(|line| labels.iter().all(|l| line.contains(l)))
            .collect();
        assert_eq!(
            found.len(),
            1,
            "`{family}` with {labels:?} must be written exactly once:\n{doc}"
        );
        let value = found[0].rsplit(' ').next().expect("a sample has a value");
        value
            .parse::<f64>()
            .unwrap_or_else(|e| panic!("`{value}` is not a number: {e}")) as u64
    }

    /// R2848 — a REAL drive loop records every count a multicast transport
    /// takes, at the point upstream's multicast transport takes it.
    ///
    /// The fixture is chosen so each count has one right answer and a wrong
    /// seam gives a different one: the peer's JOIN and its first Frame arrive
    /// batched in ONE datagram (so a per-datagram transport count reads 2
    /// where the walk's reads 3, and the Put's sender is admitted by the very
    /// datagram that carries it); the peer then announces its departure; and
    /// this node publishes one Put. Read back through the stats registry
    /// document, the form the admin metrics leg serves.
    #[cfg(all(feature = "transport-stats", feature = "codec-push"))]
    #[tokio::test]
    async fn the_drive_loop_records_each_count_where_upstream_takes_it() {
        use wz_session_core::frame_encode::encode_frame_with_push;
        use wz_session_core::push_build::build_push_literal;
        use wz_session_core::stats_registry::{MetricsQuery, StatsRegistry};

        let peer = [0x01, 0x02, 0x03, 0x04];
        let mut batch = join0(&params(&peer));
        batch.extend(encode_frame_with_push(
            0,
            build_push_literal("demo/mc", b"hello").expect("push fixture"),
            true,
        ));
        let close = wz_session_core::handshake_encode::encode_multicast_close();
        let received = (batch.len() + close.len()) as u64;
        let (mut link, log) = FakeDriver::with([(batch, src(2)), (close, src(2))]).into_link();

        let producer = MulticastTxProducer::new();
        let group = "udp/224.0.0.224:7446";
        let stats = MulticastTransportStats::new("udp/10.0.0.1:7446", group);
        producer.count_into(Some(&stats));
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();
        let own = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        let outcome = drive_publishing(
            drive_multicast_session_with_membership(
                &mut dispatcher,
                MulticastDriveConfig {
                    params: &own,
                    tick_ms: 5,
                    max_iters: Some(8),
                },
                &mut link,
                &clock,
                |_| {},
                &producer,
                |_members: &[Vec<u8>]| {},
                |_subs: &[String]| {},
                None,
                &stats,
                None,
            ),
            &producer,
            vec![multicast_put_literal("demo/out", b"sent").expect("put item")],
        )
        .await;
        assert_eq!(outcome, MulticastOutcome::IterationLimit);

        let metrics = stats.metrics();
        assert_eq!(
            metrics.peers().count(),
            0,
            "the peer announced its departure"
        );
        let departed = stats.take_departed();
        assert_eq!(departed.len(), 1, "and handed its partition back");
        assert!(stats.take_departed().is_empty(), "exactly once");

        let mut registry = StatsRegistry::new("a1b2", WhatAmI::Peer, "v1");
        let transport = registry.open_multicast_transport(metrics.group());
        registry.set_transport_metrics(transport, metrics.transport().clone());
        let (zid, left) = &departed[0];
        let remote = format!(
            "remote_zid=\"{}\"",
            wz_session_core::zid_hex::zid_to_zenoh_hex(zid)
        );
        let id = registry.open_multicast_peer(
            &wz_session_core::zid_hex::zid_to_zenoh_hex(zid),
            left.whatami,
            metrics.group(),
        );
        registry.set_transport_metrics(id, left.metrics().clone());
        let mut doc = String::new();
        registry.encode_metrics(&mut doc, MetricsQuery::default());

        let group_part = "remote_zid=\"\"";
        let sent: u64 = log.sent().iter().map(|d| d.len() as u64).sum();
        // RX: every byte the link read, and one per message the walk decoded.
        assert_eq!(
            sample(&doc, "zenoh_rx_per_transport_bytes_total", &[group_part]),
            received
        );
        assert_eq!(
            sample(
                &doc,
                "zenoh_rx_transport_message_per_transport_total",
                &[group_part]
            ),
            3,
            "JOIN and Frame from one datagram, then the Close"
        );
        // TX: every datagram written — the JOIN beacons and the one Frame —
        // one transport message each.
        assert_eq!(
            sample(&doc, "zenoh_tx_per_transport_bytes_total", &[group_part]),
            sent
        );
        assert_eq!(
            sample(
                &doc,
                "zenoh_tx_transport_message_per_transport_total",
                &[group_part]
            ),
            log.sent().len() as u64
        );
        assert_eq!(
            sample(
                &doc,
                "zenoh_tx_network_message_per_transport_total",
                &[group_part, "message=\"put\""]
            ),
            1
        );
        // The received Put is counted on its SENDER, its payload on the group.
        assert_eq!(
            sample(
                &doc,
                "zenoh_rx_network_message_per_transport_total",
                &[remote.as_str(), "message=\"put\""]
            ),
            1
        );
        assert_eq!(
            sample(
                &doc,
                "zenoh_rx_network_message_payload_per_transport_bytes_count",
                &[group_part, "message=\"put\""]
            ),
            1
        );
    }

    /// The group's partition is lent to each link of its transport in turn and handed back by it:
    /// a second link counts on from what the first counted, and each JOIN and frame is counted
    /// once, where it is handed to the link. The CONTROL is the first link's reading, alone. Red if
    /// a link does not hand its counts back (the second reading starts again from zero), or if a
    /// datagram is counted both where it is handed over and where it is written (the bytes read
    /// twice what the links wrote).
    #[cfg(all(feature = "transport-stats", feature = "codec-push"))]
    #[tokio::test]
    async fn a_second_link_of_a_transport_counts_on_from_the_first() {
        use wz_session_core::stats_registry::{MetricsQuery, StatsRegistry};

        let producer = MulticastTxProducer::new();
        let stats = MulticastTransportStats::new("udp/10.0.0.1:7446", "udp/224.0.0.224:7446");
        producer.count_into(Some(&stats));
        let own = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        // (bytes, transport messages, puts) the group sent, as the registry serves them.
        let sent_counts = |stats: &MulticastTransportStats| {
            let metrics = stats.metrics();
            let mut registry = StatsRegistry::new("a1b2", WhatAmI::Peer, "v1");
            let transport = registry.open_multicast_transport(metrics.group());
            registry.set_transport_metrics(transport, metrics.transport().clone());
            let mut doc = String::new();
            registry.encode_metrics(&mut doc, MetricsQuery::default());
            let group_part = "remote_zid=\"\"";
            (
                sample(&doc, "zenoh_tx_per_transport_bytes_total", &[group_part]),
                sample(
                    &doc,
                    "zenoh_tx_transport_message_per_transport_total",
                    &[group_part],
                ),
                sample(
                    &doc,
                    "zenoh_tx_network_message_per_transport_total",
                    &[group_part, "message=\"put\""],
                ),
            )
        };
        let mut links = Vec::new();
        for _ in 0..2 {
            let (mut link, log) = FakeDriver::with([]).into_link();
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let clock = TokioTime::new();
            let outcome = drive_publishing(
                drive_multicast_session_with_membership(
                    &mut dispatcher,
                    MulticastDriveConfig {
                        params: &own,
                        tick_ms: 5,
                        max_iters: Some(8),
                    },
                    &mut link,
                    &clock,
                    |_| {},
                    &producer,
                    |_members: &[Vec<u8>]| {},
                    |_subs: &[String]| {},
                    None,
                    &stats,
                    None,
                ),
                &producer,
                vec![multicast_put_literal("demo/out", b"sent").expect("put item")],
            )
            .await;
            assert_eq!(outcome, MulticastOutcome::IterationLimit);
            links.push((log.sent(), sent_counts(&stats)));
        }
        let bytes = |written: &[Vec<u8>]| written.iter().map(|d| d.len() as u64).sum::<u64>();
        let (first_written, first) = &links[0];
        let (second_written, both) = &links[1];
        assert_eq!(
            *first,
            (bytes(first_written), first_written.len() as u64, 1),
            "CONTROL: the first link's JOINs and put, each counted once"
        );
        assert_eq!(
            *both,
            (
                bytes(first_written) + bytes(second_written),
                (first_written.len() + second_written.len()) as u64,
                2
            ),
            "the second link counts on from the first, each datagram once"
        );
    }

    /// R311y107 §5.21 routing-namespace — the MULTICAST ingress strip end to end
    /// inside the loop: a NAMESPACED session admits a peer, then the peer's Frame
    /// carrying a Push on the ABSOLUTE keyexpr `myns/demo/mc` is delivered to a
    /// subscriber registered on the RELATIVE `demo/mc` (namespace stripped at
    /// ingress), while a Push on the OUT-OF-namespace `other/demo/mc` is DROPPED
    /// (never reaches the subscriber). The composed proof of the per-peer ingress
    /// seam driven through the real `drive_multicast_session` fan — the multicast
    /// twin of the unicast `namespace_e2e` loopback proofs.
    #[cfg(all(
        feature = "routing-namespace",
        feature = "codec-push",
        feature = "pubsub-put"
    ))]
    #[tokio::test]
    async fn drive_loop_namespaced_strips_inbound_and_drops_out_of_namespace() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use wz_session_core::frame_encode::encode_frame_with_push;
        use wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr;
        use wz_session_core::observer::ApplicationLayerObserver;
        use wz_session_core::push_build::build_push_literal;

        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let join = join0(&params(&peer_b)); // next_sn_reliable = 0
                                            // Frame 1 (SN 0): in-namespace "myns/demo/mc" -> strips to "demo/mc".
        let in_ns = encode_frame_with_push(
            0,
            build_push_literal("myns/demo/mc", b"in-ns").expect("push fixture"),
            true,
        );
        // Frame 2 (SN 1, the next reliable SN so the gate admits it): out of
        // namespace "other/demo/mc" -> dropped at the namespace ingress.
        let out_ns = encode_frame_with_push(
            1,
            build_push_literal("other/demo/mc", b"out-ns").expect("push fixture"),
            true,
        );

        let mut link = FakeDriver::link_with([(join, src(2)), (in_ns, src(2)), (out_ns, src(2))]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        // The session's per-participant namespace, installed at bring-up.
        dispatcher.set_namespace(wz_session_core::namespace::Namespace::with_keys(
            OwnedNonWildKeyExpr::new("myns").expect("valid namespace"),
            wz_session_core::table_hasher::TableHasher::from_seeds(1, 2),
        ));
        let clock = TokioTime::new();

        let fired = Arc::new(AtomicUsize::new(0));
        let mut observer = ApplicationLayerObserver::new();
        {
            let fired = fired.clone();
            // The app names the RELATIVE keyexpr; the namespace is transparent.
            observer
                .subscribe("demo/mc", move |sample| {
                    assert_eq!(sample.keyexpr, "demo/mc");
                    assert_eq!(sample.payload, b"in-ns");
                    fired.fetch_add(1, Ordering::SeqCst);
                })
                .expect("no quota is stated on this table");
        }

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(8),
            },
            &mut link,
            &clock,
            |event| {
                observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
            },
            &MulticastTxProducer::new(),
        )
        .await;

        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(dispatcher.active_peers(), 1);
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "only the in-namespace Push (stripped to demo/mc) reaches the subscriber; \
             the out-of-namespace Push is dropped at ingress"
        );
    }

    /// R311lq — the queryable REPLY plane end-to-end inside the loop: a peer
    /// JOINs, then sends a Query Frame (at the JOIN-advertised next SN)
    /// matching a registered queryable. The observer dispatches the Query to
    /// the handler (which stages a reply), the `on_event` closure drains the
    /// staged reply through `MulticastReplySink` onto the loop's outbound
    /// channel, and the loop frames the `Response` + its terminal
    /// `ResponseFinal` and multicasts them to the group — the multicast mirror
    /// of the unicast queryable reply path (zenoh-pico `_z_send_reply` ->
    /// `_z_send_n_msg` over the multicast transport, src/net/primitives.c).
    #[cfg(all(feature = "query-queryable", feature = "codec-response-final"))]
    #[tokio::test]
    async fn drive_loop_emits_queryable_reply_over_multicast() {
        use wz_session_core::frame_encode::encode_frame_with_request;
        use wz_session_core::network_message::NetworkMessage;
        use wz_session_core::observer::ApplicationLayerObserver;
        use wz_session_core::request_build::build_request_query;

        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let join = join0(&params(&peer_b)); // next_sn_reliable = 0
                                            // A literal-keyexpr Query for "demo/mc", request id 7, on the reliable
                                            // channel at the JOIN-advertised next SN (so the per-peer SN gate
                                            // admits it).
        let query = encode_frame_with_request(
            /*sn=*/ 0,
            build_request_query(
                7,
                wz_session_core::wire_key::WireKey::literal("demo/mc").expect("a literal key"),
            )
            .expect("query fixture"),
            /*reliable=*/ true,
        );

        let (mut link, sent) = FakeDriver::with([(join, src(2)), (query, src(2))]).into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        let mut observer = ApplicationLayerObserver::new();
        observer.with_app(|app_half| {
            app_half
                .queryables
                .register("demo/mc", |_query, responder| {
                    let _ = responder.send(wz_session_core::query_sink::AnswerParts::put(
                        b"reply-over-multicast",
                    ));
                })
                .expect("no quota is stated on this table")
        });

        // The reply sink pushes through the group's producer: the closure
        // pushes each drained reply onto the pipeline the loop attached, and
        // the transmit task writes it to the group (the A1c TX seam, R2937).
        let producer = MulticastTxProducer::new();
        let sink = MulticastReplySink::new(
            TokioReplyBacking::new(producer.clone()),
            wz_session_core::policy::DeclareQosExt::Stamped,
            wz_session_core::policy::ErrForm::default(),
        );

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(12),
            },
            &mut link,
            &clock,
            |event| {
                observer.dispatch_event_replying(
                    event,
                    &wz_session_core::declare_reply_sink::Unanswered,
                    &sink,
                );
            },
            &producer,
        )
        .await;

        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(dispatcher.active_peers(), 1, "JOIN admitted the querier");

        // Classify the multicast TX: skip the JOIN beacons (not T_MID_FRAME),
        // decode each Frame payload, and tally the reply-chain messages.
        let mut responses = 0usize;
        let mut finals = 0usize;
        for dg in &sent.sent() {
            if let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(dg) {
                if let Ok(messages) = parse_frame_payload(&payload) {
                    for m in &messages {
                        match m {
                            NetworkMessage::Response(_) => responses += 1,
                            NetworkMessage::ResponseFinal(rf) => {
                                assert_eq!(rf.request_id, 7, "Final terminates rid 7's chain");
                                finals += 1;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        assert_eq!(responses, 1, "exactly one Response reached the group");
        assert_eq!(
            finals, 1,
            "exactly one ResponseFinal terminated the reply chain"
        );
    }

    /// R311y107 §5.21 routing-namespace — the multicast REPLY-plane egress
    /// round-trip: a NAMESPACED session receives an in-namespace Query
    /// `myns/demo/mc`, the ingress strips it to the relative `demo/mc` so the
    /// queryable (registered on `demo/mc`) matches, the staged `Response` is built
    /// relative, and the EGRESS dequeue decorator re-prefixes it back to
    /// `myns/demo/mc` on the wire. The egress twin of the ingress-strip e2e — the
    /// composed proof that the reply seam (the `Response` variant) is namespaced
    /// through the real `drive_multicast_session` dequeue, closing the
    /// implementation-panel egress-composition gap. A reply that shipped BARE
    /// (`demo/mc`) would be dropped by a namespaced querier's ingress and hang its
    /// `z_get` — the silent failure this proof guards.
    #[cfg(all(
        feature = "routing-namespace",
        feature = "query-queryable",
        feature = "codec-response-final"
    ))]
    #[tokio::test]
    async fn drive_loop_namespaced_reply_is_reprefixed_on_egress() {
        use wz_codecs::wireexpr::WireexprOwnedVariant;
        use wz_session_core::frame_encode::encode_frame_with_request;
        use wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr;
        use wz_session_core::network_message::NetworkMessage;
        use wz_session_core::observer::ApplicationLayerObserver;
        use wz_session_core::request_build::build_request_query;

        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let join = join0(&params(&peer_b));
        // A remote NAMESPACED querier puts the ABSOLUTE keyexpr myns/demo/mc on
        // the wire (request id 7, reliable, at the JOIN-advertised next SN).
        let query = encode_frame_with_request(
            0,
            build_request_query(
                7,
                wz_session_core::wire_key::WireKey::literal("myns/demo/mc").expect("a literal key"),
            )
            .expect("query fixture"),
            true,
        );

        let (mut link, sent) = FakeDriver::with([(join, src(2)), (query, src(2))]).into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        dispatcher.set_namespace(wz_session_core::namespace::Namespace::with_keys(
            OwnedNonWildKeyExpr::new("myns").expect("valid namespace"),
            wz_session_core::table_hasher::TableHasher::from_seeds(1, 2),
        ));
        let clock = TokioTime::new();

        let mut observer = ApplicationLayerObserver::new();
        // Registered on the RELATIVE keyexpr — it only matches if the inbound
        // Query was stripped from myns/demo/mc to demo/mc at ingress.
        observer.with_app(|app_half| {
            app_half
                .queryables
                .register("demo/mc", |_query, responder| {
                    let _ = responder.send(wz_session_core::query_sink::AnswerParts::put(
                        b"reply-over-multicast",
                    ));
                })
                .expect("no quota is stated on this table")
        });

        let producer = MulticastTxProducer::new();
        let sink = MulticastReplySink::new(
            TokioReplyBacking::new(producer.clone()),
            wz_session_core::policy::DeclareQosExt::Stamped,
            wz_session_core::policy::ErrForm::default(),
        );

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(12),
            },
            &mut link,
            &clock,
            |event| {
                observer.dispatch_event_replying(
                    event,
                    &wz_session_core::declare_reply_sink::Unanswered,
                    &sink,
                );
            },
            &producer,
        )
        .await;

        assert_eq!(outcome, MulticastOutcome::IterationLimit);

        // The emitted Response carries the ABSOLUTE myns/demo/mc (the relative
        // reply re-prefixed at the egress dequeue).
        let mut responses = 0usize;
        for dg in &sent.sent() {
            if let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(dg) {
                if let Ok(messages) = parse_frame_payload(&payload) {
                    for m in &messages {
                        if let NetworkMessage::Response(r) = m {
                            let suffix = match &r.keyexpr.body {
                                WireexprOwnedVariant::WireexprLocal(a) => a
                                    .suffix
                                    .as_option()
                                    .map(|s| s.as_text().into_inner().as_str()),
                                WireexprOwnedVariant::WireexprNonlocal(a) => a
                                    .suffix
                                    .as_option()
                                    .map(|s| s.as_text().into_inner().as_str()),
                            };
                            assert_eq!(
                                suffix,
                                Some("myns/demo/mc"),
                                "the reply is re-prefixed to the namespace on egress"
                            );
                            responses += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(
            responses, 1,
            "exactly one namespaced Response reached the group"
        );
    }

    /// R311lr — the declarer-side liveliness DECLARE-reply plane end-to-end
    /// inside the loop: a peer JOINs, then sends a CURRENT liveliness
    /// `Interest` Frame (at the JOIN-advertised next SN) matching a held local
    /// liveliness token. The observer dispatches the Interest to the
    /// `LocalTokenRegistry`, which writes a `Declare(DeclToken)` reply + a
    /// terminating `Declare(DeclFinal)` through `MulticastReplySink`'s
    /// `DeclareReplySink` impl onto the loop's outbound channel, and the loop
    /// frames the `Declare`s and multicasts them to the group — the multicast
    /// mirror of the unicast declarer interest-response path (zenoh-pico
    /// `_z_send_declare` -> `_z_send_n_msg` over the multicast transport,
    /// src/net/primitives.c:52). The sink takes ONLY the declare-reply
    /// concern (the dispatch's answers): no queryable is registered, and the
    /// connectionless multicast transport has no liveliness-get reconnect
    /// cache, so per the R311lq segregation the sink need not satisfy the
    /// `ResponseSink` data-reply nor the `LivelinessGetPrune` concerns here.
    #[cfg(feature = "liveliness-token")]
    #[tokio::test]
    async fn drive_loop_emits_liveliness_token_reply_over_multicast() {
        use wz_codecs::declare::DeclareOwnedVariant;
        use wz_session_core::frame_encode::encode_frame_with_interest;
        use wz_session_core::interest_build::build_interest_liveliness_get;
        use wz_session_core::network_message::NetworkMessage;
        use wz_session_core::observer::ApplicationLayerObserver;

        let peer_b = [0x01, 0x02, 0x03, 0x04];
        let join = join0(&params(&peer_b)); // next_sn_reliable = 0
                                            // A CURRENT liveliness get for "demo/live", interest id 9, on the
                                            // reliable channel at the JOIN-advertised next SN (so the per-peer SN
                                            // gate admits it). mapping_id 0 + literal suffix = a literal keyexpr.
        let interest = encode_frame_with_interest(
            /*sn=*/ 0,
            build_interest_liveliness_get(9, 0, Some("demo/live")).expect("interest fixture"),
            /*reliable=*/ true,
        );

        let (mut link, sent) = FakeDriver::with([(join, src(2)), (interest, src(2))]).into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        // A held local liveliness token at the queried keyexpr — the declarer
        // replies with it (and only it: the sole registered token matches).
        let mut observer = ApplicationLayerObserver::new();
        observer.with_app(|app_half| {
            app_half
                .local_tokens
                .register(/*token_id=*/ 3, "demo/live")
                .expect("register held token")
        });

        // The reply sink pushes through the group's producer: the dispatch
        // writes the declare interest-response onto the attached
        // pipeline, one `Declare` per frame (the A1c TX seam, R2937).
        let producer = MulticastTxProducer::new();
        let sink = MulticastReplySink::new(
            TokioReplyBacking::new(producer.clone()),
            wz_session_core::policy::DeclareQosExt::Stamped,
            wz_session_core::policy::ErrForm::default(),
        );

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(12),
            },
            &mut link,
            &clock,
            |event| {
                observer.dispatch_event(event, &sink);
            },
            &producer,
        )
        .await;

        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(dispatcher.active_peers(), 1, "JOIN admitted the querier");

        // Classify the multicast TX: skip the JOIN beacons (not T_MID_FRAME),
        // decode each Frame payload, and tally the declare-reply chain. Both
        // the DeclToken and the terminating DeclFinal carry the get's
        // interest_id (9) — the correlation the querier matches on.
        let mut tokens = 0usize;
        let mut finals = 0usize;
        for dg in &sent.sent() {
            if let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(dg) {
                if let Ok(messages) = parse_frame_payload(&payload) {
                    for m in &messages {
                        if let NetworkMessage::Declare(d) = m {
                            match &d.body {
                                DeclareOwnedVariant::CodecZenohDeclToken(_) => {
                                    assert_eq!(
                                        d.interest_id,
                                        Some(9).into(),
                                        "DeclToken is tagged with the get's interest id"
                                    );
                                    tokens += 1;
                                }
                                DeclareOwnedVariant::CodecZenohDeclFinal(_) => {
                                    assert_eq!(
                                        d.interest_id,
                                        Some(9).into(),
                                        "DeclFinal terminates the get's interest id"
                                    );
                                    finals += 1;
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(tokens, 1, "exactly one DeclToken reply reached the group");
        assert_eq!(
            finals, 1,
            "exactly one DeclFinal terminated the interest-response chain"
        );
    }

    /// A Frame from an address that never JOINed is dropped before payload
    /// decode (zenoh-pico "Dropping _Z_FRAME from unknown peer").
    #[cfg(all(feature = "codec-push", feature = "pubsub-put"))]
    #[tokio::test]
    async fn drive_loop_drops_frame_from_unknown_peer() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use wz_session_core::frame_encode::encode_frame_with_push;
        use wz_session_core::observer::ApplicationLayerObserver;
        use wz_session_core::push_build::build_push_literal;

        let push = build_push_literal("demo/mc", b"orphan").expect("push fixture");
        let frame = encode_frame_with_push(0, push, true);
        let mut link = FakeDriver::link_with([(frame, src(7))]); // no prior JOIN
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        let fired = Arc::new(AtomicUsize::new(0));
        let mut observer = ApplicationLayerObserver::new();
        {
            let fired = fired.clone();
            observer
                .subscribe("demo/mc", move |_| {
                    fired.fetch_add(1, Ordering::SeqCst);
                })
                .expect("no quota is stated on this table");
        }

        drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(5),
            },
            &mut link,
            &clock,
            |event| {
                observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
            },
            &MulticastTxProducer::new(),
        )
        .await;

        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "unattributed frame must drop"
        );
    }

    // ── A1c — TX half: queued publish -> minted SN -> framed multicast ──

    /// A queued owned publication leaves the loop as a `T_MID_FRAME`
    /// whose minted SN matches the JOIN-advertised baseline (0), whose
    /// payload round-trips back to the Push, and whose emission advances
    /// the advertised `next_sn` in subsequent JOIN beacons — on the
    /// RELIABLE channel (`multicast_put_literal` mirrors pico's
    /// `Z_RELIABILITY_DEFAULT = RELIABLE` put default).
    #[cfg(feature = "codec-push")]
    #[tokio::test]
    async fn drive_loop_frames_queued_push_and_advances_join_next_sn() {
        use wz_session_core::network_message::NetworkMessage;

        let producer = MulticastTxProducer::new();
        let (mut link, sent) = FakeDriver::with([]).into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        let own = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        let outcome = drive_publishing(
            drive_multicast_session(
                &mut dispatcher,
                MulticastDriveConfig {
                    params: &own,
                    tick_ms: 5,
                    max_iters: Some(8),
                },
                &mut link,
                &clock,
                |_| {},
                &producer,
            ),
            &producer,
            vec![multicast_put_literal("demo/mc", b"tx-half").expect("put item")],
        )
        .await;
        assert_eq!(outcome, MulticastOutcome::IterationLimit);

        // Exactly one data frame went out, on the reliable channel
        // (R flag set — the pico put default), carrying SN 0 and the
        // Push payload.
        let frames: Vec<Vec<u8>> = sent
            .sent()
            .into_iter()
            .filter(|d| d[0] & 0x1f == wire_const::T_MID_FRAME)
            .collect();
        assert_eq!(frames.len(), 1, "one queued publish = one data frame");
        assert_ne!(
            frames[0][0] & wire_const::FLAG_T_FRAME_R,
            0,
            "multicast_put_literal publishes reliable (pico Z_RELIABILITY_DEFAULT)"
        );
        let parsed = parse_inbound(&frames[0]).expect("frame parses");
        let InboundFrame::Frame { sn, payload, .. } = parsed else {
            panic!("expected Frame");
        };
        assert_eq!(sn, 0, "first mint on a fresh ring is 0");
        let messages = parse_frame_payload(&payload).expect("payload parses");
        assert_eq!(messages.len(), 1);
        assert!(
            matches!(&messages[0], NetworkMessage::Push(_)),
            "payload is the queued Push"
        );

        // The JOIN beacons emitted AFTER the publish advertise the
        // advanced reliable next_sn (init_rx_seq stays truthful).
        let last_join = sent
            .sent()
            .into_iter()
            .rev()
            .find(|d| d[0] & 0x1f == wire_const::T_MID_JOIN)
            .expect("at least one JOIN beacon");
        let join = decode_join(&last_join).expect("JOIN decodes");
        assert_eq!(join.next_sn_reliable, 1, "publish advanced the ring");
        assert_eq!(join.next_sn_best_effort, 0, "best-effort channel untouched");
    }

    /// R311y107 §5.21 routing-namespace — the multicast PUBLISH egress
    /// (same-namespace delivery, egress half): a NAMESPACED session's queued Put
    /// on the RELATIVE `demo/mc` leaves the loop's dequeue decorator framed as the
    /// ABSOLUTE `myns/demo/mc` on the wire, so a namespaced peer on the group
    /// strips it back to `demo/mc`. The egress twin of the ingress-strip e2e —
    /// proves the Push egress arm fires through the real `drive_multicast_session`
    /// dequeue (the design's "same-ns delivery" plan item).
    #[cfg(all(
        feature = "routing-namespace",
        feature = "codec-push",
        feature = "pubsub-put"
    ))]
    #[tokio::test]
    async fn drive_loop_namespaced_publish_is_prefixed_on_egress() {
        use wz_codecs::wireexpr::WireexprOwnedVariant;
        use wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr;
        use wz_session_core::network_message::NetworkMessage;

        let producer = MulticastTxProducer::new();
        let (mut link, sent) = FakeDriver::with([]).into_link();
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        dispatcher.set_namespace(wz_session_core::namespace::Namespace::with_keys(
            OwnedNonWildKeyExpr::new("myns").expect("valid namespace"),
            wz_session_core::table_hasher::TableHasher::from_seeds(1, 2),
        ));
        let clock = TokioTime::new();

        let own = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        let outcome = drive_publishing(
            drive_multicast_session(
                &mut dispatcher,
                MulticastDriveConfig {
                    params: &own,
                    tick_ms: 5,
                    max_iters: Some(8),
                },
                &mut link,
                &clock,
                |_| {},
                &producer,
            ),
            // The app publishes the RELATIVE keyexpr; the namespace is
            // transparent, applied by the pipeline the loop attached.
            &producer,
            vec![multicast_put_literal("demo/mc", b"ns-tx").expect("put item")],
        )
        .await;
        assert_eq!(outcome, MulticastOutcome::IterationLimit);

        let frames: Vec<Vec<u8>> = sent
            .sent()
            .into_iter()
            .filter(|d| d[0] & 0x1f == wire_const::T_MID_FRAME)
            .collect();
        assert_eq!(frames.len(), 1, "one queued publish = one data frame");
        let InboundFrame::Frame { payload, .. } = parse_inbound(&frames[0]).expect("frame parses")
        else {
            panic!("expected Frame");
        };
        let messages = parse_frame_payload(&payload).expect("payload parses");
        let NetworkMessage::Push(p) = &messages[0] else {
            panic!("payload is a Push")
        };
        let suffix = match &p.keyexpr.body {
            WireexprOwnedVariant::WireexprLocal(a) => a
                .suffix
                .as_option()
                .map(|s| s.as_text().into_inner().as_str()),
            WireexprOwnedVariant::WireexprNonlocal(a) => a
                .suffix
                .as_option()
                .map(|s| s.as_text().into_inner().as_str()),
        };
        assert_eq!(
            suffix,
            Some("myns/demo/mc"),
            "the published keyexpr is namespaced on egress"
        );
    }

    // ── R311kn — multicast fragment RX: per-peer chains through the
    //    loop's reassembly Router ──

    // R2448 — `codec-fragment` joins the list because `fragment_dgram` builds
    // its wire through the production composer, exactly as `push_batch_bytes`
    // builds its batch through the production push/frame encoders that
    // `codec-push` / `pubsub-put` name. The module's cfg states every feature
    // its FIXTURES need, not only the one its subject needs.
    #[cfg(all(
        feature = "reassembly",
        feature = "codec-fragment",
        feature = "codec-push",
        feature = "pubsub-put"
    ))]
    mod fragment_rx {
        use super::*;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use wz_session_core::frame_encode::encode_frame_with_push;
        use wz_session_core::observer::ApplicationLayerObserver;
        use wz_session_core::push_build::build_push_literal;

        /// The serialized NetworkMessage batch a data frame would carry —
        /// built through the production encoders (push -> frame -> parse
        /// back the payload) so the fixture cannot drift from the wire.
        fn push_batch_bytes(keyexpr: &str, payload: &[u8]) -> Vec<u8> {
            let push = build_push_literal(keyexpr, payload).expect("push fixture");
            let frame = encode_frame_with_push(0, push, true);
            let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(&frame) else {
                panic!("frame fixture must parse");
            };
            payload.into_vec()
        }

        /// One reliable `T_MID_FRAGMENT` datagram, through the PRODUCTION wire
        /// composer.
        ///
        /// R2417 — it used to hand-build `[flags|MID][VLE(sn)][chunk]` here,
        /// which was a marker-less chain no real peer sends any more: the
        /// beacon these fixtures admit their peer with
        /// ([`join0`]) now announces this node's protocol patch level, so the
        /// peer is held to the `0x2 First` chain-start contract. `first` names
        /// the chain's leading fragment and the composer writes the ext, so the
        /// fixture cannot carry a second spelling of that byte.
        fn fragment_dgram(sn: u8, more: bool, first: bool, chunk: &[u8]) -> Vec<u8> {
            assert!(sn < 0x80, "single-byte VLE fixture range");
            wz_session_core::frame_encode::build_fragment_wire(
                u64::from(sn),
                chunk,
                /*reliable=*/ true,
                more,
                first,
                /*drop_marker=*/ false,
                None,
            )
        }

        /// A subscriber observer + fire counter for "demo/mc".
        fn counting_observer(
            expect_payload: &'static [u8],
        ) -> (ApplicationLayerObserver, Arc<AtomicUsize>) {
            let fired = Arc::new(AtomicUsize::new(0));
            let mut observer = ApplicationLayerObserver::new();
            {
                let fired = fired.clone();
                observer
                    .subscribe("demo/mc", move |sample| {
                        assert_eq!(sample.payload, expect_payload);
                        fired.fetch_add(1, Ordering::SeqCst);
                    })
                    .expect("no quota is stated on this table");
            }
            (observer, fired)
        }

        /// A two-fragment chain from a JOINed peer reassembles inside the
        /// drive loop and reaches the subscriber exactly once, through the
        /// SAME observer fan the whole-frame path uses (zenoh-pico
        /// `_z_multicast_handle_fragment_inner` -> defrag ->
        /// `_z_handle_network_message`).
        #[tokio::test]
        async fn drive_loop_reassembles_fragment_chain_to_subscriber() {
            let peer_b = [0x01, 0x02, 0x03, 0x04];
            let join = join0(&params(&peer_b)); // next_sn_reliable = 0
            let batch = push_batch_bytes("demo/mc", b"frag-over-multicast");
            let (head, tail) = batch.split_at(batch.len() / 2);

            let mut link = FakeDriver::link_with([
                (join, src(2)),
                (fragment_dgram(0, true, true, head), src(2)),
                (fragment_dgram(1, false, false, tail), src(2)),
            ]);
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let clock = TokioTime::new();
            let (mut observer, fired) = counting_observer(b"frag-over-multicast");

            let outcome = drive_multicast_session(
                &mut dispatcher,
                MulticastDriveConfig {
                    params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                    tick_ms: 5,
                    max_iters: Some(8),
                },
                &mut link,
                &clock,
                |event| {
                    observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
                },
                &MulticastTxProducer::new(),
            )
            .await;

            assert_eq!(outcome, MulticastOutcome::IterationLimit);
            assert_eq!(
                fired.load(Ordering::SeqCst),
                1,
                "the reassembled Push must reach the subscriber exactly once"
            );
        }

        /// R2848 — a REASSEMBLED message is counted too, once, on its sender:
        /// the chain's completion fans from a different site than a whole
        /// Frame's, so it is a separate recording point. Each fragment is a
        /// transport message of its own, as upstream decodes one per fragment.
        #[cfg(feature = "transport-stats")]
        #[tokio::test]
        async fn a_reassembled_message_is_counted_once_on_its_sender() {
            use wz_session_core::stats_registry::{MetricsQuery, StatsRegistry};

            let peer = [0x01, 0x02, 0x03, 0x04];
            let batch = push_batch_bytes("demo/mc", b"frag-over-multicast");
            let (head, tail) = batch.split_at(batch.len() / 2);
            let mut link = FakeDriver::link_with([
                (join0(&params(&peer)), src(2)),
                (fragment_dgram(0, true, true, head), src(2)),
                (fragment_dgram(1, false, false, tail), src(2)),
            ]);
            let stats = MulticastTransportStats::new("udp/10.0.0.1:7446", "udp/224.0.0.224:7446");
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let clock = TokioTime::new();
            let _ = drive_multicast_session_with_membership(
                &mut dispatcher,
                MulticastDriveConfig {
                    params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                    tick_ms: 5,
                    max_iters: Some(8),
                },
                &mut link,
                &clock,
                |_| {},
                &MulticastTxProducer::new(),
                |_members: &[Vec<u8>]| {},
                |_subs: &[String]| {},
                None,
                &stats,
                None,
            )
            .await;

            let metrics = stats.metrics();
            let mut registry = StatsRegistry::new("a1b2", WhatAmI::Peer, "v1");
            let transport = registry.open_multicast_transport(metrics.group());
            registry.set_transport_metrics(transport, metrics.transport().clone());
            let (zid, on_group) = metrics.peers().next().expect("the peer is on the group");
            let hex = wz_session_core::zid_hex::zid_to_zenoh_hex(zid);
            let id = registry.open_multicast_peer(&hex, on_group.whatami, metrics.group());
            registry.set_transport_metrics(id, on_group.metrics().clone());
            let mut doc = String::new();
            registry.encode_metrics(&mut doc, MetricsQuery::default());

            let remote = format!("remote_zid=\"{hex}\"");
            assert_eq!(
                sample(
                    &doc,
                    "zenoh_rx_network_message_per_transport_total",
                    &[remote.as_str(), "message=\"put\""]
                ),
                1,
                "the completed chain is one message, counted on its sender"
            );
            assert_eq!(
                sample(
                    &doc,
                    "zenoh_rx_transport_message_per_transport_total",
                    &["remote_zid=\"\""]
                ),
                3,
                "the JOIN and each of the two fragments"
            );
        }

        /// A fragment chain from an address that never JOINed is dropped
        /// before any chain opens (pico "Dropping Z_FRAGMENT from unknown
        /// peer").
        #[tokio::test]
        async fn drive_loop_drops_fragments_from_unknown_peer() {
            let batch = push_batch_bytes("demo/mc", b"orphan");
            let (head, tail) = batch.split_at(batch.len() / 2);
            let mut link = FakeDriver::link_with([
                (fragment_dgram(0, true, true, head), src(7)), // no prior JOIN
                (fragment_dgram(1, false, false, tail), src(7)),
            ]);
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let clock = TokioTime::new();
            let (mut observer, fired) = counting_observer(b"orphan");

            drive_multicast_session(
                &mut dispatcher,
                MulticastDriveConfig {
                    params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                    tick_ms: 5,
                    max_iters: Some(6),
                },
                &mut link,
                &clock,
                |event| {
                    observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
                },
                &MulticastTxProducer::new(),
            )
            .await;

            assert_eq!(
                fired.load(Ordering::SeqCst),
                0,
                "unattributed chain must drop"
            );
        }

        /// An out-of-order FRAME between two fragments clears the open
        /// chain (pico clears the channel dbuf on a frame SN-gate reject),
        /// so the chain's tail can no longer complete it.
        #[tokio::test]
        async fn drive_loop_frame_ooo_aborts_open_chain() {
            let peer_b = [0x01, 0x02, 0x03, 0x04];
            let join = join0(&params(&peer_b)); // next_sn_reliable = 0
            let batch = push_batch_bytes("demo/mc", b"never-delivered");
            let (head, tail) = batch.split_at(batch.len() / 2);
            // A stale whole frame (replaying SN 0, which the first fragment
            // already consumed) — rejected by the frame gate, clearing the
            // chain head staged at SN 0.
            let stale_frame = encode_frame_with_push(
                0,
                build_push_literal("demo/mc", b"stale").expect("push fixture"),
                true,
            );

            let mut link = FakeDriver::link_with([
                (join, src(2)),
                (fragment_dgram(0, true, true, head), src(2)),
                (stale_frame, src(2)),
                (fragment_dgram(1, false, false, tail), src(2)),
            ]);
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let clock = TokioTime::new();
            let (mut observer, fired) = counting_observer(b"never-delivered");

            drive_multicast_session(
                &mut dispatcher,
                MulticastDriveConfig {
                    params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                    tick_ms: 5,
                    max_iters: Some(10),
                },
                &mut link,
                &clock,
                |event| {
                    observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
                },
                &MulticastTxProducer::new(),
            )
            .await;

            assert_eq!(
                fired.load(Ordering::SeqCst),
                0,
                "a frame SN-gate reject must clear the channel's open chain"
            );
        }

        /// A peer's Close aborts its open chain BEFORE the slot recycles:
        /// a new peer admitted into the SAME slot starts its chains clean
        /// (no generation mixing across the recycled chain key).
        #[tokio::test]
        async fn drive_loop_close_aborts_chain_before_slot_reuse() {
            let peer_b = [0x01, 0x02, 0x03, 0x04];
            let peer_c = [0x05, 0x06, 0x07, 0x08];
            let batch = push_batch_bytes("demo/mc", b"second-peer-clean");
            let (head, tail) = batch.split_at(batch.len() / 2);

            // Peer B (slot 0) opens a chain at SN 5..., then Closes. Peer C
            // (from another address, admitted into the recycled slot 0)
            // sends a clean 2-fragment chain at SN 0/1. Without the
            // eviction abort, B's poisoned head (SN 5) would make C's SN 0
            // continuation non-consecutive and abort C's chain instead.
            let join_b = params(&peer_b);
            let mut b_tx = MulticastTxConduits::new(sn::mask_from_res(join_b.seq_num_res));
            // B advertises next_sn_reliable = 5: mint 5 on the DEFAULT reliable
            // conduit (the crate-private field setter is not reachable cross-crate).
            for _ in 0..5 {
                b_tx.mint(wz_session_core::qos::Priority::DEFAULT, true);
            }
            let join_b_dgram = encode_join(&join_b, &b_tx);

            let mut link = FakeDriver::link_with([
                (join_b_dgram, src(2)),
                (fragment_dgram(5, true, true, b"poison-head"), src(2)),
                (std::vec![wire_const::T_MID_CLOSE, 0x00], src(2)),
                (join0(&params(&peer_c)), src(3)), // recycles slot 0
                (fragment_dgram(0, true, true, head), src(3)),
                (fragment_dgram(1, false, false, tail), src(3)),
            ]);
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let clock = TokioTime::new();
            let (mut observer, fired) = counting_observer(b"second-peer-clean");

            drive_multicast_session(
                &mut dispatcher,
                MulticastDriveConfig {
                    params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                    tick_ms: 5,
                    max_iters: Some(12),
                },
                &mut link,
                &clock,
                |event| {
                    observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
                },
                &MulticastTxProducer::new(),
            )
            .await;

            assert_eq!(dispatcher.active_peers(), 1, "B closed, C live");
            assert_eq!(
                fired.load(Ordering::SeqCst),
                1,
                "the recycled slot's new chain must complete cleanly"
            );
        }
    }

    // ── R311ko — multicast fragment TX: an oversize publish re-frames as
    //    a T_MID_FRAGMENT chain at the loop's outbound seam ──

    #[cfg(all(
        feature = "transport-fragmentation",
        feature = "reassembly",
        feature = "codec-push",
        feature = "pubsub-put"
    ))]
    mod fragment_tx {
        use super::*;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use wz_session_core::observer::ApplicationLayerObserver;

        /// A group configured with a small frame budget — the owned push
        /// codec caps payloads at the bounded profile (msg_put
        /// `max-size="256"`), so "oversize" is a frame past a SMALL batch
        /// budget, exactly how the unicast fragmentation fixtures shrink
        /// the negotiated mtu rather than growing the message.
        fn small_batch_params(zid: &[u8]) -> MulticastParams {
            let base = params(zid);
            MulticastParams {
                batch_size: 64,
                // R2937 — lanes that hold a whole chain: these witnesses are
                // about the chain's shape, and a lane of the default two
                // 64-byte batches would make each later fragment wait on the
                // transmit task, which a push made as the link attaches can
                // outrun (a congestion drop, and a different test).
                tx_queue: wz_session_core::session_init_params::TxQueueConf {
                    sizes: [16; wz_session_core::qos::Priority::NUM],
                    ..base.tx_queue
                },
                ..base
            }
        }

        /// A payload comfortably past the 64-byte group batch budget,
        /// inside the owned-codec bound.
        fn oversize_payload() -> Vec<u8> {
            (0..200u32).map(|i| (i * 13) as u8).collect()
        }

        /// A queued oversize Push leaves the loop as a reliable
        /// `T_MID_FRAGMENT` chain — no oversize `T_MID_FRAME` reaches the
        /// wire, every datagram fits the batch budget, the chain SNs are
        /// ring-consecutive from the frame's minted SN (0 on a fresh
        /// ring), and the follow-on mints advance the JOIN-advertised
        /// `next_sn_reliable` to one past the chain (zenoh-pico
        /// `_z_transport_tx_send_fragment` parity).
        #[tokio::test]
        async fn drive_loop_publishes_oversize_put_as_fragment_chain() {
            let p = small_batch_params(&[0xAA, 0xBB, 0xCC, 0xDD]);
            let producer = MulticastTxProducer::new();
            let (mut link, sent) = FakeDriver::with([]).into_link();
            let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let clock = TokioTime::new();
            drive_publishing(
                drive_multicast_session(
                    &mut dispatcher,
                    MulticastDriveConfig {
                        params: &p,
                        tick_ms: 5,
                        max_iters: Some(8),
                    },
                    &mut link,
                    &clock,
                    |_| {},
                    &producer,
                ),
                &producer,
                vec![multicast_put_literal("demo/mc", &oversize_payload()).expect("put item")],
            )
            .await;

            assert!(
                !sent
                    .sent()
                    .into_iter()
                    .any(|d| d[0] & 0x1f == wire_const::T_MID_FRAME),
                "an oversize publish must never leave as a whole frame"
            );
            let frags: Vec<Vec<u8>> = sent
                .sent()
                .into_iter()
                .filter(|d| d[0] & 0x1f == wire_const::T_MID_FRAGMENT)
                .collect();
            assert!(frags.len() > 1, "200-byte put at batch 64 must fragment");
            for (i, frag) in frags.iter().enumerate() {
                assert!(
                    frag.len() <= p.batch_size as usize,
                    "fragment {i} is {} bytes, exceeds the batch budget",
                    frag.len()
                );
                let Ok(InboundFrame::Fragment {
                    reliable, sn, more, ..
                }) = parse_inbound(frag)
                else {
                    panic!("fragment {i} must parse");
                };
                assert!(reliable, "put default rides the reliable channel");
                assert_eq!(sn, i as u64, "chain SNs walk from the minted 0");
                assert_eq!(more, i + 1 < frags.len(), "M on all but the last");
            }

            // The JOIN beacons emitted AFTER the chain advertise the
            // post-chain next_sn (the chain consumed count SNs total).
            let last_join = sent
                .sent()
                .into_iter()
                .rev()
                .find(|d| d[0] & 0x1f == wire_const::T_MID_JOIN)
                .expect("at least one JOIN beacon");
            let join = decode_join(&last_join).expect("JOIN decodes");
            assert_eq!(
                join.next_sn_reliable,
                frags.len() as u64,
                "the chain consumed count SNs"
            );
        }

        /// TX -> RX round-trip through the production bytes: node A's
        /// drive loop publishes an oversize put, and node B's drive loop —
        /// fed A's emitted datagrams verbatim (JOIN beacons + fragment
        /// chain) — admits A, reassembles the chain, and fans the put to
        /// a registered subscriber exactly once.
        #[tokio::test]
        async fn drive_loop_oversize_put_round_trips_through_peer_loop() {
            let payload = oversize_payload();
            let producer = MulticastTxProducer::new();
            let (mut link_a, sent_a) = FakeDriver::with([]).into_link();
            let mut dispatcher_a = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
            let clock = TokioTime::new();
            let own = small_batch_params(&[0xAA, 0xBB, 0xCC, 0xDD]);
            drive_publishing(
                drive_multicast_session(
                    &mut dispatcher_a,
                    MulticastDriveConfig {
                        params: &own,
                        tick_ms: 5,
                        max_iters: Some(8),
                    },
                    &mut link_a,
                    &clock,
                    |_| {},
                    &producer,
                ),
                &producer,
                vec![multicast_put_literal("demo/mc", &payload).expect("put item")],
            )
            .await;

            // Node B ingests A's wire output in emit order.
            let inbound: Vec<(Vec<u8>, SocketAddr)> =
                sent_a.sent().iter().map(|d| (d.clone(), src(7))).collect();
            let budget = inbound.len() + 6;
            let mut link_b = FakeDriver::link_with(inbound);
            let mut dispatcher_b = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));

            let fired = Arc::new(AtomicUsize::new(0));
            let mut observer = ApplicationLayerObserver::new();
            {
                let fired = fired.clone();
                let expect = payload.clone();
                observer
                    .subscribe("demo/mc", move |sample| {
                        assert_eq!(sample.payload, &expect[..]);
                        fired.fetch_add(1, Ordering::SeqCst);
                    })
                    .expect("no quota is stated on this table");
            }

            drive_multicast_session(
                &mut dispatcher_b,
                MulticastDriveConfig {
                    params: &small_batch_params(&[0x55, 0x66, 0x77, 0x88]),
                    tick_ms: 5,
                    max_iters: Some(budget),
                },
                &mut link_b,
                &clock,
                |event| {
                    observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
                },
                &MulticastTxProducer::new(),
            )
            .await;

            assert_eq!(dispatcher_b.active_peers(), 1, "B admitted A's JOIN");
            assert_eq!(
                fired.load(Ordering::SeqCst),
                1,
                "the reassembled oversize put reaches the subscriber once"
            );
        }
    }

    /// Our own JOIN echoed back by multicast loopback does NOT admit us as a
    /// peer — a node is not its own peer (own-zid filter).
    #[tokio::test]
    async fn drive_loop_filters_own_join_echo() {
        let self_zid = [0xAA, 0xBB, 0xCC, 0xDD];
        // The inbound JOIN carries OUR zid (the loopback echo of our beacon).
        let mut link = FakeDriver::link_with([(join0(&params(&self_zid)), src(9))]);
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let clock = TokioTime::new();

        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&self_zid),
                tick_ms: 5,
                max_iters: Some(5),
            },
            &mut link,
            &clock,
            |_| {},
            &MulticastTxProducer::new(),
        )
        .await;

        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(dispatcher.active_peers(), 0, "own JOIN must not self-admit");
    }

    /// R311nd / R311nf (B5b-2b tail) — a both-build multicast `Session`. With
    /// the `not(transport-unicast)` gate dropped at R311nd, a build carrying
    /// BOTH transports constructs a `TokioMulticastSession` (the R311nf
    /// typestate alias for `Session<_,_,Multicast>`) alongside the unicast
    /// `TokioSession`: `publish` routes through the send seam's LIVE multicast
    /// arm onto the TX channel. R311nf turned the transport mismatch into a
    /// TYPE-LEVEL guarantee — `actions()` does not exist on
    /// `TokioMulticastSession`, so the prior R311nd
    /// `assert_eq!(session.actions(), Err(UnsupportedVariant))` assertion is
    /// gone (it would now be a compile error to even write). The test proves
    /// the two transport surfaces coexist disjointly in one build.
    ///
    /// Gated `all(transport-unicast, transport-multicast, codec-push)` so it
    /// runs under the EXISTING Layer C1q (`cargo test -p wz-runtime-tokio
    /// --features transport-multicast --lib multicast_glue`, a both-build
    /// because the crate default carries `transport-unicast` + `codec-push`).
    #[cfg(all(
        feature = "transport-unicast",
        feature = "transport-multicast",
        feature = "codec-push"
    ))]
    #[test]
    fn both_build_multicast_session_is_live() {
        use crate::observer::ApplicationLayerObserver;
        use crate::session::{PublishOptions, TokioMulticastSession};
        use std::sync::Arc;

        let group = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        let (producer, mut tap) = crate::multicast_pipeline::MulticastTxTap::attach(&group);
        // R311nf — `TokioMulticastSession` is the typestate alias for
        // `Session<TokioRuntime, TokioTime, Multicast>`. In a both-transport build
        // this is distinct from `TokioSession` (= `Session<_,_,Unicast>`) at the
        // type level; `actions()` does not exist on `TokioMulticastSession` —
        // calling it is a compile error rather than a runtime reject.
        let session: TokioMulticastSession = TokioMulticastSession::new_multicast(
            Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new())),
            Arc::new(TokioTime::new()),
            group.policy,
            producer,
        );

        // publish routes through the send seam's LIVE multicast arm -> one Push
        // pushed onto the group's pipeline (R2937). No local subscriber, so the
        // loopback leg fires nothing.
        let fired = session
            .publish("demo/both", b"hello-both", PublishOptions::put())
            .expect("multicast Put builds within codec capacity");
        assert_eq!(fired, 0, "no local subscriber: loopback fires nothing");
        let datagram = tap.try_next().expect("publish pushed one datagram");
        let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(&datagram) else {
            panic!("the pushed datagram is a Frame");
        };
        let messages = parse_frame_payload(&payload).expect("payload parses");
        assert!(
            matches!(
                messages.as_slice(),
                [wz_session_core::network_message::NetworkMessage::Push(_)]
            ),
            "the pushed multicast message is a Put Push"
        );
        assert!(
            tap.try_next().is_none(),
            "publish pushed exactly one datagram"
        );
    }

    // ── §5.16 on a GROUP: `access-acl-multicast` ──
    //
    // Upstream installs no interceptor on a multicast transport. These tests hold both halves of
    // wz going past that: it stays upstream's by default, and governs the group's link and keys
    // when the host says so.

    /// A policy denying a Put on `admin/**` in `flow`, scoped to `links` (empty = every link).
    #[cfg(all(feature = "access-acl-multicast", feature = "codec-push"))]
    fn group_deny_admin(
        flow: wz_access_control::AclFlow,
        links: Vec<wz_session_core::link::InterceptorLink>,
        usernames: Vec<wz_access_control::AclUsername>,
    ) -> crate::interceptor::InterceptorConfig {
        use wz_access_control::{
            AclConfig, AclMessage, AclPolicy, AclRule, Permission, SubjectSelector,
        };
        crate::interceptor::InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                subject: SubjectSelector::Any,
                key_exprs: vec!["admin/**".to_owned()],
                messages: vec![AclMessage::Put],
                flow,
                permission: Permission::Deny,
                link_protocols: links,
                interfaces: Vec::new(),
                usernames,
                cert_common_names: Vec::new(),
            }],
        }))
    }

    /// A multicast session over a tapped pipeline, governing its group (its `govern-multicast`
    /// policy on) when `governed`, and the tap that sees what it sends.
    #[cfg(all(feature = "access-acl-multicast", feature = "codec-push"))]
    fn tapped_group_session(
        governed: bool,
    ) -> (
        crate::session::TokioMulticastSession,
        crate::multicast_pipeline::MulticastTxTap,
    ) {
        use crate::observer::ApplicationLayerObserver;
        use std::sync::Arc;
        let mut group = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        if governed {
            group
                .policy
                .select_govern_multicast(wz_session_core::policy::GovernMulticast::On)
                .expect("a build carrying access-acl-multicast admits it on");
        }
        let (producer, tap) = crate::multicast_pipeline::MulticastTxTap::attach(&group);
        let session = crate::session::TokioMulticastSession::new_multicast(
            Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new())),
            Arc::new(TokioTime::new()),
            group.policy,
            producer,
        );
        (session, tap)
    }

    /// A UDP group link, as the matchers read it.
    #[cfg(all(feature = "access-acl-multicast", feature = "codec-push"))]
    fn udp_group_link() -> wz_session_core::link::LinkSubject {
        wz_session_core::link::LinkSubject {
            kind: Some(wz_session_core::link::LinkKind::Udp),
            interfaces: wz_session_core::link::InterfaceNames::one(
                wz_session_core::link::InterfaceBounds::BUILD,
                "eth0",
            ),
            cert_common_name: None,
            cert_credential_zid: None,
        }
    }

    /// Whether publishing `key` on `session` put a datagram on the group's pipeline.
    #[cfg(all(feature = "access-acl-multicast", feature = "codec-push"))]
    fn group_sent(
        session: &crate::session::TokioMulticastSession,
        tap: &mut crate::multicast_pipeline::MulticastTxTap,
        key: &str,
    ) -> bool {
        session
            .publish(key, b"x", crate::session::PublishOptions::put())
            .expect("a Put builds within codec capacity, and a denied one is consumed");
        tap.try_next().is_some()
    }

    /// DEFAULT = upstream: a policy installed on a group session governs nothing unless its
    /// `govern-multicast` policy is on, and the session is as unencumbered as one with no policy (the plain-put lane stays
    /// open, which a held policy would close).
    #[cfg(all(feature = "access-acl-multicast", feature = "codec-push"))]
    #[test]
    fn a_policy_does_not_govern_a_group_unless_the_host_asks() {
        use crate::interceptor::InterceptorSink;
        use wz_access_control::AclFlow;

        let (session, mut tap) = tapped_group_session(false);
        session.set_interceptors(group_deny_admin(AclFlow::Egress, Vec::new(), Vec::new()));

        assert!(
            group_sent(&session, &mut tap, "admin/secret"),
            "upstream installs no interceptor on a group: the deny rule is not consulted"
        );
        assert!(
            session.plain_put_lane_open(),
            "no policy governs the group, so no send is held to be judged"
        );
    }

    /// Governed: the deny rule applies to what the group SENDS, and the ungoverned key still goes
    /// out under the same policy (the policy was consulted, not a blanket stop).
    #[cfg(all(feature = "access-acl-multicast", feature = "codec-push"))]
    #[test]
    fn a_governed_group_does_not_send_a_denied_key() {
        use crate::interceptor::InterceptorSink;
        use wz_access_control::AclFlow;

        let (session, mut tap) = tapped_group_session(true);
        session.set_interceptors(group_deny_admin(AclFlow::Egress, Vec::new(), Vec::new()));

        assert!(
            !group_sent(&session, &mut tap, "admin/secret"),
            "the governed key must not reach the group"
        );
        assert!(
            group_sent(&session, &mut tap, "demo/data"),
            "a key no rule names still goes out"
        );
        assert!(
            !session.plain_put_lane_open(),
            "a held policy closes the lane that sends a Put unjudged"
        );
    }

    /// The group's LINK is the subject: a rule scoped to a protocol governs a group on that
    /// protocol and not one on another; a group whose link was never described is governed by
    /// every scoped rule (fail closed), because nothing says it is outside it.
    #[cfg(all(feature = "access-acl-multicast", feature = "codec-push"))]
    #[test]
    fn a_rule_scoped_to_a_link_protocol_governs_the_group_on_that_link() {
        use crate::interceptor::InterceptorSink;
        use wz_access_control::AclFlow;
        use wz_session_core::link::InterceptorLink;

        // (the link the session was told, the protocol the rule names, whether it is sent)
        let table = [
            (Some(udp_group_link()), InterceptorLink::Udp, false),
            (Some(udp_group_link()), InterceptorLink::Tcp, true),
            (None, InterceptorLink::Tcp, false),
        ];
        for (link, rule_protocol, expected_sent) in table {
            let (session, mut tap) = tapped_group_session(true);
            if let Some(link) = link.clone() {
                assert!(session.set_group_link_subject(link));
            }
            session.set_interceptors(group_deny_admin(
                AclFlow::Egress,
                vec![rule_protocol],
                Vec::new(),
            ));
            assert_eq!(
                group_sent(&session, &mut tap, "admin/secret"),
                expected_sent,
                "link {link:?}, rule scoped to {rule_protocol:?}"
            );
        }
    }

    /// A group has no authenticated member, so a rule that names a user governs nobody on it.
    #[cfg(all(feature = "access-acl-multicast", feature = "codec-push"))]
    #[test]
    fn a_rule_scoped_to_a_user_never_matches_a_group() {
        use crate::interceptor::InterceptorSink;
        use wz_access_control::{AclFlow, AclUsername};

        let (session, mut tap) = tapped_group_session(true);
        session.set_interceptors(group_deny_admin(
            AclFlow::Egress,
            Vec::new(),
            vec![AclUsername::new("alice").expect("a name")],
        ));
        assert!(
            group_sent(&session, &mut tap, "admin/secret"),
            "no member authenticated as alice, so her rule does not apply to the group"
        );
    }

    /// A policy handed to a group that does not govern it is TOLD about, once per install, and
    /// the notice names the way out; a session with a peer, a config that asks for nothing, and a
    /// group that IS governed are told nothing.
    #[cfg(all(feature = "access-acl-multicast", feature = "codec-push"))]
    #[test]
    fn a_policy_that_leaves_the_group_alone_says_so() {
        use crate::interceptor::group_policy_notice;

        let notice =
            group_policy_notice(true, true, false).expect("a group left outside its policy");
        assert!(
            notice.contains("govern-multicast"),
            "the notice must name the way to change it: {notice}"
        );
        assert_eq!(
            group_policy_notice(true, true, true),
            None,
            "a governed group has nothing to be told"
        );
        assert_eq!(
            group_policy_notice(false, true, false),
            None,
            "a transport with a peer is governed as it always was"
        );
        assert_eq!(
            group_policy_notice(true, false, false),
            None,
            "no policy governs nothing anywhere"
        );
    }

    /// The link a session is told is the first one: a re-join of the same group repeats it.
    #[cfg(all(feature = "access-acl-multicast", feature = "codec-push"))]
    #[test]
    fn a_group_link_is_set_once() {
        let (session, _tap) = tapped_group_session(false);
        assert!(session.set_group_link_subject(udp_group_link()));
        assert!(
            !session.set_group_link_subject(wz_session_core::link::LinkSubject::UNKNOWN),
            "the second description is refused and changes nothing"
        );
    }

    /// Drive a group whose one member sends a Put on `admin/secret` and then one on `demo/mc`,
    /// through the REAL loop and the dispatcher's gate, and return the keys a `**` subscriber on
    /// the session received, in order.
    #[cfg(all(
        feature = "access-acl-multicast",
        feature = "codec-push",
        feature = "pubsub-put"
    ))]
    async fn group_ingress_delivered(
        governed: bool,
        config: crate::interceptor::InterceptorConfig,
    ) -> Vec<String> {
        use crate::interceptor::InterceptorSink;
        use std::sync::{Arc, Mutex};
        use wz_session_core::frame_encode::encode_frame_with_push;
        use wz_session_core::push_build::build_push_literal;

        let peer = [0x01, 0x02, 0x03, 0x04];
        let join = join0(&params(&peer)); // next reliable SN = 0
        let frames = [
            encode_frame_with_push(
                0,
                build_push_literal("admin/secret", b"s").expect("push fixture"),
                true,
            ),
            encode_frame_with_push(
                1,
                build_push_literal("demo/mc", b"d").expect("push fixture"),
                true,
            ),
        ];
        let mut link = FakeDriver::link_with([
            (join, src(2)),
            (frames[0].clone(), src(2)),
            (frames[1].clone(), src(2)),
        ]);

        let (session, _tap) = tapped_group_session(governed);
        let delivered = Arc::new(Mutex::new(Vec::<String>::new()));
        {
            let delivered = delivered.clone();
            session
                .observer()
                .lock()
                .unwrap()
                .subscribe("**", move |sample| {
                    delivered.lock().unwrap().push(sample.keyexpr.to_owned());
                })
                .expect("no quota is stated on this table");
        }
        assert!(session.set_group_link_subject(udp_group_link()));
        session.set_interceptors(config);

        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        session.install_ingress_gate(&mut dispatcher);
        let clock = TokioTime::new();
        let outcome = drive_multicast_session(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params(&[0xAA, 0xBB, 0xCC, 0xDD]),
                tick_ms: 5,
                max_iters: Some(8),
            },
            &mut link,
            &clock,
            |event| session.dispatch_multicast_iteration_event(event),
            &MulticastTxProducer::new(),
        )
        .await;

        assert_eq!(outcome, MulticastOutcome::IterationLimit);
        assert_eq!(dispatcher.active_peers(), 1, "the member was admitted");
        let delivered = delivered.lock().unwrap().clone();
        delivered
    }

    /// Governed, a member's Put on a denied key never reaches the application, and the next
    /// frame's Put on an allowed key does (the sequence gate admitted both frames).
    #[cfg(all(
        feature = "access-acl-multicast",
        feature = "codec-push",
        feature = "pubsub-put"
    ))]
    #[tokio::test]
    async fn a_governed_group_drops_a_denied_inbound_key() {
        use wz_access_control::AclFlow;
        let delivered = group_ingress_delivered(
            true,
            group_deny_admin(AclFlow::Ingress, Vec::new(), Vec::new()),
        )
        .await;
        assert_eq!(delivered, ["demo/mc"]);
    }

    /// Not governed, the same policy leaves the group alone and both Puts arrive: upstream's
    /// shape, and the control that says the drop above was the gate and not the fixture.
    #[cfg(all(
        feature = "access-acl-multicast",
        feature = "codec-push",
        feature = "pubsub-put"
    ))]
    #[tokio::test]
    async fn an_ungoverned_group_delivers_what_a_policy_would_deny() {
        use wz_access_control::AclFlow;
        let delivered = group_ingress_delivered(
            false,
            group_deny_admin(AclFlow::Ingress, Vec::new(), Vec::new()),
        )
        .await;
        assert_eq!(delivered, ["admin/secret", "demo/mc"]);
    }
}
