// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The receive half of a unicast session's transport, as one value the session core owns: the
//! reassembly Router its fragments are staged in, and, for a receive in place (`rx-in-place`),
//! the one-record buffer each record is decoded into, where the dispatch of a datagram its link
//! keeps stopped, and the count of the paths its units took.
//!
//! A driver holds a [`UnicastRx`] beside the session's engine and hands it the bytes its link
//! lends and the time; it keeps no state of the receive between two datagrams. Every step of the
//! receive is written once, here, so a driver is its wait and its link and nothing of the protocol
//! (docs/c-abi-architecture.md, P2).
//!
//! The methods that dispatch are never inlined: a driver that is a task polls them from its
//! `poll`, and inlined they made that `poll` the size of the whole receive, once per driver type.
//!
//! [`UnicastRx`]: crate::unicast_rx::UnicastRx

use core::mem::MaybeUninit;

#[cfg(feature = "rx-in-place")]
use wz_runtime_core::TimeSource;

#[cfg(feature = "reassembly")]
use crate::chain_staging::ChainStaging;
#[cfg(feature = "rx-in-place")]
use crate::drive::SessionEngine;
#[cfg(feature = "rx-in-place")]
use crate::drive::{CopyReason, DatagramPath, DatagramReader};
use crate::driver_loop::EventSink;
#[cfg(feature = "reassembly")]
use crate::driver_loop::IterationEvent;
#[cfg(all(feature = "alloc", feature = "rx-in-place"))]
use crate::link::LinkEvent;
#[cfg(feature = "rx-in-place")]
use crate::link::SessionRuntime;
#[cfg(feature = "reassembly")]
use crate::reassembly_dispatch::ReassemblyDispatcher;
#[cfg(feature = "rx-in-place")]
use crate::session_actions::SessionLinkActions;

/// What a unicast receive stages its fragments in: a reassembly Router (`ReassemblyDispatcher`,
/// whatever arena its chains stage into), or `()` for a receive that rejoins no fragment.
pub trait RxReassembly {
    /// Whether a receive may take input now: a Router lent to the receive for the length of its
    /// session's step ([`RouterLend`]) answers whether it is lent, so a receive outside the step
    /// takes nothing it could not stage. The provided form, a Router of the receive's own or
    /// none, always may.
    fn ready(&self) -> bool {
        true
    }

    /// End the chains past their deadline at `now_ms`, telling `on_event` how many.
    fn sweep_chains<F: EventSink + ?Sized>(&mut self, now_ms: u64, on_event: &mut F);

    /// Dispatch one datagram where the link holds it, its fragments staged here, with what the
    /// receive keeps from one datagram to the next (`reader`).
    #[cfg(feature = "rx-in-place")]
    fn dispatch_in_place<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        unit: &[u8],
        actions: &SessionLinkActions<R, T>,
        engine: &mut SessionEngine<R, T>,
        reader: &mut DatagramReader,
        now_ms: u64,
        on_event: &mut F,
    ) -> DatagramPath;
}

/// A receive that rejoins no fragment: every outcome is reported as it is, and a fragment is
/// dropped once its head passed the gates, as a session that does not reassemble drops one.
impl RxReassembly for () {
    fn sweep_chains<F: EventSink + ?Sized>(&mut self, _now_ms: u64, _on_event: &mut F) {}

