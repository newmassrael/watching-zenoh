// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The receive half of a unicast session's transport, as one value the session core owns: the
//! reassembly Router its fragments are staged in, and, for a receive in place (`rx-in-place`),
//! the one-record buffer each record is decoded into and where the dispatch of a datagram its link
//! keeps stopped. The count of the paths its units took (`rx-path-counts`) is an instrument of the
//! tests and of a profiling build: it is a store on the path of every datagram.
//!
//! A driver holds a [`UnicastRx`] beside the session's engine and hands it the bytes its link
//! lends and the time; it keeps no state of the receive between two datagrams. Every step of the
//! receive is written once, here, so a driver is its wait and its link and nothing of the protocol
//! (docs/c-abi-architecture.md, P2).
//!
//! The sweep is never inlined: a driver that is a task polls it from its `poll`. The dispatch of a
//! datagram is the body of the closure a driver hands its link, one body per driver with the walk
//! of the datagram in it, so nothing is handed down a chain of calls for each unit.
//!
//! [`UnicastRx`]: crate::unicast_rx::UnicastRx

use core::mem::MaybeUninit;

#[cfg(any(feature = "reassembly", feature = "rx-in-place"))]
use wz_runtime_core::TimeSource;

#[cfg(feature = "reassembly")]
use crate::chain_staging::ChainStaging;
#[cfg(all(feature = "rx-in-place", feature = "rx-path-counts"))]
use crate::drive::Refused;
#[cfg(any(feature = "reassembly", feature = "rx-in-place"))]
use crate::drive::SessionEngine;
#[cfg(feature = "rx-in-place")]
use crate::drive::{DatagramPath, DatagramReader};
#[cfg(feature = "reassembly")]
use crate::drive::{FragmentUnit, UnitRead};
use crate::driver_loop::EventSink;
#[cfg(feature = "reassembly")]
use crate::driver_loop::IterationEvent;
#[cfg(any(feature = "reassembly", feature = "rx-in-place"))]
use crate::link::SessionRuntime;
#[cfg(feature = "reassembly")]
use crate::reassembly_dispatch::ReassemblyDispatcher;
#[cfg(any(feature = "reassembly", feature = "rx-in-place"))]
use crate::session_actions::SessionLinkActions;

/// What a unicast receive stages its fragments in: a reassembly Router (`ReassemblyDispatcher`,
/// whatever arena its chains stage into), the face's own buffers in zenoh-pico's shape
/// (`FaceRejoin`), or `()` for a receive that rejoins no fragment.
pub trait RxReassembly {
    /// Whether a receive may take input now: a Router lent to the receive for the length of its
    /// session's step (`RouterLend`) answers whether it is lent, so a receive outside the step
    /// takes nothing it could not stage. The provided form, a Router of the receive's own or
    /// none, always may.
    fn ready(&self) -> bool {
        true
    }

    /// End the chains past their deadline at `now_ms`, telling `on_event` how many.
    fn sweep_chains<F: EventSink + ?Sized>(&mut self, now_ms: u64, on_event: &mut F);

    /// What the message answers that the fragments of `channel`, its reliability and its priority, now
    /// go on with: by what is staged of it, or by `first`, what the link holds of its first fragment,
    /// where none is. A receive that rejoins none reads nothing of it, as this provided form.
    #[cfg(all(feature = "reassembly", wz_hears_parts))]
    fn answer_under_way<R: SessionRuntime, T: TimeSource>(
        &mut self,
        channel: (bool, crate::qos::Priority),
        first: &[u8],
        actions: &SessionLinkActions<R, T>,
    ) -> Option<crate::network_message::Answered> {
        let _ = (channel, first, actions);
        None
    }

    /// An admissible `Fragment` of the link, staged here from where it lies, and how its unit was
    /// read.
    #[cfg(feature = "reassembly")]
    fn take_fragment<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        fragment: FragmentUnit<'_>,
        actions: &SessionLinkActions<R, T>,
        peer: &crate::peer_row::PeerCommon<R::Word>,
        engine: &mut SessionEngine<R, T>,
        on_event: &mut F,
    ) -> UnitRead;
}

/// What a message in fragments answers, by what is `staged` of it, or by `first` where nothing is.
#[cfg(all(feature = "reassembly", wz_hears_parts))]
fn answer_begun(staged: &[u8], first: &[u8]) -> Option<crate::network_message::Answered> {
    let begun = if staged.is_empty() { first } else { staged };
    crate::network_message::answered_by(begun).map(|(answered, _)| answered)
}

/// A receive that rejoins no fragment: every outcome is reported as it is, and a fragment is
/// dropped once its head passed the gates, as a session that does not reassemble drops one.
impl RxReassembly for () {
    fn sweep_chains<F: EventSink + ?Sized>(&mut self, _now_ms: u64, _on_event: &mut F) {}

