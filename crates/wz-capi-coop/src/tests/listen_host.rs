// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a listening session's read task does on a thread of its own: the quiet read it enters
//! once every face it turns was found quiet, which waits on every face's link and the port at
//! once until the looks' deadline, the keep-alives that read sends on time, and the answers of the
//! gets it reads within it. The read task and
//! the host's wait that ends it are the subject, which the simulated world, whose sessions are
//! stepped on the test's thread, does not run (`tests::listen` holds every other test of the
//! listener). The peers are the engine itself in its client role over loopback, each stepped by
//! its read task.
//!
//! Every verdict is read off what the read task counts of itself (`Takes`): the waits its quiet
//! read began and the bound of each, how each quiet read ended, the KeepAlives its faces sent,
//! the faces it turned and the takes of its pump. A wait is for the event the step before brought
//! about (a peer's write filter opened by the listener's subscriber, a put heard, a quiet wait
//! begun, a KeepAlive sent), and [`STALL`] only names one that never comes.

use std::ops::Deref;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz_capi_port::{
    BatchStep, FilterPlane, QueryHolder, QueryableSink, SessionDrive, SessionEngine,
    SubscriberSink, WireKey,
};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::query_sink::{QueryView, ReplyOut};
use wz_session_core::sink::SampleView;
use wz_session_core::WhatAmI;

use super::get::{ask, remote_get};
use super::{client_config, config_zid, open_with, Engine};
use crate::{CoopConfig, EngineHold};

/// A session whose read task is running, closed when it is let go of: a test's session is stepped
/// by a thread of its own, and one never closed would keep its port and its task.
struct Stepped(EngineHold<Engine>);

impl Stepped {
    fn new(engine: EngineHold<Engine>) -> Self {
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        Self(engine)
    }
}

impl Deref for Stepped {
    type Target = Engine;

    fn deref(&self) -> &Engine {
        &self.0
    }
}

impl Drop for Stepped {
    fn drop(&mut self) {
        SessionDrive::close(&*self.0);
    }
}

/// How long a wait for an event of the read tasks may take before the test calls the run
/// stalled: a guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// Wait until `done`, which the step before brought about; past [`STALL`] the run stalled. Every
/// session is stepped by its own thread, so the test only looks.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let stalled = Instant::now() + STALL;
    while !done() {
        assert!(Instant::now() < stalled, "STALL: waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// What `side`'s read task counted of itself, for a STALL to name the loop it was in: its quiet
/// waits begun and ended and the bound of the last, how they ended, its passes on the kept set,
/// its quiet steps and whole turns, its takes, and what its faces' facts say now.
fn read_state(side: &Engine) -> String {
    let takes = &side.takes;
    let load = |count: &AtomicUsize| count.load(Ordering::SeqCst);
    format!(
        "quiet waits {}/{} (last bound {} ms, {} at nothing, {} ended ready, {} at bound), \
         kept {}, polls {}, quiet steps {}, face turns {}, walk looks {}, pump reads {}, \
         quiet faces {}, faces up {}, holds input {}, owes write {}, due word {}, \
         not quiet at looks: {}, keep-alives sent {}",
        load(&takes.quiet_waits_begun),
        load(&takes.quiet_waits_ended),
        load(&takes.quiet_wait_bound_ms),
        load(&takes.quiet_zero_waits),
        load(&takes.quiet_ends_ready),
        load(&takes.quiet_ends_at_deadline),
        load(&takes.kept_waits),
        load(&takes.polls),
        load(&takes.quiet_steps),
        load(&takes.face_turns),
        load(&takes.walk_looks),
        load(&takes.pump_reads),
        side.quiet_faces(),
        side.faces_up(),
        side.holds_input(),
        side.owes_write(),
        side.quiet_due_word(),
        takes.not_quiet_named(),
        load(&takes.keep_alives),
    )
}

/// [`until`] for an event of read tasks: past [`STALL`] the run stalled, and the message carries
/// what each of `sides`' tasks counted of itself ([`read_state`]), half a second apart, so a
/// stall names whether a task waits on and on or spins, and what its looks found unquiet.
fn until_reporting(what: &str, sides: &[(&str, &Engine)], mut done: impl FnMut() -> bool) {
    let stalled = Instant::now() + STALL;
    while !done() {
        if Instant::now() >= stalled {
            let first: Vec<String> = sides.iter().map(|(_, side)| read_state(side)).collect();
            std::thread::sleep(Duration::from_millis(500));
            let report: String = sides
                .iter()
                .zip(first)
                .map(|((name, side), first)| {
                    format!("\n {name}: {first}\n   then {}", read_state(side))
                })
                .collect();
            panic!("STALL: waiting for {what}{report}");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The key the listeners' subscribers hear and the clients put on.
const QUIET: &str = "demo/quiet/x";

/// Wait until `peer` knows the listener's subscriber on [`QUIET`] ([`until_known_on`]).
fn until_known(peer: &Engine) {
    until_known_on(peer, QUIET);
}

/// Wait until `peer` knows a subscriber across its link on `key`: a write filter of the peer's on
/// the key opens once the subscriber's declaration has reached it, so a put made after is sent.
fn until_known_on(peer: &Engine, key: &str) {
    let filter = peer
        .declare_write_filter(
            FilterPlane::Subscribers,
            key,
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(key),
                aggregate: false,
            }),
            false,
            None,
        )
        .expect("the peer declares a write filter")
        .id;
    until("the peer to know the listener's subscriber", || {
        !peer.write_filter_active(filter)
    });
    peer.undeclare_write_filter(filter);
}

/// One put on [`QUIET`] from `peer`.
fn put(peer: &Engine) {
    put_on(peer, QUIET);
}

/// One put on `key` from `session`, to its links' peers alone.
fn put_on(session: &Engine, key: &str) {
    session
        .publish_on_wire_all(key, &WireKey::literal(), b"q", &remote())
        .expect("a put the link carries");
}

/// A put's options that send it to the links' peers alone.
fn remote() -> PublishOptions<'static> {
    PublishOptions::put().with_locality(Locality::Remote)
}

/// Whether the read task of `session` waits in a quiet read now.
fn in_quiet_wait(session: &Engine) -> bool {
    // The begun ones read first: a wait counted in them and not yet in the ended ones read after
    // was still under way when those were read.
    let begun = session.takes.quiet_waits_begun.load(Ordering::Acquire);
    begun > session.takes.quiet_waits_ended.load(Ordering::Acquire)
}

/// The least time a read task's quiet wait is to have before it a test's read is made behind it.
#[cfg(feature = "concurrent-reads")]
const REST_LEFT_MS: usize = 1_000;

/// Wait until the read task of `session` begins a quiet wait bounded at [`REST_LEFT_MS`] at least,
/// after this call, and is in it: polled each millisecond, a read made at once then finds the task
/// waiting with nearly all of that bound left. A wait already under way when the call is made may
/// be about to end (its bound reached, a KeepAlive due), whose whole turn then holds the faces' read
/// slots and hands the session's buffer back, so a read made then leads rather than waits behind;
/// so may a short wait.
#[cfg(feature = "concurrent-reads")]
fn until_fresh_rest_wait(session: &Engine) {
    let before = begun(session);
    until_reporting(
        "a fresh rest wait of the read task",
        &[("session", session)],
        || {
            begun(session) > before
                && in_quiet_wait(session)
                && session.takes.quiet_wait_bound_ms.load(Ordering::Acquire) >= REST_LEFT_MS
        },
    );
}

/// How many KeepAlives the faces of `session` sent.
fn keep_alives(session: &Engine) -> usize {
    session.takes.keep_alives.load(Ordering::SeqCst)
}

/// A session that listens on a loopback port the kernel picks and dials nothing, stepped by its
/// read task, with the endpoint it is bound to. `tune` states what a test changes.
fn listening(tune: impl FnOnce(&mut CoopConfig)) -> (Stepped, String) {
    let mut config = CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa1),
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        ..client_config()
    };
    tune(&mut config);
    let engine = open_with(config);
    let endpoint = engine.listening().pop().expect("one port is bound");
    (Stepped::new(engine), endpoint)
}

