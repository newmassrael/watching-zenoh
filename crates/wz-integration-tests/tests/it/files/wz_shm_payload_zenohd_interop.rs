// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `transport-shm` -- the PAYLOAD, in both directions, against upstream's own SHM
//! publisher and subscriber.
//!
//! ## What was unmeasured
//!
//! `wz_shm_establishment_zenohd_interop` proves the two sides AGREE on shared
//! memory (`shm negotiated = true`, challenge-response both ways). Nothing ever
//! put a payload through that agreement with a zenoh process on the other end:
//! the atom's reason said so ("no CROSS-IMPL payload witness yet"), and the only
//! SHM round trip in the tree was wz's writer read back by wz's reader, which is
//! a self-witness of exactly the kind the establishment tests were written to
//! escape.
//!
//! `zenohd` cannot fill the gap: it relays an SHM buffer and never makes or reads
//! one. Upstream ships the two programs that do, `z_pub_shm` and `z_sub_shm`
//! (`examples/examples/`), and `ZENOHD_SHM=1 scripts/build-zenohd.sh` builds them
//! beside the shared-memory `zenohd`. `z_sub_shm` prints the kind of buffer each
//! sample arrived in -- `[SHM (IMMUT)]` or `[RAW]` -- which is the discriminator
//! this file relies on: a payload delivered raw proves nothing about shared
//! memory, and a delivered payload is the only thing a lenient reader would check.
//!
//! ## The legs
//!
//! ```text
//!   zenoh z_pub_shm --connect--> [ wz listener, a counting client ]   (leg 1, control)
//!   [ wz dialer, a put of a buffer ] --connect--> zenoh z_sub_shm --listen (leg 2, 3)
//! ```
//!
//! Leg 1 reads what zenoh wrote: upstream's provider allocates in a POOL, names a
//! header slot in ITS metadata segment, and the four-varint descriptor names that
//! slot. Its CONTROL is the same publisher against a wz acceptor that does not
//! offer SHM: zenoh then sends the payload raw, so that arm passing while leg 1
//! fails is the evidence that the failure is about shared memory and not about the
//! topology, the declarations or the harness.
//!
//! Legs 2 and 3 are wz's writer read by zenoh's reader, which validates the
//! header before it maps anything (`commons/zenoh-shm/src/reader.rs` @
//! `pub fn read_shmbuf(`). Leg 3 is the lifecycle arm: the publisher lets go of
//! its payload the moment its put returns, which is what every real
//! publisher does, and the receiver reads some time later. Until R3038 that arm
//! FAILED (open-debt item 823 (6): wz's provider unlinked the segment when its
//! owner dropped) and was a PIN of the defect; the provider now holds a chunk by
//! the reference count upstream uses, and the leg is the positive twin of leg 2.
//!
//! Both directions also read the reference count itself off the OTHER side's
//! header. Leg 1 reads zenoh's metadata segment after wz has read each sample and
//! asserts every chunk was given back; legs 2 and 3 assert that the chunk comes
//! home to wz's provider after zenoh's subscriber lets go, a decrement made by
//! zenoh's own `Drop for ShmBufInner`.
//!
//! ## The wz node is the ordinary one
//!
//! Both sides of the wz process are a zenoh session of the cooperative engine, opened by
//! `zenoh::open` from a configuration that enables shared memory, as an application opens one.
//! Nothing is installed by hand but a COUNTING client in the storage the receiving session reads
//! through, which shows how many data segments it mapped, and the chunk each payload names is read
//! back through `ZBytes::shm_descriptor` (`internal`), by which the legs read the chunk's header
//! in the provider's metadata.
//!
//! Requires `ZENOHD_SHM=1 scripts/build-zenohd.sh`. SKIPs where the oracle is
//! absent, like the establishment test: hosted CI does not provision a source
//! build for it.

use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use wz_integration_tests::bounded::BoundedStatus as _;
use wz_integration_tests::common::{
    read_captured, wait_for_substring, zenoh_shm_example_binary, ChildGuard, PortReservation,
};
use wz_session_core::extshm::ShmDescriptor;
use wz_shm_host::shm_auth_segment::tx_handoff_holds;
use wz_shm_host::shm_buffer::{chunk_position, is_invalidated, reference_state, ReferenceState};
use zenoh::bytes::ZBytes;
use zenoh::shm::{
    PosixShmClient, PosixShmProviderBackendBinaryHeap, ProtocolID, SegmentID, ShmClient,
    ShmClientStorage, ShmProviderBuilder, ShmSegment, WithProtocolID, ZShm,
};
use zenoh::{Config, Session, Wait};

/// How long a wait for zenoh, or for a header, may run before the test names it
/// stalled: a guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// How often a wait reads its capture or its header again.
const POLL: Duration = Duration::from_millis(10);

/// The window of zenoh's validator, which invalidates a chunk nobody confirmed in
/// it (`commons/zenoh-shm/src/watchdog/validator.rs` @
/// `WatchdogValidator::new(Duration::from_millis(100));`). A wait that has to span
/// windows of it is wall time by nature: the validator runs on its own clock.
const VALIDATOR_WINDOW: Duration = Duration::from_millis(100);

/// Read `done` until it holds or the stall guard runs out, and say whether it held.
fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let stall = Instant::now() + STALL;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= stall {
            return false;
        }
        std::thread::sleep(POLL);
    }
}

/// What `z_pub_shm` appends to its `[idx] ` prefix by default.
const ZENOH_PAYLOAD: &str = "Pub from Rust SHM!";

/// What `z_sub_shm` prints for a sample that arrived through shared memory, as
/// opposed to `[RAW]`: the front of either of its two SHM labels.
///
/// The example labels a shared-memory buffer `SHM (MUT)` when it can convert it
/// to a mutable one and `SHM (IMMUT)` when it cannot, and that is a question
/// about the REFERENCE COUNT, not about shared memory
/// (`examples/examples/z_sub_shm.rs` @ `Ok(_shm_mut) => "SHM (MUT)",`). A buffer
/// a zenoh publisher is still holding is shared and reads `IMMUT`; a buffer
/// whose only holder is the receiver reads `MUT`, and wz's payload is the second
/// kind. The discriminator is `SHM` against `RAW`.
const ZENOH_SAW_SHM: &str = "[SHM (";

/// The key both upstream programs publish and subscribe under.
const EXAMPLE_KEYS: &str = "demo/example/**";

/// The default client set's POSIX client, counting the data segments it attaches, so a leg reads
/// how many mappings the reader made for the chunks it was handed.
#[derive(Debug)]
struct CountingPosix {
    attaches: Arc<AtomicUsize>,
}

impl WithProtocolID for CountingPosix {
    fn id(&self) -> ProtocolID {
        PosixShmClient.id()
    }
}

impl ShmClient for CountingPosix {
    fn attach(&self, segment: SegmentID) -> zenoh::Result<Arc<dyn ShmSegment>> {
        self.attaches.fetch_add(1, Ordering::SeqCst);
        PosixShmClient.attach(segment)
    }
}