    #[cfg(feature = "reassembly")]
    fn take_fragment<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        fragment: FragmentUnit<'_>,
        actions: &SessionLinkActions<R, T>,
        peer: &crate::peer_row::PeerCommon<R::Word>,
        engine: &mut SessionEngine<R, T>,
        on_event: &mut F,
    ) -> UnitRead {
        crate::drive::fragment_without_router(
            &fragment,
            crate::drive::ReadFor::new(actions, peer),
            engine,
            on_event,
        )
    }
}

#[cfg(feature = "reassembly")]
impl<const SLOTS: usize, const CAP: usize, S, P> RxReassembly
    for ReassemblyDispatcher<SLOTS, CAP, S, P>
where
    S: ChainStaging<SLOTS, CAP>,
    P: crate::reassembly_dispatch::ChainPeers,
{
    fn sweep_chains<F: EventSink + ?Sized>(&mut self, now_ms: u64, on_event: &mut F) {
        let mut forward = |event: IterationEvent<'_, '_>| on_event.event(event);
        crate::reassembly_dispatch::sweep_reporting(self, now_ms, &mut forward);
    }

    #[cfg(wz_hears_parts)]
    fn answer_under_way<R: SessionRuntime, T: TimeSource>(
        &mut self,
        channel: (bool, crate::qos::Priority),
        first: &[u8],
        actions: &SessionLinkActions<R, T>,
    ) -> Option<crate::network_message::Answered> {
        answer_begun(crate::drive::staged_for(self, channel, actions), first)
    }

    fn take_fragment<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        fragment: FragmentUnit<'_>,
        actions: &SessionLinkActions<R, T>,
        peer: &crate::peer_row::PeerCommon<R::Word>,
        engine: &mut SessionEngine<R, T>,
        on_event: &mut F,
    ) -> UnitRead {
        crate::drive::fragment_in_place(
            fragment,
            crate::drive::ReadFor::new(actions, peer),
            engine,
            self,
            on_event,
        )
    }
}

/// A receive whose fragments rejoin in its face's own buffers, one for each channel: a
/// message under way waits for its next fragment with no deadline, so there is no chain to sweep.
#[cfg(feature = "reassembly")]
impl<const SLOTS: usize, const CAP: usize, S, P> RxReassembly
    for crate::face_rejoin::FaceRejoin<SLOTS, CAP, S, P>
where
    S: ChainStaging<SLOTS, CAP>,
    P: core::borrow::BorrowMut<crate::face_rejoin::PeerRejoin<S::Chain>>,
{
    fn sweep_chains<F: EventSink + ?Sized>(&mut self, _now_ms: u64, _on_event: &mut F) {}

    #[cfg(wz_hears_parts)]
    fn answer_under_way<R: SessionRuntime, T: TimeSource>(
        &mut self,
        (reliable, priority): (bool, crate::qos::Priority),
        first: &[u8],
        _actions: &SessionLinkActions<R, T>,
    ) -> Option<crate::network_message::Answered> {
        answer_begun(self.staged(reliable, priority), first)
    }

    fn take_fragment<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        fragment: FragmentUnit<'_>,
        actions: &SessionLinkActions<R, T>,
        peer: &crate::peer_row::PeerCommon<R::Word>,
        engine: &mut SessionEngine<R, T>,
        on_event: &mut F,
    ) -> UnitRead {
        crate::drive::fragment_in_face(
            fragment,
            crate::drive::ReadFor::new(actions, peer),
            engine,
            self,
            on_event,
        )
    }
}

/// What a receive stages its fragments in where its session chooses at its open between the two:
/// the face's reassembly Router (`Router`, lent for each step through a `RouterLend`), or the
/// link's own buffers, one for each channel (`Own`, a `FaceRejoin`).
/// A build that carries both makes every receive of a session the same choice, the one its
/// session's policy states, so each delegates to the stage it holds.
#[cfg(feature = "reassembly")]
pub enum ChosenStage<R, O> {
    /// The face's Router.
    Router(R),
    /// The link's own buffers.
    Own(O),
}

// The session chooses one of the two at its open, so its link claims what the larger does.
#[cfg(feature = "reassembly")]
impl<R: crate::chain_staging::ChainClaims, O: crate::chain_staging::ChainClaims>
    crate::chain_staging::ChainClaims for ChosenStage<R, O>
{
    const AT_ONCE: Option<usize> = crate::chain_staging::larger_claims(R::AT_ONCE, O::AT_ONCE);
}

#[cfg(feature = "reassembly")]
impl<R: RxReassembly, O: RxReassembly> RxReassembly for ChosenStage<R, O> {
    fn ready(&self) -> bool {
        match self {
            Self::Router(router) => router.ready(),
            Self::Own(own) => own.ready(),
        }
    }

    fn sweep_chains<F: EventSink + ?Sized>(&mut self, now_ms: u64, on_event: &mut F) {
        match self {
            Self::Router(router) => router.sweep_chains(now_ms, on_event),
            Self::Own(own) => own.sweep_chains(now_ms, on_event),
        }
    }