/// A client session that dials `endpoint`, stepped by its read task.
fn client(endpoint: &str, id: u8) -> Stepped {
    Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint.to_owned()],
        zid: config_zid(id),
        ..client_config()
    }))
}

/// A listener's read task reads its two quiet client faces in one run to the looks' deadline: puts
/// from each client in turn, each its own batch, are each read by a step of its own face in that
/// run, and cost the faces a few turns between them, not one a batch. The CONTROL is the takes,
/// one a put at least. Turned red by a pass that steps no face with no look where a second face
/// does not rest (`CoopEngine::quiet_pass`), or a wait that leaves a face's link out
/// (`LinkSupervisor::idle_wait`), whose puts would then wait for the deadline.
#[test]
fn a_quiet_read_of_two_faces_turns_them_once_a_deadline_not_once_a_batch() {
    const PUTS: usize = 40;
    let (listener, endpoint) = listening(|config| {
        config.max_faces = 2;
        config.idle_wait_ms = 1_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/quiet/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                },
            },
        )
        .expect("the listener declares the subscriber");
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    for peer in &peers {
        until_known(peer);
        let before = heard.load(Ordering::SeqCst);
        put(peer);
        until("the put heard", || heard.load(Ordering::SeqCst) > before);
    }
    until("both faces found quiet", || listener.quiet_faces() == 2);
    let from = heard.load(Ordering::SeqCst);
    let (turns, takes) = (
        listener.takes.face_turns.load(Ordering::SeqCst),
        listener.takes.pump_reads.load(Ordering::SeqCst),
    );
    for n in 1..=PUTS {
        put(&peers[n % 2]);
        until("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
    }
    let turns = listener.takes.face_turns.load(Ordering::SeqCst) - turns;
    let takes = listener.takes.pump_reads.load(Ordering::SeqCst) - takes;
    assert!(takes >= PUTS, "CONTROL: one take a put at least, {takes}");
    assert!(
        turns * 4 < PUTS,
        "the faces were turned {turns} times for {PUTS} batches"
    );
}

/// A listener's read task reads its one quiet client face alone to the look's deadline: a run of
/// puts, each its own batch, each read in a take of its own, costs the face a few turns, not one
/// a batch. The CONTROL is the takes, one a put at least. Turned red by a read that never steps a
/// quiet face with no look (`CoopEngine::row_turn`), or a look that never marks its face quiet.
#[test]
fn a_quiet_read_turns_its_face_once_a_deadline_not_once_a_batch() {
    const PUTS: usize = 40;
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 1_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/quiet/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                },
            },
        )
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc1);
    until_known(&peer);
    put(&peer);
    until("the put heard", || heard.load(Ordering::SeqCst) > 0);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    let from = heard.load(Ordering::SeqCst);
    let (turns, takes) = (
        listener.takes.face_turns.load(Ordering::SeqCst),
        listener.takes.pump_reads.load(Ordering::SeqCst),
    );
    for n in 1..=PUTS {
        put(&peer);
        until("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
    }
    let turns = listener.takes.face_turns.load(Ordering::SeqCst) - turns;
    let takes = listener.takes.pump_reads.load(Ordering::SeqCst) - takes;
    assert!(takes >= PUTS, "CONTROL: one take a put at least, {takes}");
    assert!(
        turns * 4 < PUTS,
        "the face was turned {turns} times for {PUTS} batches"
    );
}

/// A listener's read task reads its one quiet client face with no look while a chain stands
/// staged in the face's Router, as it does between two fragments of one message: a run of puts,
/// each its own batch, costs the face a few turns, not one a batch. The chain's deadline is the
/// face's pump's due, served by the step that comes then, not a look at every pass. CONTROL: a
/// chain is open in the face's Router before each put, and the takes are one a put at least.
/// Turned red by a staged chain that makes the face's look due (`CoopEngine::look_due` reading
/// the Router) or keeps the face from being found quiet (`CoopEngine::quiet_until`).
#[test]
fn a_chain_staged_in_a_quiet_faces_router_costs_the_face_no_look_a_batch() {
    use wz_session_core::extfragment::FragmentMarkers;
    use wz_session_core::qos::Priority;
    use wz_session_core::reassembly_dispatch::Fragment;

    const PUTS: usize = 40;
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 1_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/quiet/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                },
            },
        )
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc3);
    until_known(&peer);
    put(&peer);
    until("the put heard", || heard.load(Ordering::SeqCst) > 0);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    let row = (0..listener.direct_faces().0)
        .find(|row| listener.face_rx_paths(*row).is_some())
        .expect("CONTROL: a row holds the client's face");
    // One fragment of the reliable channel's chain at `sn`, more to come: it begins a chain, or
    // goes on with the one open, in the client face's Router; the chains open after it.
    let stage = |sn: u64| {
        listener
            .with_face_chain_router(row, |router, now_ms| {
                let _ = router.ingest(
                    Fragment {
                        peer_key: &[0x5c; 16],
                        reliable: true,
                        sn,
                        more: 1,
                        payload: b"part",
                        priority: Priority::DEFAULT,
                        markers: FragmentMarkers::NONE,
                    },
                    wz_session_core::sn::mask_from_res(0x02),
                    now_ms,
                    |_| {},
                );
                router.active_chains()
            })
            .expect("the row holds a face")
    };
    let from = heard.load(Ordering::SeqCst);
    let (turns, takes) = (
        listener.takes.face_turns.load(Ordering::SeqCst),
        listener.takes.pump_reads.load(Ordering::SeqCst),
    );
    for n in 1..=PUTS {
        assert!(
            stage(n as u64) > 0,
            "CONTROL: a chain is open before put {n}"
        );
        put(&peer);
        until("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
    }
    let turns = listener.takes.face_turns.load(Ordering::SeqCst) - turns;
    let takes = listener.takes.pump_reads.load(Ordering::SeqCst) - takes;
    assert!(takes >= PUTS, "CONTROL: one take a put at least, {takes}");
    assert!(
        turns * 4 < PUTS,
        "the face was turned {turns} times for {PUTS} batches with a chain staged"
    );
}