/// Start an upstream SHM example with the flags every leg shares, its output
/// going to one capture file. `RUST_LOG` is raised so a failing leg can show what
/// zenoh itself said about the buffer it refused.
fn spawn_zenoh(
    binary: &std::path::Path,
    name: &str,
    args: &[String],
) -> (ChildGuard, std::fs::File) {
    let log = tempfile::tempfile().expect("capture");
    let child = Command::new(binary)
        .args(args)
        .args(["--no-multicast-scouting", "--enable-shm"])
        .env(
            "RUST_LOG",
            "zenoh=info,zenoh_shm=debug,zenoh_transport=debug",
        )
        .stdout(Stdio::from(log.try_clone().expect("dup")))
        .stderr(Stdio::from(log.try_clone().expect("dup")))
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {name}: {e}"));
    (ChildGuard::wrap(name.to_string(), child), log)
}

/// A wz peer that looks for nobody, listening on `listen` and dialling `connect` (each an
/// endpoint or nothing), whose links offer shared memory when `shm` says so.
fn peer(listen: Option<&str>, connect: Option<&str>, shm: bool) -> Config {
    let list = |endpoint: Option<&str>| endpoint.map(|e| format!("\"{e}\"")).unwrap_or_default();
    Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{}] }},
              connect: {{ endpoints: [{}] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              transport: {{ shared_memory: {{ enabled: {shm} }} }} }}"#,
        list(listen),
        list(connect),
    ))
    .expect("a configuration zenoh reads")
}

/// Whether `session` holds a transport that negotiated shared memory.
fn negotiated(session: &Session) -> bool {
    session.info().transports().wait().any(|t| t.is_shm())
}

/// Put `payload` on `key` once `session` knows a subscriber of it: a put the session holds
/// no subscriber for is sent nowhere, and a put made again would be another chunk.
fn put_once_matched(session: &Session, key: &str, payload: ZBytes) {
    let publisher = session
        .declare_publisher(key.to_owned())
        .wait()
        .expect("declares the publisher");
    let matched = wait_until(|| {
        publisher
            .matching_status()
            .wait()
            .is_ok_and(|status| status.matching())
    });
    assert!(
        matched,
        "the subscriber of {key} never reached the wz session"
    );
    publisher.put(payload).wait().expect("puts");
}

/// What the wz subscriber keeps of the samples it is handed, beyond their bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RunMode {
    /// Keep nothing: every sample is let go of when its callback returns.
    Resolving,
    /// Take a buffer of the FIRST chunk off its sample and hold it (a reference of the
    /// test's own, sharing the chunk's confirmation), and let go of every sample, so that
    /// zenoh's OWN watchdog validator can be watched deciding between a chunk wz still holds
    /// and chunks wz has let go of.
    HeldBuffer,
    /// The application KEEPS the first sample's payload it is handed and lets go of the rest
    /// by returning from its callback. What is kept is then the payload as it was delivered,
    /// and not a buffer the test took, so the chunk's survival is what keeping a sample does.
    RetainedSample,
}

/// What zenoh's own validator did with the chunks of a [`RunMode::HeldBuffer`] or a
/// [`RunMode::RetainedSample`] run, read off the headers in zenoh's metadata segment.
struct WatchdogOutcome {
    /// Whether the chunk wz held stayed un-invalidated for the whole hold.
    held_stayed_valid: bool,
    /// How many chunks wz let go of.
    released: usize,
    /// Of those, the ones zenoh's validator had NOT invalidated by the end of the
    /// wait, each with what its header says: whether it is invalidated and what its
    /// reference count is. A chunk nobody holds and nobody confirms is invalidated
    /// within a window or two.
    released_still_valid: Vec<(ShmDescriptor, Option<bool>, Option<ReferenceState>)>,
}

/// THE WATCHDOG, read off ZENOH'S validator. wz holds the first chunk and let go of every
/// other. zenoh's validator clears each chunk's bit every 100 ms and invalidates one that
/// nobody confirmed in the window, so if wz confirms the bit zenoh's validator reads, the
/// held chunk stays valid for as long as it is held (six windows here) and the released
/// ones, which nobody confirms any more, do not. A wz that confirmed a DIFFERENT bit would
/// see its held chunk invalidated.
///
/// It runs while the session is open, so wz keeps acknowledging what zenoh sends while
/// zenoh's validator is watched.
///
/// `None` when fewer than two descriptors were seen, so there is no control.
fn probe_watchdog(seen: &StdMutex<Vec<ShmDescriptor>>) -> Option<WatchdogOutcome> {
    let descriptors = seen.lock().expect("seen").clone();
    if descriptors.len() < 2 {
        return None;
    }
    let held_descriptor = descriptors[0];
    // The hold spans six windows of the validator, which is the subject: a chunk wz
    // holds but does not confirm in zenoh's bit is invalidated within one or two.
    let held_until = Instant::now() + 6 * VALIDATOR_WINDOW;
    let mut held_stayed_valid = true;
    while Instant::now() < held_until {
        if is_invalidated(&held_descriptor) != Some(false) {
            held_stayed_valid = false;
            break;
        }
        std::thread::sleep(POLL);
    }
    let released = descriptors[1..].to_vec();
    let mut still_valid = released.clone();
    wait_until(|| {
        still_valid.retain(|d| is_invalidated(d) != Some(true));
        still_valid.is_empty()
    });
    Some(WatchdogOutcome {
        held_stayed_valid,
        released: released.len(),
        released_still_valid: still_valid
            .iter()
            .map(|d| (*d, is_invalidated(d), reference_state(d)))
            .collect(),
    })
}

/// What one run of a zenoh publisher against a wz subscriber saw.
struct ZenohToWz {
    /// Whether the wz session negotiated SHM with the publisher.
    negotiated: bool,
    /// The payload of every sample the wz subscriber was handed.
    received: Vec<Vec<u8>>,
    /// How many of them were handed up as shared memory, each naming its chunk.
    in_shm: usize,
    /// Of the chunks zenoh's provider handed over, how many were still holding
    /// the reference zenoh took for wz once the wz side had read them, after a
    /// wait for the publisher's own release to land. A wz that never gives a
    /// reference back leaves every one of them at one, in a header zenoh owns.
    unreleased: Vec<(ShmDescriptor, Option<ReferenceState>)>,
    /// Of the chunks zenoh's provider handed over, those its OWN watchdog
    /// validator had not invalidated once the wz side had read them and, by the
    /// handoff counters, acknowledged them. zenoh's sender keeps a hard reference
    /// to every buffer it sends, and that reference keeps the buffer's watchdog bit
    /// confirmed, until the receiver lowers the sender's handoff counter; a wz that
    /// never does leaves every chunk confirmed for as long as the publisher runs
    /// (MEASURED: counter at 3 after three puts and still 3 seconds later, every
    /// chunk confirmed and not invalidated), where a chunk its receiver
    /// acknowledged is invalidated within about 200 ms. Read off zenoh's own header.
    uninvalidated: Vec<(ShmDescriptor, Option<bool>)>,
    /// What zenoh's validator did, in [`RunMode::HeldBuffer`] and
    /// [`RunMode::RetainedSample`] only.
    watchdog: Option<WatchdogOutcome>,
    /// In [`RunMode::RetainedSample`] only: whether the reference zenoh took for the
    /// chunk of the sample the application kept was given back once that sample was
    /// dropped.
    kept_given_back: Option<bool>,
    /// How many data segments the wz side mapped while the run lasted.
    data_segment_maps: usize,
    /// How many distinct data segments the chunks wz was handed lie in, read off
    /// zenoh's own headers.
    segments_served: usize,
    /// Everything the publisher printed.
    zenoh_log: String,
}