    #[cfg(wz_hears_parts)]
    fn answer_under_way<R2: SessionRuntime, T: TimeSource>(
        &mut self,
        channel: (bool, crate::qos::Priority),
        first: &[u8],
        actions: &SessionLinkActions<R2, T>,
    ) -> Option<crate::network_message::Answered> {
        match self {
            Self::Router(router) => router.answer_under_way(channel, first, actions),
            Self::Own(own) => own.answer_under_way(channel, first, actions),
        }
    }

    fn take_fragment<R2: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        fragment: FragmentUnit<'_>,
        actions: &SessionLinkActions<R2, T>,
        peer: &crate::peer_row::PeerCommon<R2::Word>,
        engine: &mut SessionEngine<R2, T>,
        on_event: &mut F,
    ) -> UnitRead {
        match self {
            Self::Router(router) => router.take_fragment(fragment, actions, peer, engine, on_event),
            Self::Own(own) => own.take_fragment(fragment, actions, peer, engine, on_event),
        }
    }
}

/// A session's one reassembly Router, lent to its links' receives for the length of a step: the
/// session owns the Router by value and keeps one table of chain slots, not one for each link, as
/// its chains' buffers are one table already; the step that runs the links' tasks lends it
/// ([`Self::lend_for`]), so no receive holds it past a step and none holds it beside another. A
/// chain is keyed by its peer (`Fragment::peer_key`, the peer's zid on a unicast link) as well
/// as its channel, so the links' chains never meet, and the per-peer quota keeps one peer from
/// taking the others' slots; what a link sets on the Router before an ingest (its negotiated
/// fragment markers, the session's message bound) is set in the same call, so a chain is read
/// under its own link's rules.
///
/// A receive's task cannot be handed a borrow (an executor polls it with nothing but its
/// context), so the lend is a place the task looks in: each fragment takes the Router out for its
/// own length and puts it back. A receive asks [`RxReassembly::ready`] before it takes input, which
/// is `false` outside a step and while another receive stages a fragment, so it never takes a unit
/// it could not stage; a call made anyway does nothing with the Router.
///
/// The handle on the place is `H`, as a [`StepLend`](crate::step_lend::StepLend)'s is: a counted
/// one by default.
#[cfg(feature = "alloc")]
pub struct RouterLend<D, H = alloc::rc::Rc<crate::step_lend::LendCell<D>>>(
    crate::step_lend::StepLend<D, H>,
);

#[cfg(feature = "alloc")]
impl<D> RouterLend<D> {
    /// A place nothing is lent in yet, on a counted cell of its own.
    pub fn new() -> Self {
        Self(crate::step_lend::StepLend::new())
    }
}

#[cfg(feature = "alloc")]
impl<D, H: core::ops::Deref<Target = crate::step_lend::LendCell<D>>> RouterLend<D, H> {
    /// The place `place` names, whatever it holds now.
    pub fn over(place: H) -> Self {
        Self(crate::step_lend::StepLend::over(place))
    }

    /// Lend `router` to every receive that holds this place for the length of `f`, and take it
    /// back when `f` returns or unwinds. The owner holds `router` borrowed for as long, so it
    /// neither reads nor moves it meanwhile.
    pub fn lend_for<T>(&self, router: &mut D, f: impl FnOnce() -> T) -> T {
        self.0.lend_for(router, f)
    }

    /// [`Self::lend_for`] where one owner lends the place one step at a time
    /// ([`StepLend::lend_alone_for`](crate::step_lend::StepLend::lend_alone_for)).
    pub fn lend_alone_for<T>(&self, router: &mut D, f: impl FnOnce() -> T) -> T {
        self.0.lend_alone_for(router, f)
    }

    /// Whether the Router is lent here now, and not taken out by a call.
    pub fn is_lent(&self) -> bool {
        self.0.is_lent()
    }

    /// Run `f` on the Router while it is lent here, taking it out for the length of `f`; `None`,
    /// with `f` not run, while it is not.
    pub fn with<T>(&self, f: impl FnOnce(&mut D) -> T) -> Option<T> {
        self.0.with(f)
    }
}

#[cfg(feature = "alloc")]
impl<D> Default for RouterLend<D> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "alloc")]
impl<D, H: Clone> Clone for RouterLend<D, H> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

// A lend claims nothing of its own: the Router it lends does.
#[cfg(all(feature = "alloc", feature = "reassembly"))]
impl<D: crate::chain_staging::ChainClaims, H> crate::chain_staging::ChainClaims
    for RouterLend<D, H>
{
    const AT_ONCE: Option<usize> = D::AT_ONCE;
}