/// A chain staged in a quiet face's Router ends at its deadline though nothing more comes on the
/// face: the step that comes when the face's pump is due ends the chains past theirs, the
/// chain's deadline being part of that due. CONTROL: the chain is open once staged. Turned red by
/// a step that neither ends the chains past their deadline nor counts their deadline in the
/// pump's due (`CoopEngine::walk_pump`), whose chain would then stand for the face's life.
#[test]
fn a_chain_staged_in_a_quiet_faces_router_ends_at_its_deadline() {
    use wz_session_core::extfragment::FragmentMarkers;
    use wz_session_core::qos::Priority;
    use wz_session_core::reassembly_dispatch::{Fragment, IngestOutcome};

    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 1_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/quiet/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                },
            },
        )
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc4);
    until_known(&peer);
    put(&peer);
    until("the put heard", || heard.load(Ordering::SeqCst) > 0);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    let row = (0..listener.direct_faces().0)
        .find(|row| listener.face_rx_paths(*row).is_some())
        .expect("CONTROL: a row holds the client's face");
    let begun = listener
        .with_face_chain_router(row, |router, now_ms| {
            router.ingest(
                Fragment {
                    peer_key: &[0x5d; 16],
                    reliable: true,
                    sn: 1,
                    more: 1,
                    payload: b"part",
                    priority: Priority::DEFAULT,
                    markers: FragmentMarkers::NONE,
                },
                wz_session_core::sn::mask_from_res(0x02),
                now_ms,
                |_| {},
            )
        })
        .expect("the row holds a face");
    assert_eq!(begun, IngestOutcome::Begun, "CONTROL: the chain is open");
    let open_chains = || {
        listener
            .with_face_chain_router(row, |router, _| router.active_chains())
            .expect("the row holds a face")
    };
    until_reporting(
        "the staged chain to end at its deadline",
        &[("listener", &*listener)],
        || open_chains() == 0,
    );
}

/// A listener's read task waits for its one quiet face's batches on the set it kept, gathering
/// nothing under the session's lock for each: a run of puts, each its own batch, is waited for on
/// the kept set at least once for every two puts. CONTROL: one take a put at least. Turned red by a
/// read task that gathers its wait under the lock at every pass (`CoopEngine::pass_on_kept`
/// answering `Gather`), or that ends its run on the kept set at its own face's input.
#[test]
fn a_quiet_faces_batches_are_waited_for_on_the_kept_set() {
    const PUTS: usize = 40;
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 1_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/quiet/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                },
            },
        )
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc1);
    until_known(&peer);
    put(&peer);
    until("the put heard", || heard.load(Ordering::SeqCst) > 0);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    let from = heard.load(Ordering::SeqCst);
    let (kept, takes) = (
        listener.takes.kept_waits.load(Ordering::SeqCst),
        listener.takes.pump_reads.load(Ordering::SeqCst),
    );
    for n in 1..=PUTS {
        put(&peer);
        until("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
    }
    let kept = listener.takes.kept_waits.load(Ordering::SeqCst) - kept;
    let takes = listener.takes.pump_reads.load(Ordering::SeqCst) - takes;
    assert!(takes >= PUTS, "CONTROL: one take a put at least, {takes}");
    assert!(
        kept * 2 >= PUTS,
        "{kept} waits on the kept set for {PUTS} batches"
    );
}

/// A pass of the read task that its kept set serves steps the face it owns by that face's row,
/// with no walk of the rows to turn it: a run of puts to a quiet face is read by passes that
/// reach no row through `face_pass`. CONTROL: the run went on the kept set, one kept pass for
/// every two puts at least, and each put was taken. Turned red by a kept pass that turns the rows
/// as a gathered pass does (`CoopEngine::turn_rows` reached with a kept pass), one row walked a
/// put.
#[test]
fn a_kept_pass_steps_its_face_with_no_walk_of_the_rows() {
    const PUTS: usize = 40;
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 1_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/quiet/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                },
            },
        )
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc3);
    until_known(&peer);
    put(&peer);
    until("the put heard", || heard.load(Ordering::SeqCst) > 0);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    let from = heard.load(Ordering::SeqCst);
    let takes = &listener.takes;
    let read = |count: &AtomicUsize| count.load(Ordering::SeqCst);
    let (kept, passes, reads) = (
        read(&takes.kept_turns),
        read(&takes.face_passes),
        read(&takes.pump_reads),
    );
    for n in 1..=PUTS {
        put(&peer);
        until("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
    }
    let kept = read(&takes.kept_turns) - kept;
    let passes = read(&takes.face_passes) - passes;
    let reads = read(&takes.pump_reads) - reads;
    assert!(reads >= PUTS, "CONTROL: one take a put at least, {reads}");
    assert!(
        kept * 2 >= PUTS,
        "CONTROL: {kept} kept passes for {PUTS} puts"
    );
    assert!(
        passes * 4 < PUTS,
        "{passes} rows walked to turn for {PUTS} puts, {kept} of them on the kept set"
    );
}

/// A listener's read task reads the faces' dues only for a wait it gathers under the session's
/// lock: the passes of a run of puts waited for on the kept set read none, whose wait the faces'
/// quiet deadlines bound. CONTROL: the run went on the kept set, one wait there for every two
/// puts at least. Turned red by a pump that reads the faces' dues at each pass's end, whether the
/// next pass gathers its wait or not (`CoopEngine::pump`), which a received message paid in a
/// walk of the face table.
#[test]
fn a_pass_on_the_kept_set_reads_no_due_of_the_faces() {
    const PUTS: usize = 40;
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 1_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/quiet/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                },
            },
        )
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc2);
    until_known(&peer);
    put(&peer);
    until("the put heard", || heard.load(Ordering::SeqCst) > 0);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    let from = heard.load(Ordering::SeqCst);
    let takes = &listener.takes;
    let read = |count: &AtomicUsize| count.load(Ordering::SeqCst);
    let (kept, gathers, dues) = (
        read(&takes.kept_waits),
        read(&takes.pass_gathers),
        read(&takes.pass_wait_dues),
    );
    for n in 1..=PUTS {
        put(&peer);
        until("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
    }
    let kept = read(&takes.kept_waits) - kept;
    let gathers = read(&takes.pass_gathers) - gathers;
    let dues = read(&takes.pass_wait_dues) - dues;
    assert!(
        kept * 2 >= PUTS,
        "CONTROL: {kept} waits on the kept set for {PUTS} batches"
    );
    assert!(
        dues <= gathers,
        "{dues} readings of the faces' dues for {gathers} waits gathered and {kept} kept"
    );
}