/// Run `z_pub_shm` against a wz listener with a subscriber declared, until three samples
/// arrived or the budget ran out, the subscriber keeping what `mode` says. `offer_shm` says
/// whether the wz side offers shared memory at establishment; when it does not, zenoh must
/// send the payload raw, which is this helper's own control.
fn zenoh_publishes_to_wz_in(offer_shm: bool, mode: RunMode) -> Option<ZenohToWz> {
    let Some(z_pub) = zenoh_shm_example_binary("z_pub_shm") else {
        eprintln!(
            "SKIP: no z_pub_shm at target/zenohd-shm (run `ZENOHD_SHM=1 scripts/build-zenohd.sh`)"
        );
        return None;
    };
    // The session's reader, over a storage of its own whose POSIX client counts what it attaches.
    let maps = Arc::new(AtomicUsize::new(0));
    let clients = Arc::new(
        ShmClientStorage::builder()
            .with_client(Arc::new(CountingPosix {
                attaches: maps.clone(),
            }))
            .build(),
    );
    let port = PortReservation::pick();
    let endpoint = format!("tcp/127.0.0.1:{}", port.port());
    drop(port);
    let session = zenoh::open(peer(Some(&endpoint), None, offer_shm))
        .with_shm_clients(clients)
        .wait()
        .expect("the wz listener opens");

    let received: Arc<StdMutex<Vec<Vec<u8>>>> = Arc::default();
    let in_shm = Arc::new(AtomicUsize::new(0));
    let seen: Arc<StdMutex<Vec<ShmDescriptor>>> = Arc::default();
    let segments: Arc<StdMutex<std::collections::BTreeSet<u32>>> = Arc::default();
    // The first chunk's buffer the test holds in `RunMode::HeldBuffer`, and the first payload
    // the application keeps in `RunMode::RetainedSample`.
    let held: Arc<StdMutex<Option<ZShm>>> = Arc::default();
    let kept: Arc<StdMutex<Option<ZBytes>>> = Arc::default();
    let subscriber = {
        let (received, in_shm, seen, segments, held, kept) = (
            received.clone(),
            in_shm.clone(),
            seen.clone(),
            segments.clone(),
            held.clone(),
            kept.clone(),
        );
        // The routed declaration: a zenoh publisher sends nothing to a peer that has not
        // told it there is a subscriber.
        session
            .declare_subscriber(EXAMPLE_KEYS)
            .callback(move |sample| {
                let payload = sample.payload();
                if let Some(descriptor) = payload.shm_descriptor() {
                    in_shm.fetch_add(1, Ordering::SeqCst);
                    // Where the chunk lies, read off zenoh's own header while the sample holds
                    // the slot as the descriptor's.
                    if let Some((segment, _chunk)) = chunk_position(&descriptor) {
                        segments.lock().expect("segments").insert(segment);
                    }
                    let mut seen = seen.lock().expect("seen");
                    let first = seen.is_empty();
                    seen.push(descriptor);
                    if first && mode == RunMode::HeldBuffer {
                        *held.lock().expect("held") = payload.as_shm().map(ToOwned::to_owned);
                    }
                }
                if mode == RunMode::RetainedSample {
                    let mut kept = kept.lock().expect("kept");
                    if kept.is_none() {
                        *kept = Some(payload.clone());
                    }
                }
                received
                    .lock()
                    .expect("received")
                    .push(payload.to_bytes().into_owned());
            })
            .wait()
            .expect("declares the subscriber")
    };
    let (_guard, mut zenoh_log) = spawn_zenoh(
        &z_pub,
        "z_pub_shm",
        &["-m".into(), "peer".into(), "-e".into(), endpoint],
    );

    // Three samples DELIVERED, which a z_pub_shm that never dials (it died, or was built
    // without the feature) does not give: the wait ends and the run is read as it is.
    let enough = wait_until(|| received.lock().expect("received").len() >= 3);
    let negotiated = negotiated(&session);
    let watchdog = match mode {
        RunMode::HeldBuffer | RunMode::RetainedSample if enough => probe_watchdog(&seen),
        _ => None,
    };

    let received_now = received.lock().expect("received").clone();
    // Read the publisher's own headers while its process still lives. A chunk is
    // given back when its count reads zero or its slot has been reclaimed (the
    // publisher's provider collects when it allocates). The publisher's OWN
    // reference to a buffer it just sent goes when it drops that buffer, a moment
    // after the put returns, so the read waits for that rather than racing it.
    let descriptors = seen.lock().expect("seen").clone();
    let given_back = |state: &Option<ReferenceState>| {
        matches!(
            state,
            Some(ReferenceState::Held(0) | ReferenceState::Reclaimed)
        )
    };
    let mut unreleased: Vec<(ShmDescriptor, Option<ReferenceState>)> = Vec::new();
    let mut uninvalidated: Vec<(ShmDescriptor, Option<bool>)> = Vec::new();
    // Only the mode that keeps nothing is read for releases here: the other two hold the
    // first chunk on purpose, and read zenoh's validator above instead.
    if mode == RunMode::Resolving {
        wait_until(|| {
            unreleased = descriptors
                .iter()
                .map(|d| (*d, reference_state(d)))
                .filter(|(_, state)| !given_back(state))
                .collect();
            // `None` is a slot the publisher's provider has since reclaimed, which
            // is further along than invalidated; only a header still reading
            // "valid" is a chunk zenoh is still holding confirmed.
            uninvalidated = descriptors
                .iter()
                .map(|d| (*d, is_invalidated(d)))
                .filter(|(_, state)| *state == Some(false))
                .collect();
            unreleased.is_empty() && uninvalidated.is_empty()
        });
    }
    // The hold ends here, which gives back the reference the test's buffer took.
    drop(held.lock().expect("held").take());
    // The kept payload ends here, and with it the last holder of the chunk it lies in:
    // the reference zenoh took for wz must then come back, read off zenoh's own header.
    // It was NOT given back while the payload lived (the probe above read the chunk valid
    // for that whole time), so this is the drop doing it.
    let mut kept_given_back = None;
    if mode == RunMode::RetainedSample {
        drop(kept.lock().expect("kept").take());
        let first = descriptors.first().copied();
        kept_given_back = Some(wait_until(|| {
            first.is_some_and(|d| given_back(&reference_state(&d)))
        }));
    }
    drop(subscriber);
    let _ = session.close().wait();
    let segments_served = segments.lock().expect("segments").len();
    Some(ZenohToWz {
        negotiated,
        received: received_now,
        in_shm: in_shm.load(Ordering::SeqCst),
        unreleased,
        uninvalidated,
        watchdog,
        kept_given_back,
        data_segment_maps: maps.load(Ordering::SeqCst),
        segments_served,
        zenoh_log: read_captured(&mut zenoh_log),
    })
}

