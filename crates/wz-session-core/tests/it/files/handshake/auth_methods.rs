// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The authentication extension of the handshake (`Z_EXT_AUTH`), from the message an end writes to
//! what the session of the other end holds: the methods' offers on the InitSyn, the challenges on
//! the InitAck and in the cookie beside them, the answers on the OpenSyn, and what the session
//! does with a method's verdict. The methods two nodes run are the `wz-auth` crate's, whose own
//! tests hold what each one admits; the one here answers its challenge with the challenge and a
//! secret of the two ends.

use std::sync::{Arc, Mutex};

use super::world::{
    close_the_peer_reads, fixture_params_of_each_establishment_failure,
    fixture_session_init_params, new_session_actions, new_session_engine_drawing,
    poll_and_dispatch_one, Counting, LifecycleRecordingDriver, QueueDriver, SessionLinkActions,
    SetClock, TestEngine,
};
use wz_codecs::wire_const::T_MID_CLOSE;
use wz_session_core::accept_cookie::decode_accept_cookie;
use wz_session_core::accept_state::AuthAcceptState;
use wz_session_core::auth_dispatch::{
    id, AuthDispatch, AuthError, AuthIdentity, AuthMethod, AuthSubExt,
};
use wz_session_core::close_reason::CloseReason;
use wz_session_core::credential_identity::{zid_from_spki_der, CREDENTIAL_ZID_BYTES};
use wz_session_core::driver_loop::DriverLoopOutcome;
use wz_session_core::extauth::decode_auth_ext;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::link::{BoxedLinkDriver, CloseWait, LinkEvent, LinkSendOutcome, RxFrame};
use wz_session_core::reliability::Reliability;
use wz_session_core::session_fsm_unicast::{
    SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
};
use wz_session_core::session_init_params::SessionInitParams;

/// The secret the two ends share where a test names no other.
const SECRET: u64 = 0x5EC2;

/// Who an end that knows the secret is.
const PRINCIPAL: &[u8] = b"alice";

/// The verdict of an acceptor on an answer made with another secret.
const REFUSED: AuthError = AuthError::Rejected("another secret");

/// The challenge an end read off the InitAck, for the test to read.
type Heard = Arc<Mutex<Option<u64>>>;

/// A method of either end: the acceptor's challenge is a `Z64` on the InitAck, and the answer to
/// it is the challenge and the secret.
struct SharedSecret {
    id: u8,
    secret: u64,
    /// The challenge the acceptor's end issued.
    issued: Option<u64>,
    /// The challenge the dialling end was asked.
    heard: Heard,
}

impl SharedSecret {
    fn of(id: u8, secret: u64) -> Self {
        Self {
            id,
            secret,
            issued: None,
            heard: Heard::default(),
        }
    }
}

impl AuthMethod for SharedSecret {
    fn id(&self) -> u8 {
        self.id
    }

    fn open_init_syn(&mut self) -> Result<Option<AuthSubExt>, AuthError> {
        Ok(Some(AuthSubExt::Unit))
    }

    fn accept_init_ack(&mut self) -> Result<Option<AuthSubExt>, AuthError> {
        Ok(self.issued.map(AuthSubExt::Z64))
    }

    fn open_recv_init_ack(&mut self, sub: Option<AuthSubExt<&[u8]>>) -> Result<(), AuthError> {
        let Some(AuthSubExt::Z64(challenge)) = sub else {
            return Err(AuthError::Rejected("no challenge"));
        };
        *self.heard.lock().unwrap() = Some(challenge);
        Ok(())
    }

    fn open_open_syn(&mut self) -> Result<Option<AuthSubExt>, AuthError> {
        let answer = self.heard.lock().unwrap().map(|asked| asked ^ self.secret);
        Ok(answer.map(|answer| AuthSubExt::Zbuf(answer.to_le_bytes().to_vec())))
    }

    fn accept_recv_open_syn(
        &mut self,
        sub: Option<AuthSubExt<&[u8]>>,
    ) -> Result<Option<AuthIdentity>, AuthError> {
        let Some(issued) = self.issued else {
            return Err(AuthError::Rejected("no challenge outstanding"));
        };
        match sub {
            Some(AuthSubExt::Zbuf(answer)) if answer == (issued ^ self.secret).to_le_bytes() => {
                Ok((self.id == id::USRPWD).then(|| AuthIdentity(PRINCIPAL.to_vec())))
            }
            _ => Err(REFUSED),
        }
    }

