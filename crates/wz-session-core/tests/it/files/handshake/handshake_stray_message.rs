// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `handshake-stray-message`: what an establishment step does with an Init or an Open it does not
//! await, driven through the real dispatch (`poll_and_dispatch_one`) with each value selected on
//! the session's own snapshot. `fail` is upstream's (the attempt ends with `framing.error`, so a
//! Close(INVALID) where `establishment-failure` sends one); `ignore` drops the message and the
//! step keeps waiting, and a late Init or Open that reaches an established session is no sign of
//! the peer's life. An OpenSyn whose cookie the acceptor refuses is judged the same way.
//!
//! A value the build's domain leaves out is not selectable, so the build runs no session under it:
//! a test of several values passes over it, and a test of that value alone holds the build to
//! refusing it (`stray_message_is_selectable`).

use std::sync::Arc;

use super::world::{
    close_the_peer_reads, fixture_params_of_each_establishment_failure,
    fixture_session_init_params, new_session_actions, new_session_engine, poll_and_dispatch_one,
    stray_message_is_selectable, LifecycleRecordingDriver, QueueDriver, SessionLinkActions,
    SetClock, TestEngine,
};
use wz_session_core::driver_loop::DriverLoopOutcome;
use wz_session_core::link::{BoxedLinkDriver, CloseWait, LinkEvent, LinkSendOutcome, RxFrame};
use wz_session_core::policy::{HandshakeCookie, HandshakeStrayMessage};
use wz_session_core::reliability::Reliability;
use wz_session_core::session_fsm_unicast::{
    SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
};
use wz_session_core::session_init_params::SessionInitParams;
use wz_session_core::transport_refusal::HandshakeLoss;
use wz_session_wire_fixtures::{
    craft_initack_wire, craft_initack_wire_with_caps, craft_openack_wire,
};

/// Every value of the policy, for a test whose message no value replays.
const ALL_VALUES: [HandshakeStrayMessage; 3] = [
    HandshakeStrayMessage::Fail,
    HandshakeStrayMessage::Ignore,
    HandshakeStrayMessage::IgnoreAndReplay,
];

/// A session whose snapshot holds `value`, or `None` when the build's domain leaves it out.
fn session_under(value: HandshakeStrayMessage) -> Option<(Arc<SessionLinkActions>, TestEngine)> {
    session_over(value, Arc::new(LifecycleRecordingDriver::default()))
}

/// [`session_under`], over `outbound`.
fn session_over(
    value: HandshakeStrayMessage,
    outbound: Arc<dyn BoxedLinkDriver + Send + Sync>,
) -> Option<(Arc<SessionLinkActions>, TestEngine)> {
    session_of(fixture_session_init_params(), value, outbound)
}

/// [`session_over`], of `params`.
fn session_of(
    mut params: SessionInitParams,
    value: HandshakeStrayMessage,
    outbound: Arc<dyn BoxedLinkDriver + Send + Sync>,
) -> Option<(Arc<SessionLinkActions>, TestEngine)> {
    params.policy.select_handshake_stray_message(value).ok()?;
    let actions =
        new_session_actions(outbound, params, SetClock::new()).expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    Some((actions, engine))
}

/// A link over a stream, which writes each batch behind its length and brings each message once.
struct Stream;

impl BoxedLinkDriver for Stream {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        LinkSendOutcome::Sent
    }

    fn open_blocking(&self) {}

    fn close(&self, _: CloseWait) {}

    fn batch_length_prefixed(&self) -> bool {
        true
    }
}

fn deliver(
    actions: &Arc<SessionLinkActions>,
    engine: &mut TestEngine,
    wire: Vec<u8>,
) -> DriverLoopOutcome {
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);
    poll_and_dispatch_one(&mut driver, actions, engine)
}

