// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311kw / R311kx — keepalive TX track tests.
//!
//! R311kw: every production TX path funnels through the
//! `SessionLinkActions::send_wire` seam, which marks the link's
//! `transmitted` column — zenoh-pico's `_z_transport_common_t._transmitted` flag (set on
//! every send in common/tx.c:98/153, consumed by the keepalive tasks
//! in unicast/lease.c:183/196 to suppress a KeepAlive when the line
//! already spoke). The mark tests pin that behaviour for the direct
//! primitive path AND the FSM action path.
//!
//! R311kx: the keepalive TX emitter ends the link's keepalive tick —
//! `check_keepalive_deadline` emits a bare MID 0x04 KeepAlive when the
//! line was silent for a whole tick of `adopted_lease / LEASE_EXPIRE_FACTOR`
//! (zenoh-pico `_zp_unicast_keep_alive_task_fn`, unicast/lease.c:172).
//! The checker tests pin the Inactive / WithinInterval / Emitted
//! verdicts and the adopted-min cadence; the loop test pins the
//! `drive_session_until_terminal` wiring (deadline arming + emit +
//! the lease-expiry interplay) over wall-clock-short leases, the R76b
//! loop-testing convention.
// Every test here reads the keepalive track, so a build without it has nothing to run.
#![cfg(feature = "transport-keepalive")]

use std::sync::Arc;

use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_fsm_unicast::{
    SessionFsmUnicastEvent as E, SessionFsmUnicastMachine, SessionFsmUnicastState as S,
};
use wz_runtime_tokio::session_glue::{
    new_session_actions, new_session_engine, BoxedLinkDriver, SessionActionsBinding,
    SessionLinkActions,
};
use wz_runtime_tokio_test_support::{fixture_session_init_params, NoopOutboundDriver};

fn fresh_setup() -> (
    Arc<SessionLinkActions>,
    SessionFsmUnicastMachine<SessionActionsBinding>,
) {
    let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopOutboundDriver::default());
    let actions = new_session_actions(outbound, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    (actions, engine)
}

/// Nothing has spoken at construction and no tick has ended: the
/// keepalive emitter's first tick counts from `established_at` (and
/// pre-Established there is no tick at all).
#[cfg(feature = "transport-keepalive")]
#[test]
fn the_line_has_not_spoken_at_construction() {
    let (actions, _engine) = fresh_setup();
    assert!(
        !actions.link.tx.transmitted.spoke(),
        "no TX has happened at construction"
    );
    assert_eq!(actions.link.fact_keepalive_tick_at(|slot| *slot), None);
}

/// The direct wire primitive (`send_close_with_reason`, the same
/// `send_wire` seam every Frame / Fragment / batch-flush emit routes
/// through) marks the line as spoken, and stamps nothing.
#[cfg(all(feature = "codec-close", feature = "transport-keepalive"))]
#[test]
fn close_emit_marks_the_line_spoken() {
    use wz_runtime_tokio::session_glue::CloseReason;
    let (actions, _engine) = fresh_setup();
    actions.send_close_with_reason(CloseReason::Generic);
    assert!(
        actions.link.tx.transmitted.spoke(),
        "CLOSE emit must mark the line (pico sets _transmitted on every t_msg send)"
    );
    assert_eq!(
        actions.link.fact_keepalive_tick_at(|slot| *slot),
        None,
        "a frame ends no tick"
    );
}

/// The FSM action path (SentInitSyn.onentry -> `send_init_syn`)
/// marks the line too — handshake t_msg emits count as line
/// activity exactly as pico's common/tx.c seam records them.
#[cfg(all(
    feature = "codec-init-body",
    feature = "session-unicast-open",
    feature = "transport-keepalive"
))]
#[test]
fn handshake_emit_marks_the_line_spoken() {
    let (actions, mut engine) = fresh_setup();
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    assert_eq!(engine.get_current_state(), S::SentInitSyn);
    assert!(
        actions.link.tx.transmitted.spoke(),
        "InitSyn emit must mark the line"
    );
}

// ── R311kx — keepalive TX emitter ──

#[cfg(feature = "transport-keepalive")]
mod keepalive_emitter {
    use super::*;
    use wz_runtime_core::TimeSource;
    use wz_runtime_tokio::session_glue::{
        check_keepalive_deadline, KeepAliveCheckOutcome, KeepAliveConf, SessionInitParams,
    };
    use wz_runtime_tokio_test_support::{drive_to_established, LifecycleRecordingDriver};
    use wz_session_core::policy::KeepAlivePace;
    use wz_session_core::policy_binding::PolicyValue;

