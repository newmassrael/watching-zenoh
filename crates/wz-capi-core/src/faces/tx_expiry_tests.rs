// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A blocking put whose face's link took nothing within its deadline, on a session the
//! `tx-expiry-keeps-session` policy kept: the fan-out answers it as expired, never as sent, and
//! the face still receives every put answered as sent before and after it.

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use wz_runtime_tokio_test_support::{establish_pair_through_with, EstablishedPair};
use wz_session_core::inbound::InboundFrame;
use wz_session_core::link::{LinkRoom, RoomAnswer, RoomWait};
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
// Named here, not through `super`: the module's own import of it is the multicast group's.
use wz_session_core::qos::{CongestionControl, Priority};

/// The key every put of these tests is made on.
const KEY: &str = "wz/expiry/k";

/// A link that, while the test stalls it, answers a sender that may not drop its message that
/// there is no room, at once: the deadline of that message has passed, as it would after its
/// whole wait on a peer that reads nothing. Every frame goes to the recorder it wraps.
struct StallLink {
    recorder: Arc<wz_runtime_tokio_test_support::LifecycleRecordingDriver>,
    stalled: AtomicBool,
}

impl StallLink {
    fn stall(&self, stalled: bool) {
        self.stalled.store(stalled, Ordering::SeqCst);
    }
}

impl BoxedLinkDriver for StallLink {
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        self.recorder.send_blocking(bytes, reliability)
    }
    fn wait_for_room(&self, _priority: Priority, wait: RoomWait) -> RoomAnswer {
        if matches!(wait, RoomWait::Block { .. }) && self.stalled.load(Ordering::SeqCst) {
            return RoomAnswer::at_once(LinkRoom::Congested);
        }
        RoomAnswer::at_once(LinkRoom::Free)
    }
    fn open_blocking(&self) {}
    fn close(&self, _: wz_session_core::link::CloseWait) {}
}

/// A session with one face, whose link the returned handle stalls, and whose own session keeps
/// itself through an expiry as `tx-expiry-keeps-session` states.
async fn kept_face() -> (SharedSession, EstablishedPair, Arc<StallLink>) {
    let mut made = None;
    let face = establish_pair_through_with(
        0x07,
        0x08,
        |params| params.tx_queue.expiry_keeps_session = true,
        |recorder| -> Arc<dyn BoxedLinkDriver + Send + Sync> {
            let link = Arc::new(StallLink {
                recorder,
                stalled: AtomicBool::new(false),
            });
            made = Some(Arc::clone(&link));
            link
        },
    )
    .await;
    let link = made.expect("the link was made");
    let shared = SharedSession::new(
        TokioTime::new(),
        [0x11; 16].into(),
        SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
    )
    .expect("test host entropy");
    assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &face.resp_actions, false));
    (shared, face, link)
}

/// The payloads of the Puts the face was sent since its `before`-th send, in order.
fn puts_since(pair: &EstablishedPair, before: usize) -> Vec<Vec<u8>> {
    let mut payloads = Vec::new();
    for (bytes, _) in pair.resp_driver.snapshot().sends.iter().skip(before) {
        let Ok(InboundFrame::Frame { payload, .. }) = pair.init_actions.handle_inbound(bytes)
        else {
            continue;
        };
        for message in parse_frame_payload(&payload).expect("the frame decodes") {
            let NetworkMessage::Push(push) = message else {
                continue;
            };
            if let wz_codecs::push::PushOwnedVariant::CodecZenohMsgPut(put) = &push.body {
                payloads.push(
                    wz_session_core::put_payload::inline_bytes(put)
                        .expect("an inline payload")
                        .to_vec(),
                );
            }
        }
    }
    payloads
}

/// A put that may not be dropped.
fn blocking() -> PublishOptions<'static> {
    PublishOptions::put().with_congestion_control(CongestionControl::Block)
}

/// What a stall past the deadline came to, `put` making each put.
struct Stalled {
    /// The payloads of the puts answered as sent, in the order they were made.
    answered: Vec<Vec<u8>>,
    /// The answer of the put made while the link was stalled.
    refused: Result<usize, FanoutError>,
    /// The payloads the face was sent.
    received: Vec<Vec<u8>>,
}