/// The message a step awaits, refused for what it carries, ends the attempt over a stream under
/// every value, as its peer sends no other for the step: the InitAck past the offer an initiator is
/// answered with, the OpenSyn with a cookie the acceptor did not mint, and the Init of either side
/// whose stated batch holds no Open. Over a link that says nothing of the kind, which may bring
/// another, the ignoring values wait on. The CONTROL over the stream is a message out of its step,
/// behind which the awaited one still comes: dropped, and the step waits on. Turned red by a step
/// that waits on over a stream for what cannot come, or one a stream's stray message ends under `ignore`.
#[test]
fn a_refused_answer_ends_the_attempt_over_a_stream_under_every_value() {
    use wz_session_wire_fixtures::{craft_initsyn_wire, craft_opensyn_wire};
    for value in ALL_VALUES {
        for over_a_stream in [false, true] {
            let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = if over_a_stream {
                Arc::new(Stream)
            } else {
                Arc::new(LifecycleRecordingDriver::default())
            };
            let Some((actions, mut dials)) = session_over(value, Arc::clone(&outbound)) else {
                continue;
            };
            let case = format!("{value:?}, over a stream {over_a_stream}");
            let ends = over_a_stream || value == HandshakeStrayMessage::Fail;
            dials.process_event(E::OutboundStart);
            dials.process_event(E::LinkOpened);
            if value != HandshakeStrayMessage::Fail {
                let outcome = deliver(&actions, &mut dials, craft_openack_wire(0));
                assert!(
                    matches!(outcome, DriverLoopOutcome::HandshakeStrayIgnored),
                    "CONTROL {case}: {outcome:?}"
                );
                assert_eq!(
                    dials.get_current_state(),
                    S::SentInitSyn,
                    "CONTROL {case}: the InitAck is still to come"
                );
            }
            let wider = craft_initack_wire_with_caps(&[0x11; 8], 0x0b, 512);
            let _ = deliver(&actions, &mut dials, wider);
            let (state, loss) = if ends {
                (S::Closing, Some(HandshakeLoss::SizesRefused))
            } else {
                (S::SentInitSyn, None)
            };
            assert_eq!(dials.get_current_state(), state, "{case}");
            assert_eq!(actions.handshake_loss(), loss, "{case}");

            let (actions, mut accepts) =
                session_over(value, Arc::clone(&outbound)).expect("the value was selected above");
            accepts.process_event(E::InboundStart);
            let _ = deliver(&actions, &mut accepts, craft_initsyn_wire());
            assert_eq!(accepts.get_current_state(), S::SentInitAck, "{case}");
            let _ = deliver(&actions, &mut accepts, craft_opensyn_wire(&[0x77; 3]));
            let state = if ends { S::Closing } else { S::SentInitAck };
            assert_eq!(accepts.get_current_state(), state, "{case}: the OpenSyn");

            // A batch of two bytes takes the Close that says why; one of a single byte takes
            // nothing, and the attempt ends with its link.
            let init = |batch: u16| {
                let mut init = craft_initsyn_wire();
                let batch_size = init.len() - 2;
                init[batch_size..].copy_from_slice(&batch.to_le_bytes());
                init
            };
            let ack = |batch| craft_initack_wire_with_caps(&[0x11; 8], 0x0a, batch);
            let accepting = [E::InboundStart].as_slice();
            let dialling = [E::OutboundStart, E::LinkOpened].as_slice();
            for (starts, init, waits, ended) in [
                (accepting, init(2), S::AwaitingInitSyn, S::Closing),
                (accepting, init(1), S::AwaitingInitSyn, S::Closed),
                (dialling, ack(2), S::SentInitSyn, S::Closing),
                (dialling, ack(1), S::SentInitSyn, S::Closed),
            ] {
                let (actions, mut engine) = session_over(value, Arc::clone(&outbound))
                    .expect("the value was selected above");
                for event in starts {
                    engine.process_event(*event);
                }
                assert_eq!(engine.get_current_state(), waits, "CONTROL {case}");
                let _ = deliver(&actions, &mut engine, init);
                let (state, loss) = if ends {
                    (ended, Some(HandshakeLoss::SizesRefused))
                } else {
                    (waits, None)
                };
                assert_eq!(
                    engine.get_current_state(),
                    state,
                    "{case}: the batch, {waits:?}"
                );
                assert_eq!(
                    actions.handshake_loss(),
                    loss,
                    "{case}: the batch, {waits:?}"
                );
            }
        }
    }
}

/// An initiator that sent its OpenSyn and is given an InitAck again. The one it answered, byte for byte,
/// over a link that may bring a message twice is dropped under every value, and the OpenAck behind it
/// completes the establishment: the network repeated it, and its peer said nothing new. Another
/// InitAck, and any over a stream, which brings each once, is judged by the policy: `fail` ends the
/// attempt INVALID, `ignore` goes on waiting. Turned red by a step that refuses the message the
/// network repeated, or one that takes every repeat for that (`drive::step_verdict`).
#[test]
fn an_init_ack_after_the_open_syn_is_dropped_where_the_network_repeated_it() {
    let cells = [HandshakeStrayMessage::Fail, HandshakeStrayMessage::Ignore]
        .into_iter()
        .flat_map(|value| [true, false].map(|same| (value, same)))
        .flat_map(|(value, same)| [false, true].map(|stream| (value, same, stream)));
    for (value, same, over_a_stream) in cells {
        let case = format!("{value:?}, the same {same}, over a stream {over_a_stream}");
        let Some((actions, mut engine)) = session_over(value, link_of(over_a_stream)) else {
            continue;
        };
        engine.process_event(E::OutboundStart);
        engine.process_event(E::LinkOpened);
        assert_eq!(engine.get_current_state(), S::SentInitSyn);
        let _ = deliver(&actions, &mut engine, craft_initack_wire(&[0x11; 8]));
        assert_eq!(engine.get_current_state(), S::GotInitAck, "{case}");

        let again = craft_initack_wire(&[if same { 0x11 } else { 0x22 }; 8]);
        let outcome = deliver(&actions, &mut engine, again);
        if value == HandshakeStrayMessage::Fail && (over_a_stream || !same) {
            assert!(
                matches!(outcome, DriverLoopOutcome::HandshakeStrayRejected),
                "{case}: {outcome:?}"
            );
            assert_eq!(
                engine.get_current_state(),
                S::Closing,
                "{case}: the attempt ends, as upstream's establishment does"
            );
            assert_eq!(
                actions.handshake_loss(),
                Some(HandshakeLoss::MessageRefused),
                "{case}: told as the message refused"
            );
            continue;
        }
        assert!(
            matches!(outcome, DriverLoopOutcome::HandshakeStrayIgnored),
            "{case}: {outcome:?}"
        );
        assert_eq!(
            actions.handshake_loss(),
            None,
            "{case}: a dropped message ends nothing"
        );
        assert_eq!(
            engine.get_current_state(),
            S::GotInitAck,
            "{case}: still waiting"
        );
        let _ = deliver(&actions, &mut engine, craft_openack_wire(0));
        assert_eq!(
            engine.get_current_state(),
            S::Established,
            "{case}: the awaited OpenAck completes the establishment"
        );
    }
}

/// A link over a stream, or one that says nothing of how it brings what its peer sends.
fn link_of(stream: bool) -> Arc<dyn BoxedLinkDriver + Send + Sync> {
    if stream {
        Arc::new(Stream)
    } else {
        Arc::new(LifecycleRecordingDriver::default())
    }
}

