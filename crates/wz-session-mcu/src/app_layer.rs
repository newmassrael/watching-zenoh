// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2827 — the MCU session with its application layer attached.
//!
//! `wz_runtime_coop::session_drive` decodes every inbound frame and hands the
//! batch to its caller's `on_event`, and stops there. Until this module nothing
//! in the MCU stack took it further in production: the only caller counted
//! frames, and the application-layer dispatch (`ApplicationLayerObserver`, the
//! one the AP runs) was reached on the MCU only from tests. A Push therefore had
//! no subscriber to land on and a query no queryable to answer it, however the
//! firmware was written.
//!
//! `crate::app_layer::dispatch_to` is that missing step, as an `on_event` value
//! both session drivers take (`wz_runtime_coop::session_drive::run_session` and
//! `wz_runtime_coop::owned_session::spawn_owned_session`): every iteration's event goes
//! to the observer, and whatever it owes the peer — replies and their finals,
//! declare replies — is written through the SAME session's action bundle where
//! it is made, which is what the AP's `observer.dispatch(event, &actions)` does.
//!
//! The observer is shared (`Rc<RefCell<..>>`), because the firmware registers
//! its subscribers and queryables on it while the session runs, and a spawned
//! session must own its share. `!Send` is fine: the MCU session runs on a
//! local set, which is the reason the bundle is `Rc` in the first place.

// S9e -- the observer these dispatch to registers heap-boxed sinks, so everything
// that names it is the heap profile's; what a build with no allocator keeps is the
// event seam ([`SessionEvents`]) and the reply sink that discards ([`NoReplies`]),
// which an image's own dispatcher is written against.
#[cfg(all(feature = "session-slot", feature = "query-get"))]
use crate::get_mailbox::{Disposition, GetMailbox};
#[cfg(feature = "alloc")]
use core::cell::RefCell;

#[cfg(feature = "alloc")]
use core::ops::Deref;

#[cfg(any(feature = "alloc", feature = "session-slot"))]
use wz_runtime_coop::{ClockSource, CoopRuntime, CoopTime};
#[cfg(feature = "session-slot")]
use wz_session_core::driver_loop::InPlaceRecord;
#[cfg(any(feature = "alloc", feature = "session-slot"))]
use wz_session_core::driver_loop::IterationEvent;
#[cfg(any(feature = "alloc", feature = "session-slot"))]
use wz_session_core::link::BoxedLinkDriver;
#[cfg(feature = "alloc")]
use wz_session_core::observer::ApplicationLayerObserver;
#[cfg(feature = "session-slot")]
use wz_session_core::reply_sink::{ReplyRef, ReplySink};
#[cfg(feature = "alloc")]
use wz_session_core::session_actions::SessionLinkActions;
#[cfg(feature = "session-slot")]
use wz_session_core::session_slot::SlotRef;
#[cfg(feature = "session-slot")]
use wz_session_core::slot_observer::{
    AlreadyInitialised, DefaultSinks, ObserverCell, ObserverSinks, Requesters, SlotObserverOf,
};

/// The `on_event` that dispatches each iteration to `observer` and drains its
/// staged output through `actions`, the session's own send path.
///
/// Pass the same `actions` the session is driven with: a reply drained
/// through a different bundle would go out on a different session.
///
/// `actions` is the session handle of the profile: an `Rc` of the bundle, or under
/// `session-slot` a counted reference to the slot that holds it. It is taken as
/// anything that derefs to the bundle, which is what lets the clock type `C` be
/// read off the handle at the call site (a handle named through the runtime's
/// associated type would leave `C` to be spelled out).
///
/// `observer` is anything that derefs to the shared observer cell (an
/// `Rc<RefCell<ApplicationLayerObserver>>`, the form every caller has), and is named
/// by what it derefs to and not by `Rc`, so that this crate links no `alloc` of its
/// own under `session-slot`. That observer holds a session's peer-written tables
/// beside the application's, in the growable form; the slot profile's own form is
/// `dispatch_slot` over a process-wide `SlotObserver` and the session's tables in its
/// slot.
#[cfg(feature = "alloc")]
pub fn dispatch_to<C, D, H, O>(
    observer: O,
    actions: H,
) -> impl FnMut(IterationEvent<'_, '_>) + 'static
where
    C: ClockSource + 'static,
    D: BoxedLinkDriver + ?Sized + 'static,
    H: Deref<Target = SessionLinkActions<CoopRuntime<C, D>, CoopTime<C>>> + 'static,
    O: Deref<Target = RefCell<ApplicationLayerObserver>> + 'static,
{
    move |event| {
        let mut observer = observer.borrow_mut();
        // The observer may serve another session too: this one states its own answer to a query
        // it cannot resolve before its event is dispatched, as the slot profile's dispatch does.
        observer.set_unanswerable_final(actions.params.policy.query_unanswerable_final());
        observer.dispatch(event, &*actions);
    }
}

