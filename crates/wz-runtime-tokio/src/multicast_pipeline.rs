// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2937 — a multicast group's transmission pipeline, pushed onto by its
//! PRODUCERS.
//!
//! Upstream's producer pushes a message into the link's pipeline on its own
//! thread and waits there for room
//! (`io/zenoh-transport/src/multicast/tx.rs` @ `fn schedule_on_link(&self, msg: NetworkMessageRef) -> ZResult<bool> {`):
//! it reads the transport's link, clones the pipeline out of it, and pushes;
//! with no link it drops the message. The pipeline holds one stage per
//! priority, each with its own sequence numbers and its own lock, so a band
//! that waits for room holds no other band
//! (`io/zenoh-transport/src/common/pipeline.rs` @ `pub(crate) fn push_network_message(`).
//!
//! [`MulticastTxProducer`] is the handle a producer holds: its
//! [`push`](MulticastTxProducer::push) sends the message on the caller's own thread
//! through the group's transmit state (`GroupTx`), the conduits, frame numbers and
//! walk a unicast session sends with: its conduit locked, its room asked for within its wait,
//! its frame numbered and handed to the link's lanes, or cut into a chain past the frame budget.
//!
//! The drive loop owns the other side, `MulticastTxPlane`: it attaches a
//! link's pipeline to the producer when the link comes up, starts the transmit
//! task that writes the lanes, lends the pipeline's transmit state the group's
//! registry partition when the producer counts into one, advertises in its JOIN the numbers the transmit state handed the lanes, fenced so the JOIN
//! passes no frame below them, and detaches the pipeline when the link goes. A push while
//! nothing is attached is dropped, as upstream drops one while the transport has no link; a
//! group face that rejoins attaches a new pipeline to the same producer.
//!
//! A push may wait for room, so an owner that pushes onto the group under a
//! lock of its own (a node's registry, which announces its declarations on
//! every group it joined) gives the producer a deferral
//! ([`MulticastTxProducer::install_send_deferral`]): a push its thread makes
//! while it holds that lock is queued in front of the pipeline, in the order
//! it was made, and pushed by the thread once it has let go of the lock; a push
//! of any other thread leaves after what is queued
//! ([`wz_session_core::send_deferral`], the structure a unicast session keeps).

use std::sync::{Arc, RwLock};

use wz_session_core::multicast_params::MulticastParams;
use wz_session_core::owned_send::OwnedSend;
use wz_session_core::qos::Priority;
use wz_session_core::send_deferral::{DeferredSender, DeferredSends, SendDeferral};
use wz_session_core::sn::{self, MulticastTxConduits};
use wz_session_core::transport_tx::{GroupTx, GroupTxLimits};

use crate::multicast_glue::{MulticastDatagramSender, MulticastLinkDriver};
use crate::runtime_impl::TokioRuntime;

/// R3264 — the lanes a group's pipeline is built over: the datagram queue,
/// under `runtime-zero-copy` a two-class transmit pool whose budgets follow the
/// group's shape (`OutboundTx::reshape`), whose slots the group's transmit state is
/// lent to frame each datagram in (`GroupWriteDriver`). The ONE constructor the drive
/// loop's pipeline and [`MulticastTxTap::attach_pooled`] share, so what the tap proves
/// is the queue the drive loop writes from.
fn pipeline_lanes() -> (
    crate::writer_queue::OutboundTx,
    crate::writer_queue::OutboundRx,
) {
    crate::writer_queue::datagram_outbound_channel()
}

/// Why [`MulticastTxProducer::push`] did not put a message on a pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MulticastTxRefused {
    /// No link is attached: the message is dropped, as upstream's multicast
    /// transport drops one while it has no link.
    Unlinked,
    /// The group's egress namespace could not be applied to the message (its
    /// namespaced key expression exceeds what the codec carries). It is
    /// dropped rather than sent under its bare key expression.
    Namespace,
}

/// Room on a group's lanes that [`MulticastTxProducer::try_reserve`] promised one message: the
/// room of every datagram the message can take, on the conduit it rides, of the pipeline that was
/// attached when it was asked (`GroupTx::try_reserve`). While it lives the lanes count that room
/// as taken, so no other push is given it, and the message pushed under it
/// ([`MulticastTxProducer::push_reserved`]) asks for no room. Dropping it, pushed or not, gives
/// the room back.
///
/// The message is pushed onto the pipeline the room is on, and onto no pipeline attached after
/// it: a link that went meanwhile takes the message with it, as it takes whatever it queued.
#[cfg(feature = "codec-push")]
#[must_use = "a reservation that is dropped at once promises nothing: push under it, or do not ask"]
pub struct MulticastTxReservation {
    link: Arc<Link>,
    /// The message, under the group's egress namespace already.
    item: OwnedSend,
    /// How many datagrams the message can take, each of which `room` holds.
    datagrams: usize,
    room: wz_session_core::link::RoomPermit,
}

#[cfg(feature = "codec-push")]
impl std::fmt::Debug for MulticastTxReservation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MulticastTxReservation")
            .field("datagrams", &self.datagrams)
            .finish()
    }
}

#[cfg(feature = "codec-push")]
impl MulticastTxReservation {
    /// How many datagrams of room the reservation holds: what the message can take.
    pub fn datagrams(&self) -> usize {
        self.datagrams
    }

    /// Push the message onto the pipeline the room is on, asking it for none. The room is held
    /// until every datagram of the message is on the lanes, and given back then.
    fn push(self) -> wz_session_core::tx_deadline::PushOutcome {
        let Self {
            link, item, room, ..
        } = self;
        let outcome = link.send(&item, |tx, message, body| tx.send_reserved(message, body));
        drop(room);
        outcome
    }
}

/// What a send through the group's transmit state answers.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-response",
    feature = "codec-response-final",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
type SendAnswer = Result<
    wz_session_core::tx_deadline::PushOutcome,
    wz_session_core::send_wire_error::SendWireError,
>;

/// One attached link's pipeline, as producers push onto it: the group's transmit state over the
/// link's lanes.
pub(crate) struct Link {
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    params: MulticastParams,
    /// The most bytes one datagram of the link carries, which its frames are cut to where the
    /// group's batch is more.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    datagram: u16,
    /// The lanes the link's transmit task writes, on which the plane queues the JOIN and the
    /// Close and which a tap reads.
    lanes: crate::writer_queue::OutboundTx,
    /// The group's transmit state, numbered from 0 (the JOIN advertisement makes any start valid),
    /// over the link's send half (`GroupWriteDriver`): what a push frames, numbers and hands to
    /// the lanes on the thread that pushes.
    tx: GroupTx<TokioRuntime>,
    /// The transport whose registry partition the transmit state counts into while this link
    /// runs, lent by it when the link was made and handed back when the link is dropped, once the
    /// last push that holds it has counted. `None` on a group whose producer counts into none
    /// ([`MulticastTxProducer::count_into`]) and on a [`MulticastTxTap`].
    #[cfg(feature = "transport-stats")]
    counts: Option<crate::multicast_glue::MulticastTransportStats>,
    /// §5.21 routing-namespace — the group's egress prefix, taken from the
    /// dispatcher when the link was attached (`MulticastDispatcher::set_namespace`
    /// is called before bring-up), so egress and every per-peer ingress still
    /// derive from one value.
    #[cfg(feature = "routing-namespace")]
    namespace: Option<wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr>,
}

struct Shared {
    link: RwLock<Option<Arc<Link>>>,
    linked: tokio::sync::watch::Sender<bool>,
    /// A JOIN asked for ahead of the beacon's cadence ([`MulticastTxProducer::request_join`]).
    /// A `Notify` keeps one permit, so requests made before the loop looks fold into one JOIN.
    join_now: tokio::sync::Notify,
    /// What runs right after each JOIN is queued ([`MulticastTxProducer::set_after_join`]).
    after_join: RwLock<Option<AfterJoin>>,
    /// Whether the batch window is open ([`MulticastTxProducer::batch_start`]): the producer's,
    /// not the link's, so a group face that rejoins keeps it. Applied to a link's transmit state
    /// when the link is attached, under the slot's write lock, and to the attached one after it
    /// is written, so a window opened or closed while a link attaches reaches it either way.
    #[cfg(feature = "transport-batching")]
    window_open: std::sync::atomic::AtomicBool,
    /// The pushes the group's owner deferred, and the deferral that decides which
    /// ([`MulticastTxProducer::install_send_deferral`]): the producer's, not the link's, so what
    /// was deferred while the group had no link is pushed onto the link it has at the flush.
    deferred: DeferredSends<TokioRuntime, OwnedSend>,
    /// The transport whose registry partition each link attached from now on counts into
    /// ([`MulticastTxProducer::count_into`]): the producer's, not the link's, so a link made
    /// after a rejoin counts into the transport its holder named, as the one before it did.
    #[cfg(feature = "transport-stats")]
    counts: RwLock<Option<crate::multicast_glue::MulticastTransportStats>>,
}

/// What a group's loop runs right after it queues a JOIN, on the loop's own thread
/// ([`MulticastTxProducer::set_after_join`]).
pub type AfterJoin = Arc<dyn Fn() + Send + Sync>;

/// A [`MulticastTxProducer`] that does not keep it alive ([`MulticastTxProducer::downgrade`]).
#[derive(Clone)]
pub struct WeakMulticastTxProducer {
    shared: std::sync::Weak<Shared>,
}

impl WeakMulticastTxProducer {
    /// The producer, while anything else still holds it.
    pub fn upgrade(&self) -> Option<MulticastTxProducer> {
        self.shared
            .upgrade()
            .map(|shared| MulticastTxProducer { shared })
    }
}

/// The handle a multicast group's producers push through: an application's
/// session, the router's group sink, and the reply sink. Cloneable; every
/// clone pushes onto whichever pipeline is attached.
#[derive(Clone)]
pub struct MulticastTxProducer {
    shared: Arc<Shared>,
}

impl Default for MulticastTxProducer {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for MulticastTxProducer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MulticastTxProducer")
            .field("linked", &self.is_linked())
            .finish()
    }
}

impl MulticastTxProducer {
    /// A producer with no link attached yet.
    pub fn new() -> Self {
        let (linked, _) = tokio::sync::watch::channel(false);
        Self {
            shared: Arc::new(Shared {
                link: RwLock::new(None),
                linked,
                join_now: tokio::sync::Notify::new(),
                after_join: RwLock::new(None),
                #[cfg(feature = "transport-batching")]
                window_open: std::sync::atomic::AtomicBool::new(false),
                deferred: DeferredSends::new(),
                #[cfg(feature = "transport-stats")]
                counts: RwLock::new(None),
            }),
        }
    }