/// Control for leg 1 -- the same publisher and the same subscriber against a wz
/// listener that does not offer shared memory. zenoh sends the payload RAW, so
/// the samples must arrive with no chunk named and no segment mapped. If this
/// arm fails, leg 1's failure is the harness and says nothing about SHM.
// wz-proves: none -- the raw control for leg 1: wz offers no shared memory, so a delivery proves the topology and not the layout
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_pub_shm); Layer Z runs via --ignored"]
fn zenohd_publisher_reaches_a_wz_subscriber_raw_when_shm_is_not_offered() {
    let Some(run) = zenoh_publishes_to_wz_in(false, RunMode::Resolving) else {
        return;
    };
    assert!(
        !run.negotiated,
        "a wz listener that offered nothing negotiated SHM"
    );
    assert!(
        run.received.len() >= 3,
        "{} sample(s) arrived from a zenoh publisher that had no SHM to use, so the topology or \
         the declarations are wrong and leg 1 cannot be read:\n{}",
        run.received.len(),
        run.zenoh_log
    );
    for payload in &run.received {
        let text = String::from_utf8_lossy(payload);
        assert!(
            text.ends_with(ZENOH_PAYLOAD),
            "a raw sample is not the bytes z_pub_shm wrote: {text:?}"
        );
    }
    assert_eq!(
        (run.in_shm, run.data_segment_maps),
        (0, 0),
        "a payload that arrived raw was handed up as shared memory, or a segment was mapped for it"
    );
}

/// Leg 1 -- a zenoh SHM publisher dials a wz listener that offers shared memory;
/// every sample must reach the wz subscriber byte-exact AND as the chunk zenoh's
/// provider wrote.
// wz-proves: transport-shm zenoh->wz
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_pub_shm); Layer Z runs via --ignored"]
fn zenohd_shm_publisher_payload_reaches_a_wz_subscriber_through_shared_memory() {
    let Some(run) = zenoh_publishes_to_wz_in(true, RunMode::Resolving) else {
        return;
    };
    assert!(
        run.negotiated,
        "the session did not negotiate SHM, so zenoh sent the payload RAW and this leg measured \
         nothing about shared memory:\n{}",
        run.zenoh_log
    );
    assert!(
        run.received.len() >= 3,
        "{} sample(s) arrived from z_pub_shm, fewer than three ({} in shared memory):\n{}",
        run.received.len(),
        run.in_shm,
        run.zenoh_log
    );
    for payload in &run.received {
        let text = String::from_utf8_lossy(payload);
        assert!(
            text.ends_with(ZENOH_PAYLOAD),
            "a sample is not the bytes z_pub_shm wrote: {text:?}"
        );
    }
    assert!(
        run.in_shm >= run.received.len(),
        "{} samples arrived but only {} were handed up as shared memory, so some arrived RAW and \
         did not exercise shared memory",
        run.received.len(),
        run.in_shm
    );
    // THE MAPPING, read off zenoh's own headers for how many segments its chunks lie in. A reader
    // mounts a data segment once and serves every chunk of it from that mapping, as upstream's does
    // (`commons/zenoh-shm/src/reader.rs` @ `// fastest path: try to get access to already mounted SHM segment`);
    // one that maps again for each payload made as many mappings as samples.
    assert!(
        run.segments_served >= 1 && run.data_segment_maps <= run.segments_served,
        "{} data segment mapping(s) for {} sample(s) lying in {} segment(s) of zenoh's:\n{}",
        run.data_segment_maps,
        run.in_shm,
        run.segments_served,
        run.zenoh_log
    );
    // THE LIFECYCLE, read off the OTHER side's bookkeeping: zenoh's sender took
    // one reference per serialization for its receiver and its provider reclaims
    // a chunk only when the count reads zero, so a receiver that reads and never
    // lets go drains the publisher's pool one buffer per sample. The headers read
    // here are zenoh's, in a segment zenoh made; a wz that asked itself whether it
    // had released would be grading wz with wz.
    assert!(
        run.unreleased.is_empty(),
        "{} chunk(s) zenoh's provider handed over still hold the reference zenoh took for wz after \
         wz read them: {:?}\n{}",
        run.unreleased.len(),
        run.unreleased,
        run.zenoh_log
    );
    // THE HANDOFF, read off zenoh's own validator. zenoh's sender keeps a hard
    // reference to each buffer it sends, which keeps the buffer's watchdog bit
    // confirmed, until the receiver lowers the sender's handoff counter for it
    // (`io/zenoh-transport/src/unicast/establishment/ext/shm/handoff.rs` @
    // `pub fn on_rx(&self, priority: Priority) {`). A wz that reads every chunk and
    // releases its reference but never lowers the counter passes the check above and
    // leaves every chunk confirmed, and never invalidated, for as long as the
    // publisher runs. A chunk wz acknowledged is invalidated by zenoh's validator
    // within about 200 ms, as it is between two zenoh programs.
    assert!(
        run.uninvalidated.is_empty(),
        "{} chunk(s) zenoh's provider handed over were still confirmed and not invalidated after wz \
         read and released them, so zenoh is still holding them for an acknowledgement wz never \
         gave: {:?}\n{}",
        run.uninvalidated.len(),
        run.uninvalidated,
        run.zenoh_log
    );
}

