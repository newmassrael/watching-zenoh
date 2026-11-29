// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A face whose link its own thread reads, stepped as the cooperative engine steps the session of
//! a link: the session's unicast transport (`UnicastTransport`, its receive and its timers) is
//! handed each unit the link returns and the time, and says how long the link may wait for the
//! next one. The wait is the link's (`BlockingLink`); this module decides around it.
//!
//! What the tokio drive loop (`session_glue`'s `drive_core`) holds per face and this does not: a
//! `select!` over the link, the out-of-band signal, the revision of the caller's deadline and a
//! timer, and the decisions that loop takes per event (the handshake tracker, the lease and
//! keep-alive arming, the reassembly sweep), which here are the transport's, written once for
//! both engines. The link's wait ends when it is woken, so what the select raced (a deadline
//! revised, a request from outside the loop) is the waker's to signal.

use std::sync::Arc;

use wz_session_core::drive::SessionEngine;
use wz_session_core::driver_loop::EventSink;
use wz_session_core::link::{LostCause, RxFrame};
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::unicast_rx::RxReassembly;
use wz_session_core::unicast_transport::UnicastTransport;

use crate::runtime_impl::{TokioRuntime, TokioTime};
use crate::session_glue::{DriverOutcome, SessionLinkActions};

// The TCP and UDP links a face's thread reads, and their waker: the poll is `libc`'s and
// `windows-sys`'s, which `transport-link-tcp` pulls in through `link-interfaces`.
#[cfg(all(feature = "transport-link-tcp", any(unix, windows)))]
mod link;
#[cfg(all(feature = "transport-link-tcp", any(unix, windows)))]
pub use link::{DatagramLink, FaceLink, LinkWaker, StreamLink};

/// The session machine of a pumped face, the tokio engine's.
pub type FaceEngine = SessionEngine<TokioRuntime, TokioTime>;

/// The reassembly Router a pumped face stages its fragments in: the drive loop's, so a fragment
/// is rejoined the same way under either driver.
#[cfg(feature = "reassembly")]
pub type FaceRouter = crate::reassembly::TokioReassembly;

/// Without `reassembly` a pumped face rejoins no fragment.
#[cfg(not(feature = "reassembly"))]
pub type FaceRouter = ();

/// What a face's link hands its reader at the end of one wait.
pub enum Waited {
    /// One unit the link read: a batch of a stream, its length taken off, or a datagram.
    Unit(RxFrame),
    /// The wait ended with no unit because the link was woken.
    Woken,
    /// The wait ended with no unit because its bound passed.
    Bound,
    /// The link is gone.
    Lost(LostCause),
}

/// A link that the thread of its face waits on itself.
pub trait BlockingLink {
    /// Wait for the next unit for at most `wait_ms` milliseconds (`None`: no bound), or until
    /// the link is woken. A unit that is already read and not yet handed (the rest of a stream's
    /// read) is handed at once, whatever the bound.
    fn wait_unit(&mut self, wait_ms: Option<u64>) -> Waited;
}

/// One face's session as its own thread steps it: the transport, the machine and the actions.
pub struct FacePump<R = FaceRouter> {
    transport: UnicastTransport<R>,
    engine: FaceEngine,
    actions: Arc<SessionLinkActions>,
    // The host's deadline last stated as the session's application wake. The transport spends a
    // stated wake once it is due, so a deadline is stated again only when the host's moves: a
    // past one its sweep did not take away is not told a second time.
    stated_wake: Option<u64>,
    /// What ends the link's wait from a task's wake (`Self::ring_with`): the futures the drive
    /// loop raced against the read are polled with it before each wait, so what wakes them ends
    /// the wait. None: the link's wait is ended by its bound and its unit alone.
    ring: Option<std::task::Waker>,
    /// The revision of the host's deadline (a get's leg issued or ended, the face's
    /// `deadline_revised`), which ends the wait so the next step reads the new deadline.
    revised: Option<Arc<tokio::sync::Notify>>,
    /// The unit whose dispatch in place stopped before its end, kept for the next step, which
    /// reads it on before it waits on the link.
    #[cfg(feature = "rx-in-place")]
    resumed: Option<RxFrame>,
}