#[cfg(feature = "alloc")]
impl<D, H> RxReassembly for RouterLend<D, H>
where
    D: RxReassembly,
    H: core::ops::Deref<Target = crate::step_lend::LendCell<D>>,
{
    fn ready(&self) -> bool {
        self.is_lent()
    }

    // The session sweeps the Router it owns once a step, with nothing lent.
    fn sweep_chains<F: EventSink + ?Sized>(&mut self, _now_ms: u64, _on_event: &mut F) {}

    #[cfg(all(feature = "reassembly", wz_hears_parts))]
    fn answer_under_way<R: SessionRuntime, T: TimeSource>(
        &mut self,
        channel: (bool, crate::qos::Priority),
        first: &[u8],
        actions: &SessionLinkActions<R, T>,
    ) -> Option<crate::network_message::Answered> {
        self.with(|router| router.answer_under_way(channel, first, actions))
            .flatten()
    }

    // A fragment that finds no Router lent is not staged: a receive asks `ready` before it reads a
    // datagram, so the arm is the totality answer, and counted so that a test sees it never runs.
    #[cfg(feature = "reassembly")]
    fn take_fragment<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        fragment: FragmentUnit<'_>,
        actions: &SessionLinkActions<R, T>,
        peer: &crate::peer_row::PeerCommon<R::Word>,
        engine: &mut SessionEngine<R, T>,
        on_event: &mut F,
    ) -> UnitRead {
        let unreached = fragment.unreached();
        self.with(|router| router.take_fragment(fragment, actions, peer, engine, on_event))
            .unwrap_or(unreached)
    }
}

/// The units a receive in place dispatched, by the path they took
/// (`crate::drive::dispatch_datagram`): read in place as a `Frame`, a `Fragment` or a lean
/// batch, or not read as one, for one of the documented reasons. A unit of the second kind is not
/// lost: it is read where the link holds it as one transport message, refused whole as the
/// session's `framing.error`, or, a compressed batch, inflated first, and this is where a profile
/// sees how often that happens.
#[cfg(all(feature = "rx-in-place", feature = "rx-path-counts"))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RxPathCounts {
    /// Units that began with an admissible `Frame`, read in place.
    pub in_place: u32,
    /// Admissible `Fragment`s, staged into their reassembly slots from where the link held them
    /// (`reassembly`).
    pub fragment_in_place: u32,
    /// Lean lowlatency units (a bare network message batch), read in place.
    pub low_latency_in_place: u32,
    /// Compressed batches, inflated before their units were read (`DatagramPath::Inflated`).
    pub inflated: u32,
    /// `Fragment`s on a receive that holds no reassembly Router, passed through their gates and
    /// dropped (`DatagramPath::FragmentUnstaged`).
    pub fragment_unstaged: u32,
    /// `Fragment`s whose own extension chain a participant must refuse.
    pub fragment_ext_refused: u32,
    /// `Fragment`s whose head does not decode.
    pub fragment_head_refused: u32,
    /// Transport messages that carry no data, read by the control arm (`DatagramPath::Control`):
    /// handshake messages, KeepAlives, Closes, and every message the build reads no data from, a
    /// `Fragment` among them where it reassembles none.
    pub control: u32,
    /// `Frame`s whose own extension chain a participant must refuse.
    pub frame_ext_refused: u32,
    /// `Frame`s whose head does not decode.
    pub frame_head_refused: u32,
    /// Units not read at all, the Router the session's links share being held by another receive
    /// (`DatagramPath::RouterHeld`), which a session's one task never makes.
    pub router_held: u32,
    /// Reliable `Fragment`s left unread until the session's pool has a chain buffer for them
    /// (`DatagramPath::FragmentHeld`), each counted every time it is found waiting.
    pub fragment_held: u32,
    /// Reliable `Fragment`s the pool had no buffer for on a link that keeps no datagram, whose
    /// session was closed rather than the message lost (`DatagramPath::FragmentClosed`).
    pub fragment_closed: u32,
}

#[cfg(all(feature = "rx-in-place", feature = "rx-path-counts"))]
impl RxPathCounts {
    /// Count one unit that took `path`.
    pub fn count(&mut self, path: DatagramPath) {
        let slot = match path {
            DatagramPath::InPlace => &mut self.in_place,
            DatagramPath::FragmentInPlace => &mut self.fragment_in_place,
            DatagramPath::LowLatencyInPlace => &mut self.low_latency_in_place,
            DatagramPath::Inflated => &mut self.inflated,
            DatagramPath::FragmentUnstaged => &mut self.fragment_unstaged,
            DatagramPath::Refused(Refused::FragmentExt) => &mut self.fragment_ext_refused,
            DatagramPath::Refused(Refused::FragmentHead) => &mut self.fragment_head_refused,
            DatagramPath::Control => &mut self.control,
            DatagramPath::Refused(Refused::FrameExt) => &mut self.frame_ext_refused,
            DatagramPath::Refused(Refused::FrameHead) => &mut self.frame_head_refused,
            DatagramPath::RouterHeld => &mut self.router_held,
            DatagramPath::FragmentHeld => &mut self.fragment_held,
            DatagramPath::FragmentClosed => &mut self.fragment_closed,
        };
        *slot = slot.saturating_add(1);
    }

    /// Every unit that was not read in place as a `Frame`, a `Fragment` or a lean batch, whatever
    /// the reason: inflated first, read by the control arm, dropped unstaged or refused whole. The
    /// units held or not read at all are counts of their own.
    pub fn not_in_place(&self) -> u32 {
        [
            self.inflated,
            self.fragment_unstaged,
            self.fragment_ext_refused,
            self.fragment_head_refused,
            self.control,
            self.frame_ext_refused,
            self.frame_head_refused,
        ]
        .into_iter()
        .fold(0u32, u32::saturating_add)
    }
}

