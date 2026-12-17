// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311eu — `connect_and_open_session` brings an Initiator session up to
//! Established against an in-process wz acceptor, both over the R311et link
//! pipeline.
//!
//! This is the first IN-PROCESS wz<->wz handshake-to-Established test:
//! existing wz<->wz coverage spawns two wz-ap-demo binaries (Layer E). Here
//! both peers run in one process over a loopback TcpStream, so the lib-level
//! Initiator open path (`dial_locator` -> `wire_tcp_stream` ->
//! `SessionLinkActions` -> drive to Established) is exercised directly
//! without the demo binary.
//!
//! Both session engines are Lua-backed and therefore `!Send`, so neither is
//! spawned onto a worker — they run concurrently on the current task via
//! `tokio::join!` (the internal `writer_task`s, which are `Send`, run on the
//! multi-thread workers). The acceptor side is assembled inline from the
//! same production pieces (no public accept helper this round — that pairing
//! lands when the demo de-dups onto the pipeline, R311ev). Both loops are
//! bounded by an iteration cap so a handshake regression fails fast instead
//! of hanging.

use std::time::{Duration, Instant};

use tokio::net::TcpListener;

use wz_runtime_tokio::link_pipeline::wire_tcp_stream;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_fsm_unicast::SessionFsmUnicastEvent as E;
use wz_runtime_tokio::session_glue::{
    new_session_actions, new_session_engine, poll_and_dispatch_one, DriverLoopOutcome,
};
use wz_runtime_tokio::session_open::{
    connect_and_open_session, dial_locator, initiate_and_open_session, open_within, DialConfig,
    OpenError, OpenedSession, DEFAULT_OPEN_TICK_MS, OPEN_TIMEOUT,
};
use wz_runtime_tokio_test_support::fixture_session_init_params;
use wz_session_core::locator::parse_any_locator;

const ITER_CAP: usize = 64;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connect_and_open_reaches_established_against_wz_acceptor() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");

    // ── Acceptor side: accept -> wire -> InboundStart -> drive to
    //    Established, assembled inline from the production pieces. Driven
    //    concurrently with the initiator on the current task (engine !Send).
    let acceptor_fut = async move {
        let (stream, _peer) = listener.accept().await.expect("accept");
        let (mut inbound, outbound, writer_handle) = wire_tcp_stream(stream);

        let mut params = fixture_session_init_params();
        params.zid = [0x02; 4].into(); // distinct zid from the initiator
        let actions =
            new_session_actions(outbound, params, TokioTime::new()).expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        engine.process_event(E::InboundStart);

        let mut iter = 0usize;
        while actions.trace_snapshot().record_established_at < 1 {
            assert!(
                !engine.is_in_final_state(),
                "acceptor reached terminal before Established"
            );
            assert!(
                iter < ITER_CAP,
                "acceptor did not reach Established in budget"
            );
            iter += 1;
            if let DriverLoopOutcome::LinkLost(cause) =
                poll_and_dispatch_one(&mut inbound, &actions, &mut engine).await
            {
                panic!("acceptor link lost mid-handshake: {cause:?}");
            }
        }
        // Return the established count + the writer handle in a tuple (a
        // tuple is not itself a future, unlike a bare handle) so the handle
        // stays alive across `join!` — the initiator still needs the
        // acceptor's OpenAck on the wire.
        (
            actions.trace_snapshot().record_established_at,
            writer_handle,
        )
    };

    // ── Initiator side: the lib open path under test.
    let locator = parse_any_locator(&format!("tcp/{addr}")).expect("parse loopback locator");
    let mut params = fixture_session_init_params();
    params.zid = [0x01; 4].into();
    // The dial future is held across `join!`, so bind the cert-free config to
    // a `let` to outlive the `&` borrow (idiomatic borrow-across-await).
    let cfg = DialConfig::default();
    let initiator_fut = connect_and_open_session(
        locator,
        params,
        &cfg,
        TokioTime::new(),
        Some(ITER_CAP),
        DEFAULT_OPEN_TICK_MS,
    );

    let ((acc_established, _acceptor_writer), opened) = tokio::join!(acceptor_fut, initiator_fut);
    let opened = opened.expect("initiator reaches Established");
    assert!(
        opened.actions.trace_snapshot().record_established_at >= 1,
        "initiator OpenedSession is Established"
    );
    assert!(acc_established >= 1, "acceptor also reached Established");
}