    fn accept_open_ack(&mut self) -> Result<Option<AuthSubExt>, AuthError> {
        Ok(Some(AuthSubExt::Unit))
    }

    fn set_challenge_nonce(&mut self, nonce: u64) {
        self.issued = Some(nonce);
    }

    fn accept_challenge(&self) -> Option<u64> {
        self.issued
    }

    fn restore_accept_challenge(&mut self, challenge: Option<u64>) {
        self.issued = challenge;
    }
}

/// One end of a handshake: its session, its machine and the link that recorded what it wrote.
struct End {
    link: Arc<LifecycleRecordingDriver>,
    actions: Arc<SessionLinkActions>,
    engine: TestEngine,
}

impl End {
    /// An end of the node `zid` with `params`, authenticating by `methods`.
    fn of(zid: u8, params: SessionInitParams, methods: Vec<SharedSecret>) -> Self {
        let link = Arc::new(LifecycleRecordingDriver::default());
        Self::over(zid, params, methods, link.clone(), link)
    }

    /// [`Self::of`] over `driver`, which records on `link`.
    fn over(
        zid: u8,
        params: SessionInitParams,
        methods: Vec<SharedSecret>,
        driver: Arc<dyn BoxedLinkDriver + Send + Sync>,
        link: Arc<LifecycleRecordingDriver>,
    ) -> Self {
        let actions =
            new_session_actions(driver, params, SetClock::new()).expect("the heap has room");
        actions.install_auth_dispatch(AuthDispatch::new(
            methods
                .into_iter()
                .map(|method| Box::new(method) as Box<dyn AuthMethod>)
                .collect(),
        ));
        let mut engine = new_session_engine_drawing(&actions, Counting(zid));
        engine.initialize().unwrap_or_else(|never| match never {});
        Self {
            link,
            actions,
            engine,
        }
    }

    /// The last message this end wrote.
    fn wrote(&self) -> Vec<u8> {
        self.link
            .snapshot()
            .sends
            .last()
            .expect("the end wrote")
            .0
            .clone()
    }

    /// Hand this end the last message `from` wrote.
    fn reads(&mut self, from: &Self) -> DriverLoopOutcome {
        let mut link = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(from.wrote()))]);
        poll_and_dispatch_one(&mut link, &self.actions, &mut self.engine)
    }

    fn state(&self) -> S {
        self.engine.get_current_state()
    }

    /// The reason of each Close this end wrote.
    fn closes(&self) -> Vec<u8> {
        self.link
            .snapshot()
            .sends
            .iter()
            .filter(|(bytes, _)| bytes.first().map(|header| header & 0x1f) == Some(T_MID_CLOSE))
            .map(|(bytes, _)| bytes[1])
            .collect()
    }

    /// Whether this end wrote an OpenAck.
    fn acknowledged_the_open(&self) -> bool {
        self.link.snapshot().sends.iter().any(|(bytes, _)| {
            matches!(
                parse_inbound(bytes),
                Ok(InboundFrame::Open { is_ack: true, .. })
            )
        })
    }
}

/// [`fixture_session_init_params`] of the node `zid`.
fn params_of(zid: u8) -> SessionInitParams {
    SessionInitParams {
        zid: [zid; 4].into(),
        ..fixture_session_init_params()
    }
}

/// Take the two ends up to the OpenSyn the dialling one wrote.
fn walk_to_the_open_syn(dialling: &mut End, taking: &mut End) {
    taking.engine.process_event(E::InboundStart);
    dialling.engine.process_event(E::OutboundStart);
    dialling.engine.process_event(E::LinkOpened);
    taking.reads(dialling);
    assert_eq!(taking.state(), S::SentInitAck);
    dialling.reads(taking);
}

/// Take the two ends through the whole handshake to their establishment.
fn establish(dialling: &mut End, taking: &mut End) {
    walk_to_the_open_syn(dialling, taking);
    taking.reads(dialling);
    dialling.reads(taking);
    for end in [dialling, taking] {
        assert_eq!(end.state(), S::Established);
    }
}