/// Leg 5 -- THE WATCHDOG, against zenoh's own validator. A zenoh SHM publisher
/// lets go of each buffer it sends once its receiver has acknowledged it, so from
/// then on only a RECEIVER's confirmation keeps a chunk valid, and zenoh's provider
/// invalidates a chunk nobody confirmed for a whole 100 ms window
/// (`commons/zenoh-shm/src/watchdog/validator.rs` @
/// `WatchdogValidator::new(Duration::from_millis(100));`).
///
/// wz takes a buffer of its own of the FIRST chunk it is sent and holds it for six
/// windows, and lets go of every other chunk with its sample. Both facts are read off zenoh's own
/// header, in a segment zenoh made: the held chunk must stay valid for the whole
/// hold, which is only true if the bit wz confirms is the bit zenoh's validator
/// clears, and every chunk wz released must be invalidated, which is the CONTROL:
/// it shows zenoh's validator is running and invalidates a chunk nobody confirms,
/// so the held chunk's survival is the confirmation and not a validator that
/// never acted.
///
/// THIS LEG WAS BUILT TWICE. The first time it could not be kept: its control
/// failed in three designs, because zenoh's publisher held every chunk it sent wz
/// confirmed for as long as it ran, whatever wz did with the chunk, and an
/// invalidation that never happens makes a held chunk's survival vacuous. The
/// cause was the handoff counters wz never lowered, found by freezing upstream's
/// own subscriber so that it could not acknowledge (the counter climbed to five
/// and every chunk stayed confirmed for five seconds, then all six were
/// invalidated within 400 ms of it being thawed). With the acknowledgement built
/// the control works, and this is the leg.
// wz-proves: transport-shm zenoh->wz
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_pub_shm); Layer Z runs via --ignored"]
fn zenohd_shm_publisher_chunk_wz_holds_stays_valid_while_one_wz_released_is_invalidated() {
    let Some(run) = zenoh_publishes_to_wz_in(true, RunMode::HeldBuffer) else {
        return;
    };
    assert!(
        run.negotiated,
        "the session did not negotiate SHM, so zenoh sent the payload RAW and this leg measured \
         nothing about the watchdog:\n{}",
        run.zenoh_log
    );
    let outcome = run
        .watchdog
        .as_ref()
        .unwrap_or_else(|| panic!("fewer than two descriptors arrived:\n{}", run.zenoh_log));
    assert!(
        outcome.released >= 1,
        "no chunk was released, so there is no control:\n{}",
        run.zenoh_log
    );
    assert!(
        outcome.released_still_valid.is_empty(),
        "zenoh's validator did not invalidate {} of {} chunk(s) wz released and acknowledged ({:?}), \
         so it is not acting and the held chunk's survival proves nothing:\n{}",
        outcome.released_still_valid.len(),
        outcome.released,
        outcome.released_still_valid,
        run.zenoh_log
    );
    assert!(
        outcome.held_stayed_valid,
        "zenoh's validator invalidated the chunk wz was HOLDING, so the bit wz confirms is not the \
         bit zenoh's validator reads:\n{}",
        run.zenoh_log
    );
}

/// Leg 6 -- THE SAMPLE IS THE PAGE, against zenoh's own validator and headers. The
/// application keeps the first sample it is handed and lets go of the others by
/// returning from its callback, with nothing built by the test: a delivered payload is a range of the mapped chunk, so what holds the
/// chunk is the sample.
///
/// Three things are read off zenoh's own headers, in a segment zenoh made. While
/// the sample lives its chunk stays valid for six validation windows, which is only
/// true if the bit wz confirms is the bit zenoh's validator clears, held by the
/// sample's own storage and not by a hold the test made. The chunks of the samples
/// that were dropped are invalidated, which is the control: it shows the validator
/// is acting. And once the kept sample is dropped the reference zenoh took for it
/// comes back, which is the reference given back at the last drop and not before.
///
/// The twin of the leg above, which holds a chunk by a buffer the test takes: that one
/// proves the confirmation, and this one proves the delivered sample is what
/// carries it.
// wz-proves: transport-shm zenoh->wz
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_pub_shm); Layer Z runs via --ignored"]
fn zenohd_shm_publisher_chunk_of_a_sample_wz_keeps_stays_valid_until_the_sample_drops() {
    let Some(run) = zenoh_publishes_to_wz_in(true, RunMode::RetainedSample) else {
        return;
    };
    assert!(
        run.negotiated,
        "the session did not negotiate SHM, so zenoh sent the payload RAW and this leg measured \
         nothing about the sample:\n{}",
        run.zenoh_log
    );
    let outcome = run
        .watchdog
        .as_ref()
        .unwrap_or_else(|| panic!("fewer than two descriptors arrived:\n{}", run.zenoh_log));
    assert!(
        outcome.released >= 1,
        "no sample was dropped, so there is no control:\n{}",
        run.zenoh_log
    );
    assert!(
        outcome.released_still_valid.is_empty(),
        "zenoh's validator did not invalidate {} of {} chunk(s) of samples wz dropped ({:?}), so \
         it is not acting and the kept sample's survival proves nothing:\n{}",
        outcome.released_still_valid.len(),
        outcome.released,
        outcome.released_still_valid,
        run.zenoh_log
    );
    assert!(
        outcome.held_stayed_valid,
        "zenoh's validator invalidated the chunk of the sample the application KEPT, so the \
         delivered sample does not hold its chunk:\n{}",
        run.zenoh_log
    );
    assert_eq!(
        run.kept_given_back,
        Some(true),
        "the reference zenoh took for the kept sample's chunk was not given back after the sample \
         was dropped:\n{}",
        run.zenoh_log
    );
}

/// What a wz publisher does with its payload after its put returns.
#[derive(Clone, Copy, Debug)]
enum Owner {
    /// Keeps it alive for the whole leg.
    HoldsIt,
    /// Lets go the moment its put returns, as a real publisher does.
    LetsGoAtOnce,
}

/// What one run of a wz publisher against `z_sub_shm` showed.
struct WzToZenoh {
    /// Everything the zenoh subscriber printed.
    printed: String,
    /// Whether the chunk came home to wz's provider: the owner let go, zenoh's
    /// receiver let go of the reference wz's descriptor carried, the count read
    /// zero and a collection of the provider took it. Read off wz's own header, but the
    /// DECREMENT it depends on was made by zenoh's `Drop for ShmBufInner` in a
    /// process wz does not control, which is what makes it a foreign witness of the
    /// reference count rather than wz reading its own writes.
    chunk_came_home: bool,
}

/// Start upstream's `z_sub_shm` listening, dial it from a wz session with SHM offered,
/// run `scenario` against that session, and return what the subscriber printed beside
/// what the scenario measured. The scenario is handed the session, a handle on the
/// subscriber's capture and the subscriber's process id.
///
/// The dial and the SHM-negotiation assertion are the harness every wz-to-zenoh leg
/// shares; what a leg sends and what it reads off the far side's bookkeeping is its
/// scenario.
fn against_z_sub_shm<T>(scenario: impl FnOnce(&Session, std::fs::File, u32) -> T) -> (String, T) {
    let z_sub = zenoh_shm_example_binary("z_sub_shm").expect("checked by the caller");
    let port = PortReservation::pick();
    let endpoint = format!("tcp/127.0.0.1:{}", port.port());
    let (mut guard, mut zenoh_log) = spawn_zenoh(
        &z_sub,
        "z_sub_shm",
        &[
            "-m".into(),
            "peer".into(),
            "-l".into(),
            endpoint.clone(),
            "-k".into(),
            EXAMPLE_KEYS.into(),
        ],
    );
    wait_for_substring(
        &mut zenoh_log,
        "Press CTRL-C to quit",
        Duration::from_secs(20),
    )
    .unwrap_or_else(|e| panic!("z_sub_shm never became ready: {e}"));
    drop(port);

    let session = zenoh::open(peer(None, Some(&endpoint), true))
        .wait()
        .unwrap_or_else(|e| {
            panic!(
                "the wz dialer did not open with SHM offered: {e:?}\n{}",
                read_captured(&mut zenoh_log)
            )
        });
    assert!(
        wait_until(|| negotiated(&session)),
        "the session did not negotiate SHM, so a buffer would be sent as bytes and this leg \
         would measure nothing about shared memory:\n{}",
        read_captured(&mut zenoh_log)
    );
    let probe_log = zenoh_log.try_clone().expect("dup");
    let subscriber_pid = guard.child_mut().id();
    let measured = scenario(&session, probe_log, subscriber_pid);
    let _ = session.close().wait();
    (read_captured(&mut zenoh_log), measured)
}

