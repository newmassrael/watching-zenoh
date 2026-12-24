// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R3b — wz<->wz usrpwd handshake e2e (the live-wiring proof).
//!
//! Drives a REAL initiator<->responder unicast handshake over the actual
//! `encode_init`/`encode_open` + `parse_inbound` + `dispatch_datagram` path,
//! pumping each side's emitted wire bytes into the other through
//! `poll_and_dispatch_one`. Unlike the `wz_auth::usrpwd` / `auth_dispatch` kernel
//! unit tests (which exercise the four-stage exchange through the dispatch in
//! isolation), this test proves the LIVE WIRING the R3b round added:
//!
//!   - SEND: the four handshake send actions stage their usrpwd sub-ext into the
//!     role ext chain, so `encode_init`/`encode_open` actually carry the auth
//!     ext on the wire (asserted directly by re-parsing the InitSyn).
//!   - RECV: `dispatch_datagram` feeds each admitted handshake frame's ext
//!     chain into the matching demux stage, and a usrpwd reject drives
//!     `establishment.ext_rejected` (Accepting -> Closing,
//!     `CloseReason::Generic` — R311y823) surfaced as
//!     `DriverLoopOutcome::AuthRejected`.
//!
//! The responder challenge nonce is drawn fresh from OS entropy by the
//! responder's own session at InitAck (R2779; it was injected here by hand
//! before), exercising the real per-handshake nonce path. This is the wz<->wz down
//! payment on the wz<->zenohd cross-impl interop e2e (the next atom), mirroring
//! storage A11 (wz<->wz) before A10/A12 (cross-impl).

#![cfg(feature = "access-extauth-usrpwd")]

use std::sync::Arc;

use tokio::net::TcpListener;
use wz_auth::usrpwd::UsrPwdMethod;
use wz_runtime_tokio::extauth_usrpwd_store::UsrPwdStore;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_fsm_unicast::{
    SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
};
use wz_runtime_tokio::session_glue::{
    new_session_actions, new_session_engine, parse_inbound, poll_and_dispatch_one, BoxedLinkDriver,
    CloseReason, DriverLoopOutcome, InboundFrame, SessionInitParams, SessionLinkActions,
};
use wz_runtime_tokio::session_open::{
    accept_and_open_session_with_auth, connect_and_open_session_with_auth, DialConfig, DialedLink,
    DEFAULT_OPEN_TICK_MS,
};
use wz_runtime_tokio::{LinkEvent, RxFrame};
use wz_runtime_tokio_test_support::{
    close_the_peer_reads, fixture_params_of_each_establishment_failure,
    fixture_session_init_params, LifecycleRecordingDriver, QueueDriver,
};
use wz_session_core::auth_dispatch::{AuthDispatch, AuthIdentity};
use wz_session_core::extauth::decode_auth_ext;
use wz_session_core::locator::parse_any_locator;

const USER: &[u8] = b"alice";
const PASSWORD: &[u8] = b"s3cret";
/// Iteration cap for the real-TCP open loops (matches accept_and_open_session.rs).
const ITER_CAP_OPEN: usize = 64;

/// The initiator's parameters: the fixture's, of another node than the responder's, which refuses
/// an Init of its own zid.
fn initiator_params() -> SessionInitParams {
    SessionInitParams {
        zid: [0x5A; 4].into(),
        ..fixture_session_init_params()
    }
}

/// Build one session side of `params`: actions over a recording outbound driver with the
/// usrpwd `dispatch` installed, plus its initialized engine.
fn side(
    driver: &Arc<LifecycleRecordingDriver>,
    params: SessionInitParams,
    dispatch: AuthDispatch,
) -> Arc<SessionLinkActions> {
    let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = driver.clone();
    let actions =
        new_session_actions(outbound, params, TokioTime::new()).expect("the heap has room");
    actions.install_auth_dispatch(dispatch);
    actions
}

/// The most recent outbound frame the recording driver captured.
fn last_send(driver: &LifecycleRecordingDriver) -> Vec<u8> {
    driver
        .snapshot()
        .sends
        .last()
        .expect("a send was recorded")
        .0
        .clone()
}