/// An acceptor that answered an InitSyn and is given one again where its OpenSyn is due answers the one
/// it answered, byte for byte, by the InitAck it sent, byte for byte, over a link that may bring a
/// message twice, and goes on, whatever the policy makes of a message out of its step and whether it
/// holds the accept or its cookie carries it. Another InitSyn, and any over a stream, is what the policy
/// says: `fail` ends the attempt, and the ignoring values go on without it.
#[test]
fn an_init_syn_that_came_again_is_answered_by_the_same_init_ack() {
    use wz_session_wire_fixtures::{craft_initsyn_wire, craft_initsyn_wire_with_patch};
    let (first, other) = (craft_initsyn_wire(), craft_initsyn_wire_with_patch(1));
    assert_ne!(first, other, "CONTROL");
    let cases = [
        (&first, false, true),
        (&other, false, false),
        (&first, true, false),
    ];
    let cookies = [
        HandshakeCookie::Stateless,
        HandshakeCookie::Fixed,
        HandshakeCookie::Unchecked,
        HandshakeCookie::Drawn,
    ];
    let strays = [
        HandshakeStrayMessage::Fail,
        HandshakeStrayMessage::Ignore,
        HandshakeStrayMessage::IgnoreAndReplay,
    ];
    for (stray, cookie, (again, over_a_stream, answered)) in strays
        .into_iter()
        .filter(|stray| stray_message_is_selectable(*stray))
        .flat_map(|stray| cookies.map(|cookie| (stray, cookie)))
        .flat_map(|(stray, cookie)| cases.map(|case| (stray, cookie, case)))
    {
        let mut params = fixture_session_init_params();
        if params.policy.select_handshake_cookie(cookie).is_err() {
            continue;
        }
        let case =
            format!("{stray:?}, {cookie:?}, over a stream {over_a_stream}, answered {answered}");
        let recorder = Arc::new(LifecycleRecordingDriver::default());
        let link: Arc<dyn BoxedLinkDriver + Send + Sync> = if over_a_stream {
            Arc::new(Stream)
        } else {
            recorder.clone()
        };
        let (actions, mut engine) =
            session_of(params, stray, link).expect("the build's domain holds the value");
        engine.process_event(E::InboundStart);
        let _ = deliver(&actions, &mut engine, first.clone());
        assert_eq!(engine.get_current_state(), S::SentInitAck, "CONTROL");
        for sent in 2..4 {
            let _ = deliver(&actions, &mut engine, again.clone());
            if !answered {
                break;
            }
            let sends = recorder.snapshot().sends;
            assert_eq!(sends.len(), sent, "{case}");
            assert_eq!(sends.last(), sends.first(), "{case}");
        }
        assert_eq!(
            engine.get_current_state(),
            if answered || stray != HandshakeStrayMessage::Fail {
                S::SentInitAck
            } else {
                S::Closing
            },
            "{case}"
        );
    }
}

/// A peer's Close as invalid or as expired, read by a dial over a link that may bring a message late,
/// ends nothing: the step waits on, tells the Close as what the try came to while nothing follows it,
/// and takes its answer behind it. The CONTROLS end on the Close: over a stream, for a reason that
/// refuses the link, and at an acceptor.
#[test]
fn a_dial_hears_its_peer_past_a_close_of_one_try() {
    use wz_session_wire_fixtures::craft_initsyn_wire;
    const REASONS: [u8; 5] = [1, 2, 3, 4, 5];
    for (reason, dials) in REASONS
        .into_iter()
        .flat_map(|reason| [true, false].map(|dials| (reason, dials)))
    {
        for (init_came, over_a_stream) in [(false, false), (true, false), (false, true)] {
            if !dials && !init_came {
                continue;
            }
            let case = format!(
                "reason {reason}, dials {dials}, an Init came {init_came}, stream {over_a_stream}"
            );
            let params = fixture_session_init_params();
            let stray = params.policy.handshake_stray_message();
            let (actions, mut engine) = session_of(params, stray, link_of(over_a_stream))
                .expect("the build's domain holds its default");
            if dials {
                engine.process_event(E::OutboundStart);
                engine.process_event(E::LinkOpened);
            } else {
                engine.process_event(E::InboundStart);
            }
            if init_came {
                let init = if dials {
                    craft_initack_wire(&[0x11; 8])
                } else {
                    craft_initsyn_wire()
                };
                let _ = deliver(&actions, &mut engine, init);
            }
            let before = engine.get_current_state();
            let _ = deliver(&actions, &mut engine, vec![0x03, reason]);
            assert_eq!(
                actions.handshake_loss(),
                Some(HandshakeLoss::ClosedByPeer),
                "{case}"
            );
            let one_try = dials && !over_a_stream && matches!(reason, 2 | 5);
            assert_eq!(engine.get_current_state() == before, one_try, "{case}");
            assert_eq!(actions.answers_anew(), one_try, "{case}");
            if !one_try {
                continue;
            }
            if !init_came {
                let _ = deliver(&actions, &mut engine, craft_initack_wire(&[0x11; 8]));
                assert_eq!(engine.get_current_state(), S::GotInitAck, "{case}");
                assert_eq!(actions.handshake_loss(), None, "{case}: it answered");
            }
            let _ = deliver(&actions, &mut engine, craft_openack_wire(0));
            assert_eq!(engine.get_current_state(), S::Established, "{case}");
            assert_eq!(actions.handshake_loss(), None, "{case}: it opened");
        }
    }
}