/// `text` in a buffer of `provider`'s, and the chunk it names.
fn in_shm<B>(provider: &zenoh::shm::ShmProvider<B>, text: &[u8]) -> (ZBytes, ShmDescriptor)
where
    B: zenoh::shm::ShmProviderBackend,
{
    let mut buffer = provider.alloc(text.len()).wait().expect("alloc a payload");
    buffer.copy_from_slice(text);
    let payload = ZBytes::from(buffer);
    let descriptor = payload.shm_descriptor().expect("a buffer names its chunk");
    (payload, descriptor)
}

/// Dial `z_sub_shm` with SHM offered, put one payload in a buffer of shared memory and
/// return what the zenoh subscriber printed and whether the chunk came home.
fn wz_publishes_to_zenoh_subscriber(owner: Owner, key: &str, text: &str) -> WzToZenoh {
    let (printed, chunk_came_home) = against_z_sub_shm(|session, probe_log, _subscriber| {
        let provider = ShmProviderBuilder::default_backend(1usize << 16)
            .wait()
            .expect("a provider");
        let (payload, descriptor) = in_shm(&provider, text.as_bytes());
        // The arm that lets go hands the put its one holder, so the payload is gone the moment
        // the put returns, before the subscriber has had any time to read.
        let held = match owner {
            Owner::HoldsIt => Some(payload.clone()),
            Owner::LetsGoAtOnce => None,
        };
        put_once_matched(session, key, payload);
        let mut probe_log = probe_log;
        wait_until(|| read_captured(&mut probe_log).contains("Received"));
        drop(held);
        // zenoh's subscriber drops the sample after printing it, which gives back the
        // reference this descriptor carried. Every holder gone, a collection of the provider
        // takes the chunk, so collect until it has or the wait ends.
        wait_until(|| {
            provider.garbage_collect();
            reference_state(&descriptor) == Some(ReferenceState::Reclaimed)
        })
    });
    WzToZenoh {
        printed,
        chunk_came_home,
    }
}

/// Leg 2 -- wz publishes a payload it keeps alive; zenoh's reader must map it and
/// `z_sub_shm` must say it arrived through shared memory.
// wz-proves: transport-shm wz->zenoh
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_sub_shm); Layer Z runs via --ignored"]
fn wz_shm_payload_held_by_its_owner_reaches_a_zenohd_shm_subscriber() {
    if zenoh_shm_example_binary("z_sub_shm").is_none() {
        eprintln!(
            "SKIP: no z_sub_shm at target/zenohd-shm (run `ZENOHD_SHM=1 scripts/build-zenohd.sh`)"
        );
        return;
    }
    let text = "held-payload-from-wz";
    let run = wz_publishes_to_zenoh_subscriber(Owner::HoldsIt, "demo/example/wz-held", text);
    assert!(
        run.printed.contains(&format!(
            "('demo/example/wz-held': '{text}') {ZENOH_SAW_SHM}"
        )),
        "z_sub_shm did not report wz's payload as a shared-memory buffer:\n{}",
        run.printed
    );
    assert!(
        run.chunk_came_home,
        "the chunk never came home to wz's provider after the owner and zenoh's subscriber had both \
         let go, so zenoh's release of the reference wz's descriptor carried was not observed:\n{}",
        run.printed
    );
}

/// Leg 3 -- the same, for a publisher that lets go at once, which is what a real
/// publisher does: the payload is dropped the moment its put returns, and
/// zenoh's reader gets to it afterwards.
///
/// THE LIFECYCLE ARM, AND IT WAS A PIN UNTIL R3038. Until then wz's provider
/// unlinked the data segment the moment its owner dropped, so the reader found
/// nothing and `z_sub_shm` logged `Error receiving SHM buffer: Unable to open
/// POSIX shm segment: OS error 2` (open-debt item 823 (6)). This test asserted
/// that signature, so it passed while the defect stood and went red the day the
/// provider held by count. It holds by count now: serializing the descriptor
/// takes a reference for the receiver, as upstream's does
/// (`commons/zenoh-codec/src/core/zbuf.rs` @ `unsafe { shmb.inc_ref_count() };`),
/// the owner's drop gives back only its own, and the chunk is collected when the
/// count reads zero. This is the positive twin of leg 2 the pin said it would
/// become, with the same claim.
///
/// It also asserts the end of the protocol, off wz's own header: after zenoh's
/// subscriber has printed the sample and let go of the buffer, the reference its
/// descriptor carried is back and the chunk is collected. That decrement is made
/// by zenoh's `Drop for ShmBufInner` in a process wz does not control.
// wz-proves: transport-shm wz->zenoh
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_sub_shm); Layer Z runs via --ignored"]
fn wz_shm_payload_its_owner_let_go_of_at_once_is_still_readable_by_a_zenohd_shm_subscriber() {
    if zenoh_shm_example_binary("z_sub_shm").is_none() {
        eprintln!(
            "SKIP: no z_sub_shm at target/zenohd-shm (run `ZENOHD_SHM=1 scripts/build-zenohd.sh`)"
        );
        return;
    }
    let text = "released-payload-from-wz";
    let run =
        wz_publishes_to_zenoh_subscriber(Owner::LetsGoAtOnce, "demo/example/wz-released", text);
    assert!(
        !run.printed.contains("Error receiving SHM buffer"),
        "zenoh's reader refused a buffer its wz owner had let go of, which is the lifecycle defect \
         (the provider unlinked its segment when the owner dropped):\n{}",
        run.printed
    );
    assert!(
        run.printed.contains(&format!(
            "('demo/example/wz-released': '{text}') {ZENOH_SAW_SHM}"
        )),
        "z_sub_shm did not report a payload its wz owner let go of at once as a shared-memory \
         buffer:\n{}",
        run.printed
    );
    assert!(
        run.chunk_came_home,
        "the chunk never came home to wz's provider after zenoh's subscriber had let go, so zenoh's \
         release of the reference wz's descriptor carried was not observed:\n{}",
        run.printed
    );
}

/// Send `name` (`STOP` or `CONT`) to the process `pid`.
fn signal(pid: u32, name: &str) {
    let status = std::process::Command::new("kill")
        .arg(format!("-{name}"))
        .arg(pid.to_string())
        .status_bounded()
        .expect("run kill");
    assert!(status.success(), "kill -{name} {pid} failed");
}