/// The receive half of one unicast session's transport. See the module documentation.
///
/// Laid out as declared (`repr(C)`), the reader's place, which each step reads, last (`peer_row`, "Lines").
#[repr(C)]
pub struct UnicastRx<Router> {
    #[cfg(all(feature = "rx-in-place", feature = "rx-path-counts"))]
    paths: RxPathCounts,
    router: Router,
    /// What the receive keeps from one datagram to the next: the one record an inbound record is
    /// decoded into, made once with the receive, and where the dispatch of a datagram its link
    /// keeps stopped.
    #[cfg(feature = "rx-in-place")]
    reader: DatagramReader,
}

impl<Router> UnicastRx<Router> {
    /// A receive that stages its fragments in `router`, with nothing read yet.
    pub fn new(router: Router) -> Self {
        Self {
            router,
            #[cfg(feature = "rx-in-place")]
            reader: DatagramReader::new(),
            #[cfg(all(feature = "rx-in-place", feature = "rx-path-counts"))]
            paths: RxPathCounts::default(),
        }
    }

    /// [`Self::new`] built in `place` and lent back, its Router written in its own field by
    /// `make_router`: a Router of kilobytes (one slot machine per slot) is then never a value on
    /// a stack on the way to the place its session keeps it in.
    ///
    /// `make_router` writes the Router in the place it is handed and lends it back, which safe
    /// code does only by writing it there (`MaybeUninit::write`). One that lends back anything
    /// else has written no Router in this receive, which is answered `None`: `place` then holds
    /// no receive, and nothing in it is dropped. `place` is overwritten without dropping what it
    /// held.
    pub fn init_in(
        place: &mut MaybeUninit<Self>,
        make_router: impl FnOnce(&mut MaybeUninit<Router>) -> &mut Router,
    ) -> Option<&mut Self> {
        let at = place.as_mut_ptr();
        // SAFETY: `at` is valid for writes of a `Self` (it is `place`), and the Router's field is
        // lent as the uninitialised place `MaybeUninit<Router>` lays out as a `Router`.
        let router =
            unsafe { &mut *core::ptr::addr_of_mut!((*at).router).cast::<MaybeUninit<Router>>() };
        let field: *const Router = router.as_ptr();
        let made: *const Router = make_router(router);
        if !core::ptr::eq(made, field) {
            return None;
        }
        // SAFETY: the Router is written (the maker lent back its own field as a `Router`), each
        // other field is written once below through its own address, and then every field is.
        unsafe {
            #[cfg(feature = "rx-in-place")]
            core::ptr::addr_of_mut!((*at).reader).write(DatagramReader::new());
            #[cfg(all(feature = "rx-in-place", feature = "rx-path-counts"))]
            core::ptr::addr_of_mut!((*at).paths).write(RxPathCounts::default());
            Some(place.assume_init_mut())
        }
    }

    /// The Router this receive stages its fragments in.
    pub fn router(&self) -> &Router {
        &self.router
    }

    /// The units this receive dispatched in place so far, by the path they took.
    #[cfg(all(feature = "rx-in-place", feature = "rx-path-counts"))]
    pub fn path_counts(&self) -> RxPathCounts {
        self.paths
    }

    /// Whether the dispatch of the datagram this receive was last lent stopped before its end, so
    /// its link is to keep it and lend it again ([`DatagramReader::resumes`]).
    #[cfg(feature = "rx-in-place")]
    pub fn resumes_datagram(&self) -> bool {
        self.reader.resumes()
    }

    /// Whether that stop was at the end of the datagram, `len` bytes long, which is then not
    /// resumed ([`DatagramReader::ends`]).
    #[cfg(feature = "rx-in-place")]
    pub fn ends_datagram(&mut self, len: usize) -> bool {
        self.reader.ends(len)
    }

    /// Whether `datagram`, read on from that stop or from its start, goes on with the end of what the
    /// host asked and no more ([`DatagramReader::ends_ahead`]), in the session of `actions`.
    #[cfg(feature = "rx-in-place")]
    pub fn ends_ahead<R: SessionRuntime, T: TimeSource>(
        &self,
        datagram: &[u8],
        actions: &SessionLinkActions<R, T>,
    ) -> bool {
        #[cfg(feature = "transport-compression")]
        let compressed = actions.compresses_batches();
        #[cfg(not(feature = "transport-compression"))]
        let compressed = {
            let _ = actions;
            false
        };
        self.reader.ends_ahead(datagram, compressed)
    }

    /// Whether that stop was at a reliable fragment that waits for a chain buffer
    /// ([`DatagramReader::waits_for_buffer`]): the datagram is kept, and is input to read again
    /// once the Router's staging has a buffer to give, not at once.
    #[cfg(feature = "rx-in-place")]
    pub fn waits_for_chain_buffer(&self) -> bool {
        self.reader.waits_for_buffer()
    }
}