    #[cfg(feature = "rx-in-place")]
    fn dispatch_in_place<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        unit: &[u8],
        actions: &SessionLinkActions<R, T>,
        engine: &mut SessionEngine<R, T>,
        reader: &mut DatagramReader,
        now_ms: u64,
        on_event: &mut F,
    ) -> DatagramPath {
        crate::drive::dispatch_datagram(unit, actions, engine, reader, now_ms, on_event)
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

    #[cfg(feature = "rx-in-place")]
    fn dispatch_in_place<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        unit: &[u8],
        actions: &SessionLinkActions<R, T>,
        engine: &mut SessionEngine<R, T>,
        reader: &mut DatagramReader,
        now_ms: u64,
        on_event: &mut F,
    ) -> DatagramPath {
        crate::drive::dispatch_datagram_reassembling(
            unit, actions, engine, reader, self, now_ms, on_event,
        )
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
/// context), so the lend is a place the task looks in: each call takes the Router out for its own
/// length and puts it back. A receive asks [`RxReassembly::ready`] before it takes input, which
/// is `false` outside a step and inside another receive's call, so it never takes a unit it
/// could not stage; a call made anyway does nothing with the Router.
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

    // A unit that finds no Router lent is not read, never through `()`'s dispatch, which hands a
    // fragment to the copying path's owned decode that a build reassembling in place does not
    // link; a receive asks `ready` before it takes input, so the arm is the totality answer, and
    // counted so that a test sees it never runs.
    #[cfg(feature = "rx-in-place")]
    fn dispatch_in_place<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        unit: &[u8],
        actions: &SessionLinkActions<R, T>,
        engine: &mut SessionEngine<R, T>,
        reader: &mut DatagramReader,
        now_ms: u64,
        on_event: &mut F,
    ) -> DatagramPath {
        self.with(|router| {
            router.dispatch_in_place(unit, actions, engine, reader, now_ms, on_event)
        })
        .unwrap_or(DatagramPath::RouterHeld)
    }
}

/// The units a receive in place dispatched, by the path they took
/// (`crate::drive::dispatch_datagram`): read in place as a `Frame`, a `Fragment` or a lean
/// batch, or not read as one, for one of the documented reasons. A unit of the second kind is not
/// lost: it is read where the link holds it as one transport message (a compressed batch is
/// copied and inflated), and this is where a profile sees how often that happens.
#[cfg(feature = "rx-in-place")]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RxPathCounts {
    /// Units that began with an admissible `Frame`, read in place.
    pub in_place: u32,
    /// Admissible `Fragment`s, staged into their reassembly slots from where the link held them
    /// (`reassembly`).
    pub fragment_in_place: u32,
    /// Lean lowlatency units (a bare network message batch), read in place.
    pub low_latency_in_place: u32,
    /// Compressed batches.
    pub compressed: u32,
    /// `Fragment`s on a session that does not reassemble.
    pub fragment: u32,
    /// `Fragment`s whose own extension chain a participant must refuse.
    pub fragment_ext_refused: u32,
    /// `Fragment`s whose head does not decode.
    pub fragment_head_undecodable: u32,
    /// Handshake, KeepAlive, Close and every other non-`Frame` unit.
    pub not_a_frame: u32,
    /// `Frame`s whose own extension chain a participant must refuse.
    pub frame_ext_refused: u32,
    /// `Frame`s whose head does not decode.
    pub frame_head_undecodable: u32,
    /// Units not read at all, the Router the session's links share being held by another receive
    /// (`DatagramPath::RouterHeld`), which a session's one task never makes.
    pub router_held: u32,
}

#[cfg(feature = "rx-in-place")]
impl RxPathCounts {
    /// Count one unit that took `path`.
    pub fn count(&mut self, path: DatagramPath) {
        let slot = match path {
            DatagramPath::InPlace => &mut self.in_place,
            DatagramPath::FragmentInPlace => &mut self.fragment_in_place,
            DatagramPath::LowLatencyInPlace => &mut self.low_latency_in_place,
            DatagramPath::Copied(CopyReason::Compressed) => &mut self.compressed,
            DatagramPath::Copied(CopyReason::Fragment) => &mut self.fragment,
            DatagramPath::Copied(CopyReason::FragmentExtRefused) => &mut self.fragment_ext_refused,
            DatagramPath::Copied(CopyReason::FragmentHeadUndecodable) => {
                &mut self.fragment_head_undecodable
            }
            DatagramPath::Copied(CopyReason::NotAFrame) => &mut self.not_a_frame,
            DatagramPath::Copied(CopyReason::FrameExtRefused) => &mut self.frame_ext_refused,
            DatagramPath::Copied(CopyReason::FrameHeadUndecodable) => {
                &mut self.frame_head_undecodable
            }
            DatagramPath::RouterHeld => &mut self.router_held,
        };
        *slot = slot.saturating_add(1);
    }