/// A connection that arrives while the listener reads its one face quietly ends that read at
/// once: the port is in what the quiet read waits on, so the quiet read under way when the client
/// dials ends at a wait that found the port ready, and none ends at its deadline before the
/// second face stands. The first client's lease is long, so the listener's keep-alive to it is
/// due past that deadline too. CONTROL: the first face was found quiet and its quiet read was
/// waiting. Turned red by a quiet pass's wait on its face's link alone
/// (`LinkSupervisor::idle_wait` leaving the port out), which takes the connection only at its
/// deadline.
#[test]
fn a_connection_arriving_during_a_quiet_read_is_taken_at_once() {
    let (listener, endpoint) = listening(|config| {
        config.max_faces = 2;
        config.idle_wait_ms = 10_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/quiet/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                },
            },
        )
        .expect("the listener declares the subscriber");
    let first = Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint.clone()],
        zid: config_zid(0xc1),
        lease_ms: 60_000,
        ..client_config()
    }));
    until("the first client's face", || listener.faces_up() == 1);
    until_known(&first);
    put(&first);
    until("the put heard", || heard.load(Ordering::SeqCst) > 0);
    until("CONTROL: the face found quiet", || {
        listener.quiet_faces() == 1
    });
    until("CONTROL: the quiet read waiting", || {
        in_quiet_wait(&listener)
    });
    let ends = |count: &AtomicUsize| count.load(Ordering::SeqCst);
    let (ready, at_deadline) = (
        ends(&listener.takes.quiet_ends_ready),
        ends(&listener.takes.quiet_ends_at_deadline),
    );
    let second = client(&endpoint, 0xc2);
    until("the second client's face", || listener.faces_up() == 2);
    assert_eq!(
        ends(&listener.takes.quiet_ends_at_deadline),
        at_deadline,
        "a quiet read ran to its deadline before the connection was taken"
    );
    assert!(
        ends(&listener.takes.quiet_ends_ready) > ready,
        "the quiet read under way did not end at the port's readiness"
    );
    drop(second);
    drop(first);
}

/// The read task's stop ends a quiet read within one wait bound of the session: the read's
/// deadline is never past the look's reading and `idle_wait_ms`, however far the face's own due
/// lies, so the wait the stop finds under way was asked that bound at most, and has come back once
/// the stop returns. CONTROL: the face was found quiet and its quiet read was waiting. Turned red
/// by a deadline without that bound (`CoopEngine::quiet_until`), whose wait would be asked the
/// time to the pump's keep-alive.
#[test]
fn the_read_tasks_stop_ends_a_quiet_read_within_one_wait_bound() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 300;
        config.lease_ms = 60_000;
    });
    let peer = client(&endpoint, 0xc1);
    until("the client's face", || listener.faces_up() == 1);
    until("CONTROL: the face found quiet", || {
        listener.quiet_faces() == 1
    });
    until("CONTROL: the quiet read waiting", || {
        in_quiet_wait(&listener)
    });
    let bound = listener.takes.quiet_wait_bound_ms.load(Ordering::SeqCst);
    assert!(
        bound <= 300,
        "the quiet read waits {bound} ms, past the session's wait bound of 300"
    );
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    assert!(
        !in_quiet_wait(&listener),
        "the read task's stop returned while its quiet read still waited"
    );
    drop(peer);
}

/// A face's own deadlines are served by its look and its step, not by the session's bookkeeping:
/// a listener whose one client holds it to a short lease sends that client a keep-alive at each
/// third of the lease, and runs its bookkeeping at none of the eight KeepAlives counted after the
/// bring-up's. CONTROL: the bookkeeping ran as the client's face came up, and the client's link
/// is still up after them.
/// Turned red by a ledger due by a face's own deadline (`Core::settle_ledger`), which the look
/// reads before its step moves it, or by a keep-alive's verdict dispatched to the face's tables
/// (`DirectSink`), which counts as a write of them: either has each keep-alive's look run the
/// bookkeeping.
#[test]
fn a_faces_keep_alive_runs_no_bookkeeping() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 10_000;
        config.lease_ms = 60_000;
    });
    let before_up = listener.services();
    let peer = Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint.clone()],
        zid: config_zid(0xc1),
        lease_ms: 900,
        ..client_config()
    }));
    until("the client's face", || {
        listener.faces_up() == 1 && peer.faces_up() == 1
    });
    assert!(
        listener.services() > before_up,
        "CONTROL: the bookkeeping ran as the face came up"
    );
    // Whatever the bring-up left owed is served by the looks before the second KeepAlive, a
    // whole tick of the line after the first.
    let sent = keep_alives(&listener);
    until("two KeepAlives past the bring-up", || {
        keep_alives(&listener) >= sent + 2
    });
    let (before, sent) = (listener.services(), keep_alives(&listener));
    until("eight KeepAlives more, or a face lost", || {
        keep_alives(&listener) >= sent + 8 || listener.faces_up() != 1 || peer.faces_up() != 1
    });
    assert_eq!(
        (listener.faces_up(), peer.faces_up()),
        (1, 1),
        "CONTROL: the client's lease of the listener ran out"
    );
    assert_eq!(
        listener.services() - before,
        0,
        "the bookkeeping ran at a face's keep-alive"
    );
}

/// A quiet read leaves at its pump's keep-alive, however long the session's wait bound: a listener
/// whose lease is short and whose wait bound is long keeps its one client's link up across eight
/// KeepAlives while nothing but keep-alives crosses it. CONTROL: the face was found quiet, and
/// the listener waited in quiet reads meanwhile. Turned red by a quiet read whose deadline
/// leaves out the pump's due (`CoopEngine::quiet_until`, or the run's own after each step),
/// which would wait past the lease the client holds the listener to, and so lose the link before
/// the KeepAlives are sent.
#[test]
fn a_quiet_read_sends_the_keep_alive_on_time() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 10_000;
        config.lease_ms = 1_000;
    });
    let peer = client(&endpoint, 0xc1);
    until("the client's face", || {
        listener.faces_up() == 1 && peer.faces_up() == 1
    });
    until("CONTROL: the face found quiet", || {
        listener.quiet_faces() == 1
    });
    let (sent, quiet) = (
        keep_alives(&listener),
        listener.takes.quiet_waits_begun.load(Ordering::SeqCst),
    );
    until("eight KeepAlives, or a face lost", || {
        keep_alives(&listener) >= sent + 8 || listener.faces_up() != 1 || peer.faces_up() != 1
    });
    assert_eq!(
        (listener.faces_up(), peer.faces_up()),
        (1, 1),
        "the link went while the listener read it quietly"
    );
    assert!(
        listener.takes.quiet_waits_begun.load(Ordering::SeqCst) > quiet,
        "CONTROL: the listener read quietly between the KeepAlives"
    );
}

