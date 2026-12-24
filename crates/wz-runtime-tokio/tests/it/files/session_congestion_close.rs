// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2923 (`transport-qos`) — a message that may not be dropped, finding no room
//! on its link, ends the RUNNING session, and writes nothing more to the link.
//!
//! zenoh drops a transport whose blocking message could not be queued within
//! `wait_before_close` (`io/zenoh-transport/src/unicast/universal/tx.rs` @
//! `if !pushed && !msg.is_droppable() {`). Until 1.10.1 it closed it with a
//! Close frame of reason `UNRESPONSIVE`; 1.10.2 marks the transmission pipelines
//! disabled at once and deletes the transport without enqueuing a frame, because
//! a push to an unresponsive pipeline can wait without end
//! (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `tl.pipeline.mark_disabled();`).
//! wz's session statechart has the matching transition,
//! `tx.congestion.exhaust -> Closed`, and nothing raised it before R2923. Both
//! ends are witnessed apart elsewhere: the sender staging the request
//! (`session_glue`'s `link_congestion_tests`) and the transition (the
//! statechart). This witnesses the JOIN: the real drive loop, parked on a link
//! that delivers nothing, is woken by a sender on another task, takes the
//! session to its terminal state and releases the link, and no byte is written
//! after the request — which is what is asserted, because an assertion on the
//! staged request alone would pass with the loop's raise deleted.
//!
//! Gated at file scope on the feature whose sender it drives.

#![cfg(feature = "declare-keyexpr")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_fsm_unicast::{SessionFsmUnicastEvent, SessionFsmUnicastState};
use wz_runtime_tokio::session_glue::{
    drive_session_until_terminal, new_session_actions, new_session_engine, BoxedLinkDriver,
    DriverOutcome, LinkSendOutcome,
};
use wz_runtime_tokio_test_support::fixture_session_init_params;
use wz_session_core::link::{LinkRoom, RoomAnswer, RoomWait};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;
use wz_session_core::session_timeouts::SessionTimeouts;

/// An outbound link with no room on any lane: every data message congests. It counts what
/// it is given to write.
struct FullLink {
    written: Arc<AtomicUsize>,
}

impl BoxedLinkDriver for FullLink {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        self.written.fetch_add(1, Ordering::SeqCst);
        LinkSendOutcome::Sent
    }
    fn wait_for_room(&self, _priority: Priority, _wait: RoomWait) -> RoomAnswer {
        RoomAnswer::at_once(LinkRoom::Congested)
    }
    fn open_blocking(&self) {}
    fn close(&self, _: wz_session_core::link::CloseWait) {}
}

/// An inbound link that never delivers, so the loop parks until woken.
struct SilentLink;