/// The offer goes on the InitSyn, and the end that takes the link holds the name its method
/// authenticated while the end that dialled, which was asked and asked nothing, holds none.
/// Turned red by a stage of the four that writes no extension, or by a session that drops the
/// principal its method named.
#[test]
fn an_answered_challenge_establishes_both_ends_and_names_the_principal_to_one() {
    let mut dialling = End::of(1, params_of(1), vec![SharedSecret::of(id::USRPWD, SECRET)]);
    let mut taking = End::of(2, params_of(2), vec![SharedSecret::of(id::USRPWD, SECRET)]);
    dialling.engine.process_event(E::OutboundStart);
    dialling.engine.process_event(E::LinkOpened);
    let offered = dialling.wrote();
    let Ok(InboundFrame::Init { extensions, .. }) = parse_inbound(&offered) else {
        panic!("the dialling end writes an InitSyn first, not {offered:02X?}");
    };
    assert!(
        decode_auth_ext(&extensions).is_some(),
        "the InitSyn carries the methods' offers"
    );

    taking.engine.process_event(E::InboundStart);
    taking.reads(&dialling);
    dialling.reads(&taking);
    taking.reads(&dialling);
    dialling.reads(&taking);
    assert_eq!(
        (dialling.state(), taking.state()),
        (S::Established, S::Established)
    );
    assert_eq!(
        taking.actions.peer_auth_id(),
        Some(AuthIdentity(PRINCIPAL.to_vec()))
    );
    assert_eq!(dialling.actions.peer_auth_id(), None);
}

/// An answer the method refuses ends the handshake before the OpenAck, GENERIC as upstream closes
/// on every extension handler's failure
/// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
/// `.map_err(|e| (e, Some(close::reason::GENERIC)))?;`), and leaves no principal: the name an end
/// claims is not the name it proved. Turned red by a refusal that closes with the reason of a
/// malformed body, or one that lets the machine answer.
#[test]
fn a_refused_answer_closes_generic_and_names_nobody() {
    for (failure, params) in fixture_params_of_each_establishment_failure() {
        let mut dialling = End::of(
            1,
            params_of(1),
            vec![SharedSecret::of(id::USRPWD, SECRET ^ 1)],
        );
        let mut taking = End::of(
            2,
            SessionInitParams {
                zid: [2; 4].into(),
                ..params
            },
            vec![SharedSecret::of(id::USRPWD, SECRET)],
        );
        walk_to_the_open_syn(&mut dialling, &mut taking);
        let outcome = taking.reads(&dialling);
        assert!(
            matches!(&outcome, DriverLoopOutcome::AuthRejected(why) if *why == REFUSED),
            "{failure:?}: {outcome:?}"
        );
        assert_eq!(taking.state(), S::Closing, "{failure:?}");
        assert!(!taking.acknowledged_the_open(), "{failure:?}");
        assert_eq!(taking.actions.peer_auth_id(), None, "{failure:?}");
        assert_eq!(
            taking.actions.close_reason(),
            Some(CloseReason::Generic),
            "{failure:?}"
        );
        assert_eq!(
            taking.closes(),
            Vec::from_iter(close_the_peer_reads(failure, CloseReason::Generic)),
            "{failure:?}: what the refused peer reads"
        );
        assert_ne!(dialling.state(), S::Established, "{failure:?}");
    }
}