/// A client that puts back to back for three of its leases, each put a hold of its session and
/// the puts batched in windows of a millisecond as a throughput loop batches them, keeps its link
/// to the listener, and every put that answered success is heard there; none fails under congestion
/// control block. The CONTROL is the puts heard before the run, which the client knew the
/// listener's subscriber for. Turned red by a client whose read task the putting thread keeps from
/// the session's lock for a lease (`wz_host_sync::RawLock`, which lets a released lock go to
/// whichever thread takes it first): the listener's keep-alives lie unread, the client takes its
/// peer for lost, and the puts after answer success and reach nobody.
#[test]
fn a_client_putting_back_to_back_keeps_its_link_and_every_put_is_heard() {
    const LEASE_MS: u64 = 1_000;
    const KEY: &str = "demo/quiet/thr";
    let (listener, endpoint) = listening(|config| config.lease_ms = LEASE_MS);
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/quiet/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                },
            },
        )
        .expect("the listener declares the subscriber");
    let peer = Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint],
        zid: config_zid(0xc5),
        lease_ms: LEASE_MS,
        ..client_config()
    }));
    until_known_on(&peer, KEY);
    put_on(&peer, KEY);
    until("CONTROL: a put heard", || heard.load(Ordering::SeqCst) == 1);
    let opts = remote().with_congestion_control(CongestionControl::Block);
    let payload = [0x5a_u8; 64];
    let (mut sent, mut failed) = (1_usize, 0_usize);
    let started = Instant::now();
    let mut window = Instant::now();
    peer.batch_all(BatchStep::Start);
    while started.elapsed() < Duration::from_millis(3 * LEASE_MS) {
        match peer.publish_on_wire_all(KEY, &WireKey::literal(), &payload, &opts) {
            Ok(_) => sent += 1,
            Err(_) => failed += 1,
        }
        if window.elapsed() >= Duration::from_millis(1) {
            peer.batch_all(BatchStep::Stop);
            peer.batch_all(BatchStep::Start);
            window = Instant::now();
        }
    }
    peer.batch_all(BatchStep::Stop);
    // What the client's link still holds reaches the listener; a link lost does not come back,
    // as the client dials nothing again.
    let drained = Instant::now() + STALL;
    while heard.load(Ordering::SeqCst) < sent && peer.faces_up() == 1 && Instant::now() < drained {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(failed, 0, "a put under congestion control block failed");
    // Why a link ended, as each side's reads saw it, and what each read task counted of itself:
    // what a lost link is read by.
    let ends = |side: &Engine| std::format!("{:?}; {}", side.takes.link_ends(), read_state(side));
    assert_eq!(
        (peer.faces_up(), listener.faces_up()),
        (1, 1),
        "the client lost its link while it put ({sent} sent, {failed} failed, {} heard)\n \
         client: {}\n listener: {}",
        heard.load(Ordering::SeqCst),
        ends(&peer),
        ends(&listener)
    );
    assert_eq!(
        heard.load(Ordering::SeqCst),
        sent,
        "puts that answered success were not heard"
    );
}

/// A listener's read task reads the answers of a run of gets over its one quiet client face within
/// its quiet read: a get's leg held in the session's legs is no write of what the face's peer
/// declared, so neither the leg nor its answer owes the session's bookkeeping, which would end the
/// quiet read and turn the face once a get. The CONTROL is the gets, each answered. Turned red by a
/// leg held as a write of the face's tables (`registry::asks`).
#[test]
fn a_run_of_answered_gets_turns_its_face_once_a_deadline_not_once_a_get() {
    const GETS: usize = 40;
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 1_000;
        config.lease_ms = 60_000;
    });
    let peer = Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint.clone()],
        zid: config_zid(0xc1),
        lease_ms: 60_000,
        ..client_config()
    }));
    peer.declare_entity_on_wire(
        "demo/qg/**",
        WireKey::literal(),
        None,
        wz_capi_port::EntityOrder::Queryable {
            complete: false,
            allowed_origin: Locality::Any,
            sink: QueryableSink::shared(
                |query: &dyn QueryView, out: &mut dyn ReplyOut, _holder: &dyn QueryHolder| {
                    out.reply_keyed(query.keyexpr(), b"a")
                        .expect("a reply on the query's key");
                },
            ),
        },
    )
    .expect("the engine has queryables in this build");
    until("the client's face", || listener.faces_up() == 1);
    let (issued, first) = ask(&listener, "demo/qg/x", &remote_get(), None, None);
    assert_eq!(issued, Ok(1), "CONTROL: one leg, the client's");
    until("the first get to end", || first.lock().unwrap().ended);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    let turns = listener.takes.face_turns.load(Ordering::SeqCst);
    for n in 0..GETS {
        let (issued, leg) = ask(&listener, "demo/qg/x", &remote_get(), None, None);
        assert_eq!(issued, Ok(1), "get {n}: one leg");
        until("the get to end", || leg.lock().unwrap().ended);
        assert_eq!(
            leg.lock().unwrap().replies.len(),
            1,
            "CONTROL: get {n} answered"
        );
    }
    let turns = listener.takes.face_turns.load(Ordering::SeqCst) - turns;
    assert!(
        turns * 4 < GETS,
        "the face was turned {turns} times for {GETS} gets"
    );
}

/// The key a round trip's ask is put on, which the answering side's subscriber hears.
const PING: &str = "demo/rtt/ping";

/// The key a round trip's answer is put on, which the asking side's subscriber hears.
const PONG: &str = "demo/rtt/pong";

/// What one side of a round trip made, read off what its engine counts of itself (`Takes`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Work {
    /// Takes of the session's lock (`Takes::core`).
    takes: usize,
    /// Waits the read task made, each one `poll` (`Takes::polls`).
    waits: usize,
    /// Of those, the waits made on the set the read task kept (`Takes::kept_waits`).
    kept: usize,
    /// Quiet waits that came back at an entry found ready: the read task's wakes.
    wakes: usize,
    /// Quiet waits that came back at their bound, finding nothing ready.
    deadlines: usize,
    /// Units the faces' pumps took of their links' input (`Takes::pump_reads`): one batch, so one
    /// `recv`, each in this test.
    reads: usize,
    /// Faces' send places a put tried for its leg (`Takes::place_tries`): one `send` each.
    writes: usize,
    /// Tries of a face's read slot (`Takes::read_slot_takes`).
    slots: usize,
    /// Faces turned whole, a look at the link's life and a step (`Takes::face_turns`).
    turns: usize,
    /// Readings of the session's own due, which a hold that changed none of what it is read off
    /// does not make (`CoopEngine::due_readings`).
    dues: usize,
}