    /// Every unit that went down the copying path, whatever the reason.
    pub fn copied(&self) -> u32 {
        [
            self.compressed,
            self.fragment,
            self.fragment_ext_refused,
            self.fragment_head_undecodable,
            self.not_a_frame,
            self.frame_ext_refused,
            self.frame_head_undecodable,
        ]
        .into_iter()
        .fold(0u32, u32::saturating_add)
    }
}

/// The receive half of one unicast session's transport. See the module documentation.
pub struct UnicastRx<Router> {
    router: Router,
    /// What the receive keeps from one datagram to the next: the one record an inbound record is
    /// decoded into, made once with the receive, and where the dispatch of a datagram its link
    /// keeps stopped.
    #[cfg(feature = "rx-in-place")]
    reader: DatagramReader,
    #[cfg(feature = "rx-in-place")]
    paths: RxPathCounts,
}

impl<Router> UnicastRx<Router> {
    /// A receive that stages its fragments in `router`, with nothing read yet.
    pub fn new(router: Router) -> Self {
        Self {
            router,
            #[cfg(feature = "rx-in-place")]
            reader: DatagramReader::new(),
            #[cfg(feature = "rx-in-place")]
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
            #[cfg(feature = "rx-in-place")]
            core::ptr::addr_of_mut!((*at).paths).write(RxPathCounts::default());
            Some(place.assume_init_mut())
        }
    }

    /// The Router this receive stages its fragments in.
    pub fn router(&self) -> &Router {
        &self.router
    }

    /// The units this receive dispatched in place so far, by the path they took.
    #[cfg(feature = "rx-in-place")]
    pub fn path_counts(&self) -> RxPathCounts {
        self.paths
    }

    /// Whether the dispatch of the datagram this receive was last lent stopped before its end, so
    /// its link is to keep it and lend it again ([`DatagramReader::resumes`]).
    #[cfg(feature = "rx-in-place")]
    pub fn resumes_datagram(&self) -> bool {
        self.reader.resumes()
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

    /// One event of a link that hands its datagrams up as frames, at `now_ms`: a datagram
    /// dispatched where the frame holds it ([`Self::dispatch_datagram`]), or the session told its
    /// link opened or is gone, the outcome handed to `on_event`.
    #[cfg(all(feature = "alloc", feature = "rx-in-place"))]
    #[inline(never)]
    pub fn dispatch_event<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        event: LinkEvent,
        actions: &SessionLinkActions<R, T>,
        engine: &mut SessionEngine<R, T>,
        now_ms: u64,
        on_event: &mut F,
    ) {
        match event {
            LinkEvent::Rx(frame) => {
                // The records walked out of the unit are lent with the storage the link read it
                // into, so a range of one a consumer keeps is that storage and not a copy.
                #[cfg(feature = "rx-shared-bytes")]
                let on_event = &mut InFrame {
                    frame: &frame.bytes,
                    sink: on_event,
                };
                self.dispatch_datagram(&frame.bytes, actions, engine, now_ms, on_event);
            }
            LinkEvent::Ready => {
                let outcome = crate::drive::dispatch_link_ready(engine);
                on_event.event(crate::driver_loop::IterationEvent::Poll(&outcome));
            }
            LinkEvent::Lost { cause } => {
                let outcome = crate::drive::dispatch_link_lost(engine, cause);
                on_event.event(crate::driver_loop::IterationEvent::Poll(&outcome));
            }
        }
    }

