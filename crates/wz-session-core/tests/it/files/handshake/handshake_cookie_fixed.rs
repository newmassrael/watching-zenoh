// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `handshake-cookie`: the cookie an acceptor puts in its InitAck and the OpenSyn it admits,
//! driven through the real dispatch with each value selected on the session's own snapshot.
//! `fixed` sends the session's configured cookie, admits an OpenSyn whose cookie is exactly that
//! value (an empty one for an empty value) and holds what it negotiated until the OpenSyn;
//! `drawn` sends eight bytes drawn for the link and admits those alone, holding as `fixed` does;
//! `unchecked`, zenoh-pico's, sends and holds as `fixed` does and admits the held accept's
//! OpenSyn whatever its cookie; `stateless`, zenoh's, admits only the sealed cookie it minted.
//!
//! A value the build's domain leaves out is not selectable, and its test returns at once.

use std::sync::Arc;

use super::world::{
    close_the_peer_reads, fixture_params_of_each_establishment_failure,
    fixture_session_init_params, new_session_actions, new_session_engine, poll_and_dispatch_one,
    LifecycleRecordingDriver, QueueDriver, SessionLinkActions, SetClock, TestEngine,
};
use wz_codecs::wire_const::T_MID_CLOSE;
use wz_session_core::close_reason::CloseReason;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::link::{BoxedLinkDriver, LinkEvent, RxFrame};
use wz_session_core::policy::{HandshakeCookie, HandshakeStrayMessage};
use wz_session_core::session_fsm_unicast::{
    SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
};
use wz_session_core::session_init_params::SessionInitParams;
use wz_session_wire_fixtures::{craft_initsyn_wire, craft_opensyn_wire};

/// An acceptor past the InitSyn: the driver that recorded what it sent, the session, its engine and
/// the cookie its InitAck carried.
type Accepting = (
    Arc<LifecycleRecordingDriver>,
    Arc<SessionLinkActions>,
    TestEngine,
    Vec<u8>,
);

/// An acceptor under `value` whose configured cookie is `cookie`, past the InitSyn (its InitAck
/// sent), with the cookie that InitAck carried; `None` when the build leaves the value out.
fn accepting_under(
    value: HandshakeCookie,
    cookie: &[u8],
) -> Option<(Arc<SessionLinkActions>, TestEngine, Vec<u8>)> {
    let (_, actions, engine, carried) = accepting(value, cookie, None)?;
    Some((actions, engine, carried))
}

/// [`accepting_under`], with `handshake-stray-message` at `stray` when one is named, and the
/// driver that recorded what the acceptor sent; `None` when the build leaves a value out.
fn accepting(
    value: HandshakeCookie,
    cookie: &[u8],
    stray: Option<HandshakeStrayMessage>,
) -> Option<Accepting> {
    accepting_of(fixture_session_init_params(), value, cookie, stray)
}

/// [`accepting`], of `params`.
fn accepting_of(
    mut params: SessionInitParams,
    value: HandshakeCookie,
    cookie: &[u8],
    stray: Option<HandshakeStrayMessage>,
) -> Option<Accepting> {
    params.policy.select_handshake_cookie(value).ok()?;
    if let Some(stray) = stray {
        params.policy.select_handshake_stray_message(stray).ok()?;
    }
    params.cookie = cookie.to_vec();
    let driver = Arc::new(LifecycleRecordingDriver::default());
    let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = driver.clone();
    let actions =
        new_session_actions(outbound, params, SetClock::new()).expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    engine.process_event(E::InboundStart);
    deliver(&actions, &mut engine, craft_initsyn_wire());
    assert_eq!(engine.get_current_state(), S::SentInitAck);
    let sent = driver.snapshot().sends;
    let init_ack = sent.last().expect("the InitAck went out").0.clone();
    let carried = match parse_inbound(&init_ack).expect("wz parses its own InitAck") {
        InboundFrame::Init {
            is_ack: true, body, ..
        } => body
            .cookie
            .into_option()
            .map(|c| c.to_vec())
            .unwrap_or_default(),
        other => panic!("not an InitAck: {other:?}"),
    };
    Some((driver, actions, engine, carried))
}

/// The Close frames among what `driver` sent after its first `from` frames.
fn closes_after(driver: &LifecycleRecordingDriver, from: usize) -> Vec<Vec<u8>> {
    driver.snapshot().sends[from..]
        .iter()
        .filter(|(bytes, _)| bytes.first().map(|header| header & 0x1f) == Some(T_MID_CLOSE))
        .map(|(bytes, _)| bytes.clone())
        .collect()
}