/// A message only a standing session sends, a KeepAlive, a Frame or a Fragment, that comes where the
/// OpenAck is due ends the attempt under `fail` told as an OpenAck lost, since its sender opened. Where
/// the InitAck is due it is told, over datagrams, as a session its sender holds with this address
/// from before. The CONTROLS end it told as a message refused: the same messages there over a stream,
/// which carries one session alone, and a handshake message where the OpenAck is. Turned red by the
/// stream's told as a session held (`step_verdict`).
#[test]
fn a_standing_sessions_message_where_the_open_ack_is_due_tells_the_open_ack_was_lost() {
    use wz_session_wire_fixtures::craft_initsyn_wire;
    if !stray_message_is_selectable(HandshakeStrayMessage::Fail) {
        return;
    }
    let standing = [vec![0x04], vec![0x25, 0x00], vec![0x26, 0x00]];
    let handshake = [craft_initsyn_wire(), craft_initack_wire(&[0x22; 8])];
    let cases = standing
        .iter()
        .map(|wire| (wire, true, false, HandshakeLoss::OpenAckLost))
        .chain(
            standing
                .iter()
                .map(|wire| (wire, false, false, HandshakeLoss::SessionHeld)),
        )
        .chain(
            standing
                .iter()
                .map(|wire| (wire, false, true, HandshakeLoss::MessageRefused)),
        )
        .chain(
            handshake
                .iter()
                .map(|wire| (wire, true, false, HandshakeLoss::MessageRefused)),
        );
    for (wire, init_acked, over_a_stream, told) in cases {
        let case =
            format!("{wire:02x?}, the InitAck came {init_acked}, over a stream {over_a_stream}");
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = if over_a_stream {
            Arc::new(Stream)
        } else {
            Arc::new(LifecycleRecordingDriver::default())
        };
        let (actions, mut engine) = session_over(HandshakeStrayMessage::Fail, outbound)
            .expect("the build's domain holds the value");
        engine.process_event(E::OutboundStart);
        engine.process_event(E::LinkOpened);
        if init_acked {
            let _ = deliver(&actions, &mut engine, craft_initack_wire(&[0x11; 8]));
            assert_eq!(engine.get_current_state(), S::GotInitAck, "{case}");
        }
        let outcome = deliver(&actions, &mut engine, wire.clone());
        assert!(
            matches!(outcome, DriverLoopOutcome::HandshakeStrayRejected),
            "{case}: {outcome:?}"
        );
        assert_eq!(engine.get_current_state(), S::Closing, "{case}");
        assert_eq!(actions.handshake_loss(), Some(told), "{case}");
    }
}

/// Under `ignore` an InitAck repeated while the initiator waits for its OpenAck takes nothing from
/// the session: the zid, the role and the sizing caps recorded from the InitAck its step took stay
/// as they were, though the repeat names another node, another role and a narrower batch. The
/// policy drops such a message "before anything is taken from it". Turned red by a receipt that
/// records an Init's facts before the machine's step has admitted it.
#[test]
fn a_repeated_init_ack_dropped_under_ignore_takes_nothing_from_the_session() {
    for value in [
        HandshakeStrayMessage::Ignore,
        HandshakeStrayMessage::IgnoreAndReplay,
    ] {
        let Some((actions, mut engine)) = session_under(value) else {
            continue;
        };
        engine.process_event(E::OutboundStart);
        engine.process_event(E::LinkOpened);
        let _ = deliver(&actions, &mut engine, craft_initack_wire(&[0x11; 8]));
        assert_eq!(engine.get_current_state(), S::GotInitAck, "{value:?}");
        let recorded = (
            actions.peer_session_zid(),
            actions.peer_whatami_wire(),
            actions.negotiated_batch_mtu(),
        );
        // Another node (zid), another role (a router, wire 0) and a narrower batch.
        let mut repeat = craft_initack_wire_with_caps(&[0x22; 8], 0x00, 512);
        repeat[2] = 0x30;
        repeat[3..7].copy_from_slice(&[0x77; 4]);
        let outcome = deliver(&actions, &mut engine, repeat);
        assert!(
            matches!(
                outcome,
                DriverLoopOutcome::HandshakeStrayIgnored
                    | DriverLoopOutcome::HandshakeStrayReplayed
                    | DriverLoopOutcome::HandshakeStrayNotReplayed
            ),
            "{value:?}: the repeat is dropped, {outcome:?}"
        );
        assert_eq!(engine.get_current_state(), S::GotInitAck, "{value:?}");
        assert_eq!(
            (
                actions.peer_session_zid(),
                actions.peer_whatami_wire(),
                actions.negotiated_batch_mtu(),
            ),
            recorded,
            "{value:?}: the repeat took nothing"
        );
        assert_eq!(
            recorded.1,
            Some(1),
            "CONTROL: the step recorded the first InitAck's role"
        );
    }
}

/// "Established" is the machine's state and nothing else: a session that completed its handshake
/// reads established, and once `session.close` moves the machine to `Closing` it no longer does,
/// though the time it was established at stays recorded, and its handshake still reads completed,
/// which is what an owner that brings a link up asks. Turned red by a reading of the
/// establishment's time stamp as the state, which stays set through `Closing`, or by a completed
/// handshake read off the machine's state.
#[test]
fn a_session_in_closing_is_not_established() {
    if !stray_message_is_selectable(HandshakeStrayMessage::Fail) {
        return;
    }
    let (actions, mut engine) =
        session_under(HandshakeStrayMessage::Fail).expect("the build's domain holds the value");
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    let _ = deliver(&actions, &mut engine, craft_initack_wire(&[0x11; 8]));
    let _ = deliver(&actions, &mut engine, craft_openack_wire(0));
    assert_eq!(engine.get_current_state(), S::Established);
    assert!(
        actions.is_established(),
        "CONTROL: the established session reads so"
    );
    engine.process_event(E::SessionClose);
    assert_eq!(engine.get_current_state(), S::Closing);
    assert!(
        !actions.is_established(),
        "a session the machine is closing is not established"
    );
    assert!(
        actions.handshake_completed(),
        "its handshake completed, which the closing does not undo"
    );
}