/// A far end that accepts one connection and never answers the InitSyn. It holds the stream past
/// every bound the tests below set, so what ends an open is a bound and not a peer-closed link.
async fn silent_acceptor() -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let held = tokio::spawn(async move {
        let (stream, _peer) = listener.accept().await.expect("accept");
        tokio::time::sleep(Duration::from_secs(6)).await;
        drop(stream);
    });
    (addr, held)
}

/// Drive `open` and require that it has not ended at `pending_at`, then that it has ended by
/// `given_up_by`, both read from the first poll; the answer it gave.
async fn ended_between<F>(
    open: F,
    pending_at: Duration,
    given_up_by: Duration,
) -> Result<OpenedSession, OpenError>
where
    F: std::future::Future<Output = Result<OpenedSession, OpenError>>,
{
    let started = Instant::now();
    tokio::pin!(open);
    tokio::select! {
        ended = &mut open => panic!(
            "the open ended after {:?}, before {pending_at:?}: {:?}",
            started.elapsed(),
            ended.err()
        ),
        _ = tokio::time::sleep(pending_at) => {}
    }
    tokio::time::timeout(given_up_by.saturating_sub(started.elapsed()), &mut open)
        .await
        .unwrap_or_else(|_| panic!("the open was still pending at {given_up_by:?}"))
}

/// `transport/unicast/open_timeout` above two seconds: an open held to three seconds against a
/// far end that never answers is still waiting at two and a half, and has been given up, naming
/// its bound, by three and a half. Upstream holds one open, its dial and its handshake, to that
/// bound and to no shorter window (`io/zenoh-transport/src/unicast/manager.rs` @
/// `tokio::time::timeout(self.config.unicast.open_timeout, async {`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_held_to_three_seconds_waits_past_two_and_ends_at_its_bound() {
    let bound = Duration::from_secs(3);
    let (addr, held) = silent_acceptor().await;
    let locator = parse_any_locator(&format!("tcp/{addr}")).expect("parse loopback locator");
    let config = DialConfig::default().with_open_timeout(bound);

    let result = ended_between(
        connect_and_open_session(
            locator,
            fixture_session_init_params(),
            &config,
            TokioTime::new(),
            None,
            DEFAULT_OPEN_TICK_MS,
        ),
        Duration::from_millis(2_500),
        Duration::from_millis(3_500),
    )
    .await;

    match result {
        Err(OpenError::OpenTimeout(stated)) => assert_eq!(stated, bound),
        Err(other) => panic!("expected the open's bound to end it, got {other:?}"),
        Ok(_) => panic!("a silent peer must not reach Established"),
    }
    held.abort();
}

/// The handshake's own bound is the one its node states: a link handed in with a three-second
/// bound (`DialConfig::handshake_timeouts`) and no clock around it is still in its handshake at
/// two and a half seconds, and the session machine gives it up by three and a half, as a
/// handshake timeout. The InitAck and the OpenAck wait on that one bound, as zenoh-pico's two
/// receives wait on one deadline (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `z_clock_advance_ms(&recv_deadline, Z_TRANSPORT_CONNECT_TIMEOUT);`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_handshake_held_to_its_stated_bound_waits_past_two_seconds() {
    use wz_runtime_tokio::session_open::{initiate_and_open_session_with_staging, SessionOffer};

    let bound = Duration::from_secs(3);
    let (addr, held) = silent_acceptor().await;
    let locator = parse_any_locator(&format!("tcp/{addr}")).expect("parse loopback locator");
    let config = DialConfig::default().with_open_timeout(bound);
    assert_eq!(config.handshake_timeouts().opening_ms, 3_000);
    let link = dial_locator(locator, &config).await.expect("dial loopback");

    let result = ended_between(
        initiate_and_open_session_with_staging(
            link,
            fixture_session_init_params(),
            SessionOffer::universal(),
            wz_runtime_tokio::session_glue::MadeIn::default(),
            |_actions| Ok(()),
            TokioTime::new(),
            None,
            DEFAULT_OPEN_TICK_MS,
            config.handshake_timeouts(),
        ),
        Duration::from_millis(2_500),
        Duration::from_millis(3_500),
    )
    .await;

    match result {
        Err(OpenError::HandshakeTimeout) => {}
        Err(other) => panic!("expected the handshake's bound to end it, got {other:?}"),
        Ok(_) => panic!("a silent peer must not reach Established"),
    }
    held.abort();
}