/// Outcome of one full wz<->wz usrpwd handshake driven over the real wire path.
struct HandshakeOutcome {
    initiator_state: S,
    responder_state: S,
    /// The responder's verdict on the OpenSyn (where a bad credential surfaces).
    responder_open_syn_outcome: DriverLoopOutcome,
    initiator_actions: Arc<SessionLinkActions>,
    responder_actions: Arc<SessionLinkActions>,
    init_syn_wire: Vec<u8>,
    /// The reason byte of each Close the responder sent.
    responder_closes: Vec<u8>,
}

/// Drive a complete initiator<->responder usrpwd handshake. The initiator
/// authenticates with `(USER, initiator_password)`; the responder's lookup holds
/// `(USER, PASSWORD)` and a fresh OS-entropy challenge nonce.
async fn drive_handshake(initiator_password: &[u8]) -> HandshakeOutcome {
    drive_handshake_with_responder(
        initiator_password,
        UsrPwdMethod::responder(vec![(USER.to_vec(), PASSWORD.to_vec())], 0),
    )
    .await
}

/// [`drive_handshake`] against a caller-supplied RESPONDER method.
///
/// R2567 — exists so a responder backed by a SHARED store can be driven over
/// the same real wire path, which is the only way to show that a user added at
/// runtime authenticates on a LATER handshake. Everything else is identical, so
/// a leg built this way is the same witness as any other.
async fn drive_handshake_with_responder(
    initiator_password: &[u8],
    responder_method: UsrPwdMethod,
) -> HandshakeOutcome {
    drive_handshake_of(
        fixture_session_init_params(),
        initiator_password,
        responder_method,
    )
    .await
}