fn deliver(actions: &Arc<SessionLinkActions>, engine: &mut TestEngine, wire: Vec<u8>) {
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);
    let _ = poll_and_dispatch_one(&mut driver, actions, engine);
}

/// `fixed` with no configured cookie: the InitAck carries an empty cookie, an OpenSyn that
/// echoes none opens the session, and the same OpenSyn again after it is not admitted (the
/// pending accept was spent by the first).
#[test]
fn under_fixed_an_open_syn_with_an_empty_cookie_opens() {
    let Some((actions, mut engine, carried)) = accepting_under(HandshakeCookie::Fixed, &[]) else {
        return;
    };
    assert!(carried.is_empty(), "the configured cookie, empty");
    deliver(&actions, &mut engine, craft_opensyn_wire(&[]));
    assert_eq!(engine.get_current_state(), S::Established);
    assert_eq!(actions.trace_snapshot().send_open_ack, 1);
    deliver(&actions, &mut engine, craft_opensyn_wire(&[]));
    assert_eq!(engine.get_current_state(), S::Established);
    assert_eq!(
        actions.trace_snapshot().send_open_ack,
        1,
        "no second OpenSyn is admitted after the establishment"
    );
}

/// CONTROL for the refused-cookie answer: under `fixed` with no configured cookie, the cookie a
/// zenoh-pico acceptor sends, a peer that echoes the empty cookie it was given is admitted under
/// `handshake-stray-message = fail`, so the Close a refused cookie draws never goes out and the
/// session opens.
#[test]
fn under_fixed_an_echoed_empty_cookie_draws_no_close_under_fail() {
    let Some((driver, actions, mut engine, carried)) = accepting(
        HandshakeCookie::Fixed,
        &[],
        Some(HandshakeStrayMessage::Fail),
    ) else {
        return;
    };
    assert!(carried.is_empty(), "the configured cookie, empty");
    let before = driver.snapshot().sends.len();
    deliver(&actions, &mut engine, craft_opensyn_wire(&carried));
    assert_eq!(engine.get_current_state(), S::Established);
    assert_eq!(actions.trace_snapshot().send_open_ack, 1);
    assert_eq!(closes_after(&driver, before), Vec::<Vec<u8>>::new());
}

/// `fixed` with a configured cookie, under `handshake-stray-message = fail`: an OpenSyn with
/// another cookie ends the accept and records INVALID, no OpenAck goes out, and the peer reads
/// the Close(INVALID) upstream's acceptor answers a cookie it did not issue with, or under
/// `establishment-failure = fin` no Close.
#[test]
fn under_fixed_another_cookie_ends_the_accept_invalid_under_fail() {
    for (failure, params) in fixture_params_of_each_establishment_failure() {
        let Some((driver, actions, mut engine, _)) = accepting_of(
            params,
            HandshakeCookie::Fixed,
            &[0x5A, 0x5B, 0x5C],
            Some(HandshakeStrayMessage::Fail),
        ) else {
            return;
        };
        let before = driver.snapshot().sends.len();
        deliver(&actions, &mut engine, craft_opensyn_wire(&[0x5A, 0x5B]));
        assert_eq!(engine.get_current_state(), S::Closing);
        assert_eq!(actions.trace_snapshot().send_open_ack, 0);
        let closes = closes_after(&driver, before);
        assert_eq!(actions.close_reason(), Some(CloseReason::Invalid));
        let told = close_the_peer_reads(failure, CloseReason::Invalid);
        assert_eq!(
            closes
                .iter()
                .map(|close| close.get(1).copied())
                .collect::<Vec<_>>(),
            told.map(Some).into_iter().collect::<Vec<_>>(),
            "{failure:?}: {closes:?}"
        );
    }
}

/// `fixed` with a configured cookie, under `handshake-stray-message = ignore`: the InitAck
/// carries that value, an OpenSyn with another cookie or none is dropped and the accept stays
/// pending with what it negotiated, and the exact value then opens it.
#[test]
fn under_fixed_only_the_configured_cookie_is_admitted() {
    const CONFIGURED: [u8; 3] = [0x5A, 0x5B, 0x5C];
    let Some((_, actions, mut engine, carried)) = accepting(
        HandshakeCookie::Fixed,
        &CONFIGURED,
        Some(HandshakeStrayMessage::Ignore),
    ) else {
        return;
    };
    assert_eq!(
        carried, CONFIGURED,
        "the InitAck carries the configured cookie"
    );
    for wrong in [&[][..], &[0x5A, 0x5B][..], &[0x77, 0x5B, 0x5C][..]] {
        deliver(&actions, &mut engine, craft_opensyn_wire(wrong));
        assert_eq!(
            engine.get_current_state(),
            S::SentInitAck,
            "{wrong:?} is refused"
        );
    }
    assert_eq!(actions.trace_snapshot().send_open_ack, 0);
    deliver(&actions, &mut engine, craft_opensyn_wire(&CONFIGURED));
    assert_eq!(engine.get_current_state(), S::Established);
}