/// A reply sink for a session that asks nothing: a pending query of its own never
/// exists, so nothing is ever delivered to it. The closed, allocation-free type a
/// node that only ANSWERS (the admin node) gives `Requesters`, where the heap profile
/// would box a closure per query.
#[cfg(feature = "session-slot")]
#[derive(Debug, Default, Clone, Copy)]
pub struct NoReplies;

#[cfg(feature = "session-slot")]
impl ReplySink for NoReplies {
    fn on_reply(&mut self, _reply: &ReplyRef<'_>) {}

    fn on_final(&mut self, _rid: wz_session_core::wire_id::RequestId) {}
}

/// What the application registered on the slot profile, in a place the sessions'
/// `on_event`s all reach: the process-wide `SlotObserver`, installed once at
/// startup into a `static`.
///
/// `SlotObserver::new` is not `const` (its registries are built, not zeroed), so the
/// `static` is an empty cell and the image builds the observer IN it and registers on
/// it, once, before the first session runs:
///
/// ```ignore
/// static APP: SlotApp = SlotApp::new();
/// let (observer, registered) = APP
///     .install_with(|observer| observer.register_subscriber(..))
///     .ok()
///     .expect("installed once");
/// ```
///
/// In place, and not by value: the observer is about 16 KB, and an install that takes it
/// as an argument holds it again in every call that hands it on (four copies, 69 KB of
/// the Zephyr node's main frame, on a 32 KB stack).
///
/// Like every table of the profile it is `Sync` by the profile's rule: one
/// cooperative task on one core drives every session and so reaches the observer, and
/// never two at once.
#[cfg(feature = "session-slot")]
pub struct SlotApp<K: ObserverSinks = DefaultSinks> {
    observer: ObserverCell<K>,
}

// SAFETY: the profile's rule, stated on the type. The observer is reached by the one
// cooperative task that drives the node's sessions and, at startup, by the image
// before any session runs, never from an interrupt and never by two at once.
#[cfg(feature = "session-slot")]
unsafe impl<K: ObserverSinks> Sync for SlotApp<K> {}

#[cfg(feature = "session-slot")]
impl<K: ObserverSinks> SlotApp<K> {
    /// An application with no observer yet, for a `static`.
    pub const fn new() -> Self {
        Self {
            observer: ObserverCell::new(),
        }
    }