/// An OpenAck that reaches an initiator still waiting for its InitAck is out of its step too.
#[test]
fn an_open_ack_before_the_init_ack_fails_or_is_dropped_by_the_policy() {
    for value in ALL_VALUES {
        let Some((actions, mut engine)) = session_under(value) else {
            continue;
        };
        engine.process_event(E::OutboundStart);
        engine.process_event(E::LinkOpened);
        let outcome = deliver(&actions, &mut engine, craft_openack_wire(0));
        let (expected, state) = match value {
            HandshakeStrayMessage::Fail => (DriverLoopOutcome::HandshakeStrayRejected, S::Closing),
            // An OpenAck repeats no step the initiator answered, so the replay drops it too.
            HandshakeStrayMessage::Ignore | HandshakeStrayMessage::IgnoreAndReplay => {
                (DriverLoopOutcome::HandshakeStrayIgnored, S::SentInitSyn)
            }
        };
        assert_eq!(
            core::mem::discriminant(&outcome),
            core::mem::discriminant(&expected),
            "{value:?}: {outcome:?}"
        );
        assert_eq!(engine.get_current_state(), state, "{value:?}");
    }
}

/// A late InitAck that reaches an ESTABLISHED session: under `ignore` it is dropped and is no
/// sign of the peer's life, so the lease stamp it would have set stays unset; under `fail` the
/// session keeps upstream's rule, where every message the peer sends counts for the lease.
#[test]
fn a_late_init_ack_keeps_out_of_the_lease_only_under_ignore() {
    for value in ALL_VALUES {
        let Some((actions, mut engine)) = session_under(value) else {
            continue;
        };
        engine.process_event(E::OutboundStart);
        engine.process_event(E::LinkOpened);
        engine.process_event(E::InitAckReceived);
        engine.process_event(E::OpenAckReceived);
        assert_eq!(engine.get_current_state(), S::Established);
        actions.link.fact_last_inbound_at(|slot| *slot = None);

        let outcome = deliver(&actions, &mut engine, craft_initack_wire(&[0x22; 8]));
        let stamped = actions.link.fact_last_inbound_at(|slot| *slot).is_some();
        assert_eq!(engine.get_current_state(), S::Established, "{value:?}");
        match value {
            HandshakeStrayMessage::Fail => {
                assert!(stamped, "fail: upstream counts it as traffic");
                assert!(
                    !matches!(
                        outcome,
                        DriverLoopOutcome::HandshakeStrayRejected
                            | DriverLoopOutcome::HandshakeStrayIgnored
                    ),
                    "fail: the establishment is over, so no step judges it: {outcome:?}"
                );
            }
            HandshakeStrayMessage::Ignore | HandshakeStrayMessage::IgnoreAndReplay => {
                assert!(
                    !stamped,
                    "ignore: a late handshake message is no sign of life"
                );
                assert!(
                    matches!(outcome, DriverLoopOutcome::HandshakeStrayIgnored),
                    "ignore: {outcome:?}"
                );
            }
        }
    }
}

/// The acceptor's side: an InitAck where an InitSyn is awaited, and the InitSyn again where the
/// OpenSyn is awaited (a peer that resent its first message because the InitAck was late).
#[test]
fn an_acceptor_judges_a_message_out_of_its_step_by_the_policy() {
    use wz_session_wire_fixtures::craft_initsyn_wire;
    for value in [HandshakeStrayMessage::Fail, HandshakeStrayMessage::Ignore] {
        let Some((actions, mut engine)) = session_under(value) else {
            continue;
        };
        engine.process_event(E::InboundStart);
        assert_eq!(engine.get_current_state(), S::AwaitingInitSyn);
        let outcome = deliver(&actions, &mut engine, craft_initack_wire(&[0x33; 8]));
        match value {
            HandshakeStrayMessage::Fail => {
                assert!(
                    matches!(outcome, DriverLoopOutcome::HandshakeStrayRejected),
                    "fail: {outcome:?}"
                );
                assert_eq!(engine.get_current_state(), S::Closing);
                continue;
            }
            HandshakeStrayMessage::Ignore => {
                assert!(
                    matches!(outcome, DriverLoopOutcome::HandshakeStrayIgnored),
                    "ignore: {outcome:?}"
                );
                assert_eq!(engine.get_current_state(), S::AwaitingInitSyn);
            }
            HandshakeStrayMessage::IgnoreAndReplay => {
                unreachable!("the replay of this repeat has its own test")
            }
        }
        let _ = deliver(&actions, &mut engine, craft_initsyn_wire());
        assert_eq!(
            engine.get_current_state(),
            S::SentInitAck,
            "the awaited InitSyn"
        );
        let outcome = deliver(&actions, &mut engine, craft_initsyn_wire());
        assert!(
            matches!(outcome, DriverLoopOutcome::HandshakeStrayReplayed),
            "ignore: the InitSyn that came again is answered again: {outcome:?}"
        );
        assert_eq!(
            engine.get_current_state(),
            S::SentInitAck,
            "ignore: the acceptor still awaits the OpenSyn"
        );
    }
}

/// A session under `value` whose sends are recorded, or `None` when the build leaves it out.
fn recording_session_under(
    value: HandshakeStrayMessage,
) -> Option<(
    Arc<LifecycleRecordingDriver>,
    Arc<SessionLinkActions>,
    TestEngine,
)> {
    recording_session_of(fixture_session_init_params(), value)
}