impl Work {
    /// What `side` counted of itself so far.
    fn of(side: &Engine) -> Self {
        let read = |count: &AtomicUsize| count.load(Ordering::SeqCst);
        let takes = &side.takes;
        Self {
            takes: read(&takes.core),
            waits: read(&takes.polls),
            kept: read(&takes.kept_waits),
            wakes: read(&takes.quiet_ends_ready),
            deadlines: read(&takes.quiet_ends_at_deadline),
            reads: read(&takes.pump_reads),
            writes: read(&takes.place_tries),
            slots: read(&takes.read_slot_takes),
            turns: read(&takes.face_turns),
            dues: side.due_readings(),
        }
    }

    /// What was made between `before` and this reading.
    fn since(self, before: Self) -> Self {
        Self {
            takes: self.takes - before.takes,
            waits: self.waits - before.waits,
            kept: self.kept - before.kept,
            wakes: self.wakes - before.wakes,
            deadlines: self.deadlines - before.deadlines,
            reads: self.reads - before.reads,
            writes: self.writes - before.writes,
            slots: self.slots - before.slots,
            turns: self.turns - before.turns,
            dues: self.dues - before.dues,
        }
    }
}

/// What each side of a steady round trip makes for its one message in and its one message out,
/// against zenoh-pico's read task and put on the same trip. zenoh-pico's read task waits once in
/// `select` (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `return _z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT);`), takes its peer's mutex
/// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `static z_result_t _zp_unicast_process_peer_event(`), reads once
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
/// `ssize_t rb = recv(sock._fd, ptr, len, 0);`) and takes its session's mutex once for the
/// subscriptions (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_get_infos`);
/// its put writes once under its transmit mutex
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
/// `return (size_t)send(sock._fd, ptr, len, MSG_NOSIGNAL);`). wz's side makes the one wait, the one
/// wake, the one read, the one write and the one try of the face's read slot; its two takes of the
/// session's lock, the dispatch of the sample and the put's decision, stand for zenoh-pico's two
/// takes of its session's mutexes. The read pass reads the session's own due off the word its last
/// hold left, with no take (`CoopEngine::quiet_now_us`), and neither hold reads that due anew:
/// the dispatch and the put change nothing it is read off (`Core::left_due_ms`).
const ONE_TRIP: Work = Work {
    takes: 2,
    waits: 1,
    kept: 1,
    wakes: 1,
    deadlines: 0,
    reads: 1,
    writes: 1,
    slots: 1,
    turns: 0,
    dues: 0,
};

/// The quiet waits `side`'s read task began.
fn begun(side: &Engine) -> usize {
    side.takes.quiet_waits_begun.load(Ordering::Acquire)
}

/// One round trip from rest to rest: `ping` puts on [`PING`], and the trip is over once `heard`
/// moved past where it stood and each side's read task waits again in a quiet wait begun since.
/// What each side made of it, the asking side's first.
fn round_trip(ping: &Engine, pong: &Engine, heard: &AtomicUsize) -> (Work, Work) {
    let (asked, answered) = (Work::of(ping), Work::of(pong));
    let (ping_begun, pong_begun) = (begun(ping), begun(pong));
    let answers = heard.load(Ordering::SeqCst);
    put_on(ping, PING);
    until("the answer", || heard.load(Ordering::SeqCst) > answers);
    until_reporting(
        "both read tasks waiting again",
        &[("ping", ping), ("pong", pong)],
        || {
            begun(ping) > ping_begun
                && in_quiet_wait(ping)
                && begun(pong) > pong_begun
                && in_quiet_wait(pong)
        },
    );
    (Work::of(ping).since(asked), Work::of(pong).since(answered))
}

/// A steady round trip costs each side what zenoh-pico's costs it in waits, wakes, reads, writes
/// and tries of the face's read slot, one each, with no face turned whole and no wait run to its
/// bound ([`ONE_TRIP`]), and neither read task takes the session's lock after its callback
/// returned, so the asking side's next put meets no lock its read holds. A listener answers each
/// sample on [`PING`] with a put on [`PONG`] from its callback; a client asks and hears the
/// answer; each trip is read from both read tasks at rest to both at rest. CONTROL: every answer
/// was taken by the listener's session. Turned red by a second wait or a whole turn a message
/// costs (`CoopEngine::pass_on_kept` answering `Gather`), a lock take more or less on either side
/// (a pass that takes the lock for the session's dues, `CoopEngine::quiet_dues`, as zenoh-pico's
/// read task does not), a run's end that takes the lock after the callback
/// (`DirectSink::drain_pushes`), a put held for another thread rather than written in its own
/// call, or a hold that reads the session's due whatever it changed (`Core::left_due_ms`).
#[test]
fn a_round_trip_costs_each_side_one_wait_one_read_and_one_write() {
    const SETTLING: usize = 16;
    const TRIPS: usize = 8;
    let (pong, endpoint) = listening(|config| {
        config.idle_wait_ms = 60_000;
        config.lease_ms = 60_000;
    });
    let ping = Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint],
        zid: config_zid(0xc1),
        idle_wait_ms: 60_000,
        lease_ms: 60_000,
        ..client_config()
    }));
    // Each side's takes of the session's lock as its callback returned.
    let (ping_after, pong_after) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let unanswered = Arc::new(AtomicUsize::new(0));
    let session = EngineHold::downgrade(&pong.0);
    let (after, refused) = (pong_after.clone(), unanswered.clone());
    pong.declare_entity_on_wire(
        PING,
        WireKey::literal(),
        None,
        wz_capi_port::EntityOrder::Subscriber {
            allowed_origin: Locality::Any,
            sink: {
                SubscriberSink::shared(move |sample: &dyn SampleView| {
                    let Some(engine) = session.upgrade() else {
                        return;
                    };
                    if engine
                        .publish_on_wire_all(PONG, &WireKey::literal(), sample.payload(), &remote())
                        .is_err()
                    {
                        refused.fetch_add(1, Ordering::SeqCst);
                    }
                    after.store(engine.takes.core.load(Ordering::SeqCst), Ordering::SeqCst);
                })
            },
        },
    )
    .expect("the listener declares the subscriber");
    let heard = Arc::new(AtomicUsize::new(0));
    let session = EngineHold::downgrade(&ping.0);
    let (after, count) = (ping_after.clone(), heard.clone());
    ping.declare_entity_on_wire(
        PONG,
        WireKey::literal(),
        None,
        wz_capi_port::EntityOrder::Subscriber {
            allowed_origin: Locality::Any,
            sink: {
                SubscriberSink::shared(move |_sample: &dyn SampleView| {
                    if let Some(engine) = session.upgrade() {
                        after.store(engine.takes.core.load(Ordering::SeqCst), Ordering::SeqCst);
                    }
                    count.fetch_add(1, Ordering::SeqCst);
                })
            },
        },
    )
    .expect("the client declares the subscriber");
    until("the client's face", || {
        pong.faces_up() == 1 && ping.faces_up() == 1
    });
    until_known_on(&ping, PING);
    until("both faces found quiet", || {
        pong.quiet_faces() == 1 && ping.quiet_faces() == 1
    });
    until_reporting(
        "both read tasks waiting",
        &[("ping", &*ping), ("pong", &*pong)],
        || in_quiet_wait(&ping) && in_quiet_wait(&pong),
    );
    // What the open and the declarations left owed is settled by the first trips: the first that
    // turns no face whole on either side begins the steady run.
    let settled = (0..SETTLING).any(|_| {
        let (asked, answered) = round_trip(&ping, &pong, &heard);
        asked.turns == 0 && answered.turns == 0
    });
    assert!(
        settled,
        "each of {SETTLING} round trips turned a face whole"
    );
    for trip in 0..TRIPS {
        let (asked, answered) = round_trip(&ping, &pong, &heard);
        assert_eq!(asked, ONE_TRIP, "trip {trip}: the asking side");
        assert_eq!(answered, ONE_TRIP, "trip {trip}: the answering side");
        assert_eq!(
            (
                ping.takes.core.load(Ordering::SeqCst) - ping_after.load(Ordering::SeqCst),
                pong.takes.core.load(Ordering::SeqCst) - pong_after.load(Ordering::SeqCst),
            ),
            (0, 0),
            "trip {trip}: a read task took the session's lock after its callback returned"
        );
    }
    assert_eq!(
        unanswered.load(Ordering::SeqCst),
        0,
        "CONTROL: an answer was refused"
    );
}

