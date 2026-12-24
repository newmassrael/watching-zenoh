// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The multilink arm of the establishment-extension rejects, read off the
//! Close an acceptor puts on the wire.
//!
//! An acceptor that negotiates multilink requires the initiator's ephemeral
//! public key in the InitSyn's `0x4` extension; a key it cannot read aborts
//! the handshake, and zenoh closes every extension handler's failure GENERIC
//! (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
//! `.recv_init_syn((&mut state.transport.ext_mlink, init_syn.ext_mlink))` is
//! mapped by the `map_err` after it to `close::reason::GENERIC`). wz takes the `establishment.ext_rejected` arm for
//! it. The reason value is asserted here, as the auth arm's is in
//! `usrpwd_handshake_e2e` and the `QoSLink` arm's in the session core's `init_qos_link_reject`:
//! an arm that set the wrong reason would otherwise still tear the session
//! down and pass every test that only looks at the state.

use std::sync::Arc;

use super::world::{
    close_the_peer_reads, fixture_params_of_each_establishment_failure,
    fixture_session_init_params, new_session_actions, new_session_engine, poll_and_dispatch_one,
    LifecycleRecordingDriver, QueueDriver, SetClock,
};
use wz_codecs::wire_const::T_MID_CLOSE;
use wz_session_core::auth_dispatch::{AuthError, AuthMethod, AuthSubExt};
use wz_session_core::close_reason::CloseReason;
use wz_session_core::driver_loop::DriverLoopOutcome;
use wz_session_core::extmultilink::MultiLinkDispatch;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::link::{BoxedLinkDriver, LinkEvent, RxFrame};
use wz_session_core::session_fsm_unicast::{
    SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
};
use wz_session_core::session_init_params::SessionInitParams;
use wz_session_wire_fixtures::craft_initsyn_wire_with_multilink;

/// The key an initiator offers here.
const KEY: [u8; 3] = [0x02, 0xAB, 0xCD];

/// A responder that reads one key, [`KEY`], and refuses any other offer as one it cannot read. The
/// key method two nodes run is the `wz-auth` crate's, whose own tests hold which offers it reads;
/// what the session does with the method's answer is read here.
#[derive(Default)]
struct OneKey {
    challenge: Option<u64>,
    key: Option<Vec<u8>>,
}

impl AuthMethod for OneKey {
    fn id(&self) -> u8 {
        0x1
    }

    fn accept_recv_init_syn(&mut self, sub: Option<AuthSubExt<&[u8]>>) -> Result<(), AuthError> {
        match sub {
            Some(AuthSubExt::Zbuf(body)) if body == KEY => {
                self.key = Some(body.to_vec());
                Ok(())
            }
            _ => Err(AuthError::Decode),
        }
    }

    fn accept_init_ack(&mut self) -> Result<Option<AuthSubExt>, AuthError> {
        Ok(self.challenge.map(|_| AuthSubExt::Zbuf(KEY.to_vec())))
    }

    fn set_challenge_nonce(&mut self, nonce: u64) {
        self.challenge = Some(nonce);
    }

    fn accept_challenge(&self) -> Option<u64> {
        self.challenge
    }

    fn captured_peer_key_bytes(&self) -> Option<Vec<u8>> {
        self.key.clone()
    }
}

/// What a multilink acceptor did with one InitSyn: the outcome of the
/// dispatch, the state it reached, the reason it recorded, the reason byte of
/// the Close it sent if it sent one, and whether it answered with an InitAck.
struct Answer {
    outcome: DriverLoopOutcome,
    state: S,
    recorded: Option<CloseReason>,
    close_byte: Option<u8>,
    answered: bool,
}

fn multilink_acceptor_answers(params: SessionInitParams, init_syn_wire: Vec<u8>) -> Answer {
    let driver = Arc::new(LifecycleRecordingDriver::default());
    let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = driver.clone();
    let actions =
        new_session_actions(outbound, params, SetClock::new()).expect("the heap has room");
    // The dispatch an accept seam that negotiates multilink installs; without
    // it the `0x4` extension is not read at all and nothing could be refused.
    actions.install_multilink_dispatch(MultiLinkDispatch::new(Box::new(OneKey::default())));
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    engine.process_event(E::InboundStart);

    let mut queue = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(init_syn_wire))]);
    let outcome = poll_and_dispatch_one(&mut queue, &actions, &mut engine);

    let mut close_byte = None;
    let mut answered = false;
    for (bytes, ..) in &driver.snapshot().sends {
        if bytes.first().map(|h| h & 0x1f) == Some(T_MID_CLOSE) {
            assert_eq!(bytes.len(), 2, "Close is a header plus one reason byte");
            assert_eq!(close_byte, None, "one Close, not two");
            close_byte = Some(bytes[1]);
            continue;
        }
        if matches!(
            parse_inbound(bytes),
            Ok(InboundFrame::Init { is_ack: true, .. })
        ) {
            answered = true;
        }
    }
    Answer {
        outcome,
        state: engine.get_current_state(),
        recorded: actions.close_reason(),
        close_byte,
        answered,
    }
}

/// A `0x4` body that names a modulus five bytes long and carries none of them
/// is not a key: the responder cannot read it, the dispatch names the decode
/// failure, the acceptor does not answer, it records GENERIC, and the Close it
/// sends, under an `establishment-failure` that sends one, says so.
#[test]
fn an_unreadable_multilink_key_closes_generic_on_the_wire() {
    for (failure, params) in fixture_params_of_each_establishment_failure() {
        let answer = multilink_acceptor_answers(params, craft_initsyn_wire_with_multilink(&[0x05]));
        assert!(
            matches!(
                answer.outcome,
                DriverLoopOutcome::AuthRejected(AuthError::Decode)
            ),
            "{failure:?}: a multilink key the responder cannot read must surface \
             AuthRejected(Decode); got {:?}",
            answer.outcome
        );
        assert_eq!(answer.state, S::Closing, "{failure:?}");
        assert!(
            !answer.answered,
            "{failure:?}: a refused InitSyn is not answered"
        );
        assert_eq!(
            answer.recorded,
            Some(CloseReason::Generic),
            "{failure:?}: a multilink reject is an establishment-EXTENSION failure, so it \
             closes GENERIC rather than the body family's INVALID"
        );
        assert_eq!(
            answer.close_byte,
            close_the_peer_reads(failure, CloseReason::Generic),
            "{failure:?}: the byte the peer reads must be GENERIC"
        );
    }
}

/// The control: the same InitSyn carrying the key a wz initiator offers is
/// answered with an InitAck and closes nothing. Without it the refusal above
/// would also pass an acceptor that refused every InitSyn carrying the
/// extension.
#[test]
fn a_readable_multilink_key_is_answered() {
    let answer = multilink_acceptor_answers(
        fixture_session_init_params(),
        craft_initsyn_wire_with_multilink(&KEY),
    );
    assert!(
        !matches!(answer.outcome, DriverLoopOutcome::AuthRejected(_)),
        "a readable multilink key must not be refused; got {:?}",
        answer.outcome
    );
    assert_eq!(answer.close_byte, None, "nothing is closed");
    assert!(answer.answered, "the acceptor answers with an InitAck");
    assert_ne!(answer.state, S::Closing);
}