/// [`recording_session_under`] of a session of `params`.
fn recording_session_of(
    mut params: SessionInitParams,
    value: HandshakeStrayMessage,
) -> Option<(
    Arc<LifecycleRecordingDriver>,
    Arc<SessionLinkActions>,
    TestEngine,
)> {
    params.policy.select_handshake_stray_message(value).ok()?;
    let driver = Arc::new(LifecycleRecordingDriver::default());
    let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = driver.clone();
    let actions =
        new_session_actions(outbound, params, SetClock::new()).expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    Some((driver, actions, engine))
}

/// `ignore-and-replay`, initiator: the InitAck repeated after the OpenSyn went out is answered
/// with the very OpenSyn bytes sent first, the step keeps waiting, the OpenAck still completes
/// the establishment, and the establishment lets go of the held answer.
#[test]
fn a_repeated_init_ack_is_answered_with_the_open_syn_sent_first() {
    if !stray_message_is_selectable(HandshakeStrayMessage::IgnoreAndReplay) {
        return;
    }
    let (driver, actions, mut engine) =
        recording_session_under(HandshakeStrayMessage::IgnoreAndReplay)
            .expect("the build's domain holds the value");
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    let _ = deliver(&actions, &mut engine, craft_initack_wire(&[0x44; 8]));
    assert_eq!(engine.get_current_state(), S::GotInitAck);
    let sent = driver.snapshot().sends;
    let open_syn = sent.last().expect("the OpenSyn went out").0.clone();
    assert!(actions.held_answer_len() > 0, "the OpenSyn is held");

    let outcome = deliver(&actions, &mut engine, craft_initack_wire(&[0x44; 8]));
    assert!(
        matches!(outcome, DriverLoopOutcome::HandshakeStrayReplayed),
        "{outcome:?}"
    );
    let resent = driver.snapshot().sends;
    assert_eq!(resent.len(), sent.len() + 1, "one message more, the replay");
    assert_eq!(
        resent.last().expect("the replay").0,
        open_syn,
        "the same bytes"
    );
    assert_eq!(engine.get_current_state(), S::GotInitAck, "still waiting");

    let _ = deliver(&actions, &mut engine, craft_openack_wire(0));
    assert_eq!(engine.get_current_state(), S::Established);
    assert_eq!(actions.held_answer_len(), 0, "the establishment is over");
}

/// [`craft_initack_wire`] with a cookie of any length: the same message, its cookie length a
/// VLE of as many bytes as the length takes.
fn init_ack_with_cookie(cookie: &[u8]) -> Vec<u8> {
    let empty = craft_initack_wire(&[]);
    // The fixture's last byte is the one-byte length of its empty cookie.
    let mut wire = empty[..empty.len() - 1].to_vec();
    let mut len = cookie.len();
    loop {
        let low = (len & 0x7f) as u8;
        len >>= 7;
        if len == 0 {
            wire.push(low);
            break;
        }
        wire.push(low | 0x80);
    }
    wire.extend_from_slice(cookie);
    wire
}

/// `ignore-and-replay`, initiator, on the heap profile, which keeps a peer's cookie at any
/// length: an OpenSyn echoing a cookie longer than `HANDSHAKE_COOKIE_BYTES` is held whole and
/// replayed as it went out, as one with a short cookie is.
#[test]
fn an_open_syn_echoing_a_long_cookie_is_held_whole_and_replayed() {
    use wz_session_core::session_actions::HELD_ANSWER_MAX;
    if !stray_message_is_selectable(HandshakeStrayMessage::IgnoreAndReplay) {
        return;
    }
    let (driver, actions, mut engine) =
        recording_session_under(HandshakeStrayMessage::IgnoreAndReplay)
            .expect("the build's domain holds the value");
    let cookie = vec![0x66; HELD_ANSWER_MAX + 1];
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    let _ = deliver(&actions, &mut engine, init_ack_with_cookie(&cookie));
    assert_eq!(engine.get_current_state(), S::GotInitAck);
    let sent = driver.snapshot().sends;
    let open_syn = sent.last().expect("the OpenSyn went out").0.clone();
    assert!(
        open_syn.len() > HELD_ANSWER_MAX,
        "the cookie is echoed whole"
    );
    assert_eq!(actions.held_answer_len(), open_syn.len(), "held whole");

    let outcome = deliver(&actions, &mut engine, init_ack_with_cookie(&cookie));
    assert!(
        matches!(outcome, DriverLoopOutcome::HandshakeStrayReplayed),
        "{outcome:?}"
    );
    let resent = driver.snapshot().sends;
    assert_eq!(resent.len(), sent.len() + 1, "one message more, the replay");
    assert_eq!(
        resent.last().expect("the replay").0,
        open_syn,
        "the same bytes"
    );
}

/// `ignore-and-replay`, acceptor: an InitSyn repeated after the InitAck went out is answered
/// with the very InitAck bytes sent first (the cookie in it is the one already issued), and the
/// acceptor still awaits the OpenSyn.
#[test]
fn a_repeated_init_syn_is_answered_with_the_init_ack_sent_first() {
    use wz_session_wire_fixtures::craft_initsyn_wire;
    if !stray_message_is_selectable(HandshakeStrayMessage::IgnoreAndReplay) {
        return;
    }
    let (driver, actions, mut engine) =
        recording_session_under(HandshakeStrayMessage::IgnoreAndReplay)
            .expect("the build's domain holds the value");
    engine.process_event(E::InboundStart);
    let _ = deliver(&actions, &mut engine, craft_initsyn_wire());
    assert_eq!(engine.get_current_state(), S::SentInitAck);
    let sent = driver.snapshot().sends;
    let init_ack = sent.last().expect("the InitAck went out").0.clone();

    let outcome = deliver(&actions, &mut engine, craft_initsyn_wire());
    assert!(
        matches!(outcome, DriverLoopOutcome::HandshakeStrayReplayed),
        "{outcome:?}"
    );
    let resent = driver.snapshot().sends;
    assert_eq!(resent.len(), sent.len() + 1);
    assert_eq!(
        resent.last().expect("the replay").0,
        init_ack,
        "not a new cookie"
    );
    assert_eq!(engine.get_current_state(), S::SentInitAck);
}