    /// Count the group's sends from the next link attached on into `counts`, the transport the
    /// group's holder registers, or into no registry partition for `None`: the link's transmit
    /// state is lent the transport's partition while the link runs, and counts there each frame
    /// it hands the link, as a unicast session counts its own, and each message pushed or dropped.
    /// A link attached already counts on where it counted.
    #[cfg(feature = "transport-stats")]
    pub fn count_into(&self, counts: Option<&crate::multicast_glue::MulticastTransportStats>) {
        *self
            .shared
            .counts
            .write()
            .expect("multicast producer poisoned") = counts.cloned();
    }

    /// The transport the next link attached counts into ([`Self::count_into`]).
    #[cfg(feature = "transport-stats")]
    fn counts(&self) -> Option<crate::multicast_glue::MulticastTransportStats> {
        self.shared
            .counts
            .read()
            .expect("multicast producer poisoned")
            .clone()
    }

    /// Open the batch window (zenoh-pico `zp_batch_start` on a multicast transport): from now on
    /// a message joins its conduit's open frame instead of leaving as a datagram of its own,
    /// until the frame fills, an express message takes it, or the window is flushed or closed
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(`).
    /// Opening an open window changes nothing.
    #[cfg(feature = "transport-batching")]
    pub fn batch_start(&self) {
        self.shared
            .window_open
            .store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(link) = self.attached() {
            link.tx.batch_start();
        }
    }

    /// Send every conduit's open frame now and keep the window open (zenoh-pico
    /// `zp_batch_flush`).
    #[cfg(feature = "transport-batching")]
    pub fn batch_flush(&self) {
        if let Some(link) = self.attached() {
            link.tx.batch_flush();
        }
    }

    /// Close the batch window and send every conduit's open frame (zenoh-pico `zp_batch_stop`):
    /// closed before its frames are handed over, so a push racing the stop leaves alone
    /// (`GroupTx::batch_stop`).
    #[cfg(feature = "transport-batching")]
    pub fn batch_stop(&self) {
        self.shared
            .window_open
            .store(false, std::sync::atomic::Ordering::SeqCst);
        if let Some(link) = self.attached() {
            link.tx.batch_stop();
        }
    }

    /// The attached link's pipeline, read and let go of at once (see [`Self::push`]). Read by the
    /// batch window and the reservation; a push reaches the link through the shared state.
    #[cfg(any(feature = "transport-batching", feature = "codec-push"))]
    fn attached(&self) -> Option<Arc<Link>> {
        self.shared
            .link
            .read()
            .expect("multicast producer poisoned")
            .clone()
    }

    /// Whether a link's pipeline is attached right now.
    pub fn is_linked(&self) -> bool {
        self.shared
            .link
            .read()
            .expect("multicast producer poisoned")
            .is_some()
    }

    /// Wait until a link's pipeline is attached: a push made before then is
    /// dropped.
    pub async fn linked(&self) {
        let mut linked = self.shared.linked.subscribe();
        let _ = linked.wait_for(|linked| *linked).await;
    }

    /// Ask the group's loop to send its JOIN now rather than at the beacon's next turn, as
    /// pico's `zp_send_join` sends one on the caller's word
    /// (`vendor/zenoh-pico/src/transport/common/lease.c` @ `z_result_t _z_send_join(`). The
    /// loop then keeps its cadence from that JOIN. A request while no loop runs is kept for
    /// the next one.
    pub fn request_join(&self) {
        self.shared.join_now.notify_one();
    }

    /// A JOIN was asked for ([`Self::request_join`]); what the group's loop waits on beside
    /// its link.
    pub(crate) async fn join_requested(&self) {
        self.shared.join_now.notified().await;
    }

    /// Run `after` right after each JOIN the group's loop queues, on the loop's thread, in place
    /// of any earlier one. What is sent from it leaves after that JOIN: the JOIN is queued on the
    /// Control lane before it runs, and the transmit task writes the highest lane first. It is
    /// how a member answers an interest as zenoh-pico does, a JOIN first so that a sender that
    /// has not admitted it yet does admit it before the answer
    /// (`vendor/zenoh-pico/src/session/interest.c` @ `// Push a join in case it's a new node`).
    pub fn set_after_join(&self, after: AfterJoin) {
        *self
            .shared
            .after_join
            .write()
            .expect("multicast producer poisoned") = Some(after);
    }

    /// A handle that does not keep this producer alive, for a hook the producer itself holds.
    pub fn downgrade(&self) -> WeakMulticastTxProducer {
        WeakMulticastTxProducer {
            shared: Arc::downgrade(&self.shared),
        }
    }

    /// Run the hook [`Self::set_after_join`] installed, if any, cloned out of its lock first.
    pub(crate) fn run_after_join(&self) {
        let after = self
            .shared
            .after_join
            .read()
            .expect("multicast producer poisoned")
            .clone();
        if let Some(after) = after {
            after();
        }
    }

    /// Push `item` onto the attached pipeline, on the caller's thread: ask its
    /// conduit for room within the message's deadline, and only then mint and
    /// enqueue. `Ok(Congested)` is a message that found no room, which a
    /// multicast transport drops and counts, blocking or not.
    ///
    /// Under an owner's deferral ([`Self::install_send_deferral`]), a push of a thread that
    /// defers is queued in front of the pipeline and answered `Ok(Pushed)`, asking the link for
    /// nothing, so the thread waits for no room; a push of a thread that does not defer is pushed
    /// after what is queued.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    pub fn push(
        &self,
        item: OwnedSend,
    ) -> Result<wz_session_core::tx_deadline::PushOutcome, MulticastTxRefused> {
        self.shared.push(item)
    }

    /// Promise the attached pipeline the room of every datagram `item` can take, on the conduit it
    /// rides, without waiting and without marking a lane congested: what a publish that reaches
    /// all of its links or none takes on a group before it sends on any link. `Ok(None)` is a
    /// lane that cannot take all of it now, and nothing is held; `Unlinked` is a group with no
    /// link to promise anything, and `Namespace` a key the group's namespace makes too long, each
    /// of which a push would drop.
    #[cfg(feature = "codec-push")]
    pub fn try_reserve(
        &self,
        item: OwnedSend,
    ) -> Result<Option<MulticastTxReservation>, MulticastTxRefused> {
        let link = self.attached().ok_or(MulticastTxRefused::Unlinked)?;
        link.reserve(item)
    }

    /// Push the message `reservation` holds room for, asking no lane for room: it waits for its
    /// conduit's stage as a blocking push does, and is never a congestion drop. The room is given
    /// back once the message is on the lanes.
    ///
    /// Under an owner's deferral, a push of a thread that defers is queued as its other pushes
    /// are, the room given back, and pushed by the flush, which asks for room as any push does; a
    /// push of a thread that does not defer leaves after what is queued.
    #[cfg(feature = "codec-push")]
    pub fn push_reserved(
        &self,
        reservation: MulticastTxReservation,
    ) -> Result<wz_session_core::tx_deadline::PushOutcome, MulticastTxRefused> {
        self.shared.push_reserved(reservation)
    }

    /// Give the group its owner's deferral, in place of any it had: from now on a push the
    /// calling thread makes while the deferral says it defers is queued, in the order it was
    /// made, and pushed by that thread's [`Self::flush_deferred_sends`]; a push of a thread that
    /// does not defer leaves after whatever is queued ([`wz_session_core::send_deferral`]).
    /// Installed by an owner that pushes onto the group under a lock of its own, before it
    /// pushes anything under that lock. Every clone of the producer shares it.
    pub fn install_send_deferral(&self, deferral: Box<dyn SendDeferral>) {
        self.shared.deferred.install(deferral);
    }

    /// Push what the calling thread's deferral queued on the group, in the order it was queued,
    /// each waiting for room as its push would have: the flush the owner owes once the thread
    /// holds none of the locks its deferral stands for ([`SendDeferral::deferred`]).
    pub fn flush_deferred_sends(&self) {
        DeferredSender::flush_deferred_sends(&*self.shared);
    }

    /// The group as a sender its owner may owe a flush to, held weakly: an owner that holds it
    /// keeps no group alive, and a group gone meanwhile is owed nothing.
    pub fn deferred_sender(&self) -> std::sync::Weak<dyn DeferredSender> {
        let shared: Arc<dyn DeferredSender> = self.shared.clone();
        Arc::downgrade(&shared)
    }

    /// No TX body codec: the build frames no message a group sends, so the group has no link
    /// that carries one, and the message is dropped.
    #[cfg(not(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )))]
    pub fn push(
        &self,
        item: OwnedSend,
    ) -> Result<wz_session_core::tx_deadline::PushOutcome, MulticastTxRefused> {
        drop(item);
        Err(MulticastTxRefused::Unlinked)
    }

    fn attach(&self, link: Arc<Link>) {
        let mut slot = self
            .shared
            .link
            .write()
            .expect("multicast producer poisoned");
        assert!(
            slot.is_none(),
            "a multicast producer is attached to one link at a time"
        );
        // Read under the slot's write lock: a window opened or closed meanwhile is written before
        // its opener reads the slot, so either this reads it or the opener finds the link.
        #[cfg(feature = "transport-batching")]
        if self
            .shared
            .window_open
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            link.tx.batch_start();
        }
        *slot = Some(link);
        drop(slot);
        self.shared.linked.send_replace(true);
    }

    /// Detach `ours`, if it is still the attached link: a plane dropped after a
    /// later one attached must not take the later one's link away.
    fn detach(&self, ours: &Arc<Link>) {
        let mut slot = self
            .shared
            .link
            .write()
            .expect("multicast producer poisoned");
        if slot.as_ref().is_some_and(|link| Arc::ptr_eq(link, ours)) {
            *slot = None;
            drop(slot);
            self.shared.linked.send_replace(false);
        }
    }
}

/// The producer's own sends, one implementation for every clone of the handle.
impl Shared {
    /// [`MulticastTxProducer::push`].
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    fn push(
        &self,
        item: OwnedSend,
    ) -> Result<wz_session_core::tx_deadline::PushOutcome, MulticastTxRefused> {
        let sends = &self.deferred;
        if !sends.engaged() {
            return self.push_now(item);
        }
        if sends.defers_here() {
            sends.defer(item);
            return Ok(wz_session_core::tx_deadline::PushOutcome::Pushed);
        }
        sends.after_queued(
            |deferred| {
                let _ = self.push_now(deferred);
            },
            || self.push_now(item),
        )
    }