    /// Recording variant of `fresh_setup`: the driver snapshot exposes
    /// every emitted wire frame so the tests can assert the bare MID
    /// 0x04 shape.
    fn recording_setup() -> (
        Arc<LifecycleRecordingDriver>,
        Arc<SessionLinkActions>,
        SessionFsmUnicastMachine<SessionActionsBinding>,
    ) {
        let recorder = Arc::new(LifecycleRecordingDriver::default());
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = recorder.clone();
        let actions =
            new_session_actions(outbound, fixture_session_init_params(), TokioTime::new())
                .expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        (recorder, actions, engine)
    }

    /// Pre-Established the emitter is dormant — pico spawns the
    /// keep-alive task only after `_z_open` completes.
    #[test]
    fn checker_inactive_pre_established() {
        let (_rec, actions, _engine) = recording_setup();
        let now = actions.clock.now_monotonic_ms();
        assert_eq!(
            check_keepalive_deadline(&actions, now),
            KeepAliveCheckOutcome::Inactive
        );
    }

    /// A silent tick (`adopted_lease / 3`) ending emits exactly one
    /// bare-header KeepAlive, and the next tick starts at the check, so a
    /// re-check inside it reports `WithinInterval`. The handshake spoke on
    /// the line before the session was established and is no speech in the
    /// first tick: the worker's start clears the mark it left.
    ///
    /// `now_ms` is parameterised (the R77 comparator-test convention), so
    /// idle time is simulated by passing a FUTURE check instant — the
    /// `TokioTime` epoch starts near 0, which saturates stamp
    /// back-dating to no-ops.
    #[test]
    fn idle_window_emits_one_keepalive_then_suppresses() {
        let (rec, actions, mut engine) = recording_setup();
        drive_to_established(&mut engine);
        let sends_before = rec.snapshot().sends.len();

        // 4_000 ms past the (real, near-epoch) baseline stamps: beyond
        // the 10_000/3 interval.
        let idle_check = actions.clock.now_monotonic_ms() + 4_000;
        assert_eq!(
            check_keepalive_deadline(&actions, idle_check),
            KeepAliveCheckOutcome::Emitted
        );
        let snap = rec.snapshot();
        assert_eq!(snap.sends.len(), sends_before + 1, "exactly one emit");
        assert_eq!(
            snap.sends.last().unwrap().0,
            vec![0x04],
            "KeepAlive = bare MID 0x04 header, zero-byte body (pico parity)"
        );
        assert_eq!(actions.trace_snapshot().send_keep_alive, 1);
        // The next tick started at the check, which is later than the REAL
        // clock instant: a check now is inside it and suppresses.
        assert_eq!(
            check_keepalive_deadline(&actions, actions.clock.now_monotonic_ms()),
            KeepAliveCheckOutcome::WithinInterval
        );
    }