/// Leg 6 -- A SUBSCRIBER THAT READS LATE. The owner of a chunk lets go of it the moment it has
/// been sent, and the subscriber it was sent to cannot read for a second (a stopped process: the
/// frame waits in its socket), a time in which zenoh's validator, which invalidates a chunk
/// nobody confirmed for a whole 100 ms window, would have run ten times.
///
/// Between the owner letting go and the receiver attaching, something has to keep the chunk's
/// watchdog bit confirmed. Upstream's sender does: it keeps a hard reference to each buffer it
/// sends and the bit stays confirmed until the receiver lowers the sender's handoff counter
/// (`io/zenoh-transport/src/unicast/establishment/ext/shm/handoff.rs` @
/// `pub fn on_rx(&self, priority: Priority) {`). wz declares no counters, which is the clause
/// the atom has carried since Round 3052 as `no counters declared by wz as a sender`. Whether it
/// matters is a question about what the subscriber is handed when it is thawed, and it is asked
/// here of upstream's own subscriber, with wz's header read beside it for whether wz's own
/// validator invalidated the chunk during the freeze.
// wz-proves: transport-shm wz->zenoh
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_sub_shm); Layer Z runs via --ignored"]
fn wz_shm_payload_sent_to_a_zenohd_subscriber_that_reads_late_is_still_delivered_as_shared_memory()
{
    if zenoh_shm_example_binary("z_sub_shm").is_none() {
        eprintln!(
            "SKIP: no z_sub_shm at target/zenohd-shm (run `ZENOHD_SHM=1 scripts/build-zenohd.sh`)"
        );
        return;
    }
    let key = "demo/example/wz-late";
    let text = "payload-for-a-reader-that-is-late";
    let (printed, (invalidated_while_frozen, released_after_acknowledgement)) =
        against_z_sub_shm(|session, probe_log, subscriber| {
            let provider = ShmProviderBuilder::default_backend(1usize << 16)
                .wait()
                .expect("a provider");
            let confirmed_before = tx_handoff_holds();
            // The subscriber is matched before it is stopped: a stopped process reads no
            // declaration either.
            let publisher = session
                .declare_publisher(key)
                .wait()
                .expect("declares the publisher");
            assert!(
                wait_until(|| publisher
                    .matching_status()
                    .wait()
                    .is_ok_and(|status| status.matching())),
                "the subscriber of {key} never reached the wz session"
            );
            signal(subscriber, "STOP");
            let (payload, descriptor) = in_shm(&provider, text.as_bytes());
            // The put takes the one holder of the payload: the owner has let go once it returns.
            publisher.put(payload).wait().expect("puts");
            // The freeze is the subject: ten windows of the validator, for which the
            // reader cannot confirm anything.
            std::thread::sleep(10 * VALIDATOR_WINDOW);
            let invalidated = is_invalidated(&descriptor);
            signal(subscriber, "CONT");
            let mut probe_log = probe_log;
            wait_until(|| read_captured(&mut probe_log).contains("Received"));
            // THE OTHER HALF. What wz kept confirmed for the late reader has to be let go of
            // once the reader has acknowledged: a confirmation that outlived its
            // acknowledgement would hold the chunk valid for as long as the session lives,
            // and would go on confirming the slot after the chunk was collected and the slot
            // given to another. zenoh's receiver lowered the counter when it mapped the chunk,
            // so the number of chunks wz keeps confirmed comes back
            // to what it was before the send.
            let released = wait_until(|| tx_handoff_holds() <= confirmed_before);
            (invalidated, released)
        });
    assert!(
        printed.contains(&format!("('{key}': '{text}') {ZENOH_SAW_SHM}")),
        "the subscriber, thawed after a second, was not handed the chunk as shared memory \
         (wz's own header read the chunk invalidated while it was frozen: \
         {invalidated_while_frozen:?}):\n{printed}"
    );
    assert!(
        released_after_acknowledgement,
        "the chunk was delivered, and acknowledged by zenoh's receiver, but wz still held it \
         confirmed until the wait stalled: the confirmation outlived the acknowledgement:\n{printed}"
    );
}

/// Control for leg 6 -- the same freeze between two programs of upstream's: `z_pub_shm` puts, the
/// subscriber it puts to is stopped for a second and a half, and then thawed. If upstream's own
/// sender were not able to keep a chunk valid for a reader that is late, leg 6 would be asking wz
/// for something upstream does not do. It does: every put is delivered as shared memory and the
/// subscriber never reports a buffer it found invalidated.
// wz-proves: none -- the control of the late reader leg: upstream's own publisher and subscriber, so the delivery the leg asks of wz is shown to be what a sender that keeps its handoff counters gives
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_pub_shm + z_sub_shm); Layer Z runs via --ignored"]
fn zenohd_shm_payload_sent_to_a_subscriber_that_reads_late_is_still_delivered_as_shared_memory() {
    let (Some(z_pub), Some(z_sub)) = (
        zenoh_shm_example_binary("z_pub_shm"),
        zenoh_shm_example_binary("z_sub_shm"),
    ) else {
        eprintln!(
            "SKIP: no z_pub_shm or z_sub_shm at target/zenohd-shm \
             (run `ZENOHD_SHM=1 scripts/build-zenohd.sh`)"
        );
        return;
    };
    let port = PortReservation::pick();
    let listen_port = port.port();
    let (mut subscriber, mut sub_log) = spawn_zenoh(
        &z_sub,
        "z_sub_shm",
        &[
            "-m".into(),
            "peer".into(),
            "-l".into(),
            format!("tcp/127.0.0.1:{listen_port}"),
            "-k".into(),
            "demo/example/**".into(),
        ],
    );
    wait_for_substring(
        &mut sub_log,
        "Press CTRL-C to quit",
        Duration::from_secs(20),
    )
    .unwrap_or_else(|e| panic!("z_sub_shm never became ready: {e}"));
    drop(port);
    let (_publisher, mut pub_log) = spawn_zenoh(
        &z_pub,
        "z_pub_shm",
        &[
            "-m".into(),
            "peer".into(),
            "-e".into(),
            format!("tcp/127.0.0.1:{listen_port}"),
        ],
    );
    // The first sample proves the two are connected and exchanging shared memory.
    wait_for_substring(&mut sub_log, "Received PUT (", Duration::from_secs(20))
        .unwrap_or_else(|e| panic!("the subscriber was never handed a sample: {e}"));
    let before = read_captured(&mut pub_log).matches("Put SHM Data").count();

    let pid = subscriber.child_mut().id();
    signal(pid, "STOP");
    // The freeze is the subject, fifteen windows of the validator; `z_pub_shm` puts
    // once a second, so it puts while the subscriber cannot read.
    std::thread::sleep(15 * VALIDATOR_WINDOW);
    let during = read_captured(&mut pub_log).matches("Put SHM Data").count();
    signal(pid, "CONT");
    // The thawed subscriber is read once it has printed a sample for every put made
    // by the time it was thawed; what it printed for them is judged below.
    wait_until(|| {
        read_captured(&mut sub_log)
            .matches("Received PUT (")
            .count()
            >= during
    });

    let sub_text = read_captured(&mut sub_log);
    let received = sub_text.matches("Received PUT (").count();
    let puts = read_captured(&mut pub_log).matches("Put SHM Data").count();
    assert!(
        during > before,
        "the publisher put nothing while the subscriber was stopped ({before} before, {during} \
         during), so the freeze measured nothing:\n{}",
        read_captured(&mut pub_log)
    );
    assert!(
        !sub_text.contains("Buffer is invalidated"),
        "upstream's own subscriber found a buffer invalidated after being stopped, so upstream's \
         sender does not keep a chunk valid for a late reader and leg 6 asks too much:\n{sub_text}"
    );
    assert!(
        received >= during,
        "{received} sample(s) were delivered after {during} puts had been made by the time the \
         subscriber was thawed:\n{sub_text}"
    );
    assert!(
        puts >= received,
        "more samples ({received}) than puts ({puts}): the counts are not of the same thing"
    );
}