    /// Push `item` onto the attached pipeline now, on the caller's thread.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    fn push_now(
        &self,
        item: OwnedSend,
    ) -> Result<wz_session_core::tx_deadline::PushOutcome, MulticastTxRefused> {
        // Read the link, clone the pipeline out, and let the read go before
        // pushing, as upstream's schedule does: a producer waiting for room
        // must not hold off the loop attaching or detaching.
        let link = self
            .link
            .read()
            .expect("multicast producer poisoned")
            .clone();
        match link {
            Some(link) => link.push(item),
            None => {
                log::trace!("multicast message dropped: the group has no link");
                Err(MulticastTxRefused::Unlinked)
            }
        }
    }

    /// [`MulticastTxProducer::push_reserved`].
    #[cfg(feature = "codec-push")]
    fn push_reserved(
        &self,
        reservation: MulticastTxReservation,
    ) -> Result<wz_session_core::tx_deadline::PushOutcome, MulticastTxRefused> {
        let sends = &self.deferred;
        if !sends.engaged() {
            return Ok(reservation.push());
        }
        if sends.defers_here() {
            // A thread that defers holds the owner's lock, under which no push waits: the message
            // waits in the queue instead, and the room it held is not kept across the wait.
            sends.defer(reservation.item);
            return Ok(wz_session_core::tx_deadline::PushOutcome::Pushed);
        }
        sends.after_queued(
            |deferred| {
                let _ = self.push_now(deferred);
            },
            || Ok(reservation.push()),
        )
    }
}

/// A group is a sender its owner may owe a flush to, beside the unicast sessions it defers sends
/// on (`wz_session_core::send_deferral`).
///
/// A deferred push's outcome reaches no caller, and none needs it. A group closes nothing for
/// want of room: a push that finds none is dropped and counted, blocking or not, and is counted
/// here, by the push the flush makes, as at the call (`Link::push` hands the plane its tally).
/// What a push may answer its sender beside `Ok` is the message's own (its body refused, its
/// namespaced key past the codec) or the pico profile's drop behind another push, and the one
/// owner that defers pushes, a node's registry, discards every answer of the pushes it makes
/// under its lock: what it tells a group is best effort, as a group's put is.
impl DeferredSender for Shared {
    fn flush_deferred_sends(&self) {
        #[cfg(any(
            feature = "codec-push",
            feature = "codec-response",
            feature = "codec-response-final",
            any(feature = "liveliness-token", feature = "declare-subscriber")
        ))]
        self.deferred.flush(|deferred| {
            let _ = self.push_now(deferred);
        });
        // No TX body codec: nothing can be pushed, so nothing was deferred and the queue is empty.
        #[cfg(not(any(
            feature = "codec-push",
            feature = "codec-response",
            feature = "codec-response-final",
            any(feature = "liveliness-token", feature = "declare-subscriber")
        )))]
        self.deferred.flush(drop);
    }
}