/// What `ignore-and-replay` does with `repeat` given to a session that took `first` in its step
/// (an initiator its InitAck, an acceptor its InitSyn): the outcome, how many messages it sent in
/// answer, and the state the machine is left in. Asked only where the build's domain holds the
/// value.
fn replay_of(acceptor: bool, first: Vec<u8>, repeat: Vec<u8>) -> (DriverLoopOutcome, usize, S) {
    let (driver, actions, mut engine) =
        recording_session_under(HandshakeStrayMessage::IgnoreAndReplay)
            .expect("the build's domain holds the value");
    if acceptor {
        engine.process_event(E::InboundStart);
    } else {
        engine.process_event(E::OutboundStart);
        engine.process_event(E::LinkOpened);
    }
    let _ = deliver(&actions, &mut engine, first);
    let awaiting = if acceptor {
        S::SentInitAck
    } else {
        S::GotInitAck
    };
    assert_eq!(
        engine.get_current_state(),
        awaiting,
        "the step took the first"
    );
    let before = driver.snapshot().sends.len();
    let outcome = deliver(&actions, &mut engine, repeat);
    let answered = driver.snapshot().sends.len() - before;
    (outcome, answered, engine.get_current_state())
}

/// `ignore-and-replay`, initiator: the held OpenSyn answers only the InitAck it was made for, so
/// a repeat that differs from that InitAck in its version, its role, its zid, its batch, its patch
/// level or its cookie is dropped as `ignore` drops it, nothing is sent, and the step keeps
/// waiting. CONTROL: the same InitAck again is answered. Turned red by a replay that answers any
/// InitAck the step does not await (`drive::step_verdict`).
#[test]
fn a_repeated_init_ack_other_than_the_one_answered_is_dropped_unanswered() {
    use wz_session_wire_fixtures::craft_initack_wire_with_patch;
    let cookie = [0x44; 8];
    let first = || craft_initack_wire(&cookie);
    if !stray_message_is_selectable(HandshakeStrayMessage::IgnoreAndReplay) {
        return;
    }
    let control = replay_of(false, first(), first());
    assert!(
        matches!(control.0, DriverLoopOutcome::HandshakeStrayReplayed),
        "CONTROL: the same InitAck is answered: {control:?}"
    );
    assert_eq!(control.1, 1, "CONTROL: one message, the held OpenSyn");

    let edited = |at: usize, byte: u8| {
        let mut wire = first();
        wire[at] = byte;
        wire
    };
    let repeats = [
        ("another version", edited(1, 0x08)),
        ("another role", edited(2, 0x30)),
        ("another zid", edited(3, 0x77)),
        (
            "another batch",
            craft_initack_wire_with_caps(&cookie, 0x00, 512),
        ),
        (
            "another patch level",
            craft_initack_wire_with_patch(&cookie, 1),
        ),
        ("another cookie", craft_initack_wire(&[0x45; 8])),
    ];
    for (what, repeat) in repeats {
        let (outcome, answered, state) = replay_of(false, first(), repeat);
        assert!(
            matches!(outcome, DriverLoopOutcome::HandshakeStrayIgnored),
            "{what}: dropped, {outcome:?}"
        );
        assert_eq!(answered, 0, "{what}: nothing is sent");
        assert_eq!(state, S::GotInitAck, "{what}: the step keeps waiting");
    }
}

/// `ignore-and-replay`, acceptor: the held InitAck answers only the InitSyn it was made for, so a
/// repeat that differs from it in its version, its role, its zid, its batch or its patch level is
/// dropped unanswered and the acceptor still awaits the OpenSyn. CONTROL: the same InitSyn again
/// is answered. Turned red by a replay that answers any InitSyn
/// (`drive::step_verdict`).
#[cfg(feature = "session-unicast-accept")]
#[test]
fn a_repeated_init_syn_other_than_the_one_answered_is_dropped_unanswered() {
    use wz_session_wire_fixtures::{craft_initsyn_wire, craft_initsyn_wire_with_patch};
    let first = || craft_initsyn_wire_with_patch(1);
    if !stray_message_is_selectable(HandshakeStrayMessage::IgnoreAndReplay) {
        return;
    }
    let control = replay_of(true, first(), first());
    assert!(
        matches!(control.0, DriverLoopOutcome::HandshakeStrayReplayed),
        "CONTROL: the same InitSyn is answered: {control:?}"
    );
    assert_eq!(control.1, 1, "CONTROL: one message, the held InitAck");

    let edited = |at: usize, byte: u8| {
        let mut wire = first();
        wire[at] = byte;
        wire
    };
    let mut narrower = first();
    // The batch, LE, after the 4-byte zid and the resolution byte.
    narrower[8..10].copy_from_slice(&512u16.to_le_bytes());
    let repeats = [
        ("another version", edited(1, 0x08)),
        ("another role", edited(2, 0x32)),
        ("another zid", edited(3, 0x77)),
        ("a narrower batch", narrower),
        ("a higher patch level", craft_initsyn_wire_with_patch(2)),
        ("no patch level", craft_initsyn_wire()),
    ];
    for (what, repeat) in repeats {
        let (outcome, answered, state) = replay_of(true, first(), repeat);
        assert!(
            matches!(outcome, DriverLoopOutcome::HandshakeStrayIgnored),
            "{what}: dropped, {outcome:?}"
        );
        assert_eq!(answered, 0, "{what}: nothing is sent");
        assert_eq!(
            state,
            S::SentInitAck,
            "{what}: the acceptor still awaits the OpenSyn"
        );
    }
}