    /// Build the observer in the application, once, and hand it to `register`, which
    /// registers the image's sinks on it. Returns the cell the sessions dispatch to and
    /// what `register` returned. A second install leaves the observer as it was.
    ///
    /// # Errors
    ///
    /// [`AlreadyInitialised`] if an observer was installed before.
    pub fn install_with<R>(
        &'static self,
        register: impl FnOnce(&mut SlotObserverOf<K>) -> R,
    ) -> Result<(&'static ObserverCell<K>, R), AlreadyInitialised>
    where
        K: 'static,
    {
        let registered = self.observer.init_with(register)?;
        Ok((&self.observer, registered))
    }

    /// The installed observer's cell, if one was installed.
    pub fn get(&'static self) -> Option<&'static ObserverCell<K>>
    where
        K: 'static,
    {
        self.observer.is_initialised().then_some(&self.observer)
    }
}

#[cfg(feature = "session-slot")]
impl<K: ObserverSinks> Default for SlotApp<K> {
    fn default() -> Self {
        Self::new()
    }
}

/// What a session on the slot profile reports its iterations to, as a NAMEABLE type:
/// a closure cannot be named in an associated type, and a node that makes sessions
/// two ways (it dials and it accepts) names the application layer of both once.
/// `SlotDispatch` is the shell's own; an image with another application layer
/// implements the trait for its own type.
#[cfg(feature = "session-slot")]
pub trait SessionEvents {
    /// One iteration of the session's drive loop.
    fn on_event(&mut self, event: IterationEvent<'_, '_>);

    /// One record of an inbound frame, lent for the call: what the receive hands over while the
    /// frame still lies on the stack under it.
    ///
    /// A layer answers a record beside it, in place, and does nothing else here. What it sends
    /// of its own (a query it was asked to make, a put that came due) it sends in
    /// [`Self::on_event`], on the turn's own events, so that the frame of the receive and the
    /// frame of that send are never on the stack together. Defaults to [`Self::on_event`] with
    /// the event that carries the record, which is right for a layer that sends nothing of its
    /// own.
    fn on_record(&mut self, record: InPlaceRecord<'_, '_>) {
        self.on_event(IterationEvent::InPlace(record));
    }

    /// Whether the session leaves a peer's query unread, its link having no room to answer it, as
    /// [`EventSink::leaves_request`](wz_session_core::driver_loop::EventSink::leaves_request) is
    /// asked. A layer around a [`SlotDispatch`] asks that one. Defaults to no, which is right for a
    /// layer that answers no query: one that does and leaves none loses the answers its link has no
    /// room for, each told to its queryable
    /// ([`ReplyError::NoRoom`](wz_session_core::query_sink::ReplyError::NoRoom)).
    fn leaves_request(&mut self, wire: usize) -> bool {
        let _ = wire;
        false
    }
}

/// The application layer of one session on the slot profile: each iteration's event
/// goes to the process-wide `observer`, against THIS session's peer-written tables (in
/// its slot, reached through `handle`) and its own `requesters`, and what the observer
/// staged is drained through the session's own send path. The slot twin of
/// `dispatch_to`, with the same rule: build it over the handle the session is driven
/// with.
///
/// It owns the handle (a counted reference to the slot, so the slot lives as long as
/// the task that holds it) and the session's requesters; its size is what the
/// runtime's task cell has to hold beside the pump's handle.
#[cfg(feature = "session-slot")]
pub struct SlotDispatch<
    C,
    R,
    G,
    K = DefaultSinks,
    D: BoxedLinkDriver + ?Sized + 'static = dyn BoxedLinkDriver,
> where
    C: ClockSource + 'static,
    R: ReplySink,
    G: ReplySink,
    K: ObserverSinks + 'static,
{
    observer: &'static ObserverCell<K>,
    handle: SlotRef<CoopRuntime<C, D>, CoopTime<C>>,
    requesters: Requesters<R, G>,
}

#[cfg(feature = "session-slot")]
impl<C, R, G, K, D> SlotDispatch<C, R, G, K, D>
where
    C: ClockSource + 'static,
    R: ReplySink,
    G: ReplySink,
    K: ObserverSinks + 'static,
    D: BoxedLinkDriver + ?Sized + 'static,
{
    /// The application layer of the session `handle` names, over `observer`.
    ///
    /// `requesters` are held to the limits the session was opened with (the `limits` of its
    /// parameters), whatever quota they were made with: the session's creator resolved them, so a
    /// layer that makes its requesters states no limit of its own.
    pub fn new(
        observer: &'static ObserverCell<K>,
        handle: SlotRef<CoopRuntime<C, D>, CoopTime<C>>,
        mut requesters: Requesters<R, G>,
    ) -> Self {
        requesters.limit_to(&handle.params.limits);
        Self {
            observer,
            handle,
            requesters,
        }
    }

    /// The session's own pending tables, held to its limits: where a layer registers a request
    /// this dispatch has no verb for (a liveliness get).
    pub fn requesters_mut(&mut self) -> &mut Requesters<R, G> {
        &mut self.requesters
    }

    /// Ask the drive loop to raise [`IterationEvent::AppWake`] at the top of its next step.
    ///
    /// For a layer that has something to send and was called on a record the receive lent: it
    /// leaves the work to the turn's own event, before the next datagram is read and with no
    /// frame lent. Replaces the layer's stated deadline, which the layer states again on that
    /// event.
    pub fn wake_now(&self) {
        self.handle.set_app_wake_deadline_ms(Some(0));
    }
}

#[cfg(feature = "session-slot")]
impl<C, R, G, K, D> SessionEvents for SlotDispatch<C, R, G, K, D>
where
    C: ClockSource + 'static,
    R: ReplySink,
    G: ReplySink,
    // The node's rows deliver themselves: the dispatch hands them no context.
    K: ObserverSinks<Delivery = ()> + 'static,
    K::Subscriber: wz_session_core::sink::SampleSink,
    D: BoxedLinkDriver + ?Sized + 'static,
{
    fn on_event(&mut self, event: IterationEvent<'_, '_>) {
        {
            let mut peers = self.handle.peers().borrow_mut();
            // The queries of this session's link are asked by whom its key proved, or by nobody
            // shown (decision D12), and are answered by this session's policy: both are this
            // face's, read where the link may have just been established.
            peers.queries.set_requester(self.handle.verified_peer_zid());
            peers
                .queries
                .set_unanswerable_final(self.handle.params.policy.query_unanswerable_final());
            // The cell lends nothing only before its install or to a dispatch from inside a
            // dispatch; the one task never makes either, and the event then has no observer.
            if let Some(mut observer) = self.observer.try_borrow_mut() {
                observer.dispatch(
                    &mut (),
                    &mut peers,
                    &mut self.requesters,
                    event,
                    &*self.handle,
                );
            }
        }
        // A query whose deadline has passed ends with a timeout reply and its final, here, because
        // this is the one place that runs on every iteration of the session and holds the pending
        // table: nothing else on this profile sweeps it.
        #[cfg(feature = "query-get")]
        {
            let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&self.handle.clock);
            self.requesters.replies.sweep_timed_out(now_ms);
            self.publish_wake_deadline();
        }
    }

    fn leaves_request(&mut self, wire: usize) -> bool {
        let handle = &*self.handle;
        let mut peers = handle.peers().borrow_mut();
        peers
            .queries
            .leaves_request(wire, || handle.takes_answer_now())
    }
}

/// What a `get` asks of a session on the slot profile, every field borrowed from the caller. The
/// owner of a pending table and a sink has no other way to say it: the table is the session's own,
/// beside its slot, and the sink is the application's closed type `R`.
#[cfg(feature = "query-get")]
#[derive(Debug, Clone, Copy)]
pub struct GetRequest<'a> {
    /// The queried keyexpr, written as a literal. Replies whose key does not intersect it are not
    /// delivered, as both upstreams keep.
    pub keyexpr: &'a str,
    /// The selector parameters; empty states none.
    pub parameters: &'a [u8],
    /// The consolidation the peer is asked for, or none for its default. The sink sees every reply
    /// that is delivered: nothing consolidates locally on this profile.
    pub consolidation: Option<wz_session_core::query_mode::ConsolidationMode>,
    /// The target of the query, or none for the default.
    pub target: Option<wz_session_core::query_mode::QueryTarget>,
    /// How long the query may stay pending, in milliseconds; zero is
    /// [`DEFAULT_GET_TIMEOUT_MS`]. A pending entry that never expired would hold one of the
    /// table's few rows for ever, so there is no unbounded query here. A nonzero value is also
    /// sent to the peer as the request's timeout.
    pub timeout_ms: u32,
    /// The QoS of the request: [`GetRequest::request_qos`] for a get whose caller states none.
    /// The wire's default, which drops, is not written.
    pub qos: wz_session_core::sample::QosLevel,
}

#[cfg(feature = "query-get")]
impl GetRequest<'_> {
    /// The QoS a get is asked at when its caller states none: the request default
    /// (`QosLevel::REQUEST`), which blocks, as zenoh-pico's `z_get_options_default` writes BLOCK. The Final that ends a get is sent at the
    /// get's QoS, so on a link with no room it is held rather than dropped and the sink is told
    /// the get ended.
    pub const fn request_qos() -> wz_session_core::sample::QosLevel {
        wz_session_core::sample::QosLevel::REQUEST
    }
}