/// `unchecked`, zenoh-pico's: the InitAck carries the configured cookie as under `fixed`, and
/// the OpenSyn of the held accept opens it whatever cookie it echoes, where `fixed` drops it
/// (`handshake-stray-message = ignore`) and goes on waiting. The CONTROL is `fixed` with the
/// same cookies. Turned red by an `unchecked` accept that compares the cookie
/// (`fixed_cookie_echoed`).
#[test]
fn under_unchecked_any_cookie_opens_the_held_accept() {
    const CONFIGURED: [u8; 3] = [0x5A, 0x5B, 0x5C];
    for (value, opens) in [
        (HandshakeCookie::Fixed, false),
        (HandshakeCookie::Unchecked, true),
    ] {
        let Some((_, actions, mut engine, carried)) =
            accepting(value, &CONFIGURED, Some(HandshakeStrayMessage::Ignore))
        else {
            continue;
        };
        assert_eq!(
            carried, CONFIGURED,
            "{value:?}: the InitAck carries the configured cookie"
        );
        assert!(actions.fixed_cookie(), "{value:?}: the accept is held");
        deliver(&actions, &mut engine, craft_opensyn_wire(&[0x77]));
        let state = engine.get_current_state();
        assert_eq!(
            state == S::Established,
            opens,
            "{value:?}: another cookie, {state:?}"
        );
        assert_eq!(
            actions.trace_snapshot().send_open_ack,
            u32::from(opens),
            "{value:?}"
        );
    }
}

/// `drawn`: the InitAck carries eight bytes and not the configured cookie; an OpenSyn that echoes
/// none or has one byte of them changed is dropped (`handshake-stray-message = ignore`) with the
/// accept still held, and the one that echoes them opens it, its second not admitted. Turned red
/// by an InitAck that carries the configured cookie, or by an echo that is not compared
/// (`fixed_cookie_echoed`).
#[test]
fn under_drawn_only_the_bytes_the_init_ack_carried_open_the_accept() {
    const CONFIGURED: [u8; 3] = [0x5A, 0x5B, 0x5C];
    let Some((_, actions, mut engine, carried)) = accepting(
        HandshakeCookie::Drawn,
        &CONFIGURED,
        Some(HandshakeStrayMessage::Ignore),
    ) else {
        return;
    };
    assert_eq!(carried.len(), 8, "the bytes drawn: {carried:?}");
    assert!(actions.fixed_cookie(), "the accept is held");
    let mut changed = carried.clone();
    changed[0] ^= 1;
    for wrong in [&[][..], &changed[..], &CONFIGURED[..]] {
        deliver(&actions, &mut engine, craft_opensyn_wire(wrong));
        assert_eq!(
            engine.get_current_state(),
            S::SentInitAck,
            "{wrong:?} is refused"
        );
    }
    assert_eq!(actions.trace_snapshot().send_open_ack, 0);
    for _ in 0..2 {
        deliver(&actions, &mut engine, craft_opensyn_wire(&carried));
        assert_eq!(engine.get_current_state(), S::Established);
        assert_eq!(actions.trace_snapshot().send_open_ack, 1);
    }
}

/// A held accept that times out is let go with its session: the machine closes, and an OpenSyn
/// that arrives after it opens nothing.
#[test]
fn under_fixed_a_held_accept_is_let_go_when_it_times_out() {
    let Some((actions, mut engine, _)) = accepting_under(HandshakeCookie::Fixed, &[]) else {
        return;
    };
    engine.process_event(E::AcceptingInactivityTimeout);
    assert!(engine.is_in_final_state(), "the accept is closed");
    deliver(&actions, &mut engine, craft_opensyn_wire(&[]));
    assert_eq!(actions.trace_snapshot().send_open_ack, 0);
}

/// `stateless`, upstream's: the InitAck carries no configured value but a minted cookie (or
/// none, with no source to mint from), and an OpenSyn that echoes an empty cookie is refused:
/// it opens nothing, whatever `handshake-stray-message` then does with the attempt.
#[test]
fn under_stateless_an_empty_cookie_is_refused() {
    let Some((actions, mut engine, _)) = accepting_under(HandshakeCookie::Stateless, &[]) else {
        return;
    };
    assert!(!actions.fixed_cookie());
    deliver(&actions, &mut engine, craft_opensyn_wire(&[]));
    assert_ne!(engine.get_current_state(), S::Established);
    assert_eq!(actions.trace_snapshot().send_open_ack, 0);
}