/// Under `ignore` nothing is held, so the same repeat sends nothing.
#[test]
fn under_ignore_no_answer_is_held_or_sent_again() {
    if !stray_message_is_selectable(HandshakeStrayMessage::Ignore) {
        return;
    }
    let (driver, actions, mut engine) = recording_session_under(HandshakeStrayMessage::Ignore)
        .expect("the build's domain holds the value");
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    let _ = deliver(&actions, &mut engine, craft_initack_wire(&[0x55; 8]));
    assert_eq!(actions.held_answer_len(), 0);
    let before = driver.snapshot().sends.len();
    let _ = deliver(&actions, &mut engine, craft_initack_wire(&[0x55; 8]));
    assert_eq!(driver.snapshot().sends.len(), before);
}

/// The cookie an acceptor's InitAck carried, read off the bytes it sent.
fn init_ack_cookie(init_ack: &[u8]) -> Vec<u8> {
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    match parse_inbound(init_ack).expect("wz parses its own InitAck") {
        InboundFrame::Init {
            is_ack: true, body, ..
        } => body
            .cookie
            .into_option()
            .map(|c| c.to_vec())
            .unwrap_or_default(),
        other => panic!("not an InitAck: {other:?}"),
    }
}

/// An acceptor given the OpenSyn it awaits with a cookie it refuses (one it never minted, and
/// none): `fail` ends the attempt, its reason INVALID, which the peer reads in a Close as
/// upstream's acceptor answers an unknown cookie, or not at all under
/// `establishment-failure = fin`; `ignore` and `ignore-and-replay` send nothing, the step keeps
/// waiting, and the OpenSyn echoing the minted cookie still opens the session. Red while the
/// acceptor drops every refused cookie silently whatever the policy.
#[test]
fn an_open_syn_with_a_refused_cookie_is_judged_by_the_policy() {
    use wz_codecs::wire_const::{T_MID_CLOSE, T_MID_OPEN};
    use wz_session_core::close_reason::CloseReason;
    use wz_session_wire_fixtures::{craft_initsyn_wire, craft_opensyn_wire};
    let mid = |bytes: &Vec<u8>| bytes.first().map(|header| header & 0x1f);
    for refused in [&[0xFFu8; 16][..], &[][..]] {
        for (value, (failure, params)) in ALL_VALUES.into_iter().flat_map(|value| {
            fixture_params_of_each_establishment_failure()
                .into_iter()
                .map(move |params| (value, params))
        }) {
            let Some((driver, actions, mut engine)) = recording_session_of(params, value) else {
                continue;
            };
            engine.process_event(E::InboundStart);
            let _ = deliver(&actions, &mut engine, craft_initsyn_wire());
            assert_eq!(engine.get_current_state(), S::SentInitAck, "{value:?}");
            let sent = driver.snapshot().sends;
            let minted = init_ack_cookie(&sent.last().expect("the InitAck went out").0);
            assert_ne!(
                minted.as_slice(),
                refused,
                "the refused cookie is not the minted one"
            );

            let outcome = deliver(&actions, &mut engine, craft_opensyn_wire(refused));
            let answered: Vec<Vec<u8>> = driver.snapshot().sends[sent.len()..]
                .iter()
                .map(|(bytes, _)| bytes.clone())
                .collect();
            assert!(
                !answered.iter().any(|bytes| mid(bytes) == Some(T_MID_OPEN)),
                "{value:?} {refused:?}: no OpenAck answers a refused cookie: {answered:?}"
            );
            if value == HandshakeStrayMessage::Fail {
                assert!(
                    matches!(outcome, DriverLoopOutcome::HandshakeStrayRejected),
                    "fail {refused:?}: {outcome:?}"
                );
                assert_eq!(
                    engine.get_current_state(),
                    S::Closing,
                    "fail {refused:?}: the attempt ends, as upstream's acceptor ends it"
                );
                assert_eq!(
                    actions.close_reason(),
                    Some(CloseReason::Invalid),
                    "fail {refused:?} {failure:?}: the reason is recorded whatever is sent"
                );
                let closes: Vec<u8> = answered
                    .iter()
                    .filter(|&bytes| mid(bytes) == Some(T_MID_CLOSE))
                    .map(|close| close[1])
                    .collect();
                assert_eq!(
                    closes,
                    Vec::from_iter(close_the_peer_reads(failure, CloseReason::Invalid)),
                    "fail {refused:?} {failure:?}: the peer reads INVALID, upstream's reason, or \
                     nothing: {answered:?}"
                );
                continue;
            }
            assert!(
                matches!(outcome, DriverLoopOutcome::HandshakeStrayIgnored),
                "{value:?} {refused:?}: {outcome:?}"
            );
            assert_eq!(
                engine.get_current_state(),
                S::SentInitAck,
                "{value:?} {refused:?}: the acceptor still awaits the OpenSyn"
            );
            assert!(
                answered.is_empty(),
                "{value:?} {refused:?}: nothing answers it: {answered:?}"
            );
            let _ = deliver(&actions, &mut engine, craft_opensyn_wire(&minted));
            assert_eq!(
                engine.get_current_state(),
                S::Established,
                "{value:?} {refused:?}: the minted cookie still opens the session"
            );
        }
    }
}