    /// One datagram dispatched where the link holds it, record by record, its fragments staged
    /// into this receive's Router (`crate::drive::dispatch_datagram` and its reassembling form),
    /// and the path it took counted. `on_event` runs inside the link's lend.
    #[cfg(feature = "rx-in-place")]
    #[inline(never)]
    pub fn dispatch_datagram<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        unit: &[u8],
        actions: &SessionLinkActions<R, T>,
        engine: &mut SessionEngine<R, T>,
        now_ms: u64,
        on_event: &mut F,
    ) -> DatagramPath {
        let path = self.router.dispatch_in_place(
            unit,
            actions,
            engine,
            &mut self.reader,
            now_ms,
            on_event,
        );
        self.paths.count(path);
        path
    }
}

/// The sink of one unit a link read into shareable storage, `frame`: each record walked out of
/// the unit is handed on lent with that storage
/// ([`InPlaceRecord::in_frame`](crate::driver_loop::InPlaceRecord::in_frame)), everything else
/// as it came. It walks a lent payload itself (the provided `EventSink::walk_lent`), so every
/// record of the unit passes through it.
#[cfg(all(feature = "rx-shared-bytes", feature = "rx-in-place"))]
struct InFrame<'s, F: ?Sized> {
    frame: &'s crate::link::RxBytes,
    sink: &'s mut F,
}