/// Between its InitAck and the OpenSyn the end that takes the link holds no challenge: the cookie
/// it handed its peer carries it, and the OpenSyn is judged against what the cookie brings back.
/// Turned red by an end that keeps its challenge, or a cookie that carries none.
#[test]
fn a_challenge_rides_the_cookie_between_the_init_ack_and_the_open_syn() {
    let mut dialling = End::of(1, params_of(1), vec![SharedSecret::of(id::USRPWD, SECRET)]);
    let mut taking = End::of(2, params_of(2), vec![SharedSecret::of(id::USRPWD, SECRET)]);
    taking.engine.process_event(E::InboundStart);
    dialling.engine.process_event(E::OutboundStart);
    dialling.engine.process_event(E::LinkOpened);
    taking.reads(&dialling);

    let init_ack = taking.wrote();
    let Ok(InboundFrame::Init {
        is_ack: true, body, ..
    }) = parse_inbound(&init_ack)
    else {
        panic!("the end that takes the link answers with an InitAck, not {init_ack:02X?}");
    };
    let cookie = body.cookie.into_option().expect("the InitAck's cookie");
    let carried = decode_accept_cookie(
        fixture_session_init_params()
            .cookie_signing_key
            .signing_key(),
        &cookie,
    )
    .expect("the end's own cookie verifies")
    .negotiated
    .auth;
    assert!(carried.usrpwd.is_some(), "the challenge issued");
    assert_eq!(carried.pubkey, None, "of the one method that ran");
    assert_eq!(
        taking.actions.with_auth(|auth| auth.accept_state()),
        AuthAcceptState::default(),
        "the end holds what its cookie carries"
    );

    dialling.reads(&taking);
    taking.reads(&dialling);
    assert_eq!(taking.state(), S::Established);
    assert_eq!(
        taking.actions.with_auth(|auth| auth.accept_state()),
        carried,
        "the OpenSyn was judged against what the cookie brought back"
    );
}

/// Two methods of one handshake are asked two challenges. usrpwd's is written in the clear and
/// pubkey's is the secret its peer proves its key by, so one value for both would let a peer that
/// holds no key answer for it; upstream draws each method's own
/// (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @
/// `state.challenge = prng.gen();`). Turned red by one draw handed to every method.
#[test]
fn two_methods_are_asked_two_challenges() {
    let methods = || {
        vec![
            SharedSecret::of(id::USRPWD, SECRET),
            SharedSecret::of(id::PUBKEY, SECRET),
        ]
    };
    let asked = methods();
    let heard: Vec<Heard> = asked.iter().map(|method| method.heard.clone()).collect();
    let mut dialling = End::of(1, params_of(1), asked);
    let mut taking = End::of(2, params_of(2), methods());
    establish(&mut dialling, &mut taking);
    let heard: Vec<u64> = heard
        .iter()
        .map(|heard| heard.lock().unwrap().expect("each method is challenged"))
        .collect();
    assert_ne!(heard[0], heard[1]);
}

/// A link whose secure channel's handshake proved the key of the node `peer` names.
struct Channelled {
    link: Arc<LifecycleRecordingDriver>,
    peer: [u8; CREDENTIAL_ZID_BYTES],
}

impl BoxedLinkDriver for Channelled {
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        self.link.send_blocking(bytes, reliability)
    }

    fn open_blocking(&self) {}

    fn close(&self, _: CloseWait) {}

    fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        Some(self.peer)
    }
}

/// A key proved in the handshake names no node to the session, though the peer claims exactly the
/// zid of that key: the proof binds none of the frames after it, which a party on the path may
/// write (decision D9 of `docs/session-lifecycle-intent.md`). The CONTROL is the same peer over a
/// link whose secure channel proved the key. Turned red by a session that takes the method's proof
/// for the channel's.
#[test]
fn a_key_proved_in_the_handshake_verifies_no_peer() {
    let named = zid_from_spki_der(b"the key the dialling end proves");
    let verified = |channel: bool| {
        let mut dialling = End::of(
            1,
            SessionInitParams {
                zid: named.into(),
                ..fixture_session_init_params()
            },
            vec![SharedSecret::of(id::PUBKEY, SECRET)],
        );
        let link = Arc::new(LifecycleRecordingDriver::default());
        let driver: Arc<dyn BoxedLinkDriver + Send + Sync> = if channel {
            Arc::new(Channelled {
                link: link.clone(),
                peer: named,
            })
        } else {
            link.clone()
        };
        let mut taking = End::over(
            2,
            params_of(2),
            vec![SharedSecret::of(id::PUBKEY, SECRET)],
            driver,
            link,
        );
        establish(&mut dialling, &mut taking);
        (
            dialling.actions.peer_identity_verified(),
            taking.actions.peer_identity_verified(),
        )
    };
    assert_eq!(verified(false), (false, false));
    assert_eq!(verified(true), (false, true), "CONTROL: a secure channel");
}