/// One put before the stall, one while the link is stalled, and three after it is let go, each
/// through `put`, which answers as the fan-out does.
fn stall_once(
    face: &EstablishedPair,
    link: &StallLink,
    put: impl Fn(&[u8]) -> Result<usize, FanoutError>,
) -> Stalled {
    let before = face.resp_driver.snapshot().sends.len();
    let mut answered = Vec::new();
    put(b"before").expect("CONTROL: a put on a link with room is sent");
    answered.push(b"before".to_vec());
    link.stall(true);
    let refused = put(b"stalled");
    link.stall(false);
    for n in 0..3u8 {
        let payload = [b'a', b'f', b't', b'e', b'r', b'0' + n];
        put(&payload).expect("CONTROL: a put on the kept session's link with room is sent");
        answered.push(payload.to_vec());
    }
    Stalled {
        answered,
        refused,
        received: puts_since(face, before),
    }
}

/// What every stall past the deadline holds: the stalled put is refused as expired, and the face
/// receives exactly the puts answered as sent, in order, the stalled one not among them.
fn assert_answers_are_deliveries(stalled: Stalled) {
    assert_eq!(
        stalled.refused,
        Err(FanoutError::Expired),
        "a blocking put that found no room within its deadline was answered as sent"
    );
    assert_eq!(
        stalled.received, stalled.answered,
        "the face received exactly the puts answered as sent"
    );
}

/// A literal-key put: refused as expired, and every answered put arrives. Turned red by an
/// expiry read as a link that is down (`Leg::of_publish` folding `PublishError::Expired` into
/// `Leg::Skipped`), which answers the stalled put `Ok`.
#[tokio::test]
async fn a_blocking_put_past_its_deadline_on_a_kept_session_is_refused_and_answers_are_deliveries()
{
    let (shared, face, link) = kept_face().await;
    let stalled = stall_once(&face, &link, |payload| {
        shared.publish_all(KEY, payload, &blocking())
    });
    assert_answers_are_deliveries(stalled);
}

/// The plain lane's put, the first of its two faces stalled past the deadline: the other face is
/// sent it, so it is answered as sent. The CONTROL is the same put with the stalled face alone,
/// told expired. Turned red by a lane that answers one face's failure past another that took the
/// put (`SharedSession::put_plain_to`).
#[tokio::test]
async fn a_plain_put_one_face_took_is_sent_though_another_expired() {
    let params = blocking().plain_put_params();
    assert_eq!(
        params.is_some(),
        wz_session_core::publish_options::SENDS_PLAIN_PUTS,
        "the build's answer for a plain Put is the build's one answer"
    );
    // No plain lane in this build: what the test holds here is that the build says so.
    let Some(params) = params else {
        return;
    };
    let (shared, face, link) = kept_face().await;
    let plain = |payload: &[u8]| {
        shared
            .put_plain_declared(KEY, 0, payload, &params)
            .expect("no face stamps what it sends, and no group is joined")
    };
    link.stall(true);
    assert_eq!(
        plain(b"alone"),
        Err(FanoutError::Expired),
        "CONTROL: no other face"
    );
    let other = wz_runtime_tokio_test_support::establish_capability_pair_between(
        9,
        10,
        false,
        false,
        |_| {},
    )
    .await;
    assert!(shared.face_up(LISTENER_FACE_STRIDE + 2, &other.resp_actions, false));
    let before = [&face, &other].map(|pair| pair.resp_driver.snapshot().sends.len());
    assert_eq!(plain(b"both"), Ok(0), "the second face took it");
    assert_eq!(puts_since(&face, before[0]), Vec::<Vec<u8>>::new());
    assert_eq!(puts_since(&other, before[1]), [b"both".to_vec()]);
}

/// The same through a declared key, which each face names by its own alias table. Turned red by
/// `Leg::of_alias` folding `PublishAliasError::Expired` into `Leg::Skipped`.
#[tokio::test]
async fn a_blocking_aliased_put_past_its_deadline_on_a_kept_session_is_refused() {
    let (shared, face, link) = kept_face().await;
    let id = shared
        .declare_keyexpr(KEY.to_owned())
        .expect("an id is free");
    let stalled = stall_once(&face, &link, |payload| {
        shared.publish_aliased_all(id, None, payload, &blocking())
    });
    assert_answers_are_deliveries(stalled);
}