impl FacePump {
    /// The pump of the session `actions` names, its machine `engine` (initialised, and in
    /// whatever state the session stands), its handshake bounds `timeouts`, its fragments staged
    /// in a Router of the session's policy.
    pub fn new(
        actions: Arc<SessionLinkActions>,
        engine: FaceEngine,
        timeouts: SessionTimeouts,
    ) -> Self {
        #[cfg(feature = "reassembly")]
        let transport = UnicastTransport::new(
            crate::reassembly::TokioReassembly::new(crate::reassembly::reassembly_config(
                &actions.params.policy,
            )),
            timeouts,
        );
        #[cfg(not(feature = "reassembly"))]
        let transport = UnicastTransport::new((), timeouts);
        Self {
            transport,
            engine,
            actions,
            stated_wake: None,
            ring: None,
            revised: None,
            #[cfg(feature = "rx-in-place")]
            resumed: None,
        }
    }
}

/// Hand `frame` to the session read where it lies (`InputTurn::datagram`), as the cooperative
/// engine hands its link's datagram: each record lent to `on_event` as it is read, none decoded
/// into a message of its own. A dispatch that stopped before the unit's end leaves the unit in
/// `resumed` for the next step.
#[cfg(feature = "rx-in-place")]
fn hand_in_place<R: RxReassembly, F: EventSink + ?Sized>(
    turn: &mut wz_session_core::unicast_transport::InputTurn<'_, R>,
    frame: RxFrame,
    engine: &mut FaceEngine,
    actions: &SessionLinkActions,
    resumed: &mut Option<RxFrame>,
    on_event: &mut F,
) {
    let _ = turn.datagram(frame.bytes.as_slice(), engine, actions, on_event);
    if turn.resumes_datagram() {
        *resumed = Some(frame);
    }
}

impl<R: RxReassembly> FacePump<R> {
    /// The actions of the pumped session.
    pub fn actions(&self) -> &Arc<SessionLinkActions> {
        &self.actions
    }

    /// End the link's wait with `ring` (a waker that ends it, `LinkWaker`'s) when a request from
    /// outside the loop is staged on the session, or when `revised` is notified: what the drive
    /// loop's `select!` raced against its read.
    pub fn ring_with(&mut self, ring: std::task::Waker, revised: Option<Arc<tokio::sync::Notify>>) {
        self.ring = Some(ring);
        self.revised = revised;
    }

    /// The session's machine, the pump let go of: what the face's end drains with.
    pub fn into_engine(self) -> FaceEngine {
        self.engine
    }

    /// Whether the session is finished: its machine is in a final state.
    pub fn is_finished(&self) -> bool {
        self.engine.is_in_final_state()
    }

    /// How long the link may wait at `now_ms` before something is due: the first of the
    /// transport's deadlines (the handshake's, the lease's, the keep-alive's, and the
    /// application wake not yet spent, where the host's own deadline is stated), on the session's
    /// clock, less `now_ms`; `None` when nothing is armed. A deadline already past is a wait
    /// of 0.
    pub fn wait_ms(&mut self, now_ms: u64) -> Option<u64> {
        self.transport
            .due_ms(&self.engine, &self.actions, now_ms)
            .map(|at| at.saturating_sub(now_ms))
    }

    /// State `extra_ms`, the host's own deadline, as the session's application wake when it
    /// differs from the one last stated. The transport raises `IterationEvent::AppWake` once
    /// when the stated wake is due and spends it; the host's sweep at that wake moves its
    /// deadline, which is stated at the next step.
    fn state_host_wake(&mut self, extra_ms: Option<u64>) {
        if extra_ms != self.stated_wake {
            self.actions.set_app_wake_deadline_ms(extra_ms);
            self.stated_wake = extra_ms;
        }
    }