/// Every hold of the session's lock leaves, as it lets go, the session's own due in its word, which
/// the read task reads with no take of the lock: a resting listener's word names a time to come, and
/// the one hold that owes the bookkeeping leaves it to be looked at at once. Both sides' leases are
/// long, so nothing reaches the listener between the two readings. CONTROL: the resting word owes
/// nothing now. Turned red by a hold whose drop leaves the word as it stood (`CoreGuard`'s drop),
/// and the CONTROL by a word no hold writes, which stays to be looked at from the open.
#[test]
fn each_hold_leaves_the_sessions_next_due_for_the_read_task() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 60_000;
        config.lease_ms = 60_000;
    });
    let peer = Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint],
        zid: config_zid(0xc1),
        lease_ms: 60_000,
        ..client_config()
    }));
    until("the client's face", || listener.faces_up() == 1);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    until("the read task waiting", || in_quiet_wait(&listener));
    assert_ne!(
        listener.quiet_due_word(),
        0,
        "CONTROL: a resting session owes a look now"
    );
    listener.owe_bookkeeping();
    assert_eq!(
        listener.quiet_due_word(),
        0,
        "the hold that owed the bookkeeping left its due to be looked at at once"
    );
    drop(peer);
}

/// A link whose peer closes it while its face is quiet is looked at in the turn whose step read
/// the close, not left to the next read. CONTROL: the face was quiet before the close. Turned red
/// by a step that ends the link and leaves its look to the next read (`CoopEngine::row_turn`
/// answering the face as stepped with no look, or its whole turn without the look its step
/// owes), which no look after a step counts (`walk_looks`).
#[test]
fn a_link_a_step_ends_is_looked_at_in_that_turn() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 60_000;
        config.lease_ms = 60_000;
    });
    let peer = client(&endpoint, 0xc5);
    until("the client's face", || listener.faces_up() == 1);
    until_reporting(
        "the listener's face found quiet",
        &[("listener", &*listener)],
        || listener.quiet_faces() == 1,
    );
    let looks = listener.takes.walk_looks.load(Ordering::SeqCst);
    drop(peer);
    until_reporting(
        "the listener's face down",
        &[("listener", &*listener)],
        || listener.faces_up() == 0,
    );
    assert!(
        listener.takes.walk_looks.load(Ordering::SeqCst) > looks,
        "the step that read the close was followed by no look in its turn"
    );
}

/// A program's read made while the read task waits leading the session's reads, holding the
/// session's buffer of waits, waits behind it and is served by the task's next pass: woken as that
/// pass ends, not at its bound, it gathers no wait of its own and reads nothing itself, and the put
/// the pass took is heard by then. CONTROL: the put is heard. Turned red by a pass that ends
/// holding the buffer and wakes no read behind it (`HandBack::handed_back` in `turn_rows`), which
/// leaves the program's read asleep for its bound (`behind_woken` unmoved), or by a read that
/// gathers a copy of the waits beside the task's (`behind_reads` unmoved).
#[cfg(feature = "concurrent-reads")]
#[test]
fn a_program_read_behind_the_read_task_is_served_by_its_next_pass() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 60_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                },
            },
        )
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc3);
    until_known(&peer);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    until_fresh_rest_wait(&listener);
    let behind = listener.takes.behind_reads.load(Ordering::SeqCst);
    let woken = listener.takes.behind_woken.load(Ordering::SeqCst);
    std::thread::scope(|scope| {
        let read = scope.spawn(|| SessionDrive::read(&*listener, false));
        until_reporting(
            "the program's read behind the read task",
            &[("listener", &*listener)],
            || listener.reads_waiting_behind() == 1,
        );
        put(&peer);
        until("the program's read served", || read.is_finished());
        assert!(
            read.join().expect("the program's read").is_ok(),
            "the program's read answers the session open"
        );
    });
    assert_eq!(heard.load(Ordering::SeqCst), 1, "CONTROL: the put heard");
    assert_eq!(
        listener.takes.behind_reads.load(Ordering::SeqCst) - behind,
        1,
        "the program's read waited behind the read task"
    );
    assert_eq!(
        listener.takes.behind_woken.load(Ordering::SeqCst) - woken,
        1,
        "woken by the read task's pass, not by its bound"
    );
    drop(peer);
}

/// When the read task stops while a program's read waits behind it, the task's last pass hands
/// the session's buffer of waits back and wakes that read, and a read after it leads: it gathers
/// its own wait on the links, behind no read. CONTROL: the program's read waits behind the task
/// before the stop. Turned red by a run that ends holding the buffer (`turn_rows`'s hand-back
/// once `again` is false), which leaves the read asleep for its bound (`behind_woken` unmoved)
/// and the next read behind a reader that no longer runs.
#[cfg(feature = "concurrent-reads")]
#[test]
fn a_read_behind_the_read_task_leads_once_the_task_stops() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 60_000;
        config.lease_ms = 60_000;
    });
    let peer = client(&endpoint, 0xc4);
    until("the client's face", || listener.faces_up() == 1);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    until("the read task waiting", || in_quiet_wait(&listener));
    let woken = listener.takes.behind_woken.load(Ordering::SeqCst);
    std::thread::scope(|scope| {
        let read = scope.spawn(|| SessionDrive::read(&*listener, false));
        until("CONTROL: the program's read behind the read task", || {
            listener.reads_waiting_behind() == 1
        });
        SessionDrive::stop_read_task(&*listener).expect("the read task stops");
        until("the program's read woken", || read.is_finished());
        assert!(
            read.join().expect("the program's read").is_ok(),
            "the program's read answers the session open"
        );
    });
    assert_eq!(
        listener.takes.behind_woken.load(Ordering::SeqCst) - woken,
        1,
        "woken by the task's hand-back, not by its bound"
    );
    let behind = listener.takes.behind_reads.load(Ordering::SeqCst);
    let polls = listener.takes.polls.load(Ordering::SeqCst);
    SessionDrive::step_once(&*listener, 10).expect("a step once the task stopped");
    assert_eq!(
        listener.takes.behind_reads.load(Ordering::SeqCst),
        behind,
        "the read leads: it waits behind no read"
    );
    assert!(
        listener.takes.polls.load(Ordering::SeqCst) > polls,
        "it waits on the links itself"
    );
    drop(peer);
}