impl<Router: RxReassembly> UnicastRx<Router> {
    /// Whether this receive may take input now ([`RxReassembly::ready`]): a driver asks before it
    /// reads its link, so a unit its Router could not stage is left with the link and not read
    /// and thrown away.
    pub fn ready(&self) -> bool {
        self.router.ready()
    }

    /// End the fragment chains past their deadline at `now_ms`, telling `on_event` how many
    /// (`IterationEvent::ReassemblyTimeout`). A receive that rejoins no fragment has none.
    #[inline(never)]
    pub fn sweep<F: EventSink + ?Sized>(&mut self, now_ms: u64, on_event: &mut F) {
        self.router.sweep_chains(now_ms, on_event);
    }

    /// Tell `on_event` what the unit answers that the link holds `part` of, the batch's own bytes as
    /// far as they came ([`IterationEvent::AnswerComes`](crate::driver_loop::IterationEvent)). Nothing
    /// of the part is dispatched: the unit is, whole.
    #[cfg(wz_hears_parts)]
    #[cold]
    #[inline(never)]
    pub fn hear_part<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        part: &[u8],
        actions: &SessionLinkActions<R, T>,
        on_event: &mut F,
    ) {
        if let Some(answered) =
            crate::drive::part_answers(part, actions, &mut self.router, &mut *on_event)
        {
            on_event.event(crate::driver_loop::IterationEvent::AnswerComes(answered));
        }
    }

    /// One datagram dispatched where the link holds it, record by record, its fragments staged
    /// into this receive's Router (`crate::drive::dispatch_datagram_in`), and the path it took
    /// counted where the build counts it (`rx-path-counts`). `on_event` runs inside the link's
    /// lend. A receive that may take no input ([`Self::ready`]) reads nothing of it.
    #[cfg(feature = "rx-in-place")]
    #[inline]
    pub fn dispatch_datagram<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        datagram: crate::drive::LentDatagram<'_>,
        actions: &SessionLinkActions<R, T>,
        peer: &crate::peer_row::PeerCommon<R::Word>,
        engine: &mut SessionEngine<R, T>,
        now_ms: u64,
        on_event: &mut F,
    ) -> DatagramPath {
        let path = if self.router.ready() {
            crate::drive::dispatch_datagram_in(
                datagram,
                crate::drive::ReadFor::new(actions, peer),
                engine,
                &mut self.reader,
                &mut self.router,
                now_ms,
                on_event,
            )
        } else {
            DatagramPath::RouterHeld
        };
        #[cfg(feature = "rx-path-counts")]
        self.paths.count(path);
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver_loop::IterationEvent;

    /// A lent Router is reached inside the lend alone, by one call at a time: outside it no call
    /// reaches it; inside it a call takes it out for its own length, so a call made meanwhile
    /// (from inside the first) finds nothing and runs nothing; and once the lend ends the owner
    /// holds it again, with what the call did to it.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_lent_router_is_reached_inside_the_lend_alone_and_by_one_call_at_a_time() {
        let lend = RouterLend::<u32>::new();
        let link = lend.clone();
        assert!(!lend.is_lent());
        assert_eq!(
            link.with(|router| *router),
            None,
            "no Router outside a lend"
        );
        let mut router = 7u32;
        let seen = lend.lend_for(&mut router, || {
            assert!(link.is_lent(), "every handle sees the lend");
            link.with(|outer| {
                *outer += 1;
                assert!(!lend.is_lent(), "taken out for the call");
                assert_eq!(
                    lend.with(|inner| *inner),
                    None,
                    "a second call cannot reach it"
                );
                *outer
            })
        });
        assert_eq!(seen, Some(8));
        assert!(!lend.is_lent(), "back with its owner once the lend ends");
        assert_eq!(router, 8, "with what the call did to it");
    }

    /// A receive over a lend takes input only while its Router is lent: outside its session's
    /// step it answers that it is not ready, so its driver reads nothing from the link. A receive
    /// over a Router of its own is always ready.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_receive_over_a_lend_takes_input_only_inside_the_lend() {
        let lend = RouterLend::<()>::new();
        let rx = UnicastRx::new(lend.clone());
        assert!(!rx.ready(), "outside a step the receive takes no input");
        let mut router = ();
        lend.lend_for(&mut router, || {
            assert!(rx.ready(), "inside the lend it does")
        });
        assert!(!rx.ready(), "and not after it");
        assert!(
            UnicastRx::new(()).ready(),
            "a Router of its own is always there"
        );
    }

    /// A stage its session chose at its open answers as the stage it holds: a Router lent for each
    /// step takes input only inside the lend, the link's own buffers always do. CONTROL: the
    /// Router answers it takes input once lent. Turned red by a `ChosenStage` that answers either
    /// arm with the trait's provided `ready`.
    #[cfg(all(feature = "alloc", feature = "reassembly"))]
    #[test]
    fn a_chosen_stage_takes_input_as_the_stage_it_holds() {
        let lend = RouterLend::<()>::new();
        let router: ChosenStage<RouterLend<()>, ()> = ChosenStage::Router(lend.clone());
        assert!(!router.ready(), "a Router not lent takes no input");
        let mut held = ();
        lend.lend_for(&mut held, || {
            assert!(router.ready(), "CONTROL: lent, it does")
        });
        let own: ChosenStage<RouterLend<()>, ()> = ChosenStage::Own(());
        assert!(own.ready(), "the link's own buffers always take input");
    }

    /// A stage its session chose at its open ends the chains of the stage it holds, and of no
    /// other. Turned red by a `ChosenStage` whose sweep reaches the other arm or neither.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_chosen_stage_sweeps_the_stage_it_holds() {
        /// A stage that counts the sweeps it is asked for.
        #[derive(Default)]
        struct Swept(usize);

        impl RxReassembly for Swept {
            fn sweep_chains<F: EventSink + ?Sized>(&mut self, _now_ms: u64, _on_event: &mut F) {
                self.0 += 1;
            }

            fn take_fragment<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
                &mut self,
                fragment: FragmentUnit<'_>,
                actions: &SessionLinkActions<R, T>,
                peer: &crate::peer_row::PeerCommon<R::Word>,
                engine: &mut SessionEngine<R, T>,
                on_event: &mut F,
            ) -> UnitRead {
                ().take_fragment(fragment, actions, peer, engine, on_event)
            }
        }

        let mut sink = |_event: IterationEvent<'_, '_>| {};
        let mut router: ChosenStage<Swept, Swept> = ChosenStage::Router(Swept::default());
        router.sweep_chains(u64::MAX, &mut sink);
        let mut own: ChosenStage<Swept, Swept> = ChosenStage::Own(Swept::default());
        own.sweep_chains(u64::MAX, &mut sink);
        own.sweep_chains(u64::MAX, &mut sink);
        assert!(matches!(router, ChosenStage::Router(Swept(1))));
        assert!(matches!(own, ChosenStage::Own(Swept(2))));
    }

    /// A receive built in its place holds the Router its maker wrote there, with nothing read.
    #[test]
    fn a_receive_built_in_place_holds_the_router_its_maker_wrote() {
        let mut place = MaybeUninit::<UnicastRx<u32>>::uninit();
        let rx = UnicastRx::init_in(&mut place, |slot| slot.write(7)).expect("written in place");
        assert_eq!(*rx.router(), 7);
        #[cfg(all(feature = "rx-in-place", feature = "rx-path-counts"))]
        assert_eq!(rx.path_counts(), RxPathCounts::default());
    }

    /// A maker that lends back a place other than the one it was handed wrote no Router in the
    /// receive, and is refused rather than read.
    #[test]
    fn a_maker_that_lends_back_another_place_is_refused() {
        let mut place = MaybeUninit::<UnicastRx<u32>>::uninit();
        let other: &'static mut u32 = std::boxed::Box::leak(std::boxed::Box::new(9));
        assert!(UnicastRx::init_in(&mut place, |_slot| other).is_none());
    }

    /// A receive that rejoins no fragment has no chain to end.
    #[test]
    fn a_receive_without_a_router_sweeps_nothing() {
        let mut rx = UnicastRx::new(());
        let mut events = 0usize;
        rx.sweep(u64::MAX, &mut |_event: IterationEvent<'_, '_>| events += 1);
        assert_eq!(events, 0);
    }

    /// The sweep of a receive ends the chains past their deadline and says how many, and ends
    /// none before it.
    #[cfg(feature = "reassembly")]
    #[test]
    fn the_sweep_ends_a_chain_past_its_deadline_and_says_so() {
        use crate::reassembly_dispatch::{Fragment, ReassemblyConfig};
        const TIMEOUT_MS: u64 = 500;
        let mut router: ReassemblyDispatcher<2, 64> =
            ReassemblyDispatcher::new(ReassemblyConfig::new(2, TIMEOUT_MS));
        router.ingest(
            Fragment {
                peer_key: &[0x11; 16],
                reliable: true,
                sn: 1,
                more: 1,
                payload: b"part",
                priority: crate::qos::Priority::DEFAULT,
                markers: crate::extfragment::FragmentMarkers::NONE,
            },
            crate::sn::mask_from_res(0x02),
            0,
            |_| {},
        );
        let mut rx = UnicastRx::new(router);
        let mut ended = None;
        let mut events = 0usize;
        rx.sweep(TIMEOUT_MS, &mut |_event: IterationEvent<'_, '_>| {
            events += 1
        });
        assert_eq!(events, 0, "its window may not have passed whole yet");
        rx.sweep(TIMEOUT_MS + 1, &mut |event: IterationEvent<'_, '_>| {
            if let IterationEvent::ReassemblyTimeout(count) = event {
                ended = Some(count);
            }
        });
        assert_eq!(ended, Some(1));
        assert_eq!(rx.router().active_chains(), 0);
    }

    /// The receive takes its sink as a type parameter: a named sink type is handed what the sweep
    /// raises through its own `event`, and a sink behind a trait object still is, so a host that
    /// holds one keeps working.
    #[cfg(feature = "reassembly")]
    #[test]
    fn the_sweep_reports_to_a_named_sink_and_to_a_trait_object() {
        use crate::reassembly_dispatch::{Fragment, ReassemblyConfig};
        const TIMEOUT_MS: u64 = 500;
        struct Timeouts(usize);
        impl EventSink for Timeouts {
            fn event(&mut self, event: IterationEvent<'_, '_>) {
                if let IterationEvent::ReassemblyTimeout(count) = event {
                    self.0 += count;
                }
            }

            fn takes_units(&mut self, _begun: bool) {}
        }
        let begun = || {
            let mut router: ReassemblyDispatcher<2, 64> =
                ReassemblyDispatcher::new(ReassemblyConfig::new(2, TIMEOUT_MS));
            router.ingest(
                Fragment {
                    peer_key: &[0x11; 16],
                    reliable: true,
                    sn: 1,
                    more: 1,
                    payload: b"part",
                    priority: crate::qos::Priority::DEFAULT,
                    markers: crate::extfragment::FragmentMarkers::NONE,
                },
                crate::sn::mask_from_res(0x02),
                0,
                |_| {},
            );
            UnicastRx::new(router)
        };
        let mut named = Timeouts(0);
        begun().sweep(TIMEOUT_MS + 1, &mut named);
        assert_eq!(named.0, 1, "the named sink is told of the chain that ended");
        let mut behind = Timeouts(0);
        {
            let object: &mut dyn EventSink = &mut behind;
            begun().sweep(TIMEOUT_MS + 1, object);
        }
        assert_eq!(behind.0, 1, "and so is one behind a trait object");
    }

    /// A receive over a lent Router ends no chain when it sweeps, past the chain's deadline and
    /// inside the lend too: the session that owns the Router sweeps it, and that sweep ends it.
    #[cfg(all(feature = "reassembly", feature = "alloc"))]
    #[test]
    fn a_receive_over_a_lent_router_leaves_the_sweep_to_the_session() {
        use crate::reassembly_dispatch::{Fragment, IngestOutcome, ReassemblyConfig};
        const TIMEOUT_MS: u64 = 500;
        let mut router: ReassemblyDispatcher<2, 64> =
            ReassemblyDispatcher::new(ReassemblyConfig::new(2, TIMEOUT_MS));
        let begun = router.ingest(
            Fragment {
                peer_key: &[0x11; 16],
                reliable: true,
                sn: 1,
                more: 1,
                payload: b"part",
                priority: crate::qos::Priority::DEFAULT,
                markers: crate::extfragment::FragmentMarkers::NONE,
            },
            crate::sn::mask_from_res(0x02),
            0,
            |_| {},
        );
        assert_eq!(begun, IngestOutcome::Begun);
        let lend = RouterLend::new();
        let mut rx = UnicastRx::new(lend.clone());
        let mut events = 0usize;
        lend.lend_for(&mut router, || {
            rx.sweep(TIMEOUT_MS + 1, &mut |_event: IterationEvent<'_, '_>| {
                events += 1
            });
        });
        assert_eq!(events, 0, "the link's receive sweeps nothing");
        assert_eq!(router.active_chains(), 1);
        assert_eq!(router.sweep(TIMEOUT_MS + 1), 1);
        assert_eq!(router.active_chains(), 0);
    }

    /// Each path a unit takes is counted under its own name, and the total not read in place is the
    /// sum of those paths alone.
    #[cfg(all(feature = "rx-in-place", feature = "rx-path-counts"))]
    #[test]
    fn each_path_is_counted_under_its_own_name() {
        let mut counts = RxPathCounts::default();
        counts.count(DatagramPath::InPlace);
        counts.count(DatagramPath::InPlace);
        counts.count(DatagramPath::FragmentInPlace);
        counts.count(DatagramPath::LowLatencyInPlace);
        counts.count(DatagramPath::Control);
        counts.count(DatagramPath::Inflated);
        counts.count(DatagramPath::Refused(Refused::FrameHead));
        counts.count(DatagramPath::RouterHeld);
        assert_eq!(counts.in_place, 2);
        assert_eq!(counts.fragment_in_place, 1);
        assert_eq!(counts.low_latency_in_place, 1);
        assert_eq!(counts.control, 1);
        assert_eq!(counts.inflated, 1);
        assert_eq!(counts.frame_head_refused, 1);
        assert_eq!(counts.fragment_unstaged, 0);
        assert_eq!(
            counts.router_held, 1,
            "a unit no Router could take is its own count"
        );
        assert_eq!(
            counts.not_in_place(),
            3,
            "and is not one of the units read other than in place"
        );
        let full = RxPathCounts {
            in_place: u32::MAX,
            ..RxPathCounts::default()
        };
        let mut saturated = full;
        saturated.count(DatagramPath::InPlace);
        assert_eq!(saturated, full, "a count that is full stays full");
    }
}
