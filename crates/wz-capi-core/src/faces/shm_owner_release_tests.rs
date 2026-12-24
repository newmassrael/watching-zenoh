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
use wz_runtime_tokio_test_support::{
    establish_pair_through, EstablishedPair, LifecycleRecordingDriver,
};
use wz_session_core::inbound::InboundFrame;
use wz_session_core::link::{LinkRoom, RoomAnswer, RoomWait};
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
use wz_shm_host::shm_buffer::{reference_state, IssuedBuffer, ReferenceState};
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
    fn close(&self, _: wz_session_core::link::CloseWait) {}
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

/// A put of a chunk the caller gives up, as one of the node's doors makes it.
type GiveUp =
    fn(&SharedSession, &str, Arc<IssuedBuffer>, &PublishOptions<'_>) -> Result<usize, FanoutError>;

/// The registry's own put of a chunk of this process's provider.
fn by_the_registry(
    shared: &SharedSession,
    key: &str,
    chunk: Arc<IssuedBuffer>,
    opts: &PublishOptions<'_>,
) -> Result<usize, FanoutError> {
    shared.publish_shm_all(key, chunk, opts)
}

/// The port's publication of the chunk's handle, which the chunk becomes without a second
/// reference.
fn through_the_port(
    shared: &SharedSession,
    key: &str,
    chunk: Arc<IssuedBuffer>,
    opts: &PublishOptions<'_>,
) -> Result<usize, FanoutError> {
    shared.engine_ref().publish_shm_on_wire_all(
        key,
        &WireKey::literal(),
        IssuedBuffer::into_send_handle(chunk),
        opts,
    )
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
    (key, put): (&'static str, GiveUp),
    watch: Duration,
) -> WhileHeld {
    let mut chunk = IssuedBuffer::alloc(BYTES.len()).expect("a POSIX segment");
    chunk.write(BYTES);
    let chunk = Arc::new(chunk);
    let descriptor = chunk.descriptor();
    let before = face.resp_driver.snapshot().sends.len();
    link.arm();
    let opener = OpenOnDrop(Arc::clone(link));
    let (returned_tx, returned_rx) = mpsc::channel();
    let putter = {
        let shared = Arc::clone(shared);
        let runtime = tokio::runtime::Handle::current();
        std::thread::spawn(move || {
            let _runtime = runtime.enter();
            let answer = put(
                &shared,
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
        // Asked of the chunk's own header and not of the `Arc` it was given up in, which a put may
        // take the chunk out of.
        let held = matches!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(references)) if references > 0
        );
        (returned, held)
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

/// A subscriber of the node, with what it heard: the bytes, and whether it held the chunk alone
/// when its callback ran.
type Heard = Arc<StdMutex<Vec<(Vec<u8>, bool)>>>;

/// The node, its one face and the gate on that face's link, with a subscriber of the node on
/// `HEARD`.
async fn a_node_hearing_one_key() -> (Arc<SharedSession>, EstablishedPair, Arc<GateLink>, Heard) {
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
    let heard: Heard = Arc::default();
    let sink_log = Arc::clone(&heard);
    let sink: SubscriberSink = Arc::new(move || {
        let log = Arc::clone(&sink_log);
        Box::new(move |sample: &SampleRef<'_>| {
            // Read inside the callback: whatever the put still holds is alive here.
            let alone = sample
                .payload_shared
                .and_then(|bytes| bytes.shm_chunk().map(|chunk| chunk.is_unique()))
                .unwrap_or(false);
            log.lock()
                .expect("test mutex")
                .push((sample.payload.to_vec(), alone));
        })
    });
    shared
        .port_subscriber(HEARD.to_owned(), Locality::Any, sink)
        .expect("the subscriber is declared");
    (shared, face, link, heard)
}

/// The CONTROL first: a put that a subscriber of the node hears must take the plane's observer
/// to deliver, so it does not return, and its chunk stays alive, while the test holds the
/// observer; let go, it delivers the chunk, which the subscriber holds alone. Then the put nobody
/// here hears: it returns with the observer still held, the face has its frame, and the chunk is
/// gone.
async fn an_unheard_put_lets_its_chunk_go(put: GiveUp) {
    let (shared, face, link, heard) = a_node_hearing_one_key().await;

    let control = put_while_the_plane_is_held(&shared, &face, &link, (HEARD, put), WAITS_FOR);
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
        &[(BYTES.to_vec(), true)],
        "the subscriber here heard the chunk once, and held it alone: the put gave it up"
    );

    let unheard =
        put_while_the_plane_is_held(&shared, &face, &link, (UNHEARD, put), RETURNS_WITHIN);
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

/// The registry's own put. Turned red by a fan-out that asks whether the plane hears the key only
/// in the local leg, after the remote legs (`narrowed` in `SharedSession::publish_shm_all` left
/// unread), where that put waited on the observer with its chunk alive.
#[tokio::test]
#[cfg_attr(
    miri,
    ignore = "the interpreter stays past half an hour on a put of a POSIX shared-memory segment, as on the declared shm put of faces.rs, read there as one large operation, not a wait loop"
)]
async fn an_unheard_shm_put_lets_its_chunk_go_without_waiting_on_the_local_plane() {
    an_unheard_put_lets_its_chunk_go(by_the_registry).await;
}

/// The port's publication of a handle, as the registry's own put. Turned red by
/// `SharedSession::publish_shm_handle_on_wire_all` fanning out with the caller's options and not
/// `narrowed`, or by a local leg that borrows the handle (`Session::publish_shm`), where the
/// subscriber here found the put's handle beside its own.
#[tokio::test]
#[cfg_attr(
    miri,
    ignore = "the interpreter stays past half an hour on a put of a POSIX shared-memory segment, as on the declared shm put of faces.rs, read there as one large operation, not a wait loop"
)]
async fn an_unheard_handle_put_through_the_port_lets_its_chunk_go_as_the_registrys_does() {
    an_unheard_put_lets_its_chunk_go(through_the_port).await;
}