    /// One step of the session: the end of a finished session, a request from outside the loop,
    /// the rest of the last batch before the link is waited on, or one wait of the link and what
    /// it returned, then the session's timers at the time the wait ended. `now` reads the
    /// session's clock; `extra_ms` is the host's own deadline (its earliest pending get), told as
    /// the application wake once it is reached and not again until it moves. Every event is
    /// handed to `on_event`. `Some(outcome)` once the session is finished, `None` to step again.
    pub fn step<L, N, F>(
        &mut self,
        link: &mut L,
        now: &N,
        extra_ms: Option<u64>,
        on_event: &mut F,
    ) -> Option<DriverOutcome>
    where
        L: BlockingLink + ?Sized,
        N: Fn() -> u64 + ?Sized,
        F: EventSink + ?Sized,
    {
        if self.engine.is_in_final_state() {
            return Some(DriverOutcome::Terminated);
        }
        if wz_session_core::drive::check_out_of_band(&self.actions, &mut self.engine) {
            return None;
        }
        self.state_host_wake(extra_ms);
        let before_ms = now();
        // A batch's second message is in hand already: waiting on the link first would hold it
        // until the peer next speaks.
        {
            let mut turn = self.transport.input_at(before_ms);
            // A unit whose dispatch stopped before its end is read on before the link is.
            #[cfg(feature = "rx-in-place")]
            if let Some(frame) = self.resumed.take() {
                hand_in_place(
                    &mut turn,
                    frame,
                    &mut self.engine,
                    &self.actions,
                    &mut self.resumed,
                    &mut *on_event,
                );
                turn.end(&mut self.engine, &self.actions, on_event);
                return None;
            }
            // What the receive parked of the last unit: the rest of a compressed batch read in
            // place, or the rest of any batch the copying receive read.
            #[cfg(feature = "rx-in-place")]
            let rest = turn.parked(&mut self.engine, &self.actions, &mut *on_event);
            #[cfg(not(feature = "rx-in-place"))]
            let rest = turn.copied_rest(&mut self.engine, &self.actions, &mut *on_event);
            if rest {
                turn.end(&mut self.engine, &self.actions, on_event);
                return None;
            }
        }
        let wait_ms = self.wait_ms(before_ms);
        let waited = self.wait_rung(link, wait_ms)?;
        // The time of the turn is when the link returned, which what it read is stamped with. The
        // turn raises the application wake, if due, before the unit, so a due get is swept
        // whatever ended the wait.
        let now_ms = now();
        let mut turn = self
            .transport
            .begin_input(&self.actions, now_ms, &mut *on_event);
        match waited {
            Waited::Unit(frame) => {
                #[cfg(feature = "rx-in-place")]
                hand_in_place(
                    &mut turn,
                    frame,
                    &mut self.engine,
                    &self.actions,
                    &mut self.resumed,
                    &mut *on_event,
                );
                #[cfg(not(feature = "rx-in-place"))]
                turn.frame(frame, &mut self.engine, &self.actions, &mut *on_event);
                turn.end(&mut self.engine, &self.actions, on_event);
            }
            Waited::Woken | Waited::Bound => turn.end(&mut self.engine, &self.actions, on_event),
            Waited::Lost(cause) => turn.lose(&mut self.engine, cause, on_event),
        }
        None
    }

    /// One wait of `link`, with what the drive loop raced against its read polled first with the
    /// ring (`Self::ring_with`) and held while the link waits, so that what wakes it ends the
    /// wait. `None`, with no wait, when one of them is ready already: the next step takes it.
    fn wait_rung<L: BlockingLink + ?Sized>(
        &self,
        link: &mut L,
        wait_ms: Option<u64>,
    ) -> Option<Waited> {
        use core::future::Future;
        let Some(ring) = &self.ring else {
            return Some(link.wait_unit(wait_ms));
        };
        let mut cx = core::task::Context::from_waker(ring);
        let mut signalled = core::pin::pin!(self.actions.out_of_band_signalled());
        if signalled.as_mut().poll(&mut cx).is_ready() {
            return None;
        }
        let mut revised = self
            .revised
            .as_deref()
            .map(|revised| Box::pin(revised.notified()));
        if let Some(revised) = revised.as_mut() {
            if revised.as_mut().poll(&mut cx).is_ready() {
                return None;
            }
        }
        Some(link.wait_unit(wait_ms))
    }
}

/// A task's waker that ends a face's link wait: what the pump polls the drive loop's races with.
#[cfg(all(feature = "transport-link-tcp", any(unix, windows)))]
pub struct RingLink(pub LinkWaker);

#[cfg(all(feature = "transport-link-tcp", any(unix, windows)))]
impl std::task::Wake for RingLink {
    fn wake(self: Arc<Self>) {
        self.0.wake();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.wake();
    }
}

#[cfg(all(test, feature = "session-unicast-accept"))]
mod tests {
    use super::*;
    use crate::session_fsm_unicast::SessionFsmUnicastEvent;
    use crate::session_glue::new_session_engine;
    use crate::test_fixtures::handshaking_actions_with_params;
    use std::collections::VecDeque;
    use wz_runtime_tokio_test_support::fixture_params_with_zid;
    use wz_session_core::driver_loop::IterationEvent;

    /// A link that hands what the test scripted, one entry a wait, and keeps the bound of each.
    #[derive(Default)]
    struct Scripted {
        script: VecDeque<Waited>,
        waits: Vec<Option<u64>>,
    }