/// [`drive_handshake_with_responder`], the responder's session of `params`.
async fn drive_handshake_of(
    params: SessionInitParams,
    initiator_password: &[u8],
    responder_method: UsrPwdMethod,
) -> HandshakeOutcome {
    let init_driver = Arc::new(LifecycleRecordingDriver::default());
    let resp_driver = Arc::new(LifecycleRecordingDriver::default());

    let initiator_dispatch = AuthDispatch::new(vec![Box::new(UsrPwdMethod::initiator(
        USER.to_vec(),
        initiator_password.to_vec(),
    )) as _]);
    // R4a — the responder is built with a SENTINEL nonce (0).
    // R2779 — the live per-handshake nonce is drawn by the responder's OWN
    // session at InitAck, from the OS-entropy source `new_session_actions`
    // installs, which is the path every production accept takes; this test
    // used to inject one by hand, the way the accept seam did before the draw
    // moved into the session (open-debt item 803).
    let responder_dispatch = AuthDispatch::new(vec![Box::new(responder_method) as _]);

    let init_actions = side(&init_driver, initiator_params(), initiator_dispatch);
    let resp_actions = side(&resp_driver, params, responder_dispatch);

    let mut init_engine = new_session_engine(&init_actions);
    init_engine
        .initialize()
        .unwrap_or_else(|never| match never {});
    let mut resp_engine = new_session_engine(&resp_actions);
    resp_engine
        .initialize()
        .unwrap_or_else(|never| match never {});

    // Responder: Init -> AwaitingInitSyn (listener role activation).
    resp_engine.process_event(E::InboundStart);

    // Initiator: Init -> SentInitSyn; send_init_syn emits the InitSyn carrying
    // the usrpwd Unit offer.
    init_engine.process_event(E::OutboundStart);
    init_engine.process_event(E::LinkOpened);
    let init_syn_wire = last_send(&init_driver);

    // Responder Rx InitSyn -> SentInitAck; send_init_ack_with_cookie emits the
    // InitAck carrying the Z64 challenge nonce (+ the R86 HMAC-bound cookie).
    let mut d = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(init_syn_wire.clone()))]);
    poll_and_dispatch_one(&mut d, &resp_actions, &mut resp_engine).await;
    let init_ack_wire = last_send(&resp_driver);

    // Initiator Rx InitAck -> GotInitAck; open_recv_init_ack captures the nonce,
    // send_open_syn emits the OpenSyn carrying the Zbuf {user, HMAC} (+ cookie
    // echo).
    let mut d = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(init_ack_wire))]);
    poll_and_dispatch_one(&mut d, &init_actions, &mut init_engine).await;
    let open_syn_wire = last_send(&init_driver);

    // Responder Rx OpenSyn -> accept_recv_open_syn verifies the HMAC. A match
    // advances SentInitAck -> Established (emitting OpenAck); a bad credential
    // drives framing.error -> Closing and returns AuthRejected.
    let mut d = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(open_syn_wire))]);
    let responder_open_syn_outcome =
        poll_and_dispatch_one(&mut d, &resp_actions, &mut resp_engine).await;

    // On acceptance, feed the OpenAck back so the initiator reaches Established.
    if resp_engine.get_current_state() == S::Established {
        let open_ack_wire = last_send(&resp_driver);
        let mut d = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(open_ack_wire))]);
        poll_and_dispatch_one(&mut d, &init_actions, &mut init_engine).await;
    }

    HandshakeOutcome {
        initiator_state: init_engine.get_current_state(),
        responder_state: resp_engine.get_current_state(),
        responder_open_syn_outcome,
        initiator_actions: init_actions,
        responder_actions: resp_actions,
        init_syn_wire,
        responder_closes: resp_driver
            .snapshot()
            .sends
            .iter()
            .filter(|(bytes, _)| {
                bytes.first().map(|header| header & 0x1f)
                    == Some(wz_codecs::wire_const::T_MID_CLOSE)
            })
            .map(|(bytes, _)| bytes[1])
            .collect(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn usrpwd_matching_credentials_reach_established_on_both_sides() {
    let h = drive_handshake(PASSWORD).await;

    // The behavioral proof: both sides reached Established over the real wire
    // path, which is only possible if the usrpwd HMAC verified AND the cookie
    // echo matched.
    assert_eq!(
        h.initiator_state,
        S::Established,
        "initiator must reach Established"
    );
    assert_eq!(
        h.responder_state,
        S::Established,
        "responder must reach Established after verifying the usrpwd HMAC"
    );
    assert!(
        matches!(h.responder_open_syn_outcome, DriverLoopOutcome::AdvancedFsm),
        "the OpenSyn verify must AdvanceFsm; got {:?}",
        h.responder_open_syn_outcome
    );
    let resp_trace = h.responder_actions.trace_snapshot();
    assert_eq!(
        resp_trace.send_open_ack, 1,
        "the responder must emit OpenAck only after the HMAC verified"
    );
    assert_eq!(
        resp_trace.set_close_reason_count, 0,
        "a matching credential must not run any close-reason action"
    );
    let init_trace = h.initiator_actions.trace_snapshot();
    assert_eq!(init_trace.send_open_syn, 1, "the initiator emitted OpenSyn");

    // R2566 — THE JOIN. The dispatch-level tests prove the username is
    // RETURNED, and a session-level test proves the slot holds and clears it;
    // neither proves the two are connected. This is the only assertion that
    // follows the value along its whole route -- real wire bytes ->
    // `parse_inbound` -> `dispatch_datagram` -> the auth dispatch -> the
    // session slot -- which is exactly where a "correct value on a wrong route"
    // defect hides, because both halves pass in isolation.
    assert_eq!(
        h.responder_actions.peer_auth_id(),
        Some(AuthIdentity(USER.to_vec())),
        "the responder must know WHICH principal it authenticated, not merely \
         that one did"
    );
    // The initiator authenticated nobody: it PROVED an identity to the peer
    // rather than adjudicating one, so its own slot stays empty. Without this,
    // a build that wrote the identity into both sides' slots would pass above.
    assert_eq!(
        h.initiator_actions.peer_auth_id(),
        None,
        "the initiator adjudicates no principal, so its slot must stay empty"
    );

    // The wire-level proof of the SEND wiring: re-parse the InitSyn and confirm
    // the usrpwd auth ext (id 0x3) is actually on the wire (not silently empty).
    let frame = parse_inbound(&h.init_syn_wire).expect("InitSyn re-parses");
    let extensions = match frame {
        InboundFrame::Init { extensions, .. } => extensions,
        other => panic!("expected Init, got {}", std::any::type_name_of_val(&other)),
    };
    assert!(
        decode_auth_ext(&extensions).is_some(),
        "the InitSyn must carry the Z_EXT_AUTH ext (the staged usrpwd offer)"
    );
}

/// R2779 — the usrpwd challenge RIDES THE COOKIE: the acceptor holds no
/// challenge between InitAck and OpenSyn, and the OpenSyn is verified against
/// the one the cookie brings back.
///
/// Read off the artifact, not the acceptor's belief about it: the carried
/// challenge is decoded out of the cookie in the InitAck the responder
/// actually sent. And the binding between that value and what the initiator
/// answered is the real one, not an equality this test asserts: the OpenSyn
/// carries an HMAC keyed by the challenge the initiator RECEIVED, and it only
/// verifies against the challenge the acceptor RESTORED if the two are equal.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_usrpwd_challenge_rides_the_cookie_between_init_ack_and_open_syn() {
    use wz_runtime_tokio::session_glue::decode_accept_cookie;
    use wz_session_core::accept_state::AuthAcceptState;

    let init_driver = Arc::new(LifecycleRecordingDriver::default());
    let resp_driver = Arc::new(LifecycleRecordingDriver::default());
    let init_actions = side(
        &init_driver,
        initiator_params(),
        AuthDispatch::new(vec![
            Box::new(UsrPwdMethod::initiator(USER.to_vec(), PASSWORD.to_vec())) as _,
        ]),
    );
    let resp_actions = side(
        &resp_driver,
        fixture_session_init_params(),
        AuthDispatch::new(vec![Box::new(UsrPwdMethod::responder(
            vec![(USER.to_vec(), PASSWORD.to_vec())],
            0,
        )) as _]),
    );
    let mut init_engine = new_session_engine(&init_actions);
    init_engine
        .initialize()
        .unwrap_or_else(|never| match never {});
    let mut resp_engine = new_session_engine(&resp_actions);
    resp_engine
        .initialize()
        .unwrap_or_else(|never| match never {});

    resp_engine.process_event(E::InboundStart);
    init_engine.process_event(E::OutboundStart);
    init_engine.process_event(E::LinkOpened);
    let mut d = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(last_send(&init_driver)))]);
    poll_and_dispatch_one(&mut d, &resp_actions, &mut resp_engine).await;
    assert_eq!(resp_engine.get_current_state(), S::SentInitAck);
    let init_ack_wire = last_send(&resp_driver);

    let cookie = match parse_inbound(&init_ack_wire) {
        Ok(InboundFrame::Init {
            is_ack: true, body, ..
        }) => body
            .cookie
            .clone()
            .into_option()
            .expect("the InitAck carries a cookie")
            .to_vec(),
        other => panic!("the responder's last send is an InitAck, got {other:?}"),
    };
    let carried = decode_accept_cookie(
        fixture_session_init_params()
            .cookie_signing_key
            .signing_key(),
        &cookie,
    )
    .expect("the acceptor's own cookie verifies");
    let issued = carried
        .negotiated
        .auth
        .usrpwd
        .expect("the cookie carries the usrpwd challenge the InitAck issued");
    assert_eq!(
        carried.negotiated.auth.pubkey, None,
        "no pubkey method ran, so the cookie carries no pubkey challenge"
    );
    assert_eq!(
        resp_actions.with_auth(|d| d.accept_state()),
        AuthAcceptState::default(),
        "after the InitAck the acceptor holds no challenge -- it is in the cookie"
    );

    let mut d = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(init_ack_wire))]);
    poll_and_dispatch_one(&mut d, &init_actions, &mut init_engine).await;
    let mut d = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(last_send(&init_driver)))]);
    poll_and_dispatch_one(&mut d, &resp_actions, &mut resp_engine).await;
    assert_eq!(
        resp_engine.get_current_state(),
        S::Established,
        "the OpenSyn verifies against the challenge the cookie brought back"
    );
    assert_eq!(
        resp_actions.with_auth(|d| d.accept_state()).usrpwd,
        Some(issued),
        "the rebuild put back exactly the carried challenge"
    );
}