/// `transport/unicast/open_timeout`, read off the clock: one open of an endpoint, its dial and
/// its handshake, ends at the open's bound. Against a peer that accepts the connection and never
/// answers the InitSyn, an open bounded at 300 ms gives up then, naming the bound, well before
/// the ten seconds a handshake handed in with no bound of its own waits. A dial config states
/// upstream's ten seconds until a node states another.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_that_does_not_complete_ends_at_the_open_bound() {
    assert_eq!(DialConfig::default().open_timeout, OPEN_TIMEOUT);
    assert_eq!(OPEN_TIMEOUT, std::time::Duration::from_secs(10));
    let bound = std::time::Duration::from_millis(300);
    let config = DialConfig::default().with_open_timeout(bound);
    assert_eq!(config.open_timeout, bound);

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let acceptor = tokio::spawn(async move {
        let (stream, _peer) = listener.accept().await.expect("accept");
        tokio::time::sleep(std::time::Duration::from_secs(6)).await;
        drop(stream);
    });
    let locator = parse_any_locator(&format!("tcp/{addr}")).expect("parse loopback locator");

    let started = std::time::Instant::now();
    let result = open_within(config.open_timeout, async {
        let dialed = dial_locator(locator, &config)
            .await
            .map_err(OpenError::Dial)?;
        initiate_and_open_session(
            dialed,
            fixture_session_init_params(),
            TokioTime::new(),
            None,
            DEFAULT_OPEN_TICK_MS,
        )
        .await
    })
    .await;
    let spent = started.elapsed();

    match result {
        Err(OpenError::OpenTimeout(stated)) => assert_eq!(stated, bound),
        Err(other) => panic!("expected the open's bound to end it, got {other:?}"),
        Ok(_) => panic!("a silent peer must not reach Established"),
    }
    assert!(
        spent >= bound && spent < std::time::Duration::from_secs(2),
        "the open ended after {spent:?}: at its bound, before the handshake's window"
    );
    acceptor.abort();
}

/// R311kc — a peer whose InitAck ENLARGES a size parameter beyond our
/// InitSyn advertisement must surface the typed
/// [`OpenError::InitAckCapsRejected`] (zenoh-pico
/// `_Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION` parity, unicast/transport.c:
/// 123-140), not fold into `Terminal` or hang to the handshake timeout.
/// The fake acceptor speaks raw length-prefixed wire (`StreamEnvelope`:
/// u16 LE prefix + payload): it drains the initiator's InitSyn envelope
/// and answers with a crafted InitAck advertising seq_num_res=1 — the
/// fixture initiator advertised 0, so adoption is non-conforming.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn enlarging_init_ack_surfaces_caps_rejected() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use wz_session_wire_fixtures::craft_initack_wire_with_caps;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");

    let acceptor = tokio::spawn(async move {
        let (mut stream, _peer) = listener.accept().await.expect("accept");
        // Drain the InitSyn envelope (u16 LE length prefix + payload).
        let mut len = [0u8; 2];
        stream.read_exact(&mut len).await.expect("read prefix");
        let mut body = vec![0u8; u16::from_le_bytes(len) as usize];
        stream.read_exact(&mut body).await.expect("read InitSyn");
        // Reply with an InitAck enlarging seq_num_res to 1 (> advertised 0).
        let initack = craft_initack_wire_with_caps(&[0xC0, 0x01], 0x01, 0);
        let mut wire = (initack.len() as u16).to_le_bytes().to_vec();
        wire.extend_from_slice(&initack);
        stream.write_all(&wire).await.expect("write InitAck");
        // Hold the stream so the initiator's verdict is the params
        // rejection, not a racing peer-closed link event.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        drop(stream);
    });

    let locator = parse_any_locator(&format!("tcp/{addr}")).expect("parse loopback locator");
    let result = connect_and_open_session(
        locator,
        fixture_session_init_params(),
        &DialConfig::default(),
        TokioTime::new(),
        Some(ITER_CAP),
        DEFAULT_OPEN_TICK_MS,
    )
    .await;

    match result {
        Err(OpenError::InitAckCapsRejected) => {}
        Err(other) => panic!("expected InitAckCapsRejected, got {other:?}"),
        Ok(_) => panic!("enlarging InitAck must not reach Established"),
    }
    acceptor.abort();
}