    impl BlockingLink for Scripted {
        fn wait_unit(&mut self, wait_ms: Option<u64>) -> Waited {
            self.waits.push(wait_ms);
            self.script.pop_front().unwrap_or(Waited::Woken)
        }
    }

    /// A pump over a session that listens for an `InitSyn`, with its link's recorder.
    fn listening(zid: u8) -> (FacePump, Arc<crate::test_fixtures::RecordingLinkDriver>) {
        let (actions, driver) = handshaking_actions_with_params(fixture_params_with_zid(zid));
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        engine.process_event(SessionFsmUnicastEvent::InboundStart);
        (
            FacePump::new(actions, engine, SessionTimeouts::spec_defaults()),
            driver,
        )
    }

    /// A revision of the host's deadline made while the link waits ends the wait: the pump polls
    /// the revision with its ring before the wait, so the notification made during it wakes the
    /// ring. Red on a pump that waits without polling the revision first (`Self::wait_rung`):
    /// the notification would find no waiter and wake nothing.
    #[test]
    fn a_deadline_revised_during_the_wait_rings_the_link() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        struct Count(AtomicUsize);
        impl std::task::Wake for Count {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, SeqCst);
            }
        }
        struct Revising(Arc<tokio::sync::Notify>);
        impl BlockingLink for Revising {
            fn wait_unit(&mut self, _wait_ms: Option<u64>) -> Waited {
                self.0.notify_one();
                Waited::Woken
            }
        }
        let (mut pump, _driver) = listening(0x02);
        let count = Arc::new(Count(AtomicUsize::new(0)));
        let revised = Arc::new(tokio::sync::Notify::new());
        pump.ring_with(
            std::task::Waker::from(Arc::clone(&count)),
            Some(Arc::clone(&revised)),
        );
        let mut link = Revising(revised);
        let mut events = |_: IterationEvent<'_, '_>| {};
        assert!(pump.step(&mut link, &|| 0, None, &mut events).is_none());
        assert_eq!(count.0.load(SeqCst), 1, "the revision woke the ring once");
    }

    /// A unit the link returns is read where it lies: the receive in place counts the path it took,
    /// which a unit handed to the copying receive never is. Red on a pump that hands the unit
    /// as a frame (`InputTurn::frame`) in a build that reads in place.
    #[cfg(feature = "rx-in-place")]
    #[test]
    fn a_unit_the_link_returns_is_read_where_it_lies() {
        let (init_actions, init_driver) =
            handshaking_actions_with_params(fixture_params_with_zid(0x01));
        let mut initiator = new_session_engine(&init_actions);
        initiator
            .initialize()
            .unwrap_or_else(|never| match never {});
        initiator.process_event(SessionFsmUnicastEvent::OutboundStart);
        initiator.process_event(SessionFsmUnicastEvent::LinkOpened);
        let init_syn = init_driver.frame_bytes(0);
        let (mut pump, driver) = listening(0x02);
        let mut link = Scripted::default();
        link.script.push_back(Waited::Unit(RxFrame::new(init_syn)));
        let mut events = |_: IterationEvent<'_, '_>| {};
        assert!(pump.step(&mut link, &|| 0, None, &mut events).is_none());
        assert_eq!(driver.frame_count(), 1, "the session answered the InitSyn");
        assert_eq!(
            pump.transport.rx().path_counts().not_a_frame,
            1,
            "the handshake unit was read by the receive in place"
        );
    }

    /// The link waits until the first thing due: the handshake's deadline while the session
    /// awaits its peer, and the host's own deadline when that is earlier. Red on a wait that
    /// leaves out either (no bound at all, or the handshake's bound past the host's deadline).
    #[test]
    fn the_link_waits_until_the_first_deadline_of_the_session_or_its_host() {
        let (mut pump, _driver) = listening(0x02);
        let mut link = Scripted::default();
        let mut events = |_: IterationEvent<'_, '_>| {};
        assert!(pump.step(&mut link, &|| 0, None, &mut events).is_none());
        assert!(pump.step(&mut link, &|| 0, Some(1), &mut events).is_none());
        let handshake = link.waits[0].expect("an awaited handshake bounds the wait");
        assert!(
            handshake > 1,
            "the handshake's deadline is further than the host's: {handshake}"
        );
        assert_eq!(
            link.waits[1],
            Some(1),
            "the host's earlier deadline bounds it"
        );
    }

    /// A unit the link returns is handed to the session: an `InitSyn` read by a listening
    /// session is answered with its `InitAck`. Red on a step that drops the unit it waited for.
    #[test]
    fn a_unit_the_link_returns_is_handed_to_the_session() {
        let (init_actions, init_driver) =
            handshaking_actions_with_params(fixture_params_with_zid(0x01));
        let mut initiator = new_session_engine(&init_actions);
        initiator
            .initialize()
            .unwrap_or_else(|never| match never {});
        initiator.process_event(SessionFsmUnicastEvent::OutboundStart);
        initiator.process_event(SessionFsmUnicastEvent::LinkOpened);
        assert_eq!(
            init_driver.frame_count(),
            1,
            "the initiator sent its InitSyn"
        );
        let init_syn = init_driver.frame_bytes(0);

        let (mut pump, driver) = listening(0x02);
        assert_eq!(
            driver.frame_count(),
            0,
            "a listening session sends nothing first"
        );
        let mut link = Scripted::default();
        link.script.push_back(Waited::Unit(RxFrame::new(init_syn)));
        let mut events = |_: IterationEvent<'_, '_>| {};
        assert!(pump.step(&mut link, &|| 0, None, &mut events).is_none());
        assert_eq!(driver.frame_count(), 1, "the session answered the InitSyn");
    }

    /// The host's deadline, once reached, is told as the application wake, and a deadline still
    /// ahead is not. Red on a step that does not state the host's deadline as the session's
    /// application wake (`FacePump::state_host_wake`), which the transport raises nothing for.
    #[test]
    fn a_host_deadline_reached_is_told_as_the_application_wake() {
        let (mut pump, _driver) = listening(0x02);
        let mut link = Scripted::default();
        let mut wakes = 0;
        let mut events = |event: IterationEvent<'_, '_>| {
            if matches!(event, IterationEvent::AppWake) {
                wakes += 1;
            }
        };
        assert!(pump.step(&mut link, &|| 5, Some(6), &mut events).is_none());
        assert!(pump.step(&mut link, &|| 5, Some(5), &mut events).is_none());
        assert_eq!(wakes, 1, "told at the deadline and not before it");
    }

    /// A host deadline that has passed is told once: the step that reaches it raises the
    /// application wake, and a later step handed the same deadline (the host's sweep took nothing
    /// away) raises none and waits on the session's own deadlines rather than not at all; a
    /// deadline that moved is told again once reached. Red on a step that states the host's
    /// deadline at every step (the comparison in `FacePump::state_host_wake`), or that bounds its
    /// wait by the host's deadline whether or not it was spent.
    #[test]
    fn a_past_host_deadline_is_told_once_until_it_moves() {
        let (mut pump, _driver) = listening(0x02);
        let mut link = Scripted::default();
        let mut wakes = 0;
        let mut events = |event: IterationEvent<'_, '_>| {
            if matches!(event, IterationEvent::AppWake) {
                wakes += 1;
            }
        };
        assert!(pump.step(&mut link, &|| 5, Some(5), &mut events).is_none());
        assert!(pump.step(&mut link, &|| 5, Some(5), &mut events).is_none());
        assert!(pump.step(&mut link, &|| 8, Some(7), &mut events).is_none());
        assert_eq!(
            wakes, 2,
            "told at the first deadline once, and at the moved one"
        );
        assert_eq!(
            link.waits[0],
            Some(0),
            "a deadline reached is not waited for"
        );
        let after_spent = link.waits[1].expect("the handshake still bounds the wait");
        assert!(
            after_spent > 0,
            "a spent deadline does not bound the next wait: {after_spent}"
        );
    }

    /// A link that is gone is told to the session, whose machine leaves the handshake, and the
    /// loss is handed on as the outcome of the step's input. Red on a step that waits on as if
    /// the link had only been woken.
    #[test]
    fn a_lost_link_is_told_to_the_session() {
        let (mut pump, _driver) = listening(0x02);
        let mut link = Scripted::default();
        link.script.push_back(Waited::Lost(LostCause::PeerClosed));
        let mut lost = 0;
        let mut events = |event: IterationEvent<'_, '_>| {
            if matches!(
                event,
                IterationEvent::Poll(crate::session_glue::DriverLoopOutcome::LinkLost(_))
            ) {
                lost += 1;
            }
        };
        assert!(pump.step(&mut link, &|| 0, None, &mut events).is_none());
        assert_eq!(lost, 1, "the loss is handed on once");
    }
}