#[cfg(all(feature = "rx-shared-bytes", feature = "rx-in-place"))]
impl<F: EventSink + ?Sized> EventSink for InFrame<'_, F> {
    fn event(&mut self, event: crate::driver_loop::IterationEvent<'_, '_>) {
        match event {
            crate::driver_loop::IterationEvent::InPlace(record) => self.record(record),
            other => self.sink.event(other),
        }
    }

    fn judges(&self) -> bool {
        self.sink.judges()
    }

    fn admit(&mut self, facts: &crate::judged::JudgedFacts<'_>) -> crate::driver_loop::Admission {
        self.sink.admit(facts)
    }

    fn record(&mut self, record: crate::driver_loop::InPlaceRecord<'_, '_>) {
        self.sink.record(record.in_frame(self.frame));
    }

    fn fragment(&mut self, fragment: crate::driver_loop::InPlaceFragment<'_>) {
        self.sink.fragment(fragment);
    }

    fn takes_another(&mut self) -> bool {
        self.sink.takes_another()
    }

    fn end_records(&mut self) {
        self.sink.end_records();
    }

    fn holds_datagram(&self) -> bool {
        self.sink.holds_datagram()
    }

    fn lend_rejoined(&mut self, message: &crate::byte_cells::KeptBytes) {
        self.sink.lend_rejoined(message);
    }

    fn end_rejoined(&mut self, message: crate::byte_cells::KeptBytes) {
        self.sink.end_rejoined(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver_loop::IterationEvent;

    /// A unit read into shareable storage lends each of its records with that storage: a record
    /// handed to the receive's sink, by `record` or as the in-place event, reaches the session's
    /// sink with the very frame it was walked out of, and any other event reaches it as it came.
    /// CONTROL: the record as the walk makes it carries no frame. Turned red by an `InFrame` that
    /// hands a record on without its frame, or that swallows another event.
    #[cfg(all(
        feature = "rx-shared-bytes",
        feature = "rx-in-place",
        feature = "codec-request"
    ))]
    #[test]
    fn a_shared_units_records_are_handed_on_with_their_frame() {
        let request = crate::request_build::RequestQueryBuilder::new(
            3,
            crate::wire_key::WireKey::literal("q/1").expect("a literal key"),
        )
        .build()
        .expect("build");
        let frame =
            crate::link::RxBytes::lend(request.try_as_borrowed().expect("a view").encode_to_vec());
        let decoded = wz_codecs::request::RequestView::decode(
            &mut sce_forge_runtime::codec::SceCursor::new(frame.as_slice()),
        )
        .expect("the record decodes");
        let record = || {
            crate::driver_loop::InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Request(&decoded),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            )
        };
        assert!(
            record().frame().is_none(),
            "CONTROL: the walk lends a record with no frame"
        );
        let mut framed = alloc::vec::Vec::new();
        let mut others = 0usize;
        {
            let mut session = |event: IterationEvent<'_, '_>| match event {
                IterationEvent::InPlace(record) => {
                    framed.push(
                        record
                            .frame()
                            .is_some_and(|held| core::ptr::eq(held, &frame)),
                    );
                }
                _ => others += 1,
            };
            let mut sink = InFrame {
                frame: &frame,
                sink: &mut session,
            };
            sink.record(record());
            sink.event(IterationEvent::InPlace(record()));
            sink.event(IterationEvent::ReassemblyTimeout(1));
        }
        assert_eq!(framed, [true, true], "each record carries the unit's frame");
        assert_eq!(others, 1, "the other event is handed on as it came");
    }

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

    /// A receive built in its place holds the Router its maker wrote there, with nothing read.
    #[test]
    fn a_receive_built_in_place_holds_the_router_its_maker_wrote() {
        let mut place = MaybeUninit::<UnicastRx<u32>>::uninit();
        let rx = UnicastRx::init_in(&mut place, |slot| slot.write(7)).expect("written in place");
        assert_eq!(*rx.router(), 7);
        #[cfg(feature = "rx-in-place")]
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
        rx.sweep(TIMEOUT_MS - 1, &mut |_event: IterationEvent<'_, '_>| {
            events += 1
        });
        assert_eq!(events, 0, "not yet due");
        rx.sweep(TIMEOUT_MS, &mut |event: IterationEvent<'_, '_>| {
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
        begun().sweep(TIMEOUT_MS, &mut named);
        assert_eq!(named.0, 1, "the named sink is told of the chain that ended");
        let mut behind = Timeouts(0);
        {
            let object: &mut dyn EventSink = &mut behind;
            begun().sweep(TIMEOUT_MS, object);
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
            rx.sweep(TIMEOUT_MS, &mut |_event: IterationEvent<'_, '_>| {
                events += 1
            });
        });
        assert_eq!(events, 0, "the link's receive sweeps nothing");
        assert_eq!(router.active_chains(), 1);
        assert_eq!(router.sweep(TIMEOUT_MS), 1);
        assert_eq!(router.active_chains(), 0);
    }

    /// Each path a unit takes is counted under its own name, and the copied total is the sum of
    /// the copying reasons alone.
    #[cfg(feature = "rx-in-place")]
    #[test]
    fn each_path_is_counted_under_its_own_name() {
        let mut counts = RxPathCounts::default();
        counts.count(DatagramPath::InPlace);
        counts.count(DatagramPath::InPlace);
        counts.count(DatagramPath::FragmentInPlace);
        counts.count(DatagramPath::LowLatencyInPlace);
        counts.count(DatagramPath::Copied(CopyReason::NotAFrame));
        counts.count(DatagramPath::Copied(CopyReason::Compressed));
        counts.count(DatagramPath::Copied(CopyReason::FrameHeadUndecodable));
        counts.count(DatagramPath::RouterHeld);
        assert_eq!(counts.in_place, 2);
        assert_eq!(counts.fragment_in_place, 1);
        assert_eq!(counts.low_latency_in_place, 1);
        assert_eq!(counts.not_a_frame, 1);
        assert_eq!(counts.compressed, 1);
        assert_eq!(counts.frame_head_undecodable, 1);
        assert_eq!(counts.fragment, 0);
        assert_eq!(
            counts.router_held, 1,
            "a unit no Router could take is its own count"
        );
        assert_eq!(counts.copied(), 3, "and is not one the copying path took");
        let full = RxPathCounts {
            in_place: u32::MAX,
            ..RxPathCounts::default()
        };
        let mut saturated = full;
        saturated.count(DatagramPath::InPlace);
        assert_eq!(saturated, full, "a count that is full stays full");
    }
}