/// Where reads do not run beside each other, a program's read made while the read task waits reads
/// nothing and answers at once, not at its bound, and the task goes on reading the faces: the put
/// after it is heard. Once the task stops, a program's step reads again: the task let the claim go
/// with its run. CONTROL: the put is heard. Turned red by a program's read that takes no claim
/// (`CoopEngine::read_direct`), which waits on the links or behind the task for its bound and
/// leaves `reads_refused` unmoved, or by a task that holds the claim past its run, whose step after
/// the stop reads nothing.
#[cfg(not(feature = "concurrent-reads"))]
#[test]
fn a_read_while_the_task_reads_reads_nothing() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 60_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                },
            },
        )
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc5);
    until_known(&peer);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    until("the read task waiting", || in_quiet_wait(&listener));
    let refused = listener.takes.reads_refused.load(Ordering::SeqCst);
    let started = Instant::now();
    assert!(
        SessionDrive::read(&*listener, false).is_ok(),
        "the program's read answers the session open"
    );
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(10),
        "the program's read waited ({took:?}) rather than reading nothing"
    );
    assert_eq!(
        listener.takes.reads_refused.load(Ordering::SeqCst) - refused,
        1,
        "the program's read found the read task the session's reader"
    );
    put(&peer);
    until("CONTROL: the put heard by the read task", || {
        heard.load(Ordering::SeqCst) == 1
    });
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    let refused = listener.takes.reads_refused.load(Ordering::SeqCst);
    let polls = listener.takes.polls.load(Ordering::SeqCst);
    SessionDrive::step_once(&*listener, 10).expect("a step once the task stopped");
    assert_eq!(
        listener.takes.reads_refused.load(Ordering::SeqCst),
        refused,
        "the step after the stop reads: the task let the claim go"
    );
    assert!(
        listener.takes.polls.load(Ordering::SeqCst) > polls,
        "it waits on the links itself"
    );
    drop(peer);
}

/// Where the session has one reader, a program's reads keep the wait set across reads as the read
/// task keeps it across its passes: a run of puts read by a loop of the program's steps, with no
/// read task, is waited for on the kept set, and the steps gather a wait under the session's lock
/// for few of them. CONTROL: the steps waited on the kept set, one wait there for every two puts at
/// least. Turned red by a read that hands its steady set back as it ends (`turn_rows` keeping the
/// set for the read task's next pass alone, `KEPT_ACROSS_READS`), whose next read gathers its
/// wait whole, one gather a put at least.
#[cfg(not(feature = "concurrent-reads"))]
#[test]
fn the_programs_steps_keep_the_wait_set_across_reads() {
    const PUTS: usize = 40;
    let listener = open_with(CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa2),
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        idle_wait_ms: 1_000,
        lease_ms: 60_000,
        ..client_config()
    });
    let endpoint = listener.listening().pop().expect("one port is bound");
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                },
            },
        )
        .expect("the listener declares the subscriber");
    let stop = std::sync::atomic::AtomicBool::new(false);
    let (kept, gathers) = std::thread::scope(|scope| {
        let stepping = scope.spawn(|| {
            while !stop.load(Ordering::SeqCst) {
                let _ = SessionDrive::step_once(&*listener, 50);
            }
        });
        let peer = client(&endpoint, 0xc7);
        until_known(&peer);
        put(&peer);
        until("the put heard", || heard.load(Ordering::SeqCst) > 0);
        until("the listener's face found quiet", || {
            listener.quiet_faces() == 1
        });
        let from = heard.load(Ordering::SeqCst);
        let takes = &listener.takes;
        let read = |count: &AtomicUsize| count.load(Ordering::SeqCst);
        let (kept, gathers) = (read(&takes.kept_waits), read(&takes.pass_gathers));
        for n in 1..=PUTS {
            put(&peer);
            until("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
        }
        let counted = (
            read(&takes.kept_waits) - kept,
            read(&takes.pass_gathers) - gathers,
        );
        stop.store(true, Ordering::SeqCst);
        stepping.join().expect("the program's steps");
        drop(peer);
        counted
    });
    SessionDrive::close(&*listener);
    assert!(
        kept * 2 >= PUTS,
        "CONTROL: {kept} waits on the kept set for {PUTS} batches"
    );
    assert!(
        gathers * 4 < PUTS,
        "{gathers} waits gathered under the lock for {PUTS} batches, {kept} on the kept set"
    );
}

/// Where reads do not run beside each other, a hold of the session's claim made while the read
/// task waits (a test's reach of a face's slot) wakes the task, which lets the claim go at the end
/// of its pass and takes it again once the hold lets it go: the hold returns long before the
/// task's bound, and the put after it is heard. CONTROL: the hold finds the client's face. Turned
/// red by a hold that does not wake the task (`CoopEngine::hold_reading`), which waits for the
/// task's bound, by a task that goes on with its kept passes while a hold waits
/// (`CoopEngine::claim_awaited`) or keeps the claim between its reads (`ReaderBody::run`), which
/// never lets it go, or by a task that does not take the claim back, which hears no put.
#[cfg(all(
    not(feature = "concurrent-reads"),
    any(feature = "time-base", feature = "query")
))]
#[test]
fn a_hold_beside_the_read_task_is_served_at_its_pass() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 60_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                },
            },
        )
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc6);
    until_known(&peer);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    until("the read task waiting", || in_quiet_wait(&listener));
    let started = Instant::now();
    let found = (0..listener.direct_faces().0).any(|row| listener.face_rx_paths(row).is_some());
    let took = started.elapsed();
    assert!(found, "CONTROL: a row holds the client's face");
    assert!(
        took < Duration::from_secs(10),
        "the hold waited ({took:?}) for the read task's bound"
    );
    put(&peer);
    until("the put heard by the read task after the hold", || {
        heard.load(Ordering::SeqCst) == 1
    });
    drop(peer);
}
