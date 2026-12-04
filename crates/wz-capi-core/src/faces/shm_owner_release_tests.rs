// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put of a chunk of shared memory the caller gives up, which no subscriber of the node hears,
//! lets go of the chunk once its frame is on the link, without waiting on the local plane: the
//! receiver of the frame may write the chunk only when it finds its own reference alone. The test
//! holds the plane's observer from the moment the put's frame is on its way, as a drive holds it
//! while it dispatches, so the order of the two threads is fixed and no clock decides anything.

use super::*;
use std::sync::mpsc;
use std::sync::Condvar;
use std::time::Duration;
use wz_runtime_tokio::shm_buffer::IssuedBuffer;
use wz_runtime_tokio_test_support::{
    establish_pair_through, EstablishedPair, LifecycleRecordingDriver,
};
use wz_session_core::inbound::InboundFrame;
use wz_session_core::link::{LinkRoom, RoomAnswer, RoomWait};
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
// Named here, not through `super`: the module's own import of it is the multicast group's.
use wz_session_core::qos::{CongestionControl, Priority};

/// The key a subscriber of the node hears.
const HEARD: &str = "wz/shm-owner/heard";
/// The key nobody in the node hears.
const UNHEARD: &str = "wz/shm-owner/unheard";
/// The bytes every put writes into its chunk.
const BYTES: &[u8] = b"owner";
/// How long a put that needs nothing the test holds is given to return. Generous: it is the
/// time after which a put that waits on the held observer is reported, not a measurement.
const RETURNS_WITHIN: Duration = Duration::from_secs(10);
/// How long a put that must wait on the held observer is watched not returning.
const WAITS_FOR: Duration = Duration::from_millis(300);

/// A link that holds the first sender to ask it for room after the test arms it, until the test
/// lets it go. Every frame goes to the recorder it wraps.
struct GateLink {
    recorder: Arc<LifecycleRecordingDriver>,
    state: StdMutex<Gate>,
    changed: Condvar,
}

#[derive(Default)]
struct Gate {
    armed: bool,
    held: bool,
    open: bool,
}

impl GateLink {
    fn state(&self) -> MutexGuard<'_, Gate> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn arm(&self) {
        *self.state() = Gate {
            armed: true,
            ..Gate::default()
        };
    }

    /// Whether a sender came to be held within `within`.
    fn await_held(&self, within: Duration) -> bool {
        let state = self.state();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, within, |gate| !gate.held)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.held
    }

    fn open(&self) {
        self.state().open = true;
        self.changed.notify_all();
    }
}

impl BoxedLinkDriver for GateLink {
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        self.recorder.send_blocking(bytes, reliability)
    }
    fn wait_for_room(&self, _priority: Priority, wait: RoomWait) -> RoomAnswer {
        if let RoomWait::Block { .. } = wait {
            let mut state = self.state();
            if state.armed {
                state.armed = false;
                state.held = true;
                self.changed.notify_all();
                while !state.open {
                    state = self
                        .changed
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                }
            }
        }
        RoomAnswer::at_once(LinkRoom::Free)
    }
    fn open_blocking(&self) {}
    fn close_blocking(&self) {}
}

/// Opens the gate when dropped, so a failed assertion does not leave the sender held.
struct OpenOnDrop(Arc<GateLink>);

impl Drop for OpenOnDrop {
    fn drop(&mut self) {
        self.0.open();
    }
}

/// The payloads of the Puts the face was sent since its `before`-th send.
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

/// What a put on `key` came to while the plane's observer was held from the moment its frame
/// was on its way.
struct WhileHeld {
    /// The put returned while the observer was held.
    returned: bool,
    /// The chunk was still alive when the test stopped watching, the observer still held.
    owner_alive: bool,
    /// The put's answer, read once the observer was let go.
    answer: Result<usize, FanoutError>,
    /// The payloads of the puts the face was sent.
    received: Vec<Vec<u8>>,
}