impl wz_runtime_tokio::LinkDriver for SilentLink {
    async fn open(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    async fn send(
        &mut self,
        _frame: &wz_runtime_tokio::TxFrame<'_>,
        _reliability: wz_runtime_tokio::Reliability,
    ) -> std::io::Result<()> {
        Ok(())
    }
    async fn close(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    async fn poll_event(&mut self) -> wz_runtime_tokio::LinkEvent {
        std::future::pending().await
    }
}

/// The runtime has one thread and its clock is paused (`start_paused`): the clock moves only once
/// every task is idle, so the loop has parked when the test's first sleep returns, and the yields
/// after the request move no clock at all, so nothing but the sender's request can bring the
/// loop round to release the link; no deadline of its own comes due.
#[tokio::test(start_paused = true)]
async fn a_blocking_message_on_a_congested_link_ends_the_running_session_without_a_close_frame() {
    let written = Arc::new(AtomicUsize::new(0));
    let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(FullLink {
        written: written.clone(),
    });
    let actions = new_session_actions(outbound, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    engine.process_event(SessionFsmUnicastEvent::OutboundStart);
    engine.process_event(SessionFsmUnicastEvent::LinkOpened);
    engine.process_event(SessionFsmUnicastEvent::InitAckReceived);
    engine.process_event(SessionFsmUnicastEvent::OpenAckReceived);
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established,
        "the walk to Established is this witness's premise, not its claim"
    );

    let loop_actions = actions.clone();
    let session = tokio::spawn(async move {
        let mut link = SilentLink;
        let clock = TokioTime::new();
        drive_session_until_terminal(
            &mut link,
            &loop_actions,
            &mut engine,
            None,
            &clock,
            &SessionTimeouts::spec_defaults(),
            |_| {},
        )
        .await
    });

    // Returns only once every task is idle: the loop has parked.
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert_eq!(
        actions.trace_snapshot().release_link,
        0,
        "nothing has ended the session yet"
    );
    let written_before = written.load(Ordering::SeqCst);

    // The sender is not the loop: a Declare (`QoSType::DECLARE`, `Block`)
    // sent from another task.
    let sender = actions.clone();
    tokio::task::spawn_blocking(move || sender.send_declare_keyexpr(1, "home/k"))
        .await
        .expect("sender task")
        .expect("the declare is refused by no gate of its own");

    // How many turns the test gives the woken loop to release the link: a guard on a
    // count, never on a clock.
    const WAKE_TURNS: usize = 64;
    for _ in 0..WAKE_TURNS {
        if actions.trace_snapshot().release_link > 0 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(
        actions.trace_snapshot().release_link,
        1,
        "the running loop did not end the session: the congestion close was staged and \
         never raised"
    );
    // A guard on the paused clock: a loop that never ends lets it run on to here.
    let outcome = tokio::time::timeout(Duration::from_secs(60), session)
        .await
        .expect("stalled waiting for the drive task to end")
        .expect("the drive task");
    assert!(
        matches!(outcome, DriverOutcome::Terminated),
        "the session reached its terminal state: {outcome:?}"
    );
    assert_eq!(
        actions.trace_snapshot().release_link,
        1,
        "and released its link"
    );
    assert_eq!(
        actions.trace_snapshot().send_close_frame_with_reason,
        0,
        "zenoh 1.10.2 deletes a transport it could not push a blocking message to, and \
         enqueues no Close frame on a pipeline that cannot take one"
    );
    assert_eq!(
        written.load(Ordering::SeqCst),
        written_before,
        "no byte was written to the link after the request"
    );
}

/// What the thread that wrote them was told on the link target: the binary's tests share the
/// process's logger, and each reads its own thread's.
struct ToldOfLinks;

thread_local! {
    static TOLD_OF_LINKS: std::cell::RefCell<Vec<(wz_session_core::diag::Level, String)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

impl wz_session_core::diag::Sink for ToldOfLinks {
    fn write(
        &self,
        level: wz_session_core::diag::Level,
        target: &str,
        args: std::fmt::Arguments<'_>,
    ) {
        if target == wz_session_core::diag::LINK_TARGET {
            TOLD_OF_LINKS.with_borrow_mut(|told| told.push((level, args.to_string())));
        }
    }

    fn flush(&self) {}
}

static LINK_LOGGER: wz_session_core::diag::Logger<ToldOfLinks> =
    wz_session_core::diag::Logger::new(ToldOfLinks);

/// A message that may not be dropped, lost as its wait for room ends, is told once as a warning on
/// the link target, with whether its session closes for it: by default it does, and under
/// `tx-expiry-keeps-session` it is kept. CONTROL: nothing is told before the send. Turned red by
/// an expiry that settles in silence (`SessionLinkActions::settle_blocking_expiry`).
#[tokio::test]
async fn a_blocking_message_lost_for_want_of_room_is_told_on_the_link_target() {
    use wz_session_core::diag::{install, set_level, Level};
    install(&LINK_LOGGER).expect("no other test of the binary installs a logger");
    set_level(Some(Level::Warn));
    for (keeps, ends) in [(false, "the session closes"), (true, "the session is kept")] {
        let mut params = fixture_session_init_params();
        params.tx_queue.expiry_keeps_session = keeps;
        let actions = new_session_actions(
            Arc::new(FullLink {
                written: Arc::default(),
            }),
            params,
            TokioTime::new(),
        )
        .expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        engine.process_event(SessionFsmUnicastEvent::OutboundStart);
        engine.process_event(SessionFsmUnicastEvent::LinkOpened);
        engine.process_event(SessionFsmUnicastEvent::InitAckReceived);
        engine.process_event(SessionFsmUnicastEvent::OpenAckReceived);
        assert_eq!(
            TOLD_OF_LINKS.take(),
            [],
            "CONTROL: nothing is told before the send"
        );
        let sent = actions.send_declare_keyexpr(1, "home/k");
        assert_eq!(
            sent.is_err(),
            keeps,
            "a kept session's sender is told: {sent:?}"
        );
        assert_eq!(actions.congestion_close_ordered(), !keeps);
        let told = TOLD_OF_LINKS.take();
        assert!(
            matches!(told.as_slice(), [(Level::Warn, text)] if text.ends_with(ends)),
            "one warning that says {ends:?}: {told:?}"
        );
    }
}

/// An outbound link whose every lane has room.
#[cfg(feature = "codec-push")]
struct RoomyLink;

#[cfg(feature = "codec-push")]
impl BoxedLinkDriver for RoomyLink {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        LinkSendOutcome::Sent
    }
    fn wait_for_room(&self, _priority: Priority, _wait: RoomWait) -> RoomAnswer {
        RoomAnswer::at_once(LinkRoom::Free)
    }
    fn open_blocking(&self) {}
    fn close(&self, _: wz_session_core::link::CloseWait) {}
}

/// A blocking sender that waits for its link's room before its send, holding nothing else, is
/// told to send where the link has room, and where the link has none is told its wait was spent
/// and settles nothing: the send it then makes as one whose wait was spent settles the expiry,
/// once, as every such send does, which closes the session, and the wait writes nothing to the
/// link. Once
/// the close is ordered the send answers for itself and the wait asks nothing. The CONTROL is the
/// link with room, whose session no close is ordered of. Turned red by a wait that answers room on
/// a congested link (the send would then wait out `wait_before_close` again under whatever its
/// sender holds), or by an expiry settled by the wait as well as by the send.
#[cfg(feature = "codec-push")]
#[tokio::test]
async fn a_wait_for_room_ahead_of_a_blocking_send_leaves_its_expiry_to_the_spent_send() {
    use wz_session_core::session_actions::RoomAsk;
    let established = |outbound: Arc<dyn BoxedLinkDriver + Send + Sync>| {
        let actions =
            new_session_actions(outbound, fixture_session_init_params(), TokioTime::new())
                .expect("the heap has room");
        {
            let mut engine = new_session_engine(&actions);
            engine.initialize().unwrap_or_else(|never| match never {});
            engine.process_event(SessionFsmUnicastEvent::OutboundStart);
            engine.process_event(SessionFsmUnicastEvent::LinkOpened);
            engine.process_event(SessionFsmUnicastEvent::InitAckReceived);
            engine.process_event(SessionFsmUnicastEvent::OpenAckReceived);
            assert_eq!(
                engine.get_current_state(),
                SessionFsmUnicastState::Established,
                "the walk to Established is this witness's premise, not its claim"
            );
        }
        actions
    };

    let roomy = established(Arc::new(RoomyLink));
    assert!(
        roomy.wait_for_wire_room(Priority::DEFAULT),
        "CONTROL: a link with room is sent to"
    );
    assert!(
        !roomy.congestion_close_ordered(),
        "CONTROL: and no close is ordered"
    );

    let written = Arc::new(AtomicUsize::new(0));
    let full = established(Arc::new(FullLink {
        written: written.clone(),
    }));
    let written_before = written.load(Ordering::SeqCst);
    assert!(
        !full.wait_for_wire_room(Priority::DEFAULT),
        "a link with no room within the wait is told its wait was spent"
    );
    assert!(
        !full.congestion_close_ordered(),
        "the wait settles nothing: the send it is spent for does"
    );
    full.set_room_ask(RoomAsk::Spent);
    full.send_declare_keyexpr(1, "home/k")
        .expect("the declare is refused by no gate of its own");
    assert!(
        full.congestion_close_ordered(),
        "the send whose wait was spent settles the expiry: the session's close is ordered"
    );
    assert_eq!(
        written.load(Ordering::SeqCst),
        written_before,
        "neither the wait nor the spent send wrote to the link"
    );
    assert!(
        full.wait_for_wire_room(Priority::DEFAULT),
        "once the close is ordered the send refuses itself, and the wait asks nothing"
    );
}