/// R2567 — a user added AT RUNTIME authenticates on a LATER handshake.
///
/// This is the property the shared store exists for, and the one wz could not
/// express before it: `UsrPwdMethod` owned its table by value, so a mutation
/// after the method was built reached nothing. zenoh's FSM holds a reference to
/// a shared store for exactly this reason.
///
/// The ordering is the proof. The responder method is constructed FIRST, from an
/// EMPTY store; `add_user` happens AFTER, and only then does the handshake run.
/// A store that copied on clone — or a method that snapshotted its table — would
/// still be empty here and the handshake would fail with "unknown user".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_added_after_the_method_was_built_authenticates() {
    let store = UsrPwdStore::new();
    // Built while the store is EMPTY, and handed a clone.
    let responder = UsrPwdMethod::responder_with_source(Box::new(store.clone()), 0);
    assert!(store.is_empty(), "the method was built from an empty store");

    // The operator registers the user afterwards.
    store.add_user(USER.to_vec(), PASSWORD.to_vec());

    let h = drive_handshake_with_responder(PASSWORD, responder).await;
    assert_eq!(
        h.responder_state,
        S::Established,
        "a user added after construction must authenticate"
    );
    assert_eq!(
        h.responder_actions.peer_auth_id(),
        Some(AuthIdentity(USER.to_vec())),
        "and must be identified as that principal"
    );
}