/// What the pool leg measured on wz's side.
struct PoolRun {
    /// Where each chunk's own header says it lies: (segment id, offset).
    positions: Vec<(u32, u32)>,
    /// Whether the pool, which two chunks fill, still refused a third AFTER zenoh had
    /// released both and BEFORE the provider was asked to collect: a live provider is not
    /// emptied behind its program's back, and a released chunk's room is not served again
    /// until a collection takes it.
    full_after_release_before_collect: bool,
    /// Whether zenoh released the references wz's descriptors carried, read off wz's own
    /// headers (a count of zero) within the wait.
    zenoh_released_both: bool,
    /// The size of the largest chunk any collection took back (upstream's
    /// `garbage_collect` answers the largest, not the total).
    largest_collected: usize,
    /// Whether two chunks could be allocated again after that.
    pool_reusable: bool,
    /// Whether both of the first two descriptors went stale.
    descriptors_stale: bool,
}

/// Leg 4 -- A POOL, TWO CHUNKS OF ONE SEGMENT, read by zenoh's reader.
///
/// Legs 2 and 3 publish one payload, which is a pool of one chunk at offset 0, so a wz
/// that named the wrong offset for the SECOND chunk of a segment would pass both. Here a
/// provider owns a pool of one page, which its allocator fills with two chunks of half a page,
/// and publishes both: zenoh's reader follows each header to the segment and the offset in
/// it, and `z_sub_shm` must print each chunk's own text as a shared-memory buffer. A wz that
/// named the same offset for both would make `z_sub_shm` print the first chunk's text for the
/// second, and that is the failure this leg would show.
///
/// It also reads the OTHER side's end of the lifecycle: the provider is live and is not
/// asked to collect until zenoh has released both references (read off wz's own headers,
/// where the decrement zenoh's `Drop for ShmBufInner` made in a process wz does not control
/// shows as a count of zero), and until it is asked the pool still refuses a third chunk.
/// A collection then takes both home, and the pool serves two chunks again, which is the
/// reuse a pool exists for.
// wz-proves: transport-shm wz->zenoh
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_sub_shm); Layer Z runs via --ignored"]
fn wz_shm_pool_chunks_at_two_offsets_reach_a_zenohd_shm_subscriber_and_the_pool_is_reused() {
    if zenoh_shm_example_binary("z_sub_shm").is_none() {
        eprintln!(
            "SKIP: no z_sub_shm at target/zenohd-shm (run `ZENOHD_SHM=1 scripts/build-zenohd.sh`)"
        );
        return;
    }
    // Half of the page the pool's one segment is: the largest-fit backend keeps no
    // bookkeeping in the segment, so two chunks fill it and a third finds no room.
    const CHUNK: usize = 2048;
    // Two texts of a chunk each, different in every sixteenth byte, so a reader that took
    // the wrong offset cannot print the right text.
    let texts = [
        "pool-chunk-0001!".repeat(CHUNK / 16),
        "pool-chunk-0002!".repeat(CHUNK / 16),
    ];
    assert!(texts.iter().all(|text| text.len() == CHUNK));
    let (printed, run) = against_z_sub_shm(|session, probe_log, _subscriber| {
        let backend = PosixShmProviderBackendBinaryHeap::builder(2 * CHUNK)
            .wait()
            .expect("a pool");
        let provider = ShmProviderBuilder::backend(backend).wait();
        let mut descriptors = Vec::new();
        for (i, text) in texts.iter().enumerate() {
            let (payload, descriptor) = in_shm(&provider, text.as_bytes());
            descriptors.push(descriptor);
            // The put takes the one holder: the owner lets go at once, as a real publisher does.
            put_once_matched(session, &format!("demo/example/wz-pool-{i}"), payload);
        }
        let positions: Vec<(u32, u32)> = descriptors
            .iter()
            .map(|d| chunk_position(d).expect("a header for a live chunk"))
            .collect();
        let mut probe_log = probe_log;
        wait_until(|| read_captured(&mut probe_log).matches("wz-pool-").count() >= 2);
        // zenoh's subscriber drops each sample after printing it, which gives back
        // the reference its descriptor carried: wait until wz's own headers read both
        // at zero, which is nothing collected yet.
        let zenoh_released_both = wait_until(|| {
            descriptors
                .iter()
                .all(|d| reference_state(d) == Some(ReferenceState::Held(0)))
        });
        // Released and not collected: the pool must still be full.
        let full_after_release_before_collect = provider.alloc(CHUNK).wait().is_err();
        // Collect until both chunks are home.
        let mut largest_collected = 0;
        let descriptors_stale = wait_until(|| {
            largest_collected = largest_collected.max(provider.garbage_collect());
            descriptors
                .iter()
                .all(|d| reference_state(d) == Some(ReferenceState::Reclaimed))
        });
        let again: Vec<_> = (0..2).map(|_| provider.alloc(CHUNK).wait()).collect();
        let pool_reusable = again.iter().all(Result::is_ok);
        PoolRun {
            positions,
            full_after_release_before_collect,
            zenoh_released_both,
            largest_collected,
            pool_reusable,
            descriptors_stale,
        }
    });

    for (i, text) in texts.iter().enumerate() {
        assert!(
            printed.contains(&format!(
                "('demo/example/wz-pool-{i}': '{text}') {ZENOH_SAW_SHM}"
            )),
            "z_sub_shm did not report chunk {i} of wz's pool as a shared-memory buffer with its \
             own bytes:\n{printed}"
        );
    }
    assert_eq!(
        run.positions[0].0, run.positions[1].0,
        "the two chunks of one provider must name one segment: {:?}",
        run.positions
    );
    assert!(
        run.positions[0].1 != run.positions[1].1
            && run.positions[0].1.abs_diff(run.positions[1].1) >= CHUNK as u32,
        "the two chunks must lie at different offsets of the shared segment, a chunk apart at \
         least: {:?}",
        run.positions
    );
    assert!(
        run.zenoh_released_both,
        "zenoh never released the references wz's descriptors carried, so there is nothing for \
         the provider to collect:\n{printed}"
    );
    assert!(
        run.full_after_release_before_collect,
        "a live provider that was not asked to collect must still refuse a third chunk once \
         zenoh has released both"
    );
    assert_eq!(
        run.largest_collected, CHUNK,
        "the provider must have taken back a chunk zenoh released:\n{printed}"
    );
    assert!(
        run.descriptors_stale,
        "both chunks must have come home, which turns every descriptor that named them stale: \
         zenoh's release of the references wz's descriptors carried was not observed for both:\n{printed}"
    );
    assert!(
        run.pool_reusable,
        "the whole pool must be one chunk again once both were taken back"
    );
}