    /// The KeepAlive of a session that accepted stays behind its OpenAck on the wire. The session
    /// is established once the OpenAck is queued, so a writer that has not run for a keepalive
    /// interval (a process that was stopped, a host short of CPU) holds both; a peer that reads
    /// the KeepAlive first is not established yet and ends the session. Both ends are machines
    /// this thread steps, the writer is this test, and the interval passes by the check's own
    /// argument, so the order that needs a starved host elsewhere is the only one here.
    #[cfg(all(
        feature = "transport-link-tcp",
        feature = "session-unicast-open",
        feature = "session-unicast-accept",
        feature = "codec-init-body",
        feature = "codec-open-body"
    ))]
    #[tokio::test]
    async fn the_first_keepalive_of_an_accepted_session_stays_behind_its_open_ack() {
        use std::sync::Mutex;
        use wz_runtime_tokio::session_glue::poll_and_dispatch_one;
        use wz_runtime_tokio::stream_link::{stream_outbound_channel, StreamWriteDriver};
        use wz_runtime_tokio::writer_queue::{InlineWrite, OutboundRx};
        use wz_runtime_tokio::{LinkEvent, RxFrame};
        use wz_runtime_tokio_test_support::QueueDriver;
        use wz_session_core::link::LinkSubject;

        /// A socket the sending thread can write to, as a TCP link's is.
        #[derive(Default)]
        struct Socket(Mutex<Vec<u8>>);
        impl InlineWrite for Socket {
            fn try_write(&self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().expect("socket").extend_from_slice(buf);
                Ok(buf.len())
            }
        }

        /// What the writer would write now, frame by frame.
        fn written(rx: &mut OutboundRx) -> Vec<u8> {
            std::iter::from_fn(|| rx.try_recv()).flatten().collect()
        }

        /// The batches of `wire`, each behind its two-byte length.
        fn batches(mut wire: &[u8]) -> Vec<Vec<u8>> {
            let mut batches = Vec::new();
            while let Some((len, rest)) = wire.split_first_chunk::<2>() {
                let (batch, rest) = rest.split_at(usize::from(u16::from_le_bytes(*len)));
                batches.push(batch.to_vec());
                wire = rest;
            }
            batches
        }

        async fn read(
            actions: &Arc<SessionLinkActions>,
            engine: &mut SessionFsmUnicastMachine<SessionActionsBinding>,
            batch: Vec<u8>,
        ) {
            let mut link = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(batch))]);
            let _ = poll_and_dispatch_one(&mut link, actions, engine).await;
        }

        for writes_inline in [false, true] {
            let (dialled, dialler, mut dialler_engine) = recording_setup();
            let (tx, mut writer) = stream_outbound_channel();
            let socket = Arc::new(Socket::default());
            let mut params = fixture_session_init_params();
            params.zid = [0x02; 4].into();
            let link = StreamWriteDriver::new(
                tx.clone(),
                Arc::new(std::sync::atomic::AtomicBool::new(false)),
                LinkSubject::UNKNOWN,
                None,
            );
            let acceptor = new_session_actions(Arc::new(link), params, TokioTime::new())
                .expect("the heap has room");
            let mut acceptor_engine = new_session_engine(&acceptor);
            acceptor_engine
                .initialize()
                .unwrap_or_else(|never| match never {});

            acceptor_engine.process_event(E::InboundStart);
            dialler_engine.process_event(E::OutboundStart);
            dialler_engine.process_event(E::LinkOpened);
            let sent = |at: usize| dialled.snapshot().sends[at].0.clone();
            read(&acceptor, &mut acceptor_engine, sent(0)).await;
            for batch in batches(&written(&mut writer)) {
                read(&dialler, &mut dialler_engine, batch).await;
            }
            assert_eq!(dialler_engine.get_current_state(), S::GotInitAck);
            if writes_inline {
                tx.set_inline_write(socket.clone());
            }

            // The OpenAck is queued and the writer does not run until the interval is over.
            read(&acceptor, &mut acceptor_engine, sent(1)).await;
            assert_eq!(acceptor_engine.get_current_state(), S::Established);
            let idle_check = acceptor.clock.now_monotonic_ms() + 4_000;
            assert_eq!(
                check_keepalive_deadline(&acceptor, idle_check),
                KeepAliveCheckOutcome::Emitted
            );

            let mut wire = std::mem::take(&mut *socket.0.lock().expect("socket"));
            assert_eq!(!wire.is_empty(), writes_inline, "who wrote the KeepAlive");
            wire.extend(written(&mut writer));
            let read_by_dialler = batches(&wire);
            assert_eq!(
                read_by_dialler.last().map(Vec::as_slice),
                Some([0x04].as_slice()),
                "CONTROL: the KeepAlive reached the wire"
            );
            for batch in read_by_dialler {
                read(&dialler, &mut dialler_engine, batch).await;
                assert_eq!(
                    dialler_engine.get_current_state(),
                    S::Established,
                    "written inline: {writes_inline}"
                );
            }
        }
    }

    /// The keepalive worker is the machine's duty for `Established` alone:
    /// its exit stops it, so a session in `Closing` sends no KeepAlive after
    /// its Close frame however long the line stays idle, and neither drive
    /// loop nor the pacer has a wake to arm for one. The Close also shuts the
    /// link's send gate as it is handed over, so nothing the link writes while
    /// it drains leaves behind the Close.
    #[test]
    fn keepalive_stops_when_the_session_leaves_established() {
        use wz_runtime_tokio::session_glue::keepalive_wake_deadline;
        let (rec, actions, mut engine) = recording_setup();
        drive_to_established(&mut engine);
        assert!(
            actions.link.keepalive_armed(),
            "Established entry starts the keepalive worker"
        );
        assert!(keepalive_wake_deadline(&actions).is_some());

        engine.process_event(E::SessionClose);
        assert_eq!(engine.get_current_state(), S::Closing);
        assert!(
            !actions.link.keepalive_armed(),
            "the exit from Established stops the keepalive worker"
        );
        assert!(
            !actions.link.tx.transport_available.is_open(),
            "the Close shut the send gate as it was handed over"
        );
        assert_eq!(
            keepalive_wake_deadline(&actions),
            None,
            "a stopped worker arms no wake"
        );

        // 4_000 ms is past the 10_000/3 interval that emits in Established.
        let idle_check = actions.clock.now_monotonic_ms() + 4_000;
        assert_eq!(
            check_keepalive_deadline(&actions, idle_check),
            KeepAliveCheckOutcome::Inactive
        );
        let keepalives = rec
            .snapshot()
            .sends
            .iter()
            .filter(|(bytes, _)| bytes == &vec![0x04])
            .count();
        assert_eq!(keepalives, 0, "no KeepAlive reached the wire in Closing");
        assert_eq!(actions.trace_snapshot().send_keep_alive, 0);
    }

    /// The cadence divides the ADOPTED window (R311kv min(local, peer)):
    /// a peer-advertised 3_000 ms lease makes the interval 1_000 ms, so
    /// a 2_000 ms idle line emits where the local-only 10_000/3 window
    /// would still suppress. Under every `keep-alive-pace` the build holds.
    #[test]
    fn cadence_uses_adopted_peer_lease_min() {
        for pace in paces_of_the_build() {
            let session = established_with(KeepAliveConf::PICO, pace);
            let actions = &session.actions;
            assert_eq!(
                check_keepalive_deadline(actions, session.not_after + 2_000),
                KeepAliveCheckOutcome::WithinInterval,
                "{pace:?}: local-only window: 2_000 < 10_000/3"
            );
            actions.fact_peer_open_lease_ms(|slot| *slot = Some(3_000));
            assert_eq!(
                check_keepalive_deadline(actions, session.not_before + 2_000),
                KeepAliveCheckOutcome::Emitted,
                "{pace:?}: adopted window: 2_000 >= 3_000/3"
            );
        }
    }

    /// Every `keep-alive-pace` the build's domain holds: `tick` in each, and `after-last-send`
    /// where the session core carries it.
    fn paces_of_the_build() -> impl Iterator<Item = KeepAlivePace> {
        [KeepAlivePace::Tick, KeepAlivePace::AfterLastSend]
            .into_iter()
            .filter(|pace| <KeepAlivePace as PolicyValue>::DOMAIN.contains(*pace))
    }

    /// The fixture's parameters under `keep_alive` and `pace`.
    fn params_paced_by(keep_alive: KeepAliveConf, pace: KeepAlivePace) -> SessionInitParams {
        let mut params = SessionInitParams {
            keep_alive,
            ..fixture_session_init_params()
        };
        params
            .policy
            .select_keep_alive_pace(pace)
            .expect("a pace of `paces_of_the_build`");
        params
    }

    /// An established session at the start of a silence its keepalive counts from, which began
    /// between the two readings of its clock: a check timed from `not_after` is no later than its
    /// interval, and one from `not_before` no earlier, however long the test took to run.
    struct Silent {
        actions: Arc<SessionLinkActions>,
        not_after: u64,
        not_before: u64,
    }

    /// A [`Silent`] session built with `keep_alive` and `pace` over the fixture's other
    /// parameters. Under `tick` the opening tick ends at the establishment: the line was silent in
    /// it, so its KeepAlive goes and the next tick starts at the check. Under `after-last-send` the
    /// line's last send is its handshake's, and nothing is owed yet.
    fn established_with(keep_alive: KeepAliveConf, pace: KeepAlivePace) -> Silent {
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> =
            Arc::new(LifecycleRecordingDriver::default());
        let actions = new_session_actions(
            outbound,
            params_paced_by(keep_alive, pace),
            TokioTime::new(),
        )
        .expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        let not_after = actions.clock.now_monotonic_ms();
        drive_to_established(&mut engine);
        let not_before = actions.clock.now_monotonic_ms();
        // Under `after-last-send` an instant no later than the silence's start, so that a slow run
        // is not taken for an interval of silence.
        let (at, opening) = match pace {
            KeepAlivePace::Tick => (not_before, KeepAliveCheckOutcome::Emitted),
            KeepAlivePace::AfterLastSend => (not_after, KeepAliveCheckOutcome::WithinInterval),
        };
        assert_eq!(
            check_keepalive_deadline(&actions, at),
            opening,
            "CONTROL: {pace:?} at the establishment"
        );
        Silent {
            actions,
            not_after,
            not_before,
        }
    }

    /// The two originals divide different leases by different numbers, and the session
    /// keeps the one it was given. zenoh divides its OWN lease by `keep_alive`, so a peer
    /// that advertises less moves nothing; zenoh-pico divides the ADOPTED lease, so it does.
    /// The 10_000 ms lease of the fixture is 2_500 ms in four and 3_333 ms in three, and
    /// the peer's 3_000 ms is 1_000 ms in three.
    #[test]
    fn the_interval_is_the_sessions_own_share_of_the_lease_it_divides() {
        for pace in paces_of_the_build() {
            let session = established_with(KeepAliveConf::ZENOH, pace);
            let zenoh = &session.actions;
            assert_eq!(zenoh.keepalive_interval_ms(), 2_500);
            zenoh.fact_peer_open_lease_ms(|slot| *slot = Some(3_000));
            assert_eq!(
                zenoh.keepalive_interval_ms(),
                2_500,
                "a zenoh session divides its own lease, whatever the peer advertised"
            );
            assert_eq!(
                check_keepalive_deadline(zenoh, session.not_before + 2_600),
                KeepAliveCheckOutcome::Emitted,
                "{pace:?}: 2_600 ms idle is past the 2_500 ms interval"
            );

            // Control: the same peer lease under pico's division moves the interval, so the
            // 2_500 above is the basis and not an interval nothing could have moved.
            let session = established_with(KeepAliveConf::PICO, pace);
            let pico = &session.actions;
            assert_eq!(pico.keepalive_interval_ms(), 3_333);
            pico.fact_peer_open_lease_ms(|slot| *slot = Some(3_000));
            assert_eq!(pico.keepalive_interval_ms(), 1_000);
            assert_eq!(
                check_keepalive_deadline(pico, session.not_after + 900),
                KeepAliveCheckOutcome::WithinInterval,
                "{pace:?}: 900 ms idle is inside pico's 1_000 ms interval"
            );
        }
    }

    /// A driver with a queue between the hand-over of a frame and its write: it
    /// reports when its writer last finished a write, which the test sets.
    struct QueuedDriver {
        ms_since_write: std::sync::Mutex<Option<u64>>,
    }

    impl BoxedLinkDriver for QueuedDriver {
        fn send_blocking(
            &self,
            _bytes: &[u8],
            _reliability: wz_runtime_tokio::Reliability,
        ) -> wz_runtime_tokio::session_glue::LinkSendOutcome {
            wz_runtime_tokio::session_glue::LinkSendOutcome::Sent
        }
        fn reports_wire_writes(&self) -> bool {
            true
        }
        fn ms_since_wire_write(&self) -> Option<u64> {
            *self.ms_since_write.lock().unwrap()
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    fn queued_setup(
        ms_since_write: Option<u64>,
    ) -> (
        Arc<QueuedDriver>,
        Arc<SessionLinkActions>,
        SessionFsmUnicastMachine<SessionActionsBinding>,
    ) {
        let driver = Arc::new(QueuedDriver {
            ms_since_write: std::sync::Mutex::new(ms_since_write),
        });
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = driver.clone();
        let actions =
            new_session_actions(outbound, fixture_session_init_params(), TokioTime::new())
                .expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        (driver, actions, engine)
    }

    /// A frame handed to a link that has a queue is not line activity: only the
    /// writer's own report of a finished write moves the keepalive deadline. A
    /// non-control emit (CLOSE, at background priority) must leave the line
    /// unmarked on such a link, where the same emit marks it on an inline link
    /// (`close_emit_marks_the_line_spoken`).
    #[cfg(feature = "codec-close")]
    #[test]
    fn a_handover_to_a_queued_link_does_not_stamp_the_line() {
        use wz_runtime_tokio::session_glue::CloseReason;
        let (_driver, actions, _engine) = queued_setup(None);
        actions.send_close_with_reason(CloseReason::Generic);
        assert!(
            !actions.link.tx.transmitted.spoke(),
            "a frame still in the writer's queue has not spoken on the line"
        );
    }

    /// The wake deadline follows the driver's write report: a write that finished
    /// just now pushes the next keepalive a full interval out, and a link that
    /// reports an old write (its writer stuck behind data) leaves it at the
    /// establishment baseline, so the emitter fires.
    #[test]
    fn the_wake_deadline_follows_the_drivers_write_report() {
        use wz_runtime_tokio::session_glue::keepalive_wake_deadline;
        let (driver, actions, mut engine) = queued_setup(None);
        drive_to_established(&mut engine);
        let established = keepalive_wake_deadline(&actions).expect("armed once established");

        // The writer finished a write 0 ms ago: the deadline moves past the
        // establishment baseline, to at least now + interval.
        *driver.ms_since_write.lock().unwrap() = Some(0);
        std::thread::sleep(std::time::Duration::from_millis(20));
        let after_write = keepalive_wake_deadline(&actions).expect("still armed");
        assert!(
            after_write > established,
            "a fresh write must defer the keepalive: {after_write} vs {established}"
        );

        // A write the writer finished long ago (older than the session): the
        // establishment baseline wins and the deadline falls back to it.
        *driver.ms_since_write.lock().unwrap() = Some(3_600_000);
        assert_eq!(
            keepalive_wake_deadline(&actions),
            Some(established),
            "an old write report must not defer the keepalive"
        );
    }

    /// A link that carries its best-effort frames on a companion the peer leases
    /// on its own (a QUIC datagram companion): the companion has not written, and
    /// every urgent message is recorded with the class it was sent for.
    struct CompanionDriver {
        urgent: std::sync::Mutex<Vec<(Vec<u8>, wz_runtime_tokio::Reliability)>>,
    }

    impl BoxedLinkDriver for CompanionDriver {
        fn send_blocking(
            &self,
            _bytes: &[u8],
            _reliability: wz_runtime_tokio::Reliability,
        ) -> wz_runtime_tokio::session_glue::LinkSendOutcome {
            wz_runtime_tokio::session_glue::LinkSendOutcome::Sent
        }
        fn send_urgent(
            &self,
            bytes: &[u8],
            reliability: wz_runtime_tokio::Reliability,
        ) -> wz_runtime_tokio::session_glue::LinkSendOutcome {
            self.urgent
                .lock()
                .unwrap()
                .push((bytes.to_vec(), reliability));
            wz_runtime_tokio::session_glue::LinkSendOutcome::Sent
        }
        fn reports_wire_writes(&self) -> bool {
            true
        }
        fn carries_apart(&self, class: wz_runtime_tokio::Reliability) -> bool {
            class == wz_runtime_tokio::Reliability::BestEffort
        }
        fn ms_since_wire_write_for(&self, _class: wz_runtime_tokio::Reliability) -> Option<u64> {
            None
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    /// The companion is kept alive by its own clock, as upstream's companion link
    /// writes its own KeepAlive: a control frame on the link's streams in the tick
    /// holds back the link's keepalive and not the companion's, whose keepalive
    /// goes with its own class and is no speech on the link's line. Once the link
    /// is silent for a tick too, each gets one. Under `tick`, whose mark the frame leaves; a pace
    /// after the last send reads the send's own time
    /// ([`a_companion_gets_its_own_keepalive_after_a_silence`]).
    #[test]
    fn a_companion_is_kept_alive_by_its_own_clock() {
        use wz_runtime_tokio::Reliability;
        let driver = Arc::new(CompanionDriver {
            urgent: std::sync::Mutex::new(Vec::new()),
        });
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = driver.clone();
        let params = params_paced_by(KeepAliveConf::PICO, KeepAlivePace::Tick);
        let actions =
            new_session_actions(outbound, params, TokioTime::new()).expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        drive_to_established(&mut engine);

        // Past the 10_000/3 interval from establishment, with a control frame on
        // the streams in the tick that ends.
        let idle_check = actions.clock.now_monotonic_ms() + 4_000;
        actions.link.tx.transmitted.mark();
        assert_eq!(
            check_keepalive_deadline(&actions, idle_check),
            KeepAliveCheckOutcome::Emitted
        );
        assert_eq!(
            *driver.urgent.lock().unwrap(),
            vec![(vec![0x04], Reliability::BestEffort)],
            "the companion's keepalive alone, on the companion"
        );
        assert_eq!(
            actions.link.fact_keepalive_tick_at(|slot| *slot),
            Some(idle_check),
            "the link's tick ended at the check, without a keepalive"
        );
        assert_eq!(actions.trace_snapshot().send_keep_alive, 1);

        // A tick later both lines were silent: one each, so the companion's
        // keepalive was no speech on the link's line.
        assert_eq!(
            check_keepalive_deadline(&actions, idle_check + 4_000),
            KeepAliveCheckOutcome::Emitted
        );
        assert_eq!(
            driver.urgent.lock().unwrap()[1..],
            [
                (vec![0x04], Reliability::Reliable),
                (vec![0x04], Reliability::BestEffort)
            ],
            "the link's keepalive on the streams, the companion's on the companion"
        );
    }

    /// Under every `keep-alive-pace` the build holds, a link and a companion both silent for an
    /// interval get a KeepAlive each, on its own line. Turned red by a companion judged by the
    /// link's sends, or a KeepAlive of the companion's sent on the link.
    #[test]
    fn a_companion_gets_its_own_keepalive_after_a_silence() {
        use wz_runtime_tokio::Reliability;
        for pace in paces_of_the_build() {
            let driver = Arc::new(CompanionDriver {
                urgent: std::sync::Mutex::new(Vec::new()),
            });
            let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = driver.clone();
            let params = params_paced_by(KeepAliveConf::PICO, pace);
            let actions =
                new_session_actions(outbound, params, TokioTime::new()).expect("the heap has room");
            let mut engine = new_session_engine(&actions);
            engine.initialize().unwrap_or_else(|never| match never {});
            drive_to_established(&mut engine);
            let idle_check = actions.clock.now_monotonic_ms() + 4_000;
            assert_eq!(
                check_keepalive_deadline(&actions, idle_check),
                KeepAliveCheckOutcome::Emitted
            );
            assert_eq!(
                *driver.urgent.lock().unwrap(),
                [
                    (vec![0x04], Reliability::Reliable),
                    (vec![0x04], Reliability::BestEffort)
                ],
                "{pace:?}: one each"
            );
        }
    }

    /// Wire self-parity: the emitted frame parses back as a KeepAlive on
    /// the inbound side and resets the receiver's lease stamp — the
    /// full liveness round trip the emitter exists for.
    #[cfg(feature = "codec-keep-alive")]
    #[test]
    fn emitted_keepalive_parses_inbound_and_stamps_lease() {
        let (rec, actions, mut engine) = recording_setup();
        drive_to_established(&mut engine);
        let idle_check = actions.clock.now_monotonic_ms() + 4_000;
        assert_eq!(
            check_keepalive_deadline(&actions, idle_check),
            KeepAliveCheckOutcome::Emitted
        );
        let wire = rec.snapshot().sends.last().unwrap().0.clone();

        let (receiver_actions, _engine2) = fresh_setup();
        assert!(receiver_actions
            .link
            .fact_last_inbound_at(|slot| *slot)
            .is_none());
        receiver_actions
            .handle_inbound(&wire)
            .expect("emitted KeepAlive must parse");
        assert!(
            receiver_actions
                .link
                .fact_last_inbound_at(|slot| *slot)
                .is_some(),
            "inbound KeepAlive resets the receiver's lease window"
        );
    }

    /// Loop wiring over wall-clock-short leases (the R76b convention): an
    /// Established session whose link never speaks (PendingDriver) must
    /// keep emitting KeepAlives at lease/3 cadence from the loop's own
    /// deadline arming, and the lease deadline must still fire (the
    /// R311kw-carried wake-arming fix: the pre-kx loop armed from
    /// `last_inbound_at` alone, so with no peer KeepAlive this
    /// test would block on the link poll forever).
    #[tokio::test]
    async fn drive_loop_emits_keepalives_and_expires_silent_peer() {
        use std::sync::Mutex;
        use wz_runtime_tokio::session_glue::{
            drive_session_until_terminal, IterationEvent, LeaseCheckOutcome, SessionTimeouts,
        };
        use wz_runtime_tokio::LinkDriver;
        use wz_session_core::link::LinkEvent;
        use wz_session_core::reliability::Reliability;
        use wz_session_core::session_init_params::SessionInitParams;

        /// Link that never produces an event: the acceptor-side poll
        /// pends forever, so every loop wake comes from the deadline arm.
        struct PendingDriver;
        impl LinkDriver for PendingDriver {
            async fn open(&mut self) -> std::io::Result<()> {
                Ok(())
            }
            async fn send(
                &mut self,
                _frame: &wz_runtime_tokio::TxFrame<'_>,
                _reliability: Reliability,
            ) -> std::io::Result<()> {
                Ok(())
            }
            async fn close(&mut self) -> std::io::Result<()> {
                Ok(())
            }
            async fn poll_event(&mut self) -> LinkEvent {
                std::future::pending().await
            }
        }

        let params = SessionInitParams {
            // 300 ms lease -> 100 ms keepalive interval: 2+ emits before
            // the silent peer expires the session.
            lease_ms: 300,
            ..fixture_session_init_params()
        };
        let recorder = Arc::new(LifecycleRecordingDriver::default());
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = recorder.clone();
        let clock = TokioTime::new();
        let actions = new_session_actions(outbound, params, clock).expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        drive_to_established(&mut engine);

        let mut driver = PendingDriver;
        let keepalive_emits = Arc::new(Mutex::new(0u32));
        let lease_expired = Arc::new(Mutex::new(0u32));
        let ka_for_cb = keepalive_emits.clone();
        let lease_for_cb = lease_expired.clone();
        let outcome = drive_session_until_terminal(
            &mut driver,
            &actions,
            &mut engine,
            // Iteration cap bounds the test if the FSM lingers in
            // Closing after the lease expiry.
            Some(16),
            &clock,
            &SessionTimeouts::spec_defaults(),
            |event| match event {
                IterationEvent::KeepAlive(KeepAliveCheckOutcome::Emitted) => {
                    *ka_for_cb.lock().unwrap() += 1;
                }
                IterationEvent::Lease(LeaseCheckOutcome::Expired) => {
                    *lease_for_cb.lock().unwrap() += 1;
                }
                _ => {}
            },
        )
        .await;
        let _ = outcome; // Terminated or IterationLimit — both bounded.

        assert!(
            *keepalive_emits.lock().unwrap() >= 2,
            "a silent link must produce >= 2 cadence emits inside one lease window, got {}",
            *keepalive_emits.lock().unwrap()
        );
        assert_eq!(
            *lease_expired.lock().unwrap(),
            1,
            "the silent peer still expires the session (TX liveness does not mask RX silence)"
        );
        let keepalive_frames = recorder
            .snapshot()
            .sends
            .iter()
            .filter(|(bytes, _)| bytes == &vec![0x04])
            .count();
        assert!(
            keepalive_frames >= 2,
            "the emits reached the wire as bare 0x04 frames, got {keepalive_frames}"
        );
    }

    /// A link that is readable at every call and never suspends on its own: a session with an
    /// endless backlog. It counts the events it hands out and, at `notify_at`, wakes a task
    /// that was waiting, which stands for any other task of the thread (another session's
    /// timer, say) becoming ready in the middle of the backlog.
    #[cfg(feature = "codec-keep-alive")]
    struct FloodDriver {
        handed_out: Arc<std::sync::atomic::AtomicUsize>,
        total: usize,
        notify_at: usize,
        wake: Arc<tokio::sync::Notify>,
    }

    #[cfg(feature = "codec-keep-alive")]
    impl wz_runtime_tokio::LinkDriver for FloodDriver {
        async fn open(&mut self) -> std::io::Result<()> {
            Ok(())
        }
        async fn send(
            &mut self,
            _frame: &wz_runtime_tokio::TxFrame<'_>,
            _reliability: wz_session_core::reliability::Reliability,
        ) -> std::io::Result<()> {
            Ok(())
        }
        async fn close(&mut self) -> std::io::Result<()> {
            Ok(())
        }
        async fn poll_event(&mut self) -> wz_session_core::link::LinkEvent {
            use wz_session_core::link::{LinkEvent, LostCause, RxFrame};
            let n = self
                .handed_out
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                + 1;
            if n == self.notify_at {
                self.wake.notify_one();
            }
            if n > self.total {
                return LinkEvent::Lost {
                    cause: LostCause::PeerClosed,
                };
            }
            // A KeepAlive from the peer: one event of one unit, valid in Established.
            LinkEvent::Rx(RxFrame::new(vec![0x04]))
        }
    }

    /// What the thread's other task sees: how many events of the flood had been handed out when
    /// it first ran, after it was woken at `notify_at`.
    #[cfg(feature = "codec-keep-alive")]
    async fn handed_out_when_the_other_task_ran<F, Fut>(
        driver_runs: F,
        total: usize,
        notify_at: usize,
    ) -> usize
    where
        F: FnOnce(FloodDriver) -> Fut,
        Fut: core::future::Future<Output = ()>,
    {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let handed_out = Arc::new(AtomicUsize::new(0));
        let seen = Arc::new(AtomicUsize::new(0));
        let wake = Arc::new(tokio::sync::Notify::new());
        let other = {
            let (handed_out, seen, wake) = (handed_out.clone(), seen.clone(), wake.clone());
            tokio::spawn(async move {
                wake.notified().await;
                seen.store(handed_out.load(Ordering::SeqCst), Ordering::SeqCst);
            })
        };
        let driver = FloodDriver {
            handed_out,
            total,
            notify_at,
            wake,
        };
        driver_runs(driver).await;
        other.await.expect("the other task ends");
        seen.load(Ordering::SeqCst)
    }

    /// The property Layer E7s depends on, without a clock or a loaded machine: while a session
    /// has a backlog, a task that becomes ready on its thread runs within one turn of that
    /// session, which is `TURN_UNIT_BUDGET` (8) units, and not when the backlog is gone. One
    /// thread, one endless flood of one-unit events, a second task woken at the thousandth.
    #[cfg(feature = "codec-keep-alive")]
    #[tokio::test]
    async fn a_task_that_wakes_during_a_backlog_runs_within_one_turn() {
        use wz_runtime_tokio::session_glue::{drive_session_until_terminal, SessionTimeouts};
        const TOTAL: usize = 20_000;
        const NOTIFY_AT: usize = 1_000;
        const TURN_UNITS: usize = 8;

        let (_rec, actions, mut engine) = recording_setup();
        drive_to_established(&mut engine);
        let clock = TokioTime::new();
        let seen = handed_out_when_the_other_task_ran(
            |mut driver| async move {
                let _ = drive_session_until_terminal(
                    &mut driver,
                    &actions,
                    &mut engine,
                    Some(2 * TOTAL),
                    &clock,
                    &SessionTimeouts::spec_defaults(),
                    |_| {},
                )
                .await;
            },
            TOTAL,
            NOTIFY_AT,
        )
        .await;
        assert!(
            seen >= NOTIFY_AT,
            "the other task ran before it was woken: {seen}"
        );
        assert!(
            seen - NOTIFY_AT <= TURN_UNITS,
            "the other task was woken at event {NOTIFY_AT} and ran at event {seen}: the backlog \
             kept the thread for {} events, more than one turn of {TURN_UNITS}",
            seen - NOTIFY_AT
        );
    }

    /// The control of the test above: the same flood and the same second task, driven by a bare
    /// loop that takes the next event and does nothing else. The link never suspends, so the
    /// second task runs only when the flood is over. This is what proves that what lets it run in
    /// the test above is the session loop's yield and not the link's behaviour.
    #[cfg(feature = "codec-keep-alive")]
    #[tokio::test]
    async fn without_the_loops_yield_the_same_flood_keeps_the_thread() {
        use wz_runtime_tokio::LinkDriver;
        const TOTAL: usize = 20_000;
        const NOTIFY_AT: usize = 1_000;
        let seen = handed_out_when_the_other_task_ran(
            |mut driver| async move {
                loop {
                    if matches!(
                        driver.poll_event().await,
                        wz_session_core::link::LinkEvent::Lost { .. }
                    ) {
                        break;
                    }
                }
            },
            TOTAL,
            NOTIFY_AT,
        )
        .await;
        assert!(
            seen > TOTAL,
            "the second task ran at event {seen}, inside the flood of {TOTAL}: the link yields \
             by itself, so the test above would prove nothing"
        );
    }
}