impl Link {
    /// The pipeline of a group of `params` over `lanes`, whose link's datagram carries
    /// `datagram` bytes: its transmit state numbered from 0 and framed by the group's limits on it
    /// (`GroupTxLimits::of_group`), sending through the lanes, and
    /// counting into the partition `counts` lent it, whose group link's cells are its slot.
    fn over(
        lanes: crate::writer_queue::OutboundTx,
        params: &MulticastParams,
        datagram: u16,
        #[cfg(feature = "transport-stats")] counts: Option<(
            crate::multicast_glue::MulticastTransportStats,
            wz_session_core::stats_registry::TransportMetrics,
            wz_session_core::stats_registry::LinkSlot,
        )>,
        #[cfg(feature = "routing-namespace")] namespace: Option<
            wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr,
        >,
    ) -> Self {
        let sink: Arc<dyn wz_session_core::link::BoxedLinkDriver + Send + Sync> = Arc::new(
            GroupWriteDriver::new(lanes.clone(), params.batch_on(datagram)),
        );
        let limits = GroupTxLimits::of_group(params, datagram);
        #[cfg(feature = "transport-stats")]
        let (tx, counts) = match counts {
            Some((counts, partition, slot)) => (
                GroupTx::with_partition(sink, 0, limits, params.tx_queue, partition, slot),
                Some(counts),
            ),
            None => (GroupTx::new(sink, 0, limits, params.tx_queue), None),
        };
        #[cfg(not(feature = "transport-stats"))]
        let tx = GroupTx::new(sink, 0, limits, params.tx_queue);
        Self {
            #[cfg(any(
                feature = "codec-push",
                feature = "codec-response",
                feature = "codec-response-final",
                any(feature = "liveliness-token", feature = "declare-subscriber")
            ))]
            params: params.clone(),
            #[cfg(any(
                feature = "codec-push",
                feature = "codec-response",
                feature = "codec-response-final",
                any(feature = "liveliness-token", feature = "declare-subscriber")
            ))]
            datagram,
            lanes,
            tx,
            #[cfg(feature = "transport-stats")]
            counts,
            #[cfg(feature = "routing-namespace")]
            namespace,
        }
    }

    /// The group's registry partition as this link's transmit state holds it, lent to `f`
    /// (`GroupTx::partition`).
    #[cfg(feature = "transport-stats")]
    pub(crate) fn partition<U>(
        &self,
        f: impl FnOnce(&mut wz_session_core::stats_registry::TransportMetrics) -> U,
    ) -> U {
        self.tx.partition(|metrics, _| f(metrics))
    }

    /// Queue a transport message (a JOIN or a Close) on the Control lane, without asking for room:
    /// the transmit task writes the highest lane first, and upstream's TX task writes its JOIN
    /// beside the pipeline rather than through it
    /// (`io/zenoh-transport/src/multicast/link.rs` @ `async fn tx_task(`). `encode` is handed
    /// `advertised` as the transmit state wrote it: the numbers it handed the lanes, read once the
    /// frames a batch window holds open are handed over, as zenoh-pico sends its batch before a
    /// transport message
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_t_msg_inner(`),
    /// and with the lanes fenced, so the message leaves behind every frame below them.
    fn enqueue_control(
        &self,
        advertised: &mut MulticastTxConduits,
        encode: impl FnOnce(&MulticastTxConduits) -> Vec<u8>,
    ) {
        self.tx.advertise(advertised);
        let datagram = encode(advertised);
        #[cfg(feature = "transport-stats")]
        let len = datagram.len();
        // A closed queue is a finished link: the datagram is lost with it. Counted as handed over,
        // as the walk counts each frame it hands the lanes.
        let _handed = self.lanes.send(Priority::Control, datagram);
        #[cfg(feature = "transport-stats")]
        self.tx.count_control(
            len,
            match _handed {
                Ok(()) => wz_session_core::link::LinkSendOutcome::Sent,
                Err(_) => wz_session_core::link::LinkSendOutcome::Dropped(
                    wz_session_core::link::LinkDropCause::WriterGone,
                ),
            },
        );
    }
}

/// The last holder of a link that counted into a transport's partition hands the partition back
/// to it, with every frame and push of the link counted: the next link of the transport goes on
/// from these counts, and the transport's readers read them once no link holds them.
#[cfg(feature = "transport-stats")]
impl Drop for Link {
    fn drop(&mut self) {
        if let Some(counts) = self.counts.take() {
            counts.returned(self.tx.take_partition());
        }
    }
}

#[cfg(any(
    feature = "codec-push",
    feature = "codec-response",
    feature = "codec-response-final",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
impl Link {
    fn push(
        &self,
        item: OwnedSend,
    ) -> Result<wz_session_core::tx_deadline::PushOutcome, MulticastTxRefused> {
        let item = self.namespaced(item)?;
        Ok(self.send(&item, |tx, message, body| tx.send(message, body)))
    }

    /// `item` under the group's egress namespace, or the refusal of a key the namespace makes too
    /// long for the codec.
    fn namespaced(&self, item: OwnedSend) -> Result<OwnedSend, MulticastTxRefused> {
        #[cfg_attr(not(feature = "routing-namespace"), allow(unused_mut))]
        let mut item = item;
        // §5.21 routing-namespace — the one egress chokepoint every producer's
        // message passes. Nothing is relayed onto a multicast group by this
        // path (handshake-free multicast has no forwarder face here), so
        // decorating here re-namespaces nothing forwarded.
        #[cfg(feature = "routing-namespace")]
        if let Some(ns) = self.namespace.as_ref() {
            let applied = item.message_mut().map_err(|_| ()).and_then(|message| {
                wz_session_core::namespace::apply_egress(ns, message).map_err(|_| ())
            });
            if applied.is_err() {
                return Err(MulticastTxRefused::Namespace);
            }
        }
        Ok(item)
    }

    /// Promise this pipeline's lanes the room of every datagram `item` can take
    /// (`multicast_tx_frames`) on the conduit it rides, without waiting and without marking a
    /// lane congested (`GroupTx::try_reserve`): the reservation the message is then pushed under,
    /// or `None` and nothing held when the lane cannot take all of it.
    #[cfg(feature = "codec-push")]
    fn reserve(
        self: &Arc<Self>,
        item: OwnedSend,
    ) -> Result<Option<MulticastTxReservation>, MulticastTxRefused> {
        use wz_session_core::multicast_tx::multicast_tx_frames;
        let item = self.namespaced(item)?;
        // A message no owned framing carries (an undecoded body) reaches no lane.
        let Some(message) = wz_session_core::owned_send::with_send(
            &item,
            self.params.policy.declare_qos_ext(),
            |m| m.outbound,
        ) else {
            return Ok(None);
        };
        let datagrams = multicast_tx_frames(&item, &self.params, self.datagram);
        match self.tx.try_reserve(message, datagrams) {
            Ok(Some(room)) => Ok(Some(MulticastTxReservation {
                link: Arc::clone(self),
                item,
                datagrams,
                room,
            })),
            Ok(None) => Ok(None),
            // A transmit state whose send gate is shut has no link to promise anything on.
            Err(_) => Err(MulticastTxRefused::Unlinked),
        }
    }

    /// Send `item`, already under the namespace, with `send` (a send that asks for room within
    /// the message's wait, or one under a reservation that asks for none), its framing and the
    /// bound of its bytes read off it, and tell the plane what it did. A send the link refused for
    /// want of a writer is lost with the link and answered pushed, as a datagram queued on a link
    /// that ends is.
    fn send(
        &self,
        item: &OwnedSend,
        send: impl FnOnce(
            &GroupTx<TokioRuntime>,
            wz_session_core::transport_tx::Outbound,
            &wz_session_core::frame_encode::BodyEncoder<'_>,
        ) -> SendAnswer,
    ) -> wz_session_core::tx_deadline::PushOutcome {
        use wz_session_core::tx_deadline::PushOutcome;
        // Framed as a link frames its owned sends. A message no owned framing carries (an
        // undecoded body) is refused as a body its codec refuses is.
        wz_session_core::owned_send::with_send(
            item,
            self.params.policy.declare_qos_ext(),
            |message| {
                let outcome =
                    send(&self.tx, message.outbound, message.body).unwrap_or(PushOutcome::Pushed);
                #[cfg(feature = "transport-stats")]
                self.count(
                    self.tx.conduit_of(message.outbound.conduit.priority),
                    &message.count,
                    outcome,
                );
                outcome
            },
        )
        .unwrap_or(PushOutcome::Refused(
            sce_forge_runtime::codec::CodecError::UndeclaredEnumValue,
        ))
    }

    /// Count a message the group was asked to send by what its send did, on the band of the
    /// conduit `conduit` its frame rides, where its frames are counted, on the thread that pushed it: sent once pushed, as the MCU stage counts one in the
    /// group's wire counters and upstream's multicast schedule counts one
    /// (`io/zenoh-transport/src/multicast/tx.rs` @ `self.link_stats.inc_network_message(zenoh_stats::Tx, msg);`),
    /// and a congestion drop otherwise in the registry: one that found no room, one dropped behind
    /// another push (which the pico profile tells its sender of), and one whose body was refused
    /// and left nothing on the wire.
    #[cfg(feature = "transport-stats")]
    fn count(
        &self,
        conduit: wz_session_core::qos::Priority,
        count: &wz_session_core::transport_tx::TxCount,
        outcome: wz_session_core::tx_deadline::PushOutcome,
    ) {
        use wz_session_core::multicast_stats::MulticastStatsRecorder;
        use wz_session_core::tx_deadline::PushOutcome;
        let pushed = matches!(outcome, PushOutcome::Pushed);
        if pushed {
            self.tx.stats().network_message_sent(conduit, count);
        }
        self.tx.partition(|metrics, slot| {
            let Some(slot) = slot else {
                return;
            };
            let mut cells = wz_session_core::stats_registry::GroupCells::new(metrics, slot);
            if pushed {
                cells.sent_network_message(conduit, count.class());
            } else {
                cells.dropped_network_message(conduit, count.class());
            }
        });
    }
}

/// A group link's send half as its transmit state hands it frames: the lanes the link's transmit
/// task writes, and under `runtime-zero-copy` the slots of their pool lent to the walk to frame a
/// datagram in, as a unicast UDP link's write half lends them
/// (`UdpWriteDriver`). Its room is the lanes' room, and a
/// fence holds the Control lane behind what the others hold, as on a unicast link.
struct GroupWriteDriver {
    lanes: crate::writer_queue::OutboundTx,
    /// The most bytes one datagram of the group carries: its batch on the link
    /// (`MulticastParams::batch_on`), which every frame the walk cuts fits and every member reads
    /// into.
    #[cfg(feature = "runtime-zero-copy")]
    batch: usize,
    #[cfg(feature = "runtime-zero-copy")]
    lent: crate::writer_queue::LendTable,
}

impl GroupWriteDriver {
    fn new(lanes: crate::writer_queue::OutboundTx, batch: u16) -> Self {
        #[cfg(not(feature = "runtime-zero-copy"))]
        let _ = batch;
        Self {
            lanes,
            #[cfg(feature = "runtime-zero-copy")]
            batch: usize::from(batch),
            #[cfg(feature = "runtime-zero-copy")]
            lent: Default::default(),
        }
    }
}

impl wz_session_core::link::BoxedLinkDriver for GroupWriteDriver {
    fn send_blocking(
        &self,
        bytes: &[u8],
        reliability: wz_session_core::reliability::Reliability,
    ) -> wz_session_core::link::LinkSendOutcome {
        self.send_prioritized(bytes, reliability, Priority::DEFAULT)
    }

    fn send_prioritized(
        &self,
        bytes: &[u8],
        _reliability: wz_session_core::reliability::Reliability,
        priority: Priority,
    ) -> wz_session_core::link::LinkSendOutcome {
        use wz_session_core::link::{LinkDropCause, LinkSendOutcome};
        // A pooled queue takes the datagram by copying it into a slot of its own, with no
        // allocation.
        #[cfg(feature = "runtime-zero-copy")]
        if self.lanes.is_pooled() {
            return match self.lanes.send_framed(priority, &[], bytes) {
                Ok(()) => LinkSendOutcome::Sent,
                Err(crate::writer_queue::PooledSendError::TooLarge) => {
                    LinkSendOutcome::Dropped(LinkDropCause::Oversize)
                }
                Err(_) => LinkSendOutcome::Dropped(LinkDropCause::WriterGone),
            };
        }
        // A closed queue is a finished link: the datagram is lost with it.
        match self.lanes.send(priority, bytes.to_vec()) {
            Ok(()) => LinkSendOutcome::Sent,
            Err(_) => LinkSendOutcome::Dropped(LinkDropCause::WriterGone),
        }
    }

    fn wait_for_room(
        &self,
        priority: Priority,
        wait: wz_session_core::link::RoomWait,
    ) -> wz_session_core::link::RoomAnswer {
        self.lanes.link_room(priority, wait)
    }

    fn try_reserve_room(&self, priority: Priority) -> Option<wz_session_core::link::RoomPermit> {
        self.lanes.try_reserve_room(priority)
    }

    fn tx_fence(&self) {
        self.lanes.fence()
    }

    #[cfg(feature = "runtime-zero-copy")]
    fn tx_slot_acquire(
        &self,
        want: usize,
        priority: Priority,
    ) -> Option<wz_session_core::link::TxSlotGrant> {
        self.lent.acquire(&self.lanes, want, self.batch, priority)
    }

    #[cfg(feature = "runtime-zero-copy")]
    fn tx_slot_storage(&self, slot: wz_session_core::link::TxSlot) -> (*mut u8, usize) {
        self.lent.storage(slot)
    }

    #[cfg(feature = "runtime-zero-copy")]
    fn tx_slot_send(
        &self,
        slot: wz_session_core::link::TxSlot,
        start: usize,
        len: usize,
        _reliability: wz_session_core::reliability::Reliability,
        _priority: Priority,
    ) -> wz_session_core::link::LinkSendOutcome {
        self.lent.send(&self.lanes, slot, start, len, self.batch)
    }

    #[cfg(feature = "runtime-zero-copy")]
    fn tx_slot_abort(&self, slot: wz_session_core::link::TxSlot) {
        self.lent.abort(&self.lanes, slot)
    }

    // A group's socket is bound when its link is wired, and its transmit task ends when the last
    // sender of its lanes lets go.
    fn open_blocking(&self) {}

    fn close_blocking(&self) {}
}

/// R2929 / R2937 — the drive loop's side of one link's pipeline: the lanes' transmit task and the
/// numbers the JOIN advertises. What the link sends is counted where it is handed over, by the
/// link's transmit state, into the partition the producer's transport lent it.
///
/// The lanes are shaped from the group's `TxQueueConf`, per priority in units of the group
/// batch, one lane when the group runs no QoS. A receiver re-seeds its expected SN from every
/// JOIN (`MulticastDispatcher::meet_join`, as zenoh-pico does), and a JOIN written on the
/// Control lane would pass data still queued behind it; had it advertised numbers past that data,
/// the receiver would drop it as stale when it came. So the JOIN reads the numbers the transmit
/// state handed the lanes and fences the lanes in the same call (`GroupTx::advertise`): every
/// frame below them leaves before the JOIN, and a frame numbered after the read carries them or
/// more, wherever it leaves. Upstream keeps the same by the last number a written batch carries
/// (`io/zenoh-transport/src/multicast/link.rs` @ `if let Some(sn) = batch.codec.latest_sn.reliable {`).
pub(crate) struct MulticastTxPlane {
    producer: MulticastTxProducer,
    /// The attached pipeline; dropped at [`Self::finish`] so the transmit task ends once the last
    /// in-flight push lets go of its lanes.
    link: Option<Arc<Link>>,
    /// `None` once [`Self::finish`] has joined it.
    writer: Option<tokio::task::JoinHandle<()>>,
    /// The numbers the last JOIN advertised, read off the transmit state as it was queued.
    advertised: MulticastTxConduits,
}

impl MulticastTxPlane {
    /// Shape a pipeline for `params`, start the transmit task over `driver`'s
    /// send half on the TX subsystem, as upstream starts its multicast TX task,
    /// and attach the pipeline to `producer`.
    pub(crate) fn open<D: MulticastLinkDriver>(
        producer: &MulticastTxProducer,
        driver: &D,
        params: &MulticastParams,
        #[cfg(feature = "routing-namespace")] namespace: Option<
            &wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr,
        >,
    ) -> Self {
        // What the link can carry bounds what is framed for it, while the JOIN advertises the
        // group's batch.
        let datagram = driver.frame_budget();
        let batch = usize::from(params.batch_on(datagram));
        let (lanes, mut queued) = pipeline_lanes();
        // The batch the link sends and the batch a lane is counted in are the same number. A group
        // bounds a batch's send by its join interval, as upstream's does
        // (`io/zenoh-transport/src/multicast/link.rs` @
        // `tokio::time::timeout(config.join_interval, link.send_batch(&mut b))`).
        lanes.reshape(params.tx_queue.shape(
            params.is_qos,
            batch,
            batch,
            params.join_interval_ms.saturating_mul(1_000),
        ));
        let sender = match driver.datagram_sender() {
            Ok(sender) => Some(sender),
            Err(e) => {
                log::warn!("multicast link has no send half ({e}); nothing it queues is sent");
                None
            }
        };
        let mut pacing = group_writer_pacing::<crate::datagram_pacing::OfBuild>(params);
        // A producer writes its own datagram from its own thread when the link has a way to
        // (`MulticastLinkDriver::inline_sender`) and the writer paces nothing: a paced writer's
        // wait is its own, and a datagram written past it would pass the pace.
        {
            use crate::datagram_pacing::Pacing;
            if !pacing.paces() {
                if let Some(sink) = driver.inline_sender() {
                    lanes.set_inline_write(sink);
                }
            }
        }
        let writer = crate::runtime_pool::WzRuntime::Tx.spawn(async move {
            // R3264 — a pooled datagram is a slot of the link's transmit pool:
            // started as the send begins, home through the completion edge once
            // the send has returned.
            use crate::datagram_pacing::Pacing;
            while let Some((_, mut datagram)) = queued.recv_wire_tagged().await {
                // The `datagram-fragment-pacing` policy: a fragment past the burst waits here, in
                // the writer, so the producers that queued it are held only by the lane's room.
                pacing.before(&datagram, tokio::time::sleep).await;
                // Best-effort, as every multicast send is: a datagram the
                // socket refuses is not retried. It was counted when it was handed over.
                datagram.begin_write();
                let wrote = match sender.as_ref() {
                    Some(sender) => sender.send(&datagram).await.is_ok(),
                    None => false,
                };
                pacing.wrote();
                if wrote {
                    queued.recycle_wire(datagram);
                } else {
                    // Dropped: a refused send has ended too (completed, failed).
                    drop(datagram);
                }
            }
        });
        #[cfg(feature = "routing-namespace")]
        let namespace = namespace.cloned();
        // The transport the producer counts into lends this link's transmit state its partition
        // for as long as the link lives.
        #[cfg(feature = "transport-stats")]
        let link = match producer.counts() {
            Some(counts) => counts.lend(|partition, slot| {
                Arc::new(Link::over(
                    lanes,
                    params,
                    datagram,
                    Some((counts.clone(), partition, slot)),
                    #[cfg(feature = "routing-namespace")]
                    namespace,
                ))
            }),
            None => Arc::new(Link::over(
                lanes,
                params,
                datagram,
                None,
                #[cfg(feature = "routing-namespace")]
                namespace,
            )),
        };
        #[cfg(not(feature = "transport-stats"))]
        let link = Arc::new(Link::over(
            lanes,
            params,
            datagram,
            #[cfg(feature = "routing-namespace")]
            namespace,
        ));
        producer.attach(link.clone());
        Self {
            producer: producer.clone(),
            link: Some(link),
            writer: Some(writer),
            advertised: MulticastTxConduits::new(sn::mask_from_res(params.seq_num_res)),
        }
    }

    /// A JOIN was asked for through this plane's producer
    /// ([`MulticastTxProducer::request_join`]).
    pub(crate) async fn join_requested(&self) {
        self.producer.join_requested().await;
    }

    /// Run the producer's after-JOIN hook ([`MulticastTxProducer::set_after_join`]).
    pub(crate) fn after_join(&self) {
        self.producer.run_after_join();
    }

    /// Queue a transport message (a JOIN or a Close) on the attached link's Control lane, behind
    /// every frame its numbers pass (`Link::enqueue_control`); nothing while none is attached.
    pub(crate) fn enqueue_control(&mut self, encode: impl FnOnce(&MulticastTxConduits) -> Vec<u8>) {
        if let Some(link) = self.link.as_ref() {
            link.enqueue_control(&mut self.advertised, encode);
        }
    }

    /// End the link's pipeline: detach it so no producer pushes onto it any
    /// more, and let the transmit task write what the lanes hold. A departing
    /// Close queued just before is therefore on the wire when the loop returns,
    /// and the link, dropped by its last holder before the lanes close, has
    /// handed its counts back to its transport.
    pub(crate) async fn finish(mut self) {
        // The lanes end when the last holder lets go: this plane now, and a
        // producer that read the link before the detach once its push returns.
        if let Some(link) = self.link.take() {
            self.producer.detach(&link);
        }
        if let Some(writer) = self.writer.take() {
            if let Err(e) = writer.await {
                log::error!("multicast transmit task did not join cleanly: {e}");
            }
        }
    }
}

/// A pipeline attached to a producer with no link under it: its holder reads
/// the datagrams the producer's pushes queue, in the order a transmit task
/// would write them. What a push produces can then be read without a socket —
/// by a test of a producer (a session's publish, the router's group sink), or
/// by a host that carries the group's datagrams itself.
///
/// Nothing counts or advertises what is read here: the JOIN beacon and the
/// transport counts are the drive loop's, and there is none.
pub struct MulticastTxTap {
    lanes: crate::writer_queue::OutboundRx,
    /// The pipeline attached to the producer: its lanes, whose room [`Self::hold_full`] promises
    /// away, and its transmit state.
    link: Arc<Link>,
}

impl MulticastTxTap {
    /// A producer with a pipeline for `params` attached, and the tap on it.
    ///
    /// The tap's lanes are the HEAP queue: a reader that drains at its own pace
    /// keeps the byte bound it always had. [`Self::attach_pooled`] is the same
    /// over the transmit pool the drive loop's pipeline uses.
    pub fn attach(params: &MulticastParams) -> (MulticastTxProducer, Self) {
        Self::attach_over(params, crate::writer_queue::outbound_channel())
    }

    /// R3264 — [`Self::attach`] over the lanes the drive loop's pipeline builds
    /// (`pipeline_lanes`, the pooled datagram queue under `runtime-zero-copy`),
    /// so what a push puts on them can be read as the slots it lies in
    /// ([`Self::try_next_wire`]).
    #[cfg(feature = "runtime-zero-copy")]
    pub fn attach_pooled(params: &MulticastParams) -> (MulticastTxProducer, Self) {
        Self::attach_over(params, pipeline_lanes())
    }

    fn attach_over(
        params: &MulticastParams,
        (lanes, rx): (
            crate::writer_queue::OutboundTx,
            crate::writer_queue::OutboundRx,
        ),
    ) -> (MulticastTxProducer, Self) {
        let producer = MulticastTxProducer::new();
        lanes.reshape(params.tx_queue.shape(
            params.is_qos,
            usize::from(params.batch_size),
            usize::from(params.batch_size),
            params.join_interval_ms.saturating_mul(1_000),
        ));
        let link = Arc::new(Link::over(
            lanes,
            params,
            params.batch_size,
            #[cfg(feature = "transport-stats")]
            None,
            #[cfg(feature = "routing-namespace")]
            None,
        ));
        producer.attach(Arc::clone(&link));
        (producer, Self { lanes: rx, link })
    }

    /// The next datagram a push put on the lanes, if any.
    pub fn try_next(&mut self) -> Option<Vec<u8>> {
        self.try_next_wire()
            .map(crate::writer_queue::WireFrame::into_vec)
    }

    /// R3264 — [`Self::try_next`] as the frame the lanes hold: on a pooled tap,
    /// the slot of the link's transmit pool the push encoded it into, which goes
    /// home when it is dropped (or handed back with [`Self::written`]).
    pub fn try_next_wire(&mut self) -> Option<crate::writer_queue::WireFrame> {
        self.lanes
            .try_recv_wire_tagged()
            .map(|(_, datagram)| datagram)
    }

    /// Hold `band`'s lane full until the returned hold is dropped, as a transmit task that has
    /// stopped writing holds it: all its room is promised away, and nothing is queued or refused
    /// for it, so the lane is not marked congested and a push that asks it for room waits for
    /// room, up to the push's own deadline, as it waits on a link whose writer has not emptied
    /// it. Dropping the hold gives the room back and wakes whoever waits for it.
    pub fn hold_full(&self, band: Priority) -> LaneHeldFull {
        let mut promised = Vec::new();
        while let Ok(permit) = self.link.lanes.try_reserve(band) {
            promised.push(permit);
        }
        LaneHeldFull {
            _promised: promised,
        }
    }

    /// Return once a push waits for room on this tap's lanes (a lane [`Self::hold_full`] holds,
    /// say). It reads the lanes' count of waiting senders, which a sender raises under the lanes'
    /// lock before its wait lets the lock go, until the count is raised: no clock is read.
    pub fn await_a_waiting_push(&self) {
        while self.lanes.room_waiters() == 0 {
            std::thread::yield_now();
        }
    }

    /// R3264 — the holder has written `datagram` out, as a transmit task does:
    /// its slot goes home through the completion edge, counted as written.
    pub fn written(&self, mut datagram: crate::writer_queue::WireFrame) {
        datagram.begin_write();
        self.lanes.recycle_wire(datagram);
    }

    /// R3264 — what the lanes' transmit pool has done and how many slots are
    /// free, by the pool's own count; `None` on a heap tap.
    #[cfg(feature = "runtime-zero-copy")]
    pub fn tx_pool_stats(&self) -> Option<(crate::link_tx_pool::TxPoolStats, usize, usize)> {
        self.lanes.tx_pool_stats()
    }
}

/// A lane of a [`MulticastTxTap`] held full ([`MulticastTxTap::hold_full`]) until this is
/// dropped.
#[must_use = "a lane is held full only while the hold lives"]
pub struct LaneHeldFull {
    _promised: Vec<crate::writer_queue::Permit>,
}

impl Drop for MulticastTxPlane {
    /// A loop that is dropped rather than finished (its future cancelled)
    /// still takes its pipeline off the producer, so later pushes are dropped
    /// as unlinked instead of queueing on lanes nobody writes.
    fn drop(&mut self) {
        if let Some(link) = self.link.take() {
            self.producer.detach(&link);
        }
    }
}

/// The pacing of a group's transmit task: `P`'s, for the `datagram-fragment-pacing` value and the
/// burst and gap of the snapshots the group's parameters carry. [`OfBuild`](crate::datagram_pacing::OfBuild)
/// is the writer's in production; a test names the pacing it observes.
fn group_writer_pacing<P: crate::datagram_pacing::Pacing>(params: &MulticastParams) -> P {
    P::of_snapshot(&params.policy, &params.limits)
}

#[cfg(test)]
mod writer_pacing_tests {
    use super::*;
    use crate::datagram_pacing::ByPolicy;
    use wz_session_core::policy::{DatagramFragmentPacing, SessionPolicy};
    use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};

    fn params(policy: SessionPolicy) -> MulticastParams {
        MulticastParams {
            whatami: wz_session_core::WhatAmI::Peer,
            zid: [1, 2, 3, 4].into(),
            lease_ms: 5_000,
            join_interval_ms: 100,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: TxQueueConf::of_snapshot(
                &policy,
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            link_rx: LinkRxConf::default(),
            max_sessions: None,
            policy,
            limits: wz_session_core::limits::SessionLimits::BUILD,
        }
    }

    /// A group's transmit task paces as the snapshot its parameters carry says, not as the
    /// build's default does: each value the domain allows is selected and observed on a writer
    /// that holds both.
    #[test]
    fn a_group_writer_paces_as_its_parameters_snapshot_says() {
        for (value, paced) in [
            (DatagramFragmentPacing::On, true),
            (DatagramFragmentPacing::Off, false),
        ] {
            let mut policy = SessionPolicy::defaults();
            if policy.select_datagram_fragment_pacing(value).is_err() {
                continue;
            }
            let pacing: ByPolicy = group_writer_pacing(&params(policy));
            assert_eq!(pacing.is_paced(), paced, "{value:?}");
        }
    }

    /// The waits a group's transmit task under `params` asks before one fragment past `burst`,
    /// written back to back.
    fn group_waits(params: &MulticastParams, burst: usize) -> Vec<Option<std::time::Duration>> {
        let mut pacing: crate::datagram_pacing::Paced = group_writer_pacing(params);
        crate::datagram_pacing::fragment_waits(&mut pacing, burst + 1)
    }

    /// `params` of a group whose session states `limits`.
    fn params_under(limits: wz_session_core::limits::SessionLimits) -> MulticastParams {
        MulticastParams {
            limits,
            ..params(SessionPolicy::defaults())
        }
    }

    /// `DATAGRAM_FRAGMENT_BURST` with nothing stated: a group's transmit task lets the build's
    /// burst through back to back and holds the next fragment the gap.
    #[tokio::test(start_paused = true)]
    async fn datagram_fragment_burst_with_nothing_stated_paces_a_group_writer_by_the_build() {
        let burst = wz_session_core::caps::DATAGRAM_FRAGMENT_BURST;
        assert_eq!(
            group_waits(&params(SessionPolicy::defaults()), burst),
            crate::datagram_pacing::burst_then_gap(
                burst,
                wz_session_core::caps::DATAGRAM_FRAGMENT_GAP_US
            )
        );
    }

    /// `DATAGRAM_FRAGMENT_BURST` stated as two in the group's limits: its transmit task holds the
    /// third fragment the gap.
    #[tokio::test(start_paused = true)]
    async fn datagram_fragment_burst_stated_is_the_burst_a_group_writer_uses() {
        use wz_session_core::limit_binding::LimitSpec;
        let mut limits = wz_session_core::limits::SessionLimits::BUILD;
        let stated = limits.select_datagram_fragment_burst(2);
        if wz_session_core::limits::DatagramFragmentBurst::DOMAIN.is_singleton() {
            // A build that keeps the build's value alone refuses the statement itself.
            assert!(stated.is_err());
            return;
        }
        stated.expect("two is inside the domain");
        assert_eq!(
            group_waits(&params_under(limits), 2),
            crate::datagram_pacing::burst_then_gap(
                2,
                wz_session_core::caps::DATAGRAM_FRAGMENT_GAP_US
            )
        );
    }

    /// `DATAGRAM_FRAGMENT_GAP_US` with nothing stated: the fragment past the burst of a group's
    /// transmit task waits the build's gap.
    #[tokio::test(start_paused = true)]
    async fn datagram_fragment_gap_us_with_nothing_stated_paces_a_group_writer_by_the_build() {
        let burst = wz_session_core::caps::DATAGRAM_FRAGMENT_BURST;
        let waits = group_waits(&params(SessionPolicy::defaults()), burst);
        assert_eq!(
            waits.last().copied().flatten(),
            Some(std::time::Duration::from_micros(
                wz_session_core::caps::DATAGRAM_FRAGMENT_GAP_US as u64
            ))
        );
    }

    /// `DATAGRAM_FRAGMENT_GAP_US` stated as 500 in the group's limits: the fragment past the
    /// burst of its transmit task waits 500 microseconds.
    #[tokio::test(start_paused = true)]
    async fn datagram_fragment_gap_us_stated_is_the_gap_a_group_writer_uses() {
        use wz_session_core::limit_binding::LimitSpec;
        let mut limits = wz_session_core::limits::SessionLimits::BUILD;
        let stated = limits.select_datagram_fragment_gap_us(500);
        if wz_session_core::limits::DatagramFragmentGapUs::DOMAIN.is_singleton() {
            // A build that keeps the build's value alone refuses the statement itself.
            assert!(stated.is_err());
            return;
        }
        stated.expect("500 is inside the domain");
        let burst = wz_session_core::caps::DATAGRAM_FRAGMENT_BURST;
        assert_eq!(
            group_waits(&params_under(limits), burst),
            crate::datagram_pacing::burst_then_gap(burst, 500)
        );
    }
}

// R2937 — the producer's push against a pipeline whose lanes nobody drains (a
// tap that is never read is a link that has stopped writing). A reply
// terminator carries its own congestion control, so one item shape gives both
// a droppable and a blocking message.
#[cfg(all(test, feature = "codec-response-final"))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::sample::QosLevel;
    use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
    use wz_session_core::tx_deadline::PushOutcome;

    const CLOSE_WAIT: Duration = Duration::from_millis(300);

    fn params(is_qos: bool) -> MulticastParams {
        MulticastParams {
            whatami: wz_session_core::WhatAmI::Peer,
            zid: [1, 2, 3, 4].into(),
            lease_ms: 5_000,
            join_interval_ms: 100,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 64,
            is_qos,
            compression: false,
            tx_queue: TxQueueConf {
                // One batch per lane: a few frames fill it.
                sizes: [1; Priority::NUM],
                wait_before_drop_us: 1_000,
                wait_before_close_us: CLOSE_WAIT.as_micros() as u64,
                ..TxQueueConf::of_snapshot(
                    &wz_session_core::policy::SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                )
            },
            link_rx: LinkRxConf::default(),
            max_sessions: None,
            policy: wz_session_core::policy::SessionPolicy::of_original(
                wz_session_core::policy::Original::Zenoh,
            ),
            limits: wz_session_core::limits::SessionLimits::BUILD,
        }
        .under_rule(wz_session_core::multicast_params::GroupJoinRule::Pico)
        .expect("zenoh-pico's rule of the JOIN, which every build holds")
    }

    fn terminal(priority: Priority, congestion: CongestionControl) -> OwnedSend {
        OwnedSend::reliable(
            wz_session_core::network_message::NetworkMessage::ResponseFinal(
                wz_session_core::response_final_build::build_response_final(
                    1,
                    QosLevel::from_parts(priority, congestion, false),
                ),
            ),
        )
    }

    /// The number of network messages in one `T_MID_FRAME` datagram.
    fn messages_in(datagram: &[u8]) -> usize {
        let wz_session_core::inbound::InboundFrame::Frame { payload, .. } =
            wz_session_core::inbound::parse_inbound(datagram).expect("a frame")
        else {
            panic!("the datagram is a T_MID_FRAME");
        };
        wz_session_core::network_message::parse_frame_payload(&payload)
            .expect("its messages")
            .len()
    }

    /// While the producer's batch window is open, the messages of one conduit are held in one
    /// frame and leave as ONE datagram when the window closes; with it closed, each message is
    /// a datagram of its own.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn a_window_sends_a_conduits_messages_as_one_datagram_when_it_closes() {
        let (producer, mut tap) = MulticastTxTap::attach(&params(false));
        producer.batch_start();
        for _ in 0..3 {
            assert_eq!(
                producer.push(terminal(Priority::DEFAULT, CongestionControl::Drop)),
                Ok(PushOutcome::Pushed)
            );
        }
        assert!(tap.try_next().is_none(), "held while the window is open");

        producer.batch_stop();

        let datagram = tap.try_next().expect("the window's frame");
        assert_eq!(messages_in(&datagram), 3, "all three, in one frame");
        assert!(tap.try_next().is_none(), "one datagram");

        assert_eq!(
            producer.push(terminal(Priority::DEFAULT, CongestionControl::Drop)),
            Ok(PushOutcome::Pushed)
        );
        let alone = tap.try_next().expect("sent at once with the window closed");
        assert_eq!(messages_in(&alone), 1);
    }

    /// A flush sends the window's frame and keeps the window open: the next message waits for
    /// the next flush.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn a_flush_sends_the_open_frame_and_keeps_the_window() {
        let (producer, mut tap) = MulticastTxTap::attach(&params(false));
        producer.batch_start();
        assert_eq!(
            producer.push(terminal(Priority::DEFAULT, CongestionControl::Drop)),
            Ok(PushOutcome::Pushed)
        );

        producer.batch_flush();

        assert_eq!(messages_in(&tap.try_next().expect("flushed")), 1);
        assert_eq!(
            producer.push(terminal(Priority::DEFAULT, CongestionControl::Drop)),
            Ok(PushOutcome::Pushed)
        );
        assert!(tap.try_next().is_none(), "the window is still open");
        producer.batch_stop();
        assert!(
            tap.try_next().is_some(),
            "and its frame leaves when it closes"
        );
    }

    /// Push droppable messages at `priority` until one finds no room.
    fn fill(producer: &MulticastTxProducer, priority: Priority) {
        for _ in 0..64 {
            if producer.push(terminal(priority, CongestionControl::Drop))
                == Ok(PushOutcome::Congested)
            {
                return;
            }
        }
        panic!("the lane never filled");
    }

    /// A blocking message on a full lane waits for room for its whole
    /// `wait_before_close` on the pushing thread, and only then is a
    /// congestion drop — upstream's blocking put on a stalled multicast link.
    /// A droppable one on the same lane is answered at once. Before R2937 the
    /// producer handed the message to an unbounded channel and returned, so
    /// a blocking publish never blocked.
    #[test]
    fn a_blocking_push_waits_on_its_own_thread_before_it_is_dropped() {
        let (producer, _tap) = MulticastTxTap::attach(&params(false));
        fill(&producer, Priority::DEFAULT);

        let started = Instant::now();
        let outcome = producer.push(terminal(Priority::DEFAULT, CongestionControl::Block));
        let waited = started.elapsed();
        assert_eq!(outcome, Ok(PushOutcome::Congested));
        assert!(
            waited >= CLOSE_WAIT,
            "a blocking push returned after {waited:?}, before its {CLOSE_WAIT:?}"
        );

        let started = Instant::now();
        let outcome = producer.push(terminal(Priority::DEFAULT, CongestionControl::Drop));
        assert_eq!(outcome, Ok(PushOutcome::Congested));
        assert!(
            started.elapsed() < CLOSE_WAIT / 3,
            "a droppable push on a congested lane does not wait"
        );
    }

    /// Wait until another thread's push holds one of the group's conduits.
    fn until_held(tap: &MulticastTxTap) {
        let started = Instant::now();
        while !tap.link.tx.sending() {
            assert!(
                started.elapsed() < CLOSE_WAIT / 2,
                "the blocking push never took its conduit"
            );
            std::thread::yield_now();
        }
    }

    /// A droppable push does not wait for the stage a blocking push holds across its wait for
    /// room: it asks the lane itself, without the stage, and on the full lane it is a congestion
    /// drop within its own `wait_before_drop` while the blocking push still waits. zenoh bounds a
    /// droppable push by `wait_before_drop`
    /// (`commons/zenoh-config/src/defaults.rs` @ `wait_before_drop: 1000,`); its pipeline holds the
    /// stage across the blocking wait
    /// (`io/zenoh-transport/src/common/pipeline.rs` @ `let mut queue = zlock!(self.stage_in[idx]);`),
    /// and a push that queued behind it would wait out the blocking one's `wait_before_close`.
    #[test]
    fn a_droppable_push_behind_a_blocking_one_is_dropped_within_its_own_wait() {
        let (producer, tap) = MulticastTxTap::attach(&params(false));
        fill(&producer, Priority::DEFAULT);
        let waiting = producer.clone();
        let blocked = std::thread::spawn(move || {
            waiting.push(terminal(Priority::DEFAULT, CongestionControl::Block))
        });
        until_held(&tap);

        let started = Instant::now();
        let outcome = producer.push(terminal(Priority::DEFAULT, CongestionControl::Drop));
        let took = started.elapsed();
        assert_eq!(outcome, Ok(PushOutcome::Congested));
        assert!(
            !blocked.is_finished(),
            "the droppable push returned only once the blocking one let go of its stage"
        );
        assert!(
            took < CLOSE_WAIT / 3,
            "a droppable push waited {took:?} behind a blocking one"
        );
        assert_eq!(
            blocked.join().expect("blocked pusher"),
            Ok(PushOutcome::Congested)
        );
    }

    /// Under the pico profile a droppable push whose conduit a blocking push holds, waiting for room
    /// on the full lane, is answered `Held`, which its sender is told of, where a congestion drop
    /// is answered `Congested`, which a multicast put answers as sent; the blocking push still
    /// waits out its own deadline.
    #[test]
    fn under_the_pico_profile_a_push_behind_another_push_is_answered_held() {
        use wz_session_core::policy::SessionPolicy;
        let mut pico = params(false);
        pico.tx_queue = TxQueueConf {
            sizes: [1; Priority::NUM],
            // `fill` pushes droppable messages until one finds no room, each within this wait.
            wait_before_drop_us: 1_000,
            wait_before_close_us: CLOSE_WAIT.as_micros() as u64,
            ..TxQueueConf::pico_of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            )
        };
        let (producer, tap) = MulticastTxTap::attach(&pico);
        fill(&producer, Priority::DEFAULT);
        let waiting = producer.clone();
        let blocked = std::thread::spawn(move || {
            waiting.push(terminal(Priority::DEFAULT, CongestionControl::Block))
        });
        until_held(&tap);

        let started = Instant::now();
        let outcome = producer.push(terminal(Priority::DEFAULT, CongestionControl::Drop));
        let took = started.elapsed();
        assert_eq!(outcome, Ok(PushOutcome::Held));
        assert!(
            took < CLOSE_WAIT / 3,
            "a push behind another push waited {took:?}"
        );
        assert!(
            !blocked.is_finished(),
            "CONTROL: the blocking push still held the conduit"
        );
        assert_eq!(
            blocked.join().expect("blocked pusher"),
            Ok(PushOutcome::Congested)
        );
    }

    /// A band waiting for room holds only its own conduit: while a blocking
    /// push waits on the full Data lane, a push on RealTime, whose lane has
    /// room, goes through at once — upstream holds one priority's stage while
    /// it waits (`io/zenoh-transport/src/common/pipeline.rs` @ `pub(crate) fn push_network_message(`).
    #[cfg(feature = "transport-qos")]
    #[test]
    fn a_band_waiting_for_room_does_not_hold_another() {
        let (producer, _tap) = MulticastTxTap::attach(&params(true));
        fill(&producer, Priority::DEFAULT);

        let waiting = producer.clone();
        let blocked = std::thread::spawn(move || {
            waiting.push(terminal(Priority::DEFAULT, CongestionControl::Block))
        });
        // Let the blocking push take its stage and start waiting.
        std::thread::sleep(CLOSE_WAIT / 6);

        let started = Instant::now();
        let outcome = producer.push(terminal(Priority::RealTime, CongestionControl::Drop));
        let took = started.elapsed();
        assert_eq!(
            outcome,
            Ok(PushOutcome::Pushed),
            "the RealTime lane has room"
        );
        assert!(
            took < CLOSE_WAIT / 3,
            "a RealTime push waited {took:?} behind a blocked Data push"
        );
        assert_eq!(
            blocked.join().expect("blocked pusher"),
            Ok(PushOutcome::Congested)
        );
    }

    /// A control datagram queued behind data leaves behind it: the lanes serve their priorities
    /// in strict order, so the Control lane would send the later datagram first, and a
    /// declaration or an undeclaration would pass the data queued before it. The fence the push
    /// raises holds the Control lane until that data is gone.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn a_control_datagram_leaves_behind_the_data_queued_before_it() {
        let (producer, mut tap) = MulticastTxTap::attach(&params(true));
        assert_eq!(
            producer.push(terminal(Priority::DEFAULT, CongestionControl::Drop)),
            Ok(PushOutcome::Pushed)
        );
        assert_eq!(
            producer.push(terminal(Priority::Control, CongestionControl::Drop)),
            Ok(PushOutcome::Pushed)
        );

        let first = tap.lanes.try_recv_wire_tagged().expect("the data datagram");
        let second = tap
            .lanes
            .try_recv_wire_tagged()
            .expect("the control datagram");
        assert_eq!(
            (first.0, second.0),
            (Priority::DEFAULT, Priority::Control),
            "the control datagram was queued last and leaves last"
        );
    }

    /// A transport message queued on the Control lane, a JOIN, is encoded from the numbers the
    /// transmit state handed the lanes and leaves behind every frame below them: the lanes serve
    /// Control first, so without the fence the JOIN would pass the data queued before it, and a
    /// member re-seeded from it would drop that data as stale. Turned red by an
    /// `enqueue_control` that does not fence the lanes, or that hands its encoder numbers read
    /// before the frames handed over.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn a_join_reads_past_what_was_handed_over_and_leaves_behind_it() {
        let (producer, mut tap) = MulticastTxTap::attach(&params(true));
        assert_eq!(
            producer.push(terminal(Priority::DEFAULT, CongestionControl::Drop)),
            Ok(PushOutcome::Pushed)
        );
        let mut advertised = MulticastTxConduits::new(sn::mask_from_res(0x02));
        let mut told = None;
        tap.link.enqueue_control(&mut advertised, |on| {
            told = Some(on.advertise_default().next_reliable);
            vec![0xEE]
        });
        assert_eq!(told, Some(1), "the JOIN reads past the frame numbered 0");
        let first = tap.lanes.try_recv_wire_tagged().expect("the data datagram");
        let second = tap.lanes.try_recv_wire_tagged().expect("the JOIN");
        assert_eq!(
            (first.0, second.0),
            (Priority::DEFAULT, Priority::Control),
            "the JOIN was queued last and leaves last"
        );
        assert_eq!(second.1.into_vec(), [0xEE]);
    }

    /// A JOIN queued while the batch window holds a frame open hands that frame to the lanes
    /// first and reads past it, as zenoh-pico sends its batch before a transport message. Turned
    /// red by an `enqueue_control` that leaves the open frame behind the JOIN, or that advertises
    /// the number the open frame carries as unspent.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn a_join_hands_the_windows_open_frame_over_first() {
        let (producer, mut tap) = MulticastTxTap::attach(&params(false));
        producer.batch_start();
        for _ in 0..2 {
            assert_eq!(
                producer.push(terminal(Priority::DEFAULT, CongestionControl::Drop)),
                Ok(PushOutcome::Pushed)
            );
        }
        assert!(tap.try_next().is_none(), "held while the window is open");
        let mut advertised = MulticastTxConduits::new(sn::mask_from_res(0x02));
        let mut told = None;
        tap.link.enqueue_control(&mut advertised, |on| {
            told = Some(on.advertise_default().next_reliable);
            vec![0xEE]
        });
        let frame = tap.try_next().expect("the window's frame");
        assert_eq!(messages_in(&frame), 2, "both messages, in the one frame");
        assert_eq!(tap.try_next(), Some(vec![0xEE]), "the JOIN leaves after it");
        assert_eq!(told, Some(1), "the open frame was numbered 0");
    }

    /// A window opened while no link is attached is the producer's, and the link attached after
    /// it batches, so a group face that rejoins keeps its window. Turned red by an attach that does
    /// not open the window on the attached link's transmit state.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn a_window_opened_before_the_link_attaches_holds_its_messages() {
        let group = params(false);
        let producer = MulticastTxProducer::new();
        producer.batch_start();
        let (lanes, mut rx) = crate::writer_queue::outbound_channel();
        lanes.reshape(group.tx_queue.shape(
            group.is_qos,
            usize::from(group.batch_size),
            usize::from(group.batch_size),
            group.join_interval_ms.saturating_mul(1_000),
        ));
        producer.attach(Arc::new(Link::over(
            lanes,
            &group,
            group.batch_size,
            #[cfg(feature = "transport-stats")]
            None,
            #[cfg(feature = "routing-namespace")]
            None,
        )));
        for _ in 0..2 {
            assert_eq!(
                producer.push(terminal(Priority::DEFAULT, CongestionControl::Drop)),
                Ok(PushOutcome::Pushed)
            );
        }
        assert!(
            rx.try_recv_wire_tagged().is_none(),
            "held in the window the producer opened"
        );
        producer.batch_stop();
        let (_, frame) = rx.try_recv_wire_tagged().expect("the window's frame");
        assert_eq!(messages_in(&frame.into_vec()), 2);
    }

    /// A deferral the test turns on and off, counting the pushes it was told were deferred.
    struct TestDeferral {
        defers: Arc<std::sync::atomic::AtomicBool>,
        deferred: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl SendDeferral for TestDeferral {
        fn defers(&self) -> bool {
            self.defers.load(std::sync::atomic::Ordering::SeqCst)
        }
        fn deferred(&self) {
            self.deferred
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// Install a [`TestDeferral`] on `producer`, deferring from now on, and hand back its two
    /// handles: whether it defers, and how many pushes it was told were deferred.
    fn deferring(
        producer: &MulticastTxProducer,
    ) -> (
        Arc<std::sync::atomic::AtomicBool>,
        Arc<std::sync::atomic::AtomicUsize>,
    ) {
        let defers = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let deferred = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        producer.install_send_deferral(Box::new(TestDeferral {
            defers: Arc::clone(&defers),
            deferred: Arc::clone(&deferred),
        }));
        (defers, deferred)
    }

    /// The `ResponseFinal` for `request_id`, on the Data band, which may not be dropped.
    fn final_of(request_id: wz_session_core::wire_id::RequestId) -> OwnedSend {
        OwnedSend::reliable(
            wz_session_core::network_message::NetworkMessage::ResponseFinal(
                wz_session_core::response_final_build::build_response_final(
                    request_id,
                    QosLevel::from_parts(Priority::DEFAULT, CongestionControl::Block, false),
                ),
            ),
        )
    }

    /// The request id each `ResponseFinal` the tap holds ends, in the order the tap gives them.
    fn finals_read(tap: &mut MulticastTxTap) -> Vec<wz_session_core::wire_id::RequestId> {
        let mut finals = Vec::new();
        while let Some(datagram) = tap.try_next() {
            let wz_session_core::inbound::InboundFrame::Frame { payload, .. } =
                wz_session_core::inbound::parse_inbound(&datagram).expect("a frame")
            else {
                panic!("the datagram is a T_MID_FRAME");
            };
            for message in wz_session_core::network_message::parse_frame_payload(&payload)
                .expect("its messages")
            {
                if let wz_session_core::network_message::NetworkMessage::ResponseFinal(done) =
                    message
                {
                    finals.push(done.request_id);
                }
            }
        }
        finals
    }

    /// A push made while its thread defers puts nothing on the pipeline, so it asks the lane for
    /// no room and its thread waits for none however full the lane is; it is pushed by the flush
    /// the thread owes once it defers no more.
    #[test]
    fn a_push_its_thread_defers_reaches_no_lane_until_the_flush() {
        let (producer, mut tap) = MulticastTxTap::attach(&params(false));
        let (defers, deferred) = deferring(&producer);
        assert_eq!(
            producer.push(final_of(1)),
            Ok(PushOutcome::Pushed),
            "a deferred push is accepted"
        );
        assert!(
            finals_read(&mut tap).is_empty(),
            "nothing reached the lanes"
        );
        assert_eq!(
            deferred.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the owner is told the thread owes a flush"
        );

        defers.store(false, std::sync::atomic::Ordering::SeqCst);
        producer.flush_deferred_sends();
        assert_eq!(finals_read(&mut tap), [1], "the flush pushed it");
        producer.flush_deferred_sends();
        assert!(
            finals_read(&mut tap).is_empty(),
            "and a second finds nothing"
        );
    }

    /// A push of a thread that does not defer leaves after what is queued: a message decided after
    /// one still deferred can never reach the group first. The flush owed for the deferred one
    /// then finds nothing left.
    #[test]
    fn a_push_made_after_a_deferred_one_leaves_after_it() {
        let (producer, mut tap) = MulticastTxTap::attach(&params(false));
        let (defers, _) = deferring(&producer);
        assert_eq!(producer.push(final_of(1)), Ok(PushOutcome::Pushed));
        defers.store(false, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(producer.push(final_of(2)), Ok(PushOutcome::Pushed));
        assert_eq!(
            finals_read(&mut tap),
            [1, 2],
            "the deferred push leaves first, the later one after it"
        );
        producer.flush_deferred_sends();
        assert!(
            finals_read(&mut tap).is_empty(),
            "the owed flush finds nothing left"
        );
    }

    /// The flush of a deferred push waits for room on a full lane as the push would have, under
    /// the lock that orders the group's queued pushes: a lock held across a wait for an event,
    /// under which the lock-order check of a debug build lets a thread wait for room (under any
    /// other lock it refuses the wait). The lane is held full until the flush waits on it, so the
    /// order of the two threads is fixed and no clock is read.
    #[test]
    fn a_flush_waits_for_room_on_a_full_lane_and_pushes_once_there_is_some() {
        let mut long = params(false);
        long.tx_queue.wait_before_close_us = 3_600_000_000;
        let (producer, mut tap) = MulticastTxTap::attach(&long);
        let (defers, _) = deferring(&producer);
        assert_eq!(producer.push(final_of(1)), Ok(PushOutcome::Pushed));
        defers.store(false, std::sync::atomic::Ordering::SeqCst);
        let full = tap.hold_full(Priority::DEFAULT);
        let flushing = producer.clone();
        let flushed = std::thread::spawn(move || flushing.flush_deferred_sends());
        tap.await_a_waiting_push();
        assert!(finals_read(&mut tap).is_empty(), "nothing was pushed yet");
        drop(full);
        flushed
            .join()
            .expect("the flush waited for room, holding no lock a wait is refused under");
        assert_eq!(
            finals_read(&mut tap),
            [1],
            "the flush pushed it once the lane was let go"
        );
    }

    /// A lane the tap holds full holds a push that may not be dropped until the hold goes, and the
    /// tap reads that the push waits without reading a clock: what a test of a sender held by a
    /// full group stands on.
    #[test]
    fn a_lane_held_full_holds_a_push_until_it_is_let_go() {
        let mut long = params(false);
        long.tx_queue.wait_before_close_us = 3_600_000_000;
        let (producer, mut tap) = MulticastTxTap::attach(&long);
        let full = tap.hold_full(Priority::DEFAULT);
        let pushing = producer.clone();
        let pushed = std::thread::spawn(move || pushing.push(final_of(1)));
        tap.await_a_waiting_push();
        assert!(finals_read(&mut tap).is_empty(), "nothing was queued yet");
        drop(full);
        assert_eq!(
            pushed.join().expect("the pushing thread ends"),
            Ok(PushOutcome::Pushed),
            "the push found room once the lane was let go"
        );
        assert_eq!(finals_read(&mut tap), [1]);
    }

    /// Nothing attached: a push is dropped as unlinked, as upstream drops one
    /// while its transport has no link.
    #[test]
    fn a_push_with_no_link_attached_is_dropped() {
        let producer = MulticastTxProducer::new();
        assert!(!producer.is_linked());
        assert_eq!(
            producer.push(terminal(Priority::DEFAULT, CongestionControl::Drop)),
            Err(MulticastTxRefused::Unlinked)
        );
    }

    /// A push under a reservation asks the lane for no room: with the lane's one batch promised
    /// to it, a push that asks is a congestion drop, and the reserved one is queued. Its room is
    /// given back once it is on the lane. Turned red by a reserved stage queue that asks the lane
    /// for room, which finds the lane's own promise there and drops the message.
    #[cfg(feature = "codec-push")]
    #[test]
    fn a_reserved_push_is_queued_on_a_lane_its_own_promise_fills() {
        let (producer, mut tap) = MulticastTxTap::attach(&params(false));
        let reservation = producer
            .try_reserve(final_of(1))
            .expect("a link is attached")
            .expect("the lane has room");
        assert_eq!(reservation.datagrams(), 1);
        assert!(
            producer
                .try_reserve(final_of(2))
                .expect("a link is attached")
                .is_none(),
            "the lane's one batch is promised, and a second promise finds no room"
        );
        assert_eq!(
            producer.push(terminal(Priority::DEFAULT, CongestionControl::Drop)),
            Ok(PushOutcome::Congested),
            "a push that asks the lane finds no room"
        );

        assert_eq!(producer.push_reserved(reservation), Ok(PushOutcome::Pushed));

        assert_eq!(
            finals_read(&mut tap),
            [1],
            "the reserved push is on the lane"
        );
        assert!(
            producer
                .try_reserve(final_of(3))
                .expect("a link is attached")
                .is_some(),
            "the room was given back once the message was written"
        );
    }

    /// A reservation the lane cannot take whole promises none of it, and a dropped reservation
    /// gives its room back. With no link attached there is nothing to promise.
    #[cfg(feature = "codec-push")]
    #[test]
    fn a_reservation_is_room_held_until_it_is_dropped() {
        let (producer, mut tap) = MulticastTxTap::attach(&params(false));
        let held = producer
            .try_reserve(final_of(1))
            .expect("a link is attached")
            .expect("the lane has room");
        assert!(producer
            .try_reserve(final_of(2))
            .expect("a link is attached")
            .is_none());
        drop(held);
        assert!(
            producer
                .try_reserve(final_of(2))
                .expect("a link is attached")
                .is_some(),
            "dropping a reservation gives its room back"
        );
        assert!(finals_read(&mut tap).is_empty(), "and pushes nothing");

        let unlinked = MulticastTxProducer::new();
        assert!(matches!(
            unlinked.try_reserve(final_of(1)),
            Err(MulticastTxRefused::Unlinked)
        ));
    }

    /// A reserved push its thread defers is queued as the thread's other pushes are, and its
    /// room is given back at once, since no push waits under the owner's lock: the lane takes
    /// another promise meanwhile, and the flush pushes the message. Turned red by a deferral
    /// that keeps the reservation's room while the message waits in the queue.
    #[cfg(feature = "codec-push")]
    #[test]
    fn a_reserved_push_its_thread_defers_gives_its_room_back_and_waits_for_the_flush() {
        let (producer, mut tap) = MulticastTxTap::attach(&params(false));
        let (defers, deferred) = deferring(&producer);
        let reservation = producer
            .try_reserve(final_of(1))
            .expect("a link is attached")
            .expect("the lane has room");

        assert_eq!(producer.push_reserved(reservation), Ok(PushOutcome::Pushed));

        assert_eq!(deferred.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(
            finals_read(&mut tap).is_empty(),
            "nothing is on a lane before the flush"
        );
        assert!(
            producer
                .try_reserve(final_of(2))
                .expect("a link is attached")
                .is_some(),
            "the deferred push holds no room"
        );
        defers.store(false, std::sync::atomic::Ordering::SeqCst);
        producer.flush_deferred_sends();
        assert_eq!(finals_read(&mut tap), [1], "the flush pushed it");
    }
}