/// How long a query with no timeout of its own stays pending: zenoh's default.
#[cfg(feature = "query-get")]
pub const DEFAULT_GET_TIMEOUT_MS: u32 = 10_000;

/// Why a `get` was not issued. Nothing was sent and nothing is pending in either case.
#[cfg(feature = "query-get")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GetError {
    /// The pending table is full, or the keyexpr is longer than the table keeps.
    Register(wz_session_core::registry_error::RegisterError),
    /// The request could not be written or sent: the session has no transport at the moment.
    Send(wz_session_core::send_wire_error::SendWireError),
    /// The keyexpr is empty: it names no key, so there is nothing to ask.
    NoKey,
}

#[cfg(all(feature = "session-slot", feature = "query-get"))]
impl<C, R, G, K, D> SlotDispatch<C, R, G, K, D>
where
    C: ClockSource + 'static,
    R: ReplySink,
    G: ReplySink,
    K: ObserverSinks + 'static,
    D: BoxedLinkDriver + ?Sized + 'static,
{
    /// Ask a query on this session and deliver what answers it to `sink`.
    ///
    /// In the order both upstreams keep: the pending entry is registered first (so no solicited
    /// reply can precede it), then the request is written into the slot the link lends, and an
    /// entry whose request failed to go out is removed again, so a refused query leaves no row
    /// behind that would later end with a final for a query nobody was told was asked. The
    /// request id is fresh, and the sink's `on_final` runs once, when the peer's final arrives or
    /// the deadline passes.
    ///
    /// Nothing here allocates: the request is encoded from `request`'s own text, and the pending
    /// row is one of the table's.
    ///
    /// # Errors
    ///
    /// [`GetError::NoKey`] for an empty keyexpr, before anything is registered or sent;
    /// [`GetError::Register`] when the table has no free row, [`GetError::Send`] when the request
    /// could not go out.
    pub fn get(
        &mut self,
        request: &GetRequest<'_>,
        sink: R,
    ) -> Result<wz_session_core::reply::ReplyHandle, GetError> {
        use wz_session_core::reply_acceptance::ReplyAcceptance;

        let key =
            wz_session_core::wire_key::WireKey::literal(request.keyexpr).ok_or(GetError::NoKey)?;
        let actions = &*self.handle;
        // An id comes round again while a query still waits under it only where the link agreed on
        // ids of eight bits, of which there are as many as this asks for.
        let replies = &self.requesters.replies;
        let rid = (0..=u8::MAX)
            .map(|_| actions.alloc_next_request_id())
            .find(|rid| !replies.awaits(*rid))
            .ok_or(GetError::Register(
                wz_session_core::registry_error::RegisterError::TableFull,
            ))?;
        let timeout_ms = match request.timeout_ms {
            0 => DEFAULT_GET_TIMEOUT_MS,
            asked => asked,
        };
        let now_ms = wz_runtime_core::TimeSource::now_monotonic_ms(&actions.clock);
        let handle = self
            .requesters
            .replies
            .register_sink(
                rid,
                // One final: the peer's. A query answered from this node's own queryables
                // would be a second, and a session on this profile does not loop a get back.
                1,
                // A clock this far along has no later instant: the get then waits on its final.
                Some(now_ms.saturating_add(u64::from(timeout_ms))),
                ReplyAcceptance::Matching(request.keyexpr),
                sink,
            )
            .map_err(GetError::Register)?;
        // The deadline is the loop's to wake for from now on, before the request is even sent: a
        // loop that went to sleep between this call and the next event would otherwise sleep past it.
        self.publish_wake_deadline();
        let actions = &*self.handle;
        let sent = actions.send_get_parts(wz_session_core::query_parts::GetParts {
            rid,
            key,
            query: &wz_session_core::query_parts::QueryParts {
                parameters: request.parameters,
                consolidation: request.consolidation,
                target: request.target,
                timeout_ms: request.timeout_ms,
                qos: request.qos,
                ..wz_session_core::query_parts::QueryParts::PLAIN
            },
        });
        if let Err(why) = sent {
            self.requesters.replies.unregister(rid);
            self.publish_wake_deadline();
            return Err(GetError::Send(why));
        }
        Ok(handle)
    }

    /// State the earliest pending deadline to the drive loop, which budgets its wait by it
    /// together with the transport's own. Called wherever the pending table changes.
    fn publish_wake_deadline(&self) {
        self.handle
            .set_app_wake_deadline_ms(self.requesters.replies.next_deadline_ms());
    }

    /// Ask what the application left in `mailbox`, on this session, as this layer's own event.
    ///
    /// A query this session cannot take now (no free pending row, no transport) stays for the next
    /// event, and one that can never be asked (a key the wire cannot carry) is freed and counted
    /// by the mailbox. The sink is offered as a copy so that a refused offer leaves the row whole.
    pub fn drain_mailbox<const N: usize>(&mut self, mailbox: &GetMailbox<R, N>)
    where
        R: Clone,
    {
        use wz_session_core::registry_error::RegisterError;
        use wz_session_core::send_wire_error::SendWireError;

        if mailbox.waiting() == 0 {
            return;
        }
        mailbox.drain(|request, sink| match self.get(request, sink) {
            Ok(_) => Disposition::Asked,
            // No free pending row now, the session is between transports, or its link took
            // nothing within the deadline: each passes.
            Err(GetError::Register(RegisterError::TableFull))
            | Err(GetError::Send(SendWireError::TransportUnavailable | SendWireError::Expired)) => {
                Disposition::Retry
            }
            Err(_) => Disposition::Reject,
        });
    }

    /// Whether the session has completed its handshake and not yet lost its transport: a `get`
    /// before that is refused as [`GetError::Send`].
    pub fn is_established(&self) -> bool {
        self.handle.is_established()
    }

    /// How many queries are waiting for their final.
    pub fn pending_gets(&self) -> usize {
        self.requesters.replies.len()
    }

    /// The earliest deadline among the pending queries, in the session clock's milliseconds. A
    /// link that sleeps while the session is idle must wake no later than this, or a query ends
    /// late by as much as the sleep.
    pub fn next_get_deadline_ms(&self) -> Option<u64> {
        self.requesters.replies.next_deadline_ms()
    }
}