/// Decision D4 over a socket: a dial made for a node, answered at its locator by
/// another, closes at the InitAck. The far end answers every InitSyn with an
/// InitAck from `FIXTURE_LISTENER_ZID` and reports the first frame the dialler
/// sends after it. A dial made for another zid sends a Close carrying INVALID,
/// upstream's reason, and never an OpenSyn; a dial made for the zid the InitAck
/// carries sends its OpenSyn. The same far end gives the two answers, so the
/// refusal can only be the zid's. The staging is the one the mesh dial installs
/// (`FaceTemplate::into_parts` with the plan's `expected_zid`).
async fn first_frame_after_the_init_ack(
    expected: [u8; 16],
) -> (
    Result<wz_runtime_tokio::session_open::OpenedSession, OpenError>,
    Vec<u8>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use wz_runtime_tokio::session_open::{
        dial_locator, initiate_and_open_session_with_staging, SessionOffer,
    };
    use wz_session_wire_fixtures::craft_initack_wire;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");

    let far_end = tokio::spawn(async move {
        let (mut stream, _peer) = listener.accept().await.expect("accept");
        let mut len = [0u8; 2];
        stream.read_exact(&mut len).await.expect("read prefix");
        let mut body = vec![0u8; u16::from_le_bytes(len) as usize];
        stream.read_exact(&mut body).await.expect("read InitSyn");
        let initack = craft_initack_wire(&[0xC0, 0x01]);
        let mut wire = (initack.len() as u16).to_le_bytes().to_vec();
        wire.extend_from_slice(&initack);
        stream.write_all(&wire).await.expect("write InitAck");
        stream
            .read_exact(&mut len)
            .await
            .expect("read the next prefix");
        let mut next = vec![0u8; u16::from_le_bytes(len) as usize];
        stream
            .read_exact(&mut next)
            .await
            .expect("read the next frame");
        next
    });

    let locator = parse_any_locator(&format!("tcp/{addr}")).expect("parse loopback locator");
    let link = dial_locator(locator, &DialConfig::default())
        .await
        .expect("dial loopback");
    let result = initiate_and_open_session_with_staging(
        link,
        fixture_session_init_params(),
        SessionOffer::universal(),
        wz_runtime_tokio::session_glue::MadeIn::default(),
        move |actions| {
            actions.expect_peer_zid(expected);
            Ok(())
        },
        TokioTime::new(),
        Some(ITER_CAP),
        DEFAULT_OPEN_TICK_MS,
        DialConfig::default().handshake_timeouts(),
    )
    .await;
    let next = tokio::time::timeout(std::time::Duration::from_secs(5), far_end)
        .await
        .expect("the dialler sent a frame after the InitAck")
        .expect("the far end ran");
    (result, next)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dial_made_for_another_node_closes_invalid_at_the_init_ack() {
    use wz_codecs::wire_const::T_MID_CLOSE;
    use wz_runtime_tokio::session_glue::CloseReason;

    let mut another = [0u8; 16];
    another[..4].copy_from_slice(&[0xB0, 0xB1, 0xB2, 0xB3]);
    let (result, next) = first_frame_after_the_init_ack(another).await;
    match result {
        Err(OpenError::InitAckPeerMismatch) => {}
        Err(other) => panic!("expected InitAckPeerMismatch, got {other:?}"),
        Ok(_) => panic!("a node the dial was not made for must not reach Established"),
    }
    assert_eq!(
        next.first().map(|h| h & 0x1f),
        Some(T_MID_CLOSE),
        "the frame after the InitAck is a Close, not an OpenSyn: {next:02x?}"
    );
    assert_eq!(
        next.get(1).copied(),
        Some(CloseReason::Invalid as u8),
        "and it carries INVALID: {next:02x?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dial_made_for_the_node_that_answers_goes_on_to_the_open() {
    use wz_codecs::wire_const::T_MID_OPEN;
    use wz_session_wire_fixtures::FIXTURE_LISTENER_ZID;

    let mut the_node = [0u8; 16];
    the_node[..FIXTURE_LISTENER_ZID.len()].copy_from_slice(&FIXTURE_LISTENER_ZID);
    let (_result, next) = first_frame_after_the_init_ack(the_node).await;
    // The far end stops at the OpenSyn, so the open does not finish; what is
    // held is the frame the dialler sent.
    assert_eq!(
        next.first().map(|h| h & 0x1f),
        Some(T_MID_OPEN),
        "the frame after the InitAck is the OpenSyn: {next:02x?}"
    );
}