/// R2567 — the negation: a user REMOVED at runtime stops authenticating.
///
/// Its own test rather than an assertion tacked onto the one above, because it
/// pins the opposite direction: `del_user` must actually revoke. Without it, a
/// store that only ever grew would satisfy the add case.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_removed_at_runtime_stops_authenticating() {
    let store = UsrPwdStore::new();
    store.add_user(USER.to_vec(), PASSWORD.to_vec());
    let responder = UsrPwdMethod::responder_with_source(Box::new(store.clone()), 0);

    assert!(store.del_user(USER), "the user was present to remove");

    let h = drive_handshake_with_responder(PASSWORD, responder).await;
    assert_eq!(
        h.responder_state,
        S::Closing,
        "a revoked credential must be refused"
    );
    // R2779 — refused BECAUSE the user is unknown, not for any reason: an
    // acceptor that lost its challenge also ends in Closing, and this test
    // could not tell the two apart until it named the reason.
    assert!(
        matches!(
            h.responder_open_syn_outcome,
            DriverLoopOutcome::AuthRejected(wz_session_core::auth_dispatch::AuthError::Rejected(
                "usrpwd: unknown user"
            ))
        ),
        "a revoked user must be refused as unknown; got {:?}",
        h.responder_open_syn_outcome
    );
    assert_eq!(
        h.responder_actions.peer_auth_id(),
        None,
        "and must leave no principal behind"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn usrpwd_bad_password_rejects_and_tears_down_the_responder() {
    for (failure, params) in fixture_params_of_each_establishment_failure() {
        let h = drive_handshake_of(
            params,
            b"wrong-password",
            UsrPwdMethod::responder(vec![(USER.to_vec(), PASSWORD.to_vec())], 0),
        )
        .await;

        // The reject must surface as the typed AuthRejected outcome (the wz mirror
        // of zenoh's establishment FSM propagating the usrpwd verify error).
        // R2779 — and for THIS reason. The test used to accept any rejection, so
        // an acceptor that lost its challenge refused the handshake for a
        // different reason and this test stayed green through it; the control
        // that disabled the OpenSyn restore is what showed it.
        assert!(
            matches!(
                h.responder_open_syn_outcome,
                DriverLoopOutcome::AuthRejected(
                    wz_session_core::auth_dispatch::AuthError::Rejected("usrpwd: bad password")
                )
            ),
            "a bad password must surface DriverLoopOutcome::AuthRejected for the \
             password; got {:?}",
            h.responder_open_syn_outcome
        );
        // establishment.ext_rejected tears the Accepting session down to
        // Closing(Generic) — R311y823.
        assert_eq!(
            h.responder_state,
            S::Closing,
            "a bad credential must drive the responder Accepting -> Closing"
        );
        // R2566 — the anti-vacuity half of the join assertion in the matching-
        // credentials test above. A REJECTED handshake must leave no principal
        // behind: the username reached `decode_open_syn` here too, and the thing
        // being pinned is that it goes no further when the HMAC fails. Without this
        // arm, an implementation that recorded the CLAIMED username before
        // verifying it would satisfy the positive test and silently hand the ACL
        // plane an unauthenticated identity.
        assert_eq!(
            h.responder_actions.peer_auth_id(),
            None,
            "a rejected handshake must not leave an authenticated principal"
        );
        assert_ne!(
            h.initiator_state,
            S::Established,
            "the initiator never gets an OpenAck, so it must not reach Established"
        );
        let resp_trace = h.responder_actions.trace_snapshot();
        assert_eq!(
            resp_trace.send_open_ack, 0,
            "send_open_ack must NOT fire when the usrpwd HMAC verify fails"
        );
        assert!(
            resp_trace.set_close_reason_count >= 1,
            "the reject must run a close-reason mutator on the way to Closing"
        );
        // R311y823 — this used to say `set_close_reason_invalid (wire
        // Close(INVALID))` in prose while asserting only that SOME reason ran, so
        // it could not have caught the value being wrong. It is now the AUTH arm's
        // witness for the establishment-extension family: zenoh closes GENERIC on
        // every ext handler's failure, and its usrpwd verify error reaches
        // `link.close(Some(GENERIC))` through exactly that map_err
        // (`unicast/establishment/accept.rs:302`, `open.rs:329`).
        assert_eq!(
            h.responder_actions.close_reason(),
            Some(CloseReason::Generic),
            "an auth reject is an establishment-EXTENSION failure, so it closes \
             GENERIC (wire Close(GENERIC)) rather than the body family's INVALID"
        );
        assert_eq!(
            h.responder_closes,
            Vec::from_iter(close_the_peer_reads(failure, CloseReason::Generic)),
            "{failure:?}: what the refused peer reads"
        );
    }
}

/// R4a — the PRODUCTION open seams, end-to-end over a real TCP loopback: the
/// responder runs `accept_and_open_session_with_auth` (which draws a fresh
/// per-handshake challenge nonce IN-SEAM from OS entropy) and the initiator runs
/// `connect_and_open_session_with_auth`, both with a matching usrpwd dispatch.
/// This closes the review's C1: the responder auth path is no longer
/// test-double-only — the actual production accept seam authenticates a real
/// initiator over a real socket. Mirrors `accept_and_open_session.rs`'s
/// happy-path pairing, with auth on both sides.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn usrpwd_production_open_seams_authenticate_over_real_tcp() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");

    // Responder: accept -> accept_and_open_session_with_auth. The dispatch
    // carries the credential lookup; the SEAM injects the live challenge nonce.
    let acceptor_fut = async move {
        let (stream, _peer) = listener.accept().await.expect("accept");
        let mut params = fixture_session_init_params();
        params.zid = [0x02; 4].into();
        let responder = AuthDispatch::new(vec![Box::new(UsrPwdMethod::responder(
            vec![(USER.to_vec(), PASSWORD.to_vec())],
            0, // sentinel; the seam refreshes it from OS entropy per handshake
        )) as _]);
        accept_and_open_session_with_auth(
            DialedLink::Tcp(stream),
            params,
            responder,
            TokioTime::new(),
            Some(ITER_CAP_OPEN),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
    };

    // Initiator: connect_and_open_session_with_auth with the matching credential.
    let locator = parse_any_locator(&format!("tcp/{addr}")).expect("parse loopback locator");
    let mut params = fixture_session_init_params();
    params.zid = [0x01; 4].into();
    let cfg = DialConfig::default();
    let initiator =
        AuthDispatch::new(vec![
            Box::new(UsrPwdMethod::initiator(USER.to_vec(), PASSWORD.to_vec())) as _,
        ]);
    let initiator_fut = connect_and_open_session_with_auth(
        locator,
        params,
        initiator,
        &cfg,
        TokioTime::new(),
        Some(ITER_CAP_OPEN),
        DEFAULT_OPEN_TICK_MS,
    );

    let (accepted, opened) = tokio::join!(acceptor_fut, initiator_fut);
    let accepted = accepted
        .expect("usrpwd responder reaches Established via accept_and_open_session_with_auth");
    let opened = opened
        .expect("usrpwd initiator reaches Established via connect_and_open_session_with_auth");
    assert!(
        accepted.actions.trace_snapshot().record_established_at >= 1,
        "responder Established after authenticating the real initiator"
    );
    assert!(
        opened.actions.trace_snapshot().record_established_at >= 1,
        "initiator Established after the usrpwd handshake over real TCP"
    );
}