/// [`SlotDispatch`] as the `on_event` closure a session driver takes.
#[cfg(feature = "session-slot")]
pub fn dispatch_slot<C, R, G, K, D>(
    observer: &'static ObserverCell<K>,
    handle: SlotRef<CoopRuntime<C, D>, CoopTime<C>>,
    requesters: Requesters<R, G>,
) -> impl FnMut(IterationEvent<'_, '_>) + 'static
where
    C: ClockSource + 'static,
    R: ReplySink + 'static,
    G: ReplySink + 'static,
    K: ObserverSinks<Delivery = ()> + 'static,
    K::Subscriber: wz_session_core::sink::SampleSink,
    D: BoxedLinkDriver + ?Sized + 'static,
{
    let mut dispatch = SlotDispatch::new(observer, handle, requesters);
    move |event| dispatch.on_event(event)
}

#[cfg(all(
    test,
    feature = "query-queryable",
    feature = "codec-response",
    feature = "pubsub-put",
    feature = "held-sessions",
    not(feature = "session-slot")
))]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use alloc::rc::Rc;
    use alloc::vec;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use core::net::SocketAddr;
    use wz_codecs::lent::{
        Push, PushVariant, Query, Request, RequestVariant, Wireexpr, WireexprNonlocal,
        WireexprVariant,
    };
    use wz_runtime_coop::ip_link::{owned_link, OwnedLink};
    use wz_runtime_coop::link_cells::{CellRc, OneTask};
    use wz_runtime_coop::owned_session::{owned_actions, OwnedLinkParts};
    use wz_runtime_coop::session_drive::SessionDatagramLink;
    use wz_runtime_coop::session_runtime::SessionHandle;
    use wz_runtime_coop::sync::Shared;
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core::session_init_params::SessionInitParams;
    use wz_session_core::signing_key::SigningKey;
    use wz_session_core::WhatAmI;

    use crate::memory::{MemoryEnd, MemoryNetwork};

    #[derive(Clone, Default)]
    struct FrozenClock;
    impl ClockSource for FrozenClock {
        fn now_us(&self) -> u64 {
            0
        }
    }

    fn params() -> SessionInitParams {
        SessionInitParams {
            whatami: WhatAmI::Peer,
            zid: [0x01, 0x02, 0x03, 0x04].into(),
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 2,
            batch_size: 1024,
            lease_ms: 10_000,
            keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
            initial_sn: 0,
            cookie: wz_session_core::session_init_params::cookie_bytes([0u8; 16]),
            tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
            policy: wz_session_core::policy::SessionPolicy::defaults(),
            limits: wz_session_core::limits::SessionLimits::BUILD,
            cookie_signing_key: SigningKey::new(vec![7u8; 32])
                .expect(">=32-byte key")
                .into(),
            region: None,
        }
    }

    /// The session's own handle on its actions and the parts that keep them ([`owned`]).
    type Owned = (
        SessionHandle<FrozenClock, MemoryEnd>,
        OwnedLinkParts<FrozenClock, MemoryEnd, Shared, OwnedLink<MemoryEnd, OneTask>>,
    );

    /// The actions of a session over `end`, a link bound just now, which the session owns: the
    /// session's own handle on the actions, as its pump and its event sink hold it, and the parts
    /// that keep the link and the actions, which the test holds while it sends.
    fn owned(
        end: CellRc<MemoryEnd>,
        params: SessionInitParams,
        clock: CoopTime<FrozenClock>,
    ) -> Owned {
        let Ok(opened) = owned_link(end) else {
            panic!("a link bound just now has one handle");
        };
        let (_key, parts) =
            owned_actions::<FrozenClock, MemoryEnd, Shared, _>(opened, params, clock)
                .expect("the heap has room");
        (parts.actions().clone(), parts)
    }

    fn wire(suffix: &str) -> Wireexpr<'_> {
        Wireexpr {
            body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                id: 0,
                suffix_len: Some(suffix.len() as u64).into(),
                suffix: Some(wz_codecs::Text::try_from(suffix).unwrap()).into(),
            }),
        }
    }

    /// The whole seam on a link between two ends: a Push reaches the subscriber
    /// the firmware registered, and a query's reply leaves on the session's own
    /// link. The CONTROL is the same event with no registration: nothing
    /// fires, and the reply's payload is not on the wire. Something IS sent
    /// then — an unanswered query is still terminated with a ResponseFinal,
    /// which is zenoh's behaviour — so the witness is the reply's own bytes,
    /// not the number of datagrams.
    #[test]
    fn a_push_reaches_its_subscriber_and_a_reply_leaves_on_the_session() {
        let net = MemoryNetwork::new();
        let node_at = SocketAddr::from(([10, 0, 0, 1], 7471));
        let peer_at = SocketAddr::from(([10, 0, 0, 2], 7472));
        let driver = net.bind(node_at, Some(peer_at)).expect("bind node end");
        let peer = net.bind(peer_at, Some(node_at)).expect("bind peer end");

        let runtime = CoopRuntime::try_new(FrozenClock).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        // The session owns the node's end; the parts keep it for the length of the test.
        let (actions, _link) = owned(driver, params(), clock);
        // The reply leaves as a data send, which a session lets through only once established.
        actions.enter_established();

        let observer = Rc::new(RefCell::new(ApplicationLayerObserver::new()));
        let mut on_event = dispatch_to(observer.clone(), actions.clone());
        static PUSHES: AtomicUsize = AtomicUsize::new(0);

        let push = || {
            let mut push = Push {
                keyexpr: wire("home/temp"),
                ..Push::default()
            };
            if let PushVariant::CodecZenohMsgPut(ref mut put) = push.body {
                put.payload_len = Some(4).into();
                put.extensions_has_0x12 = wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                    extensions: None,
                    payload: wz_codecs::Bytes::try_from(b"21.0" as &[u8]).unwrap(),
                };
            }
            NetworkMessage::Push(Box::new(
                push.try_into_owned_in::<wz_session_core::wire::WireStorage>()
                    .unwrap(),
            ))
        };
        let query = || {
            let request = Request {
                rid: 42,
                keyexpr: wire("svc/a"),
                body: RequestVariant::CodecZenohQuery(Query::default()),
                ..Request::default()
            };
            NetworkMessage::Request(Box::new(
                request
                    .try_into_owned_in::<wz_session_core::wire::WireStorage>()
                    .unwrap(),
            ))
        };
        // Whether any datagram the peer received carries the reply payload.
        let peer_saw_pong = || {
            let mut seen = false;
            while peer.recv_with(&mut |bytes| {
                seen |= bytes.windows(4).any(|w| w == b"pong");
            }) {}
            seen
        };

        // CONTROL: nothing registered, so nothing fires and no reply leaves.
        crate::lend_frame(&[push(), query()], |event| {
            on_event(event);
        });
        std::assert!(!peer_saw_pong(), "no queryable, no reply payload");
        std::assert_eq!(PUSHES.load(Ordering::SeqCst), 0);

        // Through the fallible `*_sink` registrations, the ones that exist on
        // both bounded backings: this crate is also built with
        // `bounded-heapless`, which compiles out the infallible wrappers.
        observer
            .borrow_mut()
            .register_subscriber(
                "home/temp",
                wz_session_core::locality::Locality::Any,
                wz_session_core::sink::BoxedSink::new(|_| {
                    PUSHES.fetch_add(1, Ordering::SeqCst);
                }),
            )
            .expect("a fresh observer takes the subscriber");
        observer.borrow_mut().with_app(|app| {
            app.queryables
                .register_sink(
                    "svc/a",
                    wz_session_core::locality::Locality::Any,
                    false,
                    wz_session_core::query_sink::BoxedQuerySink::new(|_query, responder| {
                        let _ =
                            responder.send(wz_session_core::query_sink::AnswerParts::put(b"pong"));
                    }),
                )
                .expect("a fresh observer takes the queryable")
        });

        crate::lend_frame(&[push(), query()], |event| {
            on_event(event);
        });
        std::assert_eq!(
            PUSHES.load(Ordering::SeqCst),
            1,
            "the Push reached its subscriber"
        );
        std::assert!(peer_saw_pong(), "the reply left on the session's link");
    }

    /// The session states its own `query-unanswerable-final` to the observer before its event is
    /// dispatched: a value another session left on the observer is not the one this session's
    /// queries are answered by. Every value the build's domain holds is tried; one it leaves out
    /// is held by no session of the build.
    #[test]
    fn the_dispatch_states_its_sessions_unanswerable_final_to_the_observer() {
        use wz_session_core::policy::{QueryUnanswerableFinal, SessionPolicy};

        for value in [
            QueryUnanswerableFinal::None,
            QueryUnanswerableFinal::EmptyFinal,
        ] {
            let mut policy = SessionPolicy::defaults();
            if policy.select_query_unanswerable_final(value).is_err() {
                continue;
            }
            let net = MemoryNetwork::new();
            let node_at = SocketAddr::from(([10, 0, 0, 1], 7473));
            let peer_at = SocketAddr::from(([10, 0, 0, 2], 7474));
            let driver = net.bind(node_at, Some(peer_at)).expect("bind node end");
            let runtime = CoopRuntime::try_new(FrozenClock).expect("the heap has room");
            let (actions, _link) = owned(
                driver,
                SessionInitParams { policy, ..params() },
                CoopTime::new(&runtime),
            );

            let observer = Rc::new(RefCell::new(ApplicationLayerObserver::new()));
            let other = match value {
                QueryUnanswerableFinal::None => QueryUnanswerableFinal::EmptyFinal,
                QueryUnanswerableFinal::EmptyFinal => QueryUnanswerableFinal::None,
            };
            observer.borrow_mut().set_unanswerable_final(other);
            let mut on_event = dispatch_to(observer.clone(), actions);
            crate::lend_frame(&[], |event| {
                on_event(event);
            });
            std::assert_eq!(
                observer
                    .borrow()
                    .face_ref()
                    .queries
                    .answers_unresolved_queries(),
                value == QueryUnanswerableFinal::EmptyFinal,
                "{}",
                value.id()
            );
        }
    }
}