/// Put a chunk the caller gives up on `key`, hold the plane's observer once the put's frame
/// asks the face's link for room, and watch the put for `watch` with the observer held.
fn put_while_the_plane_is_held(
    shared: &Arc<SharedSession>,
    face: &EstablishedPair,
    link: &Arc<GateLink>,
    key: &'static str,
    watch: Duration,
) -> WhileHeld {
    let mut chunk = IssuedBuffer::alloc(BYTES.len()).expect("a POSIX segment");
    chunk.write(BYTES);
    let chunk = Arc::new(chunk);
    let owner = Arc::downgrade(&chunk);
    let before = face.resp_driver.snapshot().sends.len();
    link.arm();
    let opener = OpenOnDrop(Arc::clone(link));
    let (returned_tx, returned_rx) = mpsc::channel();
    let putter = {
        let shared = Arc::clone(shared);
        let runtime = tokio::runtime::Handle::current();
        std::thread::spawn(move || {
            let _runtime = runtime.enter();
            let answer = shared.publish_shm_all(
                key,
                chunk,
                &PublishOptions::put().with_congestion_control(CongestionControl::Block),
            );
            let _ = returned_tx.send(());
            answer
        })
    };
    assert!(
        link.await_held(RETURNS_WITHIN),
        "the put on {key} never asked the face's link for room"
    );
    let (returned, owner_alive) = {
        let _observer = shared.local.observer().guard();
        link.open();
        let returned = returned_rx.recv_timeout(watch).is_ok();
        (returned, owner.upgrade().is_some())
    };
    drop(opener);
    let answer = putter.join().expect("the putting thread ends");
    WhileHeld {
        returned,
        owner_alive,
        answer,
        received: puts_since(face, before),
    }
}

/// The CONTROL first: a put that a subscriber of the node hears must take the plane's observer
/// to deliver, so it does not return, and its chunk stays alive, while the test holds the
/// observer; let go, it delivers. Then the put nobody here hears: it returns with the observer
/// still held, the face has its frame, and the chunk is gone. Turned red by a fan-out that asks
/// whether the plane hears the key only in the local leg, after the remote legs (`narrowed` in
/// `SharedSession::publish_shm_all` left unread), where that put waited on the observer with its
/// chunk alive.
#[tokio::test]
async fn an_unheard_shm_put_lets_its_chunk_go_without_waiting_on_the_local_plane() {
    let mut made = None;
    let face = establish_pair_through(
        0x09,
        0x0A,
        |recorder| -> Arc<dyn BoxedLinkDriver + Send + Sync> {
            let link = Arc::new(GateLink {
                recorder,
                state: StdMutex::new(Gate::default()),
                changed: Condvar::new(),
            });
            made = Some(Arc::clone(&link));
            link
        },
    )
    .await;
    let link = made.expect("the link was made");
    let shared = Arc::new(
        SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy"),
    );
    assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &face.resp_actions, false));
    let heard = Arc::new(StdMutex::new(Vec::<Vec<u8>>::new()));
    let sink_log = Arc::clone(&heard);
    let sink: SubscriberSink = Arc::new(move || {
        let log = Arc::clone(&sink_log);
        Box::new(move |sample: &dyn SampleView| {
            log.lock()
                .expect("test mutex")
                .push(sample.payload().to_vec());
        })
    });
    shared
        .port_subscriber(HEARD.to_owned(), Locality::Any, sink)
        .expect("the subscriber is declared");

    let control = put_while_the_plane_is_held(&shared, &face, &link, HEARD, WAITS_FOR);
    assert!(
        !control.returned && control.owner_alive,
        "CONTROL: a put a subscriber here hears waits on the held observer with its chunk alive"
    );
    assert_eq!(
        control.answer,
        Ok(1),
        "CONTROL: the subscriber here was delivered to"
    );
    assert_eq!(
        control.received,
        vec![BYTES.to_vec()],
        "CONTROL: the face has the frame"
    );
    // Run whatever the publish staged; a build that runs the fire inside the put has none.
    shared.drain_local_plane();
    assert_eq!(
        heard.lock().expect("test mutex").as_slice(),
        &[BYTES.to_vec()],
        "CONTROL: the subscriber here heard the chunk's bytes once"
    );

    let unheard = put_while_the_plane_is_held(&shared, &face, &link, UNHEARD, RETURNS_WITHIN);
    assert_eq!(
        unheard.received,
        vec![BYTES.to_vec()],
        "the face has the frame of the put nobody here hears"
    );
    assert!(
        unheard.returned,
        "a put nobody here hears waited on the plane's observer after its frame was on the link"
    );
    assert!(
        !unheard.owner_alive,
        "a put nobody here hears still held its chunk after it returned"
    );
    assert_eq!(unheard.answer, Ok(0), "nobody here was delivered to");
}
