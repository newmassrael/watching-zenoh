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
use wz_session_core::query_sink::AnswerParts;

#[cfg(all(wz_owners, feature = "ticker"))]
use wz_capi_port::Tick;
use wz_capi_port::{BatchStep, FilterPlane, SessionDrive, SubscriberSink, WireKey};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::get::{ask, remote_get};
#[cfg(any(wz_leaders, feature = "reassembly-router"))]
use super::open_with_under;
use super::{client_config, config_zid, open_with, Engine};
#[cfg(wz_owners)]
use crate::{CallbackWait, CallbackWaitRefused};
use crate::{CoopConfig, EngineHold};
#[cfg(all(wz_leaders, feature = "read-team", wz_owners))]
use wz_host_test_support::stall::lasted_at_least;
use wz_host_test_support::stall::until;
#[cfg(wz_leaders)]
use wz_session_core::policy::ConcurrentReads;
#[cfg(any(wz_leaders, feature = "reassembly-router"))]
use wz_session_core::policy::SessionPolicy;

/// How long a wait of this file's own may last before the run is called stalled.
const STALL: Duration = Duration::from_secs(20);

/// A session whose read task is running, closed when it is let go of: a test's session is stepped
/// by a thread of its own, and one never closed would keep its port and its task.
struct Stepped(EngineHold<Engine>);

impl Stepped {
    fn new(engine: EngineHold<Engine>) -> Self {
        start_read_task(&engine);
        Self(engine)
    }
}

/// Start `session`'s read task. The host's threads are the process's, shared by the tests that run
/// at once: a start the host gives no thread is tried again as their sessions close, up to
/// [`STALL`].
fn start_read_task(session: &Engine) {
    let stalled = Instant::now() + STALL;
    loop {
        match SessionDrive::start_read_task(session) {
            Ok(()) => return,
            Err(wz_capi_port::ReadTaskStartRefused::NoThread) if Instant::now() < stalled => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(refused) => panic!("the read task starts: {refused:?}"),
        }
    }
}

/// Sets its flag as it is let go of, an unwind among the ways.
struct Ending<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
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

/// What `side`'s read task counted of itself, for a STALL to name the loop it was in: its quiet
/// waits begun and ended and the bound of the last, how they ended, its waits past a look,
/// its quiet steps and whole turns, its takes, and what its faces' facts say now.
fn read_state(side: &Engine) -> String {
    let takes = &side.takes;
    let load = |count: &AtomicUsize| count.load(Ordering::SeqCst);
    // Where the faces go to the pool's owners, their waits and what they hold of the session.
    #[cfg(wz_owners)]
    let owners = format!(
        "; owners: passes {}, steps {}/{}, waits {}/{}, holding {}, faces given {}, given back {}",
        load(&takes.owner_passes),
        load(&takes.owner_steps[0]),
        load(&takes.owner_steps[1]),
        load(&takes.owner_waits),
        load(&takes.owner_waits_ended),
        side.owners_holding(),
        load(&takes.faces_owned),
        load(&takes.owned_given_back),
    );
    #[cfg(not(wz_owners))]
    let owners = String::new();
    format!(
        "quiet waits {}/{} (last bound {} us, {} at nothing, {} ended ready, {} at bound), \
         past a look {}, polls {}, quiet steps {}, face turns {}, walk looks {}, pump reads {}, \
         quiet faces {}, faces up {}, holds input {}, owes write {}, due word {}, \
         keep-alives sent {}{owners}",
        load(&takes.quiet_waits_begun),
        load(&takes.quiet_waits_ended),
        takes.quiet_wait_bound_us.load(Ordering::SeqCst),
        load(&takes.quiet_zero_waits),
        load(&takes.quiet_ends_ready),
        load(&takes.quiet_ends_at_deadline),
        load(&takes.waits_past_look),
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
        load(&takes.keep_alives),
    )
}

/// [`until`] for an event of read tasks: past [`STALL`] the run stalled, and the message carries
/// what each of `sides`' tasks counted of itself ([`read_state`]), half a second apart, so a
/// stall names whether a task waits on and on or spins.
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
    let filter = known_kept_on(peer, key);
    peer.undeclare_write_filter(filter);
}

/// [`until_known_on`], the write filter kept declared: its undeclaration, which reaches the
/// subscriber's side on the link, is left to the peer's close.
fn known_kept_on(peer: &Engine, key: &str) -> wz_capi_port::FilterId {
    let filter = asking_on(peer, key);
    until("the peer to know the listener's subscriber", || {
        !peer.write_filter_active(filter)
    });
    filter
}

/// A write filter of `peer`'s on `key`, declared: its Interest is on its way to the listener.
fn asking_on(peer: &Engine, key: &str) -> wz_capi_port::FilterId {
    peer.declare_write_filter(
        FilterPlane::Subscribers,
        key,
        &WireKey::literal(),
        Some(InterestAsk {
            mapping_id: 0,
            suffix: Some(key),
            aggregate: false,
        }),
        Locality::Remote,
        None,
    )
    .expect("the peer declares a write filter")
    .id
}

/// Wait for `listener`'s reads to have taken `takes` units off their links
/// (`Takes::pump_reads`): the control of a run of puts, one take a put at least. A step counts
/// what it took once the callbacks of what it read returned, so a put heard may not be counted yet.
#[cfg(feature = "reassembly-router")]
fn until_taken(listener: &Engine, takes: usize) {
    until("one take a put at least", || {
        listener.takes.pump_reads.load(Ordering::SeqCst) >= takes
    });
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

/// Wait for the pass of `session`'s read task that handed the last sample heard to end, so what
/// that pass counted is read whole: a sample is handed inside its face's step, before the step
/// counts what it took (`Takes::pump_reads`), so a count read at the sample alone may miss it.
/// The pass under way when this is called ends it, or, ended already, the next one does.
#[cfg(feature = "reassembly-router")]
fn until_pass_ended(session: &Engine) {
    let ended = session.takes.passes_ended.load(Ordering::Acquire);
    until("the pass that handed the last sample to end", || {
        session.takes.passes_ended.load(Ordering::Acquire) > ended
    });
}

/// How many KeepAlives the faces of `session` sent.
#[cfg(all(feature = "link-tasks", wz_owners))]
fn keep_alives(session: &Engine) -> usize {
    session.takes.keep_alives.load(Ordering::SeqCst)
}

/// A session that listens on a loopback port the kernel picks and dials nothing, stepped by its
/// read task, with the endpoint it is bound to. `tune` states what a test changes.
fn listening(tune: impl FnOnce(&mut crate::tests::Stated)) -> (Stepped, String) {
    stepped_listener(open_with(listener_config(tune)))
}

/// [`listening`] under `policy`, the snapshot of the session's policies a test selected.
#[cfg(any(wz_leaders, feature = "reassembly-router"))]
fn listening_under(
    policy: SessionPolicy,
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> (Stepped, String) {
    stepped_listener(open_with_under(listener_config(tune), policy))
}

/// [`listening`], under the policies whose reads lead and follow each other where the build's read
/// task is a team (`read-team`): neither an owner of a face (`owners`) nor a second thread of the
/// task reads beside the seat of a session that has one reader, its `concurrent-reads` policy off
/// as upstream leaves it.
fn listening_to_own(tune: impl FnOnce(&mut crate::tests::Stated)) -> (Stepped, String) {
    #[cfg(all(wz_leaders, feature = "read-team"))]
    {
        listening_under(reading_concurrently(), tune)
    }
    #[cfg(not(all(wz_leaders, feature = "read-team")))]
    {
        listening(tune)
    }
}

/// A client session that dials `endpoint` under the policies whose reads lead and follow each
/// other, so its faces go to the pool's owners ([`listening_to_own`]).
#[cfg(wz_owners)]
fn client_to_own(endpoint: &str, id: u8) -> Stepped {
    Stepped::new(open_with_under(
        client_config()
            .with(|config| CoopConfig {
                zid: config_zid(id),
                ..config
            })
            .dial(vec![endpoint.to_owned()]),
        reading_concurrently(),
    ))
}

/// The config of [`listening`]'s session, `tune` stating what a test changes.
fn listener_config(tune: impl FnOnce(&mut crate::tests::Stated)) -> crate::tests::Stated {
    let mut config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            ..config
        })
        .listen(vec!["tcp/127.0.0.1:0".to_owned()]);
    tune(&mut config);
    config
}

/// The listening `engine` stepped by its read task, with the endpoint it is bound to.
fn stepped_listener(engine: EngineHold<Engine>) -> (Stepped, String) {
    // The process's pool is shared by the tests that run at once: a listener's owners are its own,
    // so what a test reads of them is its session's alone.
    #[cfg(wz_owners)]
    engine.use_pool(pool_of(2));
    let endpoint = crate::tests::listened(&engine)
        .pop()
        .expect("one port is bound");
    (Stepped::new(engine), endpoint)
}

/// The policies of a session whose reads lead and follow each other (`concurrent-reads` on),
/// which upstream leaves off.
#[cfg(wz_leaders)]
fn reading_concurrently() -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_concurrent_reads(ConcurrentReads::On)
        .expect("a build carrying concurrent-reads admits it on");
    policy
}

/// The policies of a session whose faces' slots a test reaches beside its read task: those of
/// reads that lead and follow each other, where a slot is free between turns, in a build that has
/// them. The one reader of a session keeps every slot to itself from its seat.
#[cfg(feature = "reassembly-router")]
fn reached_beside_reads() -> SessionPolicy {
    #[cfg(wz_leaders)]
    {
        reading_concurrently()
    }
    #[cfg(not(wz_leaders))]
    {
        SessionPolicy::defaults()
    }
}

/// A client session that dials `endpoint`, stepped by its read task.
fn client(endpoint: &str, id: u8) -> Stepped {
    Stepped::new(open_with(
        client_config()
            .with(|config| CoopConfig {
                zid: config_zid(id),
                ..config
            })
            .dial(vec![endpoint.to_owned()]),
    ))
}

/// A listener's read task reads its one quiet client face with no look while a best-effort chain
/// stands staged in the face's Router, as it does between two fragments of one message (a
/// reliable chain has no deadline: `ReassemblyConfig::untimed_reliable`): a run of puts,
/// each its own batch, costs the face a few turns, not one a batch. The chain's deadline is the
/// face's pump's due, served by the step that comes then, not a look at every pass. CONTROL: a
/// chain is open in the face's Router before each put, and the takes are one a put at least.
/// Turned red by a staged chain that arms the face's life (`Session::arm_life`) rather than
/// its pump's due, or keeps the face from being stepped with no look (`Session::step_owed`).
#[cfg(feature = "reassembly-router")]
#[test]
fn a_chain_staged_in_a_quiet_faces_router_costs_the_face_no_look_a_batch() {
    use wz_session_core::extfragment::FragmentMarkers;
    use wz_session_core::qos::Priority;
    use wz_session_core::reassembly_dispatch::Fragment;

    const PUTS: usize = 40;
    let (listener, endpoint) =
        listening_under(super::in_routers(reached_beside_reads()), |config| {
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
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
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
    // One fragment of the best-effort channel's chain at `sn`, more to come: it begins a chain, or
    // goes on with the one open, in the client face's Router; the chains open after it.
    let stage = |sn: u64| {
        listener
            .with_face_chain_router(row, |router, now_ms| {
                let _ = router.ingest(
                    Fragment {
                        peer_key: &[0x5c; 16],
                        reliable: false,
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
    until_pass_ended(&listener);
    let turns = listener.takes.face_turns.load(Ordering::SeqCst) - turns;
    until_taken(&listener, takes + PUTS);
    assert!(
        turns * 4 < PUTS,
        "the face was turned {turns} times for {PUTS} batches with a chain staged"
    );
}

/// A best-effort chain staged in a quiet face's Router ends at its deadline though nothing more
/// comes on the face (a reliable one has none: `ReassemblyConfig::untimed_reliable`): the
/// step that comes when the face's pump is due ends the chains past theirs, the
/// chain's deadline being part of that due. CONTROL: the chain is open once staged. Turned red by
/// a step that neither ends the chains past their deadline nor counts their deadline in the
/// pump's due (`Session::walk`), whose chain would then stand for the face's life. Where
/// chains grow (`grow-with-peers`) no chain has a deadline, as upstream's has none
/// (`tests::a_growing_sessions_step_leaves_a_best_effort_chain_open`).
#[cfg(all(feature = "reassembly-router", not(feature = "grow-with-peers")))]
#[test]
fn a_chain_staged_in_a_quiet_faces_router_ends_at_its_deadline() {
    use wz_session_core::extfragment::FragmentMarkers;
    use wz_session_core::qos::Priority;
    use wz_session_core::reassembly_dispatch::{Fragment, IngestOutcome};

    let (listener, endpoint) =
        listening_under(super::in_routers(reached_beside_reads()), |config| {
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
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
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
                    reliable: false,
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

/// The read task's stop ends a quiet read within one wait bound of the session: the read's
/// deadline is never past the look's reading and `idle_wait_ms`, however far the face's own due
/// lies, so the wait the stop finds under way was asked that bound at most, and has come back once
/// the stop returns. CONTROL: the face was found quiet and its quiet read was waiting. Turned red
/// by a deadline without that bound (`Session::seat_wait` not bounded by its `most_us`), whose wait
/// would be asked the time to the pump's keep-alive.
// The seat's quiet read of an established face, which no read makes where the team's threads
// own the faces (`owners`).
#[cfg(not(wz_owners))]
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
    let bound = listener.takes.quiet_wait_bound_us.load(Ordering::SeqCst);
    assert!(
        bound <= 300_000,
        "the quiet read waits {bound} us, past the session's wait bound of 300 ms"
    );
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    assert!(
        !in_quiet_wait(&listener),
        "the read task's stop returned while its quiet read still waited"
    );
    drop(peer);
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
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let peer = Stepped::new(open_with(
        client_config()
            .with(|config| CoopConfig {
                zid: config_zid(0xc5),
                lease_ms: LEASE_MS,
                ..config
            })
            .dial(vec![endpoint]),
    ));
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

/// Gets that reach their deadline in a session whose faces go to the pool's owners are left by the
/// session's bookkeeping to the thread that makes its calls (`SessionTables::leave_ended_gets`)
/// and handed out there, each told once that it timed out and let go of after that. The CONTROL
/// is each get asked of the client, which keeps the query and never answers it, told nothing
/// before its deadline. Turned red by gets left that no thread takes (`Session::end_left_gets`),
/// which stand told nothing, or by left gets two threads take, which are told twice.
#[cfg(wz_owners)]
#[test]
fn gets_past_their_deadline_are_handed_out_by_the_thread_they_were_left_to() {
    const GETS: usize = 2;
    let (listener, endpoint) = listening_to_own(|config| config.lease_ms = 60_000);
    let keeper = Stepped::new(open_with(
        client_config()
            .with(|config| CoopConfig {
                zid: config_zid(0xc4),
                lease_ms: 60_000,
                ..config
            })
            .dial(vec![endpoint]),
    ));
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    let session = EngineHold::downgrade(&keeper.0);
    keeper
        .declare_entity_on_wire(
            "demo/left/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Any,
                false,
                false,
                wz_capi_port::QueryableSink::shared(
                    move |_query: &wz_session_core::query_sink::QueryRef<'_>,
                          row: wz_capi_port::QueryRow,
                          _queryable: wz_capi_port::QblId| {
                        counted.fetch_add(1, Ordering::SeqCst);
                        let engine = session.upgrade().expect("the session keeping its query");
                        let _kept = wz_capi_port::SessionApi::keep_query(&*engine, row)
                            .expect("room to keep the query");
                    },
                ),
            ),
        )
        .expect("the engine has queryables in this build");
    until("the client's queryable heard", || {
        listener.peers_answering("demo/left/x") == 1
    });
    let mut opts = remote_get();
    opts.timeout_ms = 300;
    let told: Vec<_> = (0..GETS)
        .map(|n| {
            let (issued, told) = super::get::ask_told(&*listener, "demo/left/x", &opts, None);
            assert_eq!(issued, Ok(1), "get {n}: one leg, the client's");
            assert_eq!(
                told.end(),
                None,
                "CONTROL: get {n} told nothing before its deadline"
            );
            told
        })
        .collect();
    until("the client to be asked each get", || {
        asked.load(Ordering::SeqCst) == GETS
    });
    for (n, told) in told.iter().enumerate() {
        until_reporting("the get's deadline", &[("listener", &listener)], || {
            told.dropped()
        });
        assert_eq!(
            told.end(),
            Some(wz_capi_port::GetOutcome::TimedOut),
            "get {n} timed out"
        );
        assert_eq!(told.ends(), 1, "get {n} told its end once");
        assert_eq!(
            told.after_drop.load(Ordering::SeqCst),
            0,
            "get {n} told nothing after its drop"
        );
    }
}

/// A dialler whose read counts a reach of its faces as it gathers its wait, which changes
/// nothing, still has every get it asks answered: a move of the links a read's own hold makes
/// after the look that bounds its wait is served by a later look. CONTROL: a get asked before any
/// such move is answered. Turned red by a read that waits out a move made under its own hold,
/// whose look the session then owes and no read makes.
#[test]
fn a_move_made_as_a_read_gathers_its_wait_leaves_the_gets_answered() {
    const GETS: usize = 8;
    let (listener, endpoint) = listening(|_| {});
    listener
        .declare_entity_on_wire(
            "demo/mv/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Any,
                false,
                false,
                crate::tests::answering(&listener.0, |query, out| {
                    out.send(AnswerParts::keyed(query.keyexpr, b"a"))
                        .expect("a reply on the query's key");
                }),
            ),
        )
        .expect("the engine has queryables in this build");
    let peer = Stepped::new(open_with(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xc3),
                ..config
            })
            .dial(vec![endpoint.clone()]),
    ));
    until("the dialler's face", || listener.faces_up() == 1);
    let answered = |n: usize| {
        let (issued, leg) = ask(&peer, "demo/mv/x", &remote_get(), None);
        assert!(issued.is_ok(), "get {n} is asked: {issued:?}");
        until_reporting("the get to end", &[("dialler", &peer)], || {
            leg.lock().unwrap().ended
        });
        let replies = leg.lock().unwrap().replies.len();
        replies
    };
    // The listener's queryable reaches the dialler at a time of its own: the first get that is
    // answered is the CONTROL.
    until("the CONTROL get to be answered", || answered(0) == 1);
    for n in 1..=GETS {
        peer.takes.moves_at_waits.store(1, Ordering::SeqCst);
        assert_eq!(
            answered(n),
            1,
            "get {n}, asked after a read counted a move, is answered"
        );
    }
}

/// Every hold of the session's lock leaves, as it lets go, the session's own due in its word, which
/// the read task reads with no take of the lock: a resting listener's word names a time to come, and
/// the one hold that owes the bookkeeping leaves it to be looked at at once. Both sides' leases are
/// long and the peer's last word, a put sent behind all it owed the listener, was heard, so nothing
/// reaches the listener between the two readings. CONTROL: the resting word owes
/// nothing now. Turned red by a hold whose drop leaves the word as it stood (`CoreGuard`'s drop),
/// and the CONTROL by a word no hold writes, which stays to be looked at from the open.
#[test]
fn each_hold_leaves_the_sessions_next_due_for_the_read_task() {
    let (listener, endpoint) = listening_to_own(|config| {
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
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let peer = Stepped::new(open_with(
        client_config()
            .with(|config| CoopConfig {
                zid: config_zid(0xc1),
                lease_ms: 60_000,
                ..config
            })
            .dial(vec![endpoint]),
    ));
    until("the client's face", || listener.faces_up() == 1);
    until_known(&peer);
    put(&peer);
    until("the put heard", || heard.load(Ordering::SeqCst) == 1);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    #[cfg(not(wz_owners))]
    until("the read task waiting", || in_quiet_wait(&listener));
    #[cfg(wz_owners)]
    until_reporting(
        "the face's owner waiting",
        &[("listener", &listener)],
        || owning(&listener) && owners_waiting(&listener) == listener.owners_holding(),
    );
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

/// Where reads lead and follow each other, a program's read that leads while the read task steps
/// the one face, its row lent, waits on the session's wake and not on that face, and is woken when
/// the task gives the row back, long before its bound of 60 s: the face's input is the task's to
/// read. The put's callback holds the task's step, and the program's read is made only then, with
/// the row lent and the seat left free: a read made before the put waits for the seat as a
/// follower and leads at the task's next stand-up, which any end of the task's pass makes, so it
/// may be the one that reads the put. CONTROL: the program's read leads, the one reader inside a
/// pass, while the callback holds the task. Turned red by a give-back that rings no wake
/// (`Session::give_back`), which leaves the program's read asleep for its bound, or by a wait
/// on the lent face, whose input ends it at once and again. The session's `concurrent-reads`
/// policy is on, under which a program's read beside the task leads and follows.
// The seat's quiet read of an established face, which no read makes where the team's threads
// own the faces (`owners`).
#[cfg(all(wz_leaders, not(wz_owners)))]
#[test]
fn a_read_that_leads_while_a_face_is_lent_wakes_when_it_is_given_back() {
    let (listener, endpoint) = listening_under(reading_concurrently(), |config| {
        config.idle_wait_ms = 60_000;
        config.lease_ms = 60_000;
    });
    let entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (into, held) = (entered.clone(), release.clone());
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    into.store(true, Ordering::SeqCst);
                    let stalled = Instant::now() + STALL;
                    while !held.load(Ordering::SeqCst) && Instant::now() < stalled {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc3);
    until_known(&peer);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    until("the read task waiting", || in_quiet_wait(&listener));
    put(&peer);
    until("the put's callback entered", || {
        entered.load(Ordering::SeqCst)
    });
    std::thread::scope(|scope| {
        let read = scope.spawn(|| {
            let read = SessionDrive::read(&*listener, false);
            (read, Instant::now())
        });
        until_reporting(
            "CONTROL: the program's read leading while the task steps the face",
            &[("listener", &*listener)],
            || {
                assert!(
                    !read.is_finished(),
                    "the program's read returned before the task gave the face back"
                );
                listener.takes.readers_inside.load(Ordering::SeqCst) == 1
            },
        );
        // The leader is in its wait once it has gathered it; the margin lets it begin.
        std::thread::sleep(Duration::from_millis(100));
        let released = Instant::now();
        release.store(true, Ordering::SeqCst);
        until("the program's read woken", || read.is_finished());
        let (read, returned) = read.join().expect("the program's read");
        assert!(read.is_ok(), "the program's read answers the session open");
        let took = returned.duration_since(released);
        assert!(
            took < Duration::from_secs(10),
            "the give-back woke the program's read, not its bound ({took:?})"
        );
    });
    drop(peer);
}

/// A program's read made while the read task sits in the reader's seat reads nothing and answers
/// at once: it waits neither on the links nor for the seat, however long the session's wait bound.
/// Where reads lead and follow each other it is so while the session's `concurrent-reads` policy
/// is off, its default and upstream's, the task being the session's one reader
/// (`ReaderBody::run`). CONTROL: the read task waits in a quiet read, so it sits in the seat.
/// Turned red by a read that waits on the links beside the task (`seat_refusals` unmoved,
/// `readers_most` past one), or one that waits for the seat (its bound, which is long).
// The task's quiet read, which no read makes where the team's threads own the faces (`owners`).
#[cfg(not(wz_owners))]
#[test]
fn a_program_read_beside_the_read_task_reads_nothing_and_answers_at_once() {
    const BOUND_MS: u32 = 5_000;
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = BOUND_MS;
        config.lease_ms = 60_000;
    });
    let peer = client(&endpoint, 0xc3);
    until("the client's face", || listener.faces_up() == 1);
    until("CONTROL: the read task waiting", || {
        in_quiet_wait(&listener)
    });
    let refused = listener.takes.seat_refusals.load(Ordering::SeqCst);
    let started = Instant::now();
    let read = SessionDrive::read(&*listener, false);
    let took = started.elapsed();
    assert!(read.is_ok(), "the program's read answers the session open");
    assert_eq!(
        listener.takes.seat_refusals.load(Ordering::SeqCst) - refused,
        1,
        "the program's read found the seat taken and read nothing"
    );
    assert!(
        took < Duration::from_millis(u64::from(BOUND_MS) / 2),
        "the program's read answered at once, not after the bound of {BOUND_MS} ms ({took:?})"
    );
    assert_eq!(
        listener.takes.readers_most.load(Ordering::SeqCst),
        1,
        "never two readers inside a pass"
    );
    drop(peer);
}

/// A subscriber of `listener`'s that hands each sample's number, the first 0, to `then` before it is
/// counted as heard.
#[cfg(all(wz_leaders, any(wz_owners, not(feature = "read-team"))))]
fn hearing_each(
    listener: &Engine,
    then: impl Fn(usize) + Send + Sync + 'static,
) -> Arc<AtomicUsize> {
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    then(count.load(Ordering::SeqCst));
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the listener declares the subscriber");
    heard
}

/// The bounds of a listener whose read task ends no wait and sends no KeepAlive in a test's time.
#[cfg(all(wz_leaders, any(wz_owners, not(feature = "read-team"))))]
fn long_waits(config: &mut crate::tests::Stated) {
    config.idle_wait_ms = 5_000;
    config.lease_ms = 60_000;
}

/// One put of `peer`'s at a time, each heard before the next, until `heard` counts `to`.
#[cfg(all(wz_leaders, any(wz_owners, not(feature = "read-team"))))]
fn put_one_by_one(peer: &Engine, heard: &AtomicUsize, to: usize) {
    while heard.load(Ordering::SeqCst) < to {
        let next = heard.load(Ordering::SeqCst) + 1;
        put(peer);
        until("the put heard", || heard.load(Ordering::SeqCst) == next);
    }
}

/// A `udp/` listener whose reads lead and follow each other hears each put of its two peers as it
/// arrives, whichever reader of the port's one socket took the put's datagram off it: the port's
/// look for a new source, or the read of the other peer's link. Its waits are longer than
/// [`STALL`], so a put left to one of them stalls the run. Turned red by a port that sorts a
/// datagram for a link and tells nobody (`UdpPort::sort`): the link's reader waits on a socket the
/// datagram is no longer on.
#[cfg(all(feature = "udp-listen", wz_leaders))]
#[test]
fn a_udp_listeners_peers_are_each_heard_as_their_puts_arrive() {
    const PUTS: usize = 200;
    let (listener, endpoint) = listening_under(reading_concurrently(), |config| {
        config.set_listen(vec!["udp/127.0.0.1:0".to_owned()]);
        config.idle_wait_ms = 60_000;
        config.lease_ms = 240_000;
    });
    let heard = hearing(&listener);
    // A peer's KeepAlive would bring the socket ready again: none is due in the run.
    let peers = [0xc1, 0xc2].map(|id| {
        Stepped::new(open_with(
            client_config()
                .with(|config| CoopConfig {
                    zid: config_zid(id),
                    lease_ms: 240_000,
                    ..config
                })
                .dial(vec![endpoint.clone()]),
        ))
    });
    for peer in &peers {
        until_known(peer);
    }
    for n in 0..PUTS {
        put(&peers[n % peers.len()]);
        until("the put heard", || heard.load(Ordering::SeqCst) == n + 1);
    }
}

/// A `udp/` listener whose reads lead and follow each other takes a new peer whose `InitSyn` the
/// read of another peer's link took off the port's one socket, however long that read takes to
/// tell the port of it: the entries the reader's wait keeps, the port's on a socket the datagram
/// is no longer on, are put anew, and the port is asked for the source. The port leaves its socket
/// to its links' reads once its first peer is up, so the second peer's `InitSyn` is a link's
/// read's each round (`udp_link::hand_new_sources_to_links`). CONTROL: a link's read took the
/// second peer's source in every round. Turned red by a step that leaves those entries kept once
/// its link holds a new source (`Session::walk` telling `waits_moved` nothing): the second
/// peer's open is answered at no step.
#[cfg(all(feature = "udp-listen", feature = "model", wz_leaders))]
#[test]
fn a_udp_listener_takes_a_peer_whose_init_a_link_s_read_took_off_its_socket() {
    const ROUNDS: usize = 8;
    const PUTS: usize = 4;
    use wz_runtime_coop::udp_link::hand_new_sources_to_links;
    /// The port is its own again once the round ends, however it ends.
    struct Handed;
    impl Drop for Handed {
        fn drop(&mut self) {
            hand_new_sources_to_links(0, 0);
        }
    }
    for round in 0..ROUNDS {
        let (listener, endpoint) = listening_under(reading_concurrently(), |config| {
            config.set_listen(vec!["udp/127.0.0.1:0".to_owned()]);
            config.idle_wait_ms = 60_000;
            config.lease_ms = 240_000;
        });
        let port: u16 = endpoint
            .rsplit(':')
            .next()
            .and_then(|port| port.parse().ok())
            .expect("the endpoint names its port");
        let heard = hearing(&listener);
        let peer = |id| {
            Stepped::new(open_with(
                client_config()
                    .with(|config| CoopConfig {
                        zid: config_zid(id),
                        lease_ms: 240_000,
                        ..config
                    })
                    .dial(vec![endpoint.clone()]),
            ))
        };
        let first = peer(0xc1);
        until_known(&first);
        let handed = Handed;
        hand_new_sources_to_links(port, 20);
        let second = peer(0xc2);
        until_known(&second);
        assert!(
            hand_new_sources_to_links(0, 0) > 0,
            "CONTROL: a link's read took the second peer's source in round {round}"
        );
        drop(handed);
        let peers = [first, second];
        for n in 0..PUTS {
            put(&peers[n % peers.len()]);
            until("the put heard", || heard.load(Ordering::SeqCst) == n + 1);
        }
    }
}

/// The read task of a session with one reader (its `concurrent-reads` policy off) sits in the
/// reader's seat for its whole run: over its messages nobody sits in it again. CONTROL: the
/// session has one reader, and its passes waited for input meanwhile. Turned red by a read that
/// stands up after a pass (`ReaderBody::run` sitting for each read).
#[cfg(all(wz_leaders, any(wz_owners, not(feature = "read-team"))))]
#[test]
fn the_one_reader_of_a_session_keeps_its_seat_between_its_messages() {
    const WARM: usize = 8;
    const PUTS: usize = 64;
    let (listener, endpoint) = listening(long_waits);
    assert!(listener.has_one_reader(), "CONTROL: the policy is off");
    let heard = hearing_each(&listener, |_| {});
    let peer = client(&endpoint, 0xc1);
    until_known(&peer);
    put_one_by_one(&peer, &heard, WARM);
    let [_, waits] = super::listen::one_reader_counts(&listener.takes);
    let sits = listener.sits_in_the_seat();
    put_one_by_one(&peer, &heard, WARM + PUTS);
    let [_, after] = super::listen::one_reader_counts(&listener.takes);
    assert!(after > waits, "CONTROL: the passes waited for input");
    assert_eq!(
        listener.sits_in_the_seat(),
        sits,
        "nobody sat in the seat over {PUTS} messages"
    );
}

/// Wait until the one reader of `listener` waits for input holding its seat and nothing else that
/// another thread could want: neither the session's lock nor a face's send place. Both are tried
/// well inside one wait: between two readings that find the reader in the same wait, the first a
/// while before.
#[cfg(all(wz_leaders, any(wz_owners, not(feature = "read-team"))))]
fn until_its_seat_is_all_it_holds(listener: &Engine, what: &str) {
    until_reporting(what, &[("listener", listener)], || {
        let begun = || listener.takes.quiet_waits_begun.load(Ordering::SeqCst);
        let wait = begun();
        if !in_quiet_wait(listener) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
        listener.seat_is_taken_with_the_lock_free()
            && listener.send_places_are_free()
            && in_quiet_wait(listener)
            && begun() == wait
    });
}

/// What a turn of a session's one reader holds goes on no further than the records its link had
/// brought: past the last of a burst put in one batch the reader waits holding neither the
/// session's lock nor a send place. CONTROL: each burst heard whole. Turned red by a turn that
/// holds either past its last record.
#[cfg(all(wz_leaders, any(wz_owners, not(feature = "read-team"))))]
#[test]
fn the_one_reader_holds_no_lock_past_the_records_it_was_brought() {
    const BURST: usize = 8;
    let (listener, endpoint) = listening(long_waits);
    let heard = hearing_each(&listener, |_| {});
    let peer = client(&endpoint, 0xc1);
    until_known(&peer);
    for burst in 1..=4 {
        peer.batch_all(BatchStep::Start);
        for _ in 0..BURST {
            put(&peer);
        }
        peer.batch_all(BatchStep::Stop);
        until("the burst heard", || {
            heard.load(Ordering::SeqCst) == burst * BURST
        });
        until_its_seat_is_all_it_holds(&listener, "nothing held past the burst");
    }
}

/// Before each receive of its link a session's one reader holds neither the session's lock nor a
/// send place, its seat kept: the session is another thread's to send through while the reader
/// waits for the next message. CONTROL: each message heard. Turned red by a wait or a receive made
/// with either held.
#[cfg(all(wz_leaders, any(wz_owners, not(feature = "read-team"))))]
#[test]
fn the_one_reader_holds_no_lock_before_the_next_receive() {
    const PUTS: usize = 16;
    let (listener, endpoint) = listening(long_waits);
    let heard = hearing_each(&listener, |_| {});
    let peer = client(&endpoint, 0xc1);
    until_known(&peer);
    for next in 1..=PUTS {
        put_one_by_one(&peer, &heard, next);
        until_its_seat_is_all_it_holds(&listener, "nothing held before the next receive");
    }
}

/// Where reads lead and follow each other, a program's read made while the read task sits in the
/// reader's seat is admitted under the session's `concurrent-reads` policy: it follows the task
/// and leads a pass once the task stood up, and is not refused. CONTROL: the read task waits in a
/// quiet read, so it sits in the seat; the read answers the session open. Turned red by a gate
/// that refuses a read beside the task whatever the policy (`seat_refusals` moved), or one that
/// holds the read past the task's passes.
#[cfg(all(wz_leaders, not(wz_owners)))]
#[test]
fn a_program_read_beside_the_read_task_follows_it_under_the_concurrent_reads_policy() {
    const BOUND_MS: u32 = 200;
    let (listener, endpoint) = listening_under(reading_concurrently(), |config| {
        config.idle_wait_ms = BOUND_MS;
        config.lease_ms = 60_000;
    });
    let peer = client(&endpoint, 0xc3);
    until("the client's face", || listener.faces_up() == 1);
    until("CONTROL: the read task waiting", || {
        in_quiet_wait(&listener)
    });
    let refused = listener.takes.seat_refusals.load(Ordering::SeqCst);
    let started = Instant::now();
    let read = SessionDrive::read(&*listener, false);
    let took = started.elapsed();
    assert!(
        read.is_ok(),
        "CONTROL: the program's read answers the session open"
    );
    assert_eq!(
        listener.takes.seat_refusals.load(Ordering::SeqCst),
        refused,
        "the program's read was admitted beside the task, not refused"
    );
    assert!(
        took < STALL,
        "the program's read led a pass once the task stood up ({took:?})"
    );
    drop(peer);
}

/// Sets `stop` as it drops, so the threads a test spawns end even where the test fails first.
struct StopOnDrop<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Two program threads read a listening session of two client links, each in a loop, with no read
/// task: every put each client sends is handed out once, in the order it was sent, one reader
/// at most is ever inside a pass, and every read returns within the session's wait bound, the
/// one that found the seat taken as well. Where reads do not lead and follow each other, or the
/// session's `concurrent-reads` policy is off, a read is refused the seat; where they lead and
/// follow each other under the policy it follows, and no face is stepped by two reads at once.
/// CONTROL: both threads read, and, with one reader, a read found the seat taken. Turned red by a
/// read that reads beside another (a face handed between readers, or two readers' records counted
/// twice), or one that waits for the seat past its bound.
#[test]
fn two_program_threads_read_a_two_link_session_one_reader_at_a_time() {
    two_program_threads_read(open_with, false);
    #[cfg(wz_leaders)]
    two_program_threads_read(
        |config| open_with_under(config, reading_concurrently()),
        true,
    );
}

/// [`two_program_threads_read_a_two_link_session_one_reader_at_a_time`] of a session `open`
/// opens, whose reads lead and follow each other where `concurrent`.
fn two_program_threads_read(
    open: impl FnOnce(crate::tests::Stated) -> EngineHold<Engine>,
    concurrent: bool,
) {
    const PUTS: u16 = 40;
    const BOUND_MS: u32 = 200;
    let listener = open(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa2),
                max_faces: 2,
                idle_wait_ms: BOUND_MS,
                lease_ms: 60_000,
                ..config
            })
            .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
    );
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let heard = Arc::new(std::sync::Mutex::new(Vec::<(u8, u16)>::new()));
    let into = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/quiet/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    if let [from, high, low] = *sample.payload {
                        into.lock()
                            .unwrap()
                            .push((from, u16::from_be_bytes([high, low])));
                    }
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let count = || heard.lock().unwrap().len();
    let found_taken = || listener.takes.seat_refusals.load(Ordering::SeqCst);
    let refused = found_taken();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let reads = std::thread::scope(|scope| {
        let readers: Vec<_> = (0..2)
            .map(|_| {
                scope.spawn(|| {
                    let (mut reads, mut longest) = (0usize, Duration::ZERO);
                    while !stop.load(Ordering::SeqCst) {
                        let started = Instant::now();
                        SessionDrive::read(&*listener, false).expect("the session stays open");
                        longest = longest.max(started.elapsed());
                        reads += 1;
                    }
                    (reads, longest)
                })
            })
            .collect();
        let stopping = StopOnDrop(&stop);
        let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
        for peer in &peers {
            until_known(peer);
        }
        for n in 0..PUTS {
            for (from, peer) in (0u8..).zip(&peers) {
                let before = count();
                let [high, low] = n.to_be_bytes();
                peer.publish_on_wire_all(QUIET, &WireKey::literal(), &[from, high, low], &remote())
                    .expect("a put the link carries");
                until("the put heard", || count() > before);
            }
        }
        drop(stopping);
        let reads: Vec<_> = readers
            .into_iter()
            .map(|reader| reader.join().expect("a reading thread"))
            .collect();
        drop(peers);
        reads
    });
    SessionDrive::close(&*listener);
    for (reader, (made, longest)) in reads.iter().enumerate() {
        assert!(*made > 0, "CONTROL: thread {reader} read");
        assert!(
            *longest < Duration::from_millis(u64::from(BOUND_MS) * 10),
            "thread {reader}'s read outlived the bound of {BOUND_MS} ms ({longest:?})"
        );
    }
    if !concurrent {
        assert!(
            found_taken() > refused,
            "CONTROL: a read found the seat taken"
        );
    }
    #[cfg(wz_leaders)]
    assert_eq!(
        listener.takes.rows_stepped_twice.load(Ordering::SeqCst),
        0,
        "no face stepped by two reads at once"
    );
    assert_eq!(
        listener.takes.readers_most.load(Ordering::SeqCst),
        1,
        "never two readers inside a pass"
    );
    let heard = heard.lock().unwrap();
    for from in 0u8..2 {
        let sent: Vec<u16> = heard
            .iter()
            .filter(|(by, _)| *by == from)
            .map(|(_, n)| *n)
            .collect();
        assert_eq!(
            sent,
            (0..PUTS).collect::<Vec<_>>(),
            "client {from}'s puts, each handed out once, in order"
        );
    }
}

/// Where reads lead and follow each other, two faces are processed in parallel by two reads, as
/// upstream's receive tasks of two links run apart: a read that leads a pass owing two faces a turn
/// while another read waits for the seat claims one and leaves the other to that read
/// (`Session::leaves_to_follower`), which leads the next pass as the first stands up and steps the
/// second face while the first face's callback runs. Two program threads read in a loop, with no
/// read task, under the session's `concurrent-reads` policy. The pass that reads the first put
/// is held in the seat (`Takes::holds_input_passes`) until the other read waits for the seat, and
/// is made to owe both faces (`Takes::owes_every_face`), so it is the one that owes both. The two
/// callbacks meet ([`Meet`]): the first returns only once the second has entered beside it, so
/// the two puts are both heard only where the two callbacks overlap. The verdict is that order,
/// with no count of the reads' work and no time: the guard against a hang ([`STALL`]) is no
/// deadline the order is judged by. CONTROL: both puts heard. Turned red by a pass that claims
/// every face it owes while a read waits for the seat (`Session::follows`), whose second face then
/// waits behind the first callback, by a read that steps the faces it claimed while it sits in the
/// seat (`Session::lead`), or by a face stepped by two reads at once.
#[cfg(wz_leaders)]
#[test]
fn two_faces_are_processed_in_parallel() {
    // No wait of a read ends at its bound, nor does a KeepAlive leave either side or fall due, while
    // the test runs: what ends a wait is a put.
    const BOUND_MS: u32 = 600_000;
    const LEASE_MS: u64 = 600_000;
    let listener = open_with_under(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa3),
                max_faces: 2,
                idle_wait_ms: BOUND_MS,
                lease_ms: LEASE_MS,
                ..config
            })
            .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
        reading_concurrently(),
    );
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let meet = Arc::new(Meet::default());
    let heard = Arc::new(AtomicUsize::new(0));
    let (meeting, count) = (meet.clone(), heard.clone());
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    // The first callback returns once the second has entered beside it; a test
                    // that failed first lets it go.
                    meeting.both_inside();
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let stop = std::sync::atomic::AtomicBool::new(false);
    let ended = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                while !stop.load(Ordering::SeqCst) {
                    SessionDrive::read(&*listener, false).expect("the session stays open");
                }
                ended.fetch_add(1, Ordering::SeqCst);
            });
        }
        // Whatever ends the test, the reads, which wait for input past the test, are woken until
        // both are out of their loops, once the peers closed.
        let _ending = EndReads {
            stop: &stop,
            meet: &meet,
            ended: &ended,
            reads: 2,
            session: &listener,
        };
        let peers = [0xc1, 0xc2].map(|id| {
            Stepped::new(open_with(
                client_config()
                    .with(|config| CoopConfig {
                        zid: config_zid(id),
                        lease_ms: LEASE_MS,
                        ..config
                    })
                    .dial(vec![endpoint.clone()]),
            ))
        });
        // A test that failed lets the first callback go before the peers close.
        let _releasing = LetsGo(&meet);
        for peer in &peers {
            let _kept = known_kept_on(peer, QUIET);
        }
        until("both faces found quiet", || listener.quiet_faces() == 2);
        let sides = [
            ("listener", &*listener),
            ("first peer", &*peers[0]),
            ("second peer", &*peers[1]),
        ];
        // The pass that reads the first put is held in the seat until the other read waits for
        // the seat, and owes both faces a turn.
        let passes = || listener.takes.passes_ended.load(Ordering::SeqCst);
        listener.takes.owes_every_face.store(true, Ordering::SeqCst);
        listener
            .takes
            .holds_input_passes
            .store(true, Ordering::SeqCst);
        // A face found quiet may have input on its way still. A read that claimed one for it before
        // the hold stood would read the put with it, its callback begun outside the seat: the put is
        // made once a pass begun behind the hold ended, the one under way at the hold being the
        // first, or is held, and the other read, which claims nothing then, waits for the seat.
        let from = passes();
        until_reporting("a pass begun behind the hold", &sides, || {
            listener.wake_reads();
            passes() >= from + 2 || listener.takes.input_pass_held.load(Ordering::SeqCst)
        });
        until_reporting("no read stepping a face", &sides, || {
            listener.reads_waiting_for_the_seat() == 1
        });
        put(&peers[0]);
        until_reporting("the first put's pass held in the seat", &sides, || {
            listener.takes.input_pass_held.load(Ordering::SeqCst)
        });
        until_reporting("the other read waits for the seat", &sides, || {
            listener.reads_waiting_for_the_seat() == 1
        });
        listener
            .takes
            .holds_input_passes
            .store(false, Ordering::SeqCst);
        until_reporting("the first callback running", &sides, || meet.entered() == 1);
        put(&peers[1]);
        until_reporting("the second callback begun beside the first", &sides, || {
            meet.met()
        });
        until_reporting("both puts heard", &sides, || {
            heard.load(Ordering::SeqCst) == 2
        });
        // The peers close while the listener's reads still read their Closes, which their own
        // closes wait for.
        drop(peers);
    });
    SessionDrive::close(&*listener);
    assert_eq!(heard.load(Ordering::SeqCst), 2, "CONTROL: both puts heard");
    assert!(meet.met(), "the two faces' callbacks ran at once");
    assert!(
        listener
            .takes
            .faces_left_to_followers
            .load(Ordering::SeqCst)
            > 0,
        "a pass left a face it owed a turn to the read that waited for the seat"
    );
    assert_eq!(
        listener.takes.rows_stepped_twice.load(Ordering::SeqCst),
        0,
        "no face stepped by two reads at once"
    );
}

/// A read with none waiting for the reader's seat claims every face its pass owes a turn
/// (`Session::follows`): it waits on none it could step. One program thread reads in a loop under
/// the session's `concurrent-reads` policy, its passes made to owe both faces
/// (`Takes::owes_every_face`). CONTROL: both peers' puts heard. Turned red by a pass that leaves a
/// face to a read when none waits for the seat.
#[cfg(wz_leaders)]
#[test]
fn a_read_with_none_waiting_for_the_seat_claims_every_face_owed() {
    const BOUND_MS: u32 = 200;
    let listener = open_with_under(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa4),
                max_faces: 2,
                idle_wait_ms: BOUND_MS,
                ..config
            })
            .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
        reading_concurrently(),
    );
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the listener declares the subscriber");
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !stop.load(Ordering::SeqCst) {
                SessionDrive::read(&*listener, false).expect("the session stays open");
            }
        });
        let stopping = StopOnDrop(&stop);
        let peers = [0xc3, 0xc4].map(|id| {
            Stepped::new(open_with(
                client_config()
                    .with(|config| CoopConfig {
                        zid: config_zid(id),
                        ..config
                    })
                    .dial(vec![endpoint.clone()]),
            ))
        });
        for peer in &peers {
            let _kept = known_kept_on(peer, QUIET);
        }
        listener.takes.owes_every_face.store(true, Ordering::SeqCst);
        put(&peers[0]);
        put(&peers[1]);
        let sides = [
            ("listener", &*listener),
            ("first peer", &*peers[0]),
            ("second peer", &*peers[1]),
        ];
        until_reporting("both puts heard", &sides, || {
            heard.load(Ordering::SeqCst) == 2
        });
        // The peers close while the listener's read still reads their Closes.
        drop(peers);
        drop(stopping);
    });
    SessionDrive::close(&*listener);
    assert_eq!(heard.load(Ordering::SeqCst), 2, "CONTROL: both puts heard");
    assert_eq!(listener.reads_waiting_for_the_seat(), 0);
    assert_eq!(
        listener
            .takes
            .faces_left_to_followers
            .load(Ordering::SeqCst),
        0,
        "no face left to a read while none waited for the seat"
    );
}

/// Two callbacks that meet: each waits in [`Meet::both_inside`] until the other has entered, so
/// the two return only where they ran at once, the happens-before a test of two threads asserts in
/// place of a count of their work or a time. A `std::sync::Barrier` of two has no way out for a
/// callback whose partner never comes; a test lets a waiting callback go as it ends ([`LetsGo`]),
/// so one that failed closes its sessions rather than waiting on the callback for good.
#[cfg(wz_leaders)]
#[derive(Default)]
struct Meet {
    met: std::sync::Mutex<Met>,
    moved: std::sync::Condvar,
}

/// What a [`Meet`] holds: the callbacks that entered, and whether the test let them go.
#[cfg(wz_leaders)]
#[derive(Default)]
struct Met {
    entered: usize,
    let_go: bool,
}

#[cfg(wz_leaders)]
impl Meet {
    /// Enter, and wait until a second callback has entered or the test let the callbacks go.
    fn both_inside(&self) {
        let mut met = self.met.lock().expect("no callback panics while it meets");
        met.entered += 1;
        self.moved.notify_all();
        let _met = self
            .moved
            .wait_while(met, |met| met.entered < 2 && !met.let_go)
            .expect("no callback panics while it meets");
    }

    /// The callbacks that entered.
    fn entered(&self) -> usize {
        self.met
            .lock()
            .expect("no callback panics while it meets")
            .entered
    }

    /// Whether two callbacks entered, each then inside while the other was.
    fn met(&self) -> bool {
        self.entered() >= 2
    }

    /// Let every callback that waits for a second go, and any that enters from here on.
    fn let_go(&self) {
        self.met
            .lock()
            .expect("no callback panics while it meets")
            .let_go = true;
        self.moved.notify_all();
    }
}

/// Lets the callbacks of a [`Meet`] go as it drops, an unwind among the ways.
#[cfg(wz_leaders)]
struct LetsGo<'a>(&'a Meet);

#[cfg(wz_leaders)]
impl Drop for LetsGo<'_> {
    fn drop(&mut self) {
        self.0.let_go();
    }
}

/// Ends a test's reads that wait for input past the test: the callback that waits for a second
/// one let go, the reads' loops told to stop, and the session's reads woken until every read is
/// out of its loop.
#[cfg(wz_leaders)]
struct EndReads<'a> {
    stop: &'a std::sync::atomic::AtomicBool,
    meet: &'a Meet,
    ended: &'a AtomicUsize,
    reads: usize,
    session: &'a Engine,
}

#[cfg(wz_leaders)]
impl Drop for EndReads<'_> {
    fn drop(&mut self) {
        self.meet.let_go();
        self.stop.store(true, Ordering::SeqCst);
        self.session
            .takes
            .holds_input_passes
            .store(false, Ordering::SeqCst);
        while self.ended.load(Ordering::SeqCst) < self.reads {
            self.session.wake_reads();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// A pool of owners of the test's own, as wide as `width`: the process's is shared by every test,
/// so a test that counts an owner's work alone, or the owners themselves, gives its sessions one
/// of these.
#[cfg(wz_owners)]
fn pool_of(width: usize) -> &'static crate::engine::owners::OwnerPool {
    let pool = std::boxed::Box::leak(std::boxed::Box::new(crate::engine::owners::OwnerPool::new()));
    pool.name(core::num::NonZeroUsize::new(width))
        .expect("the build holds that many owners");
    pool
}

/// `session` gives its faces to `pool` from here on, its read task started again.
#[cfg(wz_owners)]
fn in_pool(session: &Engine, pool: &'static crate::engine::owners::OwnerPool) {
    SessionDrive::stop_read_task(session).expect("the read task stops");
    session.use_pool(pool);
    start_read_task(session);
}

/// The threads that own faces are one pool of the process, whatever the sessions: sessions that
/// each take the faces of several clients run their callbacks on their seats and the pool's
/// owners alone, the pool making an owner as a face comes and none past its width. So N sessions
/// run on N seats and at most the pool's width of owners, where a team for each session made
/// each its own owners, as many as its CPUs. CONTROL: every client's put heard, on more faces than
/// the pool is wide, the owners holding them. Turned red by owners made for each session or for
/// each face past the width (`OwnerPool::choose`), or a read task that makes threads of its own
/// beside its seat (`Session::start_reader`).
#[cfg(wz_owners)]
#[test]
fn the_threads_of_many_sessions_are_their_seats_and_the_pools_width() {
    const LISTENERS: u8 = 3;
    const CLIENTS: u8 = 3;
    const WIDTH: usize = 2;
    let pool = pool_of(WIDTH);
    let threads = Arc::new(std::sync::Mutex::new(
        std::collections::BTreeSet::<usize>::new(),
    ));
    let mut listeners = Vec::new();
    let mut clients = Vec::new();
    for n in 0..LISTENERS {
        let (listener, endpoint) = listening_to_own(|config| {
            config.zid = config_zid(0xa1 + n);
            config.lease_ms = 60_000;
        });
        in_pool(&listener, pool);
        let heard = Arc::new(AtomicUsize::new(0));
        let (count, into) = (heard.clone(), threads.clone());
        listener
            .declare_entity_on_wire(
                QUIET,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                        into.lock().unwrap().insert(wz_platform::os::current_word());
                        count.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the listener declares the subscriber");
        for k in 0..CLIENTS {
            let peer = client_to_own(&endpoint, 0xc0 + n * CLIENTS + k);
            in_pool(&peer, pool);
            until_known(&peer);
            clients.push((peer, heard.clone()));
        }
        listeners.push(listener);
    }
    let held = || {
        listeners
            .iter()
            .map(|listener| listener.owners_holding())
            .sum::<usize>()
    };
    let stalled = Instant::now() + STALL;
    loop {
        for (peer, heard) in &clients {
            let before = heard.load(Ordering::SeqCst);
            put(peer);
            until("the put heard", || heard.load(Ordering::SeqCst) > before);
        }
        assert!(
            pool.owners_now() <= WIDTH,
            "{} owners in a pool {WIDTH} wide",
            pool.owners_now()
        );
        if held() >= WIDTH && listeners.iter().all(|listener| owning(listener)) {
            break;
        }
        assert!(
            Instant::now() < stalled,
            "STALL: the listeners' faces owned"
        );
    }
    let faces: usize = listeners.iter().map(|listener| listener.faces_up()).sum();
    assert!(
        faces > WIDTH,
        "CONTROL: {faces} faces, more than the pool's width"
    );
    let sessions = listeners.len() + clients.len();
    let seats: usize = listeners
        .iter()
        .map(|listener| listener.read_task_threads())
        .chain(clients.iter().map(|(peer, _)| peer.read_task_threads()))
        .sum();
    assert_eq!(
        seats, sessions,
        "each session's read task is its seat alone"
    );
    assert!(
        seats + pool.owners_now() <= sessions + WIDTH,
        "{seats} seats and {} owners for {sessions} sessions",
        pool.owners_now()
    );
    let ran = threads.lock().unwrap().len();
    assert!(
        ran <= listeners.len() + WIDTH,
        "the callbacks ran on {ran} threads, past the seats and the pool's width"
    );
    drop(clients);
}

/// `session`'s faces go to a pool of its own two owners wide (`owners`): two faces are then
/// stepped at once however few CPUs the host lets the process run on, as the team of two that
/// leads and follows steps them elsewhere.
#[cfg(wz_owners)]
fn two_owners(session: &Engine) {
    in_pool(session, pool_of(2));
}

/// What a run of puts from two peers came to on a listener read by `readers` program threads while
/// a subscriber of its was declared and undeclared over and over
/// ([`puts_heard_while_a_subscriber_churns`]).
#[cfg(wz_pushes_apart)]
struct Churned {
    /// The steady subscriber's samples: the peer and the number of each put.
    heard: Vec<(u8, u16)>,
    /// The calls of a churned subscriber begun after its undeclaration returned.
    late: usize,
    /// The calls the churned subscribers were handed.
    churned_calls: usize,
    /// The churned subscribers declared.
    declared: usize,
    /// The Pushes the listener handed, and of them those it handed with nothing of the session held.
    pushes: usize,
    apart: usize,
}

/// Every put of two peers is heard once, in each peer's order, by a listener's steady subscriber,
/// read by `readers` program threads at once under the session's `concurrent-reads` policy, while
/// another subscriber on the same key is declared and undeclared over and over from a thread of
/// the test's: what the run came to.
#[cfg(wz_pushes_apart)]
fn puts_heard_while_a_subscriber_churns(readers: usize) -> Churned {
    use std::sync::atomic::AtomicBool;
    use std::sync::Mutex;
    use wz_session_core::driver_loop::RecordKind;

    const PUTS: u16 = 400;
    let listener = open_with_under(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa4),
                max_faces: 2,
                lease_ms: 60_000,
                ..config
            })
            .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
        reading_concurrently(),
    );
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let heard = Arc::new(Mutex::new(Vec::<(u8, u16)>::new()));
    let into = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/quiet/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    if let [from, high, low] = *sample.payload {
                        into.lock()
                            .unwrap()
                            .push((from, u16::from_be_bytes([high, low])));
                    }
                }),
            ),
        )
        .expect("the listener declares the steady subscriber");
    let (late, churned_calls) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let mut declared = 0;
    let stop = AtomicBool::new(false);
    let churning = AtomicBool::new(true);
    let hands = || listener.takes.record_hands[RecordKind::Push as usize].load(Ordering::SeqCst);
    let aparts = || {
        listener.takes.repeats.load(Ordering::SeqCst)
            - listener.takes.keys_named.load(Ordering::SeqCst)
    };
    let (mut pushes, mut apart) = (0, 0);
    std::thread::scope(|scope| {
        for _ in 0..readers {
            scope.spawn(|| {
                while !stop.load(Ordering::SeqCst) {
                    SessionDrive::read(&*listener, false).expect("the session stays open");
                }
            });
        }
        let stopping = StopOnDrop(&stop);
        let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
        for peer in &peers {
            until_known(peer);
        }
        let (hands_before, apart_before) = (hands(), aparts());
        let churn = scope.spawn(|| {
            let mut declared = 0;
            while churning.load(Ordering::SeqCst) {
                let gone = Arc::new(AtomicBool::new(false));
                let (seen, calls, late) = (gone.clone(), churned_calls.clone(), late.clone());
                let row = listener
                    .declare_entity_on_wire(
                        QUIET,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(move |_: &SampleRef<'_>| {
                                calls.fetch_add(1, Ordering::SeqCst);
                                if seen.load(Ordering::SeqCst) {
                                    late.fetch_add(1, Ordering::SeqCst);
                                }
                            }),
                        ),
                    )
                    .expect("the listener declares a churned subscriber")
                    .id;
                declared += 1;
                std::thread::sleep(Duration::from_micros(200));
                let _ = listener.undeclare_entity(row);
                gone.store(true, Ordering::SeqCst);
            }
            declared
        });
        let opts = remote().with_congestion_control(CongestionControl::Block);
        std::thread::scope(|puts| {
            for (from, peer) in (0u8..).zip(&peers) {
                let opts = &opts;
                puts.spawn(move || {
                    for n in 0..PUTS {
                        let [high, low] = n.to_be_bytes();
                        peer.publish_on_wire_all(
                            QUIET,
                            &WireKey::literal(),
                            &[from, high, low],
                            opts,
                        )
                        .expect("a put the link carries");
                    }
                });
            }
        });
        let expected = usize::from(PUTS) * peers.len();
        until_reporting("every put heard", &[("listener", &*listener)], || {
            heard.lock().unwrap().len() >= expected
        });
        churning.store(false, Ordering::SeqCst);
        declared = churn.join().expect("the churn ran");
        (pushes, apart) = (hands() - hands_before, aparts() - apart_before);
        drop(stopping);
        drop(peers);
    });
    SessionDrive::close(&*listener);
    let heard = std::mem::take(&mut *heard.lock().unwrap());
    Churned {
        heard,
        late: late.load(Ordering::SeqCst),
        churned_calls: churned_calls.load(Ordering::SeqCst),
        declared,
        pushes,
        apart,
    }
}

/// Two program threads read a listener's two client links at once while a subscriber on the key
/// the clients put on is declared and undeclared over and over, each Push handed with nothing of
/// the session held (`Session::name_repeat`) over the rows its tables tell
/// (`published`): every put is heard once and in each peer's order by the steady subscriber, and
/// no churned subscriber's call begins after its undeclaration returned. The session's lock is not
/// handed from Push to Push: a link's Pushes after the first that keeps what they are read by are
/// handed apart. The CONTROL is the same run read by one thread, and that the churned subscribers
/// were declared and handed samples. Turned red by a list that names a row after its withdrawal
/// returned, by a withdrawal that does not wait for a reading (`PublishedRows::change`), by a key
/// copy kept past a record that is no Push, or by a Push handed under the session's lock each time.
#[cfg(wz_pushes_apart)]
#[test]
fn puts_from_two_links_are_each_heard_once_apart_from_the_lock_while_subscribers_churn() {
    for readers in [1, 2] {
        let run = puts_heard_while_a_subscriber_churns(readers);
        println!(
            "{readers} reader(s): {} of {} Pushes handed under the session's lock",
            run.pushes - run.apart,
            run.pushes
        );
        assert!(
            run.declared > 0 && run.churned_calls > 0,
            "CONTROL ({readers} reader(s)): the churned subscribers were declared and handed samples"
        );
        assert_eq!(
            run.heard.len(),
            800,
            "{readers} reader(s): each put heard once"
        );
        for from in 0u8..2 {
            let sent: Vec<u16> = run
                .heard
                .iter()
                .filter(|(by, _)| *by == from)
                .map(|(_, n)| *n)
                .collect();
            assert_eq!(
                sent,
                (0..400).collect::<Vec<u16>>(),
                "{readers} reader(s): peer {from}'s puts, each heard once, in order"
            );
        }
        assert_eq!(
            run.late, 0,
            "{readers} reader(s): a churned subscriber was handed a sample after its undeclaration"
        );
        assert!(
            run.pushes >= 800,
            "CONTROL ({readers} reader(s)): the Pushes were counted: {}",
            run.pushes
        );
        assert!(
            (run.pushes - run.apart) * 8 <= run.pushes,
            "{readers} reader(s): {} of {} Pushes were handed under the session's lock",
            run.pushes - run.apart,
            run.pushes
        );
    }
}

/// A peer that comes once another went, in the face it leaves free, has its Pushes read by its own
/// declarations: the id the first declared for one key names another of its own, and a Push whose
/// bytes the first's began with is on that one. The listener takes one face, so the next peer
/// dials once the listener let go of the first's face: a link taken while the table is full is
/// closed unread, and its dial ends in its handshake. The CONTROL is that the first's Pushes were
/// known by their bytes. Turned red by a link's read that keeps what the link before it was handed
/// (`PushRepeats::forget` at the link's events).
#[cfg(wz_push_runs)]
#[test]
fn a_new_links_pushes_are_read_by_its_own_declarations() {
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 1;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let into = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/quiet/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.keyexpr.to_owned());
                }),
            ),
        )
        .expect("the listener declares the subscriber");
    let mut ids = Vec::new();
    for (peers, key) in (1usize..).zip(["demo/quiet/a", "demo/quiet/b"]) {
        let peer = client(&endpoint, 0xc0 + peers as u8);
        until_known_on(&peer, key);
        let hold = wz_capi_port::SessionApi::acquire_keyexpr(&*peer, key)
            .expect("a session with ids left declares");
        ids.push(crate::tests::held_mapping(&hold));
        let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
        for _ in 0..4 {
            peer.publish_on_wire_all(key, &wire, b"q", &remote())
                .expect("a put the link carries");
        }
        until("the peer's puts", || {
            heard.lock().unwrap().len() >= peers * 4
        });
        drop(peer);
        until("the listener to let go of the peer's face", || {
            !listener.faces_full_now()
        });
    }
    assert_eq!(ids[0], ids[1], "CONTROL: both name their keys by one id");
    assert!(
        listener.takes.repeats.load(Ordering::SeqCst) >= 3,
        "CONTROL: the first's were known by their bytes"
    );
    let heard = heard.lock().unwrap();
    assert_eq!(heard[..4], ["demo/quiet/a"; 4]);
    assert_eq!(heard[4..], ["demo/quiet/b"; 4]);
}

/// With `read-team` the read task is threads that read the faces at once, so the callbacks of two
/// peers run at once with no read of the program's: the two callbacks meet ([`Meet`]), each
/// returning only once the other has entered, and the two puts are sent back to back. Where the team's threads own the faces
/// (`owners`) the two faces go to two owners; elsewhere two threads lead and follow each other.
/// CONTROL: both puts heard. Turned red by a team of one thread, a share that gives both faces to
/// one owner (`OwnerPool::choose`), or a pass that claims both faces while the other thread
/// waits for the seat: one thread then steps the two faces in turn, and the first callback waits
/// for good, the hang the guard ([`STALL`]) names. The verdict is that order, with no count of the
/// team's work and no time.
#[cfg(all(wz_leaders, feature = "read-team"))]
#[test]
fn a_read_teams_threads_run_two_peers_callbacks_at_once() {
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 2;
        config.lease_ms = 60_000;
    });
    #[cfg(wz_owners)]
    two_owners(&listener);
    let meet = Arc::new(Meet::default());
    let heard = Arc::new(AtomicUsize::new(0));
    let (meeting, count) = (meet.clone(), heard.clone());
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    meeting.both_inside();
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    // A test that failed lets a callback that waits for the other go before the peers close.
    let _releasing = LetsGo(&meet);
    for peer in &peers {
        until_known(peer);
    }
    put(&peers[0]);
    put(&peers[1]);
    until("both puts heard", || heard.load(Ordering::SeqCst) == 2);
    drop(peers);
    assert_eq!(heard.load(Ordering::SeqCst), 2, "CONTROL: both puts heard");
    assert!(meet.met(), "the two peers' callbacks ran at once");
    assert_eq!(
        listener.takes.rows_stepped_twice.load(Ordering::SeqCst),
        0,
        "no face stepped by two reads at once"
    );
}

/// Declare a queryable on `peer` that keeps its query and answers it from a thread of its own with
/// `count` replies of `len` bytes, each beginning with its number and of a key of its own, then lets
/// it go.
#[cfg(all(wz_leaders, feature = "read-team"))]
fn answers_beside(peer: &Stepped, count: u32, len: usize) {
    answers_in_turn(peer, count, len, |_, _| ());
}

/// [`answers_beside`], each reply made once `turn` returned for its number, which is called with
/// `count` as well once the last was made.
#[cfg(all(wz_leaders, feature = "read-team"))]
fn answers_in_turn(
    peer: &Stepped,
    count: u32,
    len: usize,
    turn: impl Fn(&Engine, u32) + Send + Sync + 'static,
) {
    let turn = Arc::new(turn);
    let session = EngineHold::downgrade(&peer.0);
    peer.declare_entity_on_wire(
        FLOODED,
        WireKey::literal(),
        None,
        wz_capi_port::ListenerAsk::queryable(
            Locality::Any,
            false,
            false,
            wz_capi_port::QueryableSink::shared(
                move |_query: &wz_session_core::query_sink::QueryRef<'_>,
                      row: wz_capi_port::QueryRow,
                      _queryable: wz_capi_port::QblId| {
                    let engine = session.upgrade().expect("the session keeping its query");
                    let kept = wz_capi_port::SessionApi::keep_query(&*engine, row)
                        .expect("room to keep the query")
                        .expect("the query is asked by a peer");
                    let answering = session;
                    let turn = turn.clone();
                    std::thread::spawn(move || {
                        let mut payload = vec![0; len];
                        for n in 0..count {
                            let key = format!("demo/flooded/{len}/{n}");
                            payload[..4].copy_from_slice(&n.to_le_bytes());
                            // A session closed meanwhile is asked no more.
                            let Some(engine) = answering.upgrade() else {
                                return;
                            };
                            turn(&engine, n);
                            // Refused once the peer that asked has closed.
                            let _ = engine.reply_query(
                                kept,
                                &key,
                                &(&AnswerParts::keyed(&key, &payload)).into(),
                                wz_session_core::query_sink::ReplyFrom::default(),
                            );
                        }
                        if let Some(engine) = answering.upgrade() {
                            turn(&engine, count);
                            engine.release_query(kept);
                        }
                    });
                },
            ),
        ),
    )
    .expect("the engine has queryables in this build");
}

/// The keys the peers of [`answers_beside`] answer.
#[cfg(all(wz_leaders, feature = "read-team"))]
const FLOODED: &str = "demo/flooded/**";

/// What a get two peers flooded was handed ([`flooded`]).
#[cfg(all(wz_leaders, feature = "read-team"))]
#[derive(Default)]
struct Handed {
    /// The number of each peer's reply, in the order they were handed.
    numbers: [Vec<u32>; 2],
    /// What the get was told that was no reply.
    errors: Vec<Vec<u8>>,
    /// Whether two calls of it ran at once.
    overlapped: bool,
    /// Whether it ended.
    ended: bool,
}

/// Tells what it is of that the get's callback was let go of.
#[cfg(all(wz_leaders, feature = "read-team"))]
struct EndsHanded(Arc<std::sync::Mutex<Handed>>);

#[cfg(all(wz_leaders, feature = "read-team"))]
impl Drop for EndsHanded {
    fn drop(&mut self) {
        self.0.lock().unwrap().ended = true;
    }
}

/// Two peers of `listener` at `endpoint` that answer a get at once ([`answers_beside`]), each with
/// `count` replies, the first's of `len` bytes and the second's a byte longer.
#[cfg(all(wz_leaders, feature = "read-team"))]
fn flooding(listener: &Stepped, endpoint: &str, (count, len): (u32, usize)) -> [Stepped; 2] {
    let peers = [0xc1, 0xc2].map(|id| {
        Stepped::new(open_with(
            client_config()
                .with(|config| CoopConfig {
                    zid: config_zid(id),
                    ..config
                })
                .dial(vec![endpoint.to_owned()]),
        ))
    });
    for (at, peer) in (0u8..).zip(&peers) {
        answers_beside(peer, count, len.saturating_add(usize::from(at)));
    }
    until("both peers' queryables heard", || {
        listener.peers_answering(FLOODED) == 2
    });
    peers
}

/// Ask `listener` a get in `mode` of the peers of [`flooding`], whose replies are of `len` bytes at
/// the least, under `token` and ended at `timeout_ms`, each of its calls running `each` with its
/// number: what the get was handed.
#[cfg(all(wz_leaders, feature = "read-team"))]
fn ask_flooding(
    listener: &Stepped,
    len: usize,
    mode: wz_session_core::query_mode::ConsolidationMode,
    timeout_ms: u32,
    token: Option<wz_capi_port::cancellation::TokenRef>,
    each: impl Fn(&Engine, usize) + Send + Sync + 'static,
) -> Arc<std::sync::Mutex<Handed>> {
    let handed = Arc::new(std::sync::Mutex::new(Handed::default()));
    let mut opts = remote_get().with_consolidation(mode);
    opts.timeout_ms = timeout_ms;
    let session = EngineHold::downgrade(&listener.0);
    let ends = EndsHanded(handed.clone());
    let (calls, inside) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let issued = listener.issue_get(
        &wz_capi_port::GetOrder::plain(
            FLOODED,
            &WireKey::literal(),
            wz_capi_port::GetOf::Query(opts.ask()),
        ),
        token,
        wz_capi_port::ReplyCallback::shared(
            move |reply: &wz_session_core::reply_sink::ReplyRef<'_>| {
                let overlaps = inside.fetch_add(1, Ordering::SeqCst) != 0;
                let payload = reply.payload.to_vec();
                {
                    let mut handed = ends.0.lock().unwrap();
                    handed.overlapped |= overlaps;
                    if reply.kind == wz_session_core::reply_sink::ReplyKind::Put {
                        let number = payload[..4]
                            .try_into()
                            .expect("a reply begins with its number");
                        handed.numbers[payload.len() - len].push(u32::from_le_bytes(number));
                    } else {
                        handed.errors.push(payload);
                    }
                }
                let call = calls.fetch_add(1, Ordering::SeqCst);
                if let Some(engine) = session.upgrade() {
                    each(&engine, call);
                }
                inside.fetch_sub(1, Ordering::SeqCst);
            },
        ),
    );
    assert_eq!(issued, Ok(listener.faces_up()), "every peer is asked");
    handed
}

/// Wait in a get's first call until a link is left behind it (`Session::links_behind`): the other
/// peer's, or both where the call hands a reply that waited.
#[cfg(all(wz_leaders, feature = "read-team"))]
fn until_one_is_left(engine: &Engine) {
    until("a link to be left", || engine.links_behind() > 0);
}

/// A get with no consolidation of two peers that answer at once ([`flooding`], [`ask_flooding`]),
/// each of its calls running `each` with how many samples on [`QUIET`] the peers heard and the
/// call's number, the first once the other peer's link is left behind it: the peers and what the get
/// was handed.
#[cfg(all(wz_leaders, feature = "read-team"))]
fn flooded(
    listener: &Stepped,
    endpoint: &str,
    (count, len): (u32, usize),
    timeout_ms: u32,
    token: Option<wz_capi_port::cancellation::TokenRef>,
    each: impl Fn(&Engine, &AtomicUsize, usize) + Send + Sync + 'static,
) -> ([Stepped; 2], Arc<std::sync::Mutex<Handed>>) {
    let peers = flooding(listener, endpoint, (count, len));
    let heard = Arc::new(AtomicUsize::new(0));
    for peer in &peers {
        let heard = heard.clone();
        peer.declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    heard.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the peer declares the subscriber");
    }
    let handed = ask_flooding(
        listener,
        len,
        wz_session_core::query_mode::ConsolidationMode::None,
        timeout_ms,
        token,
        move |engine, call| {
            if call == 0 {
                until_one_is_left(engine);
            }
            each(engine, &heard, call);
        },
    );
    (peers, handed)
}

/// Every reply of two peers reaches a get whose callback is slower than their links, one call at a
/// time and each peer's in its order: once the replies of the one peer that wait for the other's
/// call fill the session's room, that peer's link is left at its next one, and its stream holds the
/// peer back. Of many short replies the rows are what runs out, of long ones the bytes. CONTROL: a
/// link was left, in the first call. Turned red by a read that asks for no place
/// (`DirectSink::leaves_behind`), or by an end that reads no link on (`Session::hand_what_waited`).
#[cfg(all(wz_leaders, feature = "read-team"))]
#[test]
fn no_reply_of_two_peers_is_lost_to_a_callback_slower_than_their_links() {
    use wz_session_core::caps::MAX_PENDING_REPLIES;
    // As long as a message of the build's own bound on a rejoined one, which a megabyte holds fewer
    // of than the rows.
    const LONG: usize = 3_000;
    const ARENA: usize = 1 << 20;
    const { assert!(ARENA / LONG < MAX_PENDING_REPLIES) };
    let past = |room: usize| u32::try_from(room + room / 2 + 8).expect("a test's count");
    for (count, len) in [(past(MAX_PENDING_REPLIES), 100), (past(ARENA / LONG), LONG)] {
        let (listener, endpoint) = listening_to_own(|config| {
            config.max_faces = 2;
            config.lease_ms = 60_000;
            config.limits = super::entity_tables::lowered(|l| l.select_key_arena_bytes(ARENA));
        });
        #[cfg(wz_owners)]
        two_owners(&listener);
        let (peers, handed) = flooded(
            &listener,
            &endpoint,
            (count, len),
            600_000,
            None,
            |_, _, _| {},
        );
        until("the get to end", || handed.lock().unwrap().ended);
        let handed = handed.lock().unwrap();
        assert_eq!(
            handed.errors,
            Vec::<Vec<u8>>::new(),
            "{len} bytes: nothing lost"
        );
        for (peer, numbers) in handed.numbers.iter().enumerate() {
            assert!(
                numbers.iter().copied().eq(0..count),
                "{len} bytes: peer {peer}'s {count} replies, each once and in order: {numbers:?}"
            );
        }
        assert!(!handed.overlapped, "{len} bytes: one call at a time");
        assert_eq!(listener.links_behind(), 0, "{len} bytes: no link is left");
        drop(peers);
    }
}

/// What three, six and eight peers declare at once is told a declaration watch whole while its calls
/// run, each of them slower than the links: of the links read beside a call, the one whose Declare the
/// watches' room has no place for is left at it, and read on at a call's end, so each peer's
/// queryables come once and in the order declared, none counted lost. Each call returns once a
/// link is left, or once every link but the one whose reader makes the call was read, which a read
/// that leaves none comes to. CONTROL: a link was left. Turned red by a read that asks for no place
/// (`DirectSink::leaves_declare`), and by an end that reads no link on
/// (`Session::read_left_declares`), whose last declarations never come.
#[cfg(all(wz_leaders, feature = "read-team", wz_leaves_declares))]
#[test]
fn no_declaration_of_many_peers_is_lost_to_a_watch_slower_than_their_links() {
    for peers in [3, 6, 8] {
        a_slow_watch_is_told_each_of(peers);
    }
}

/// The body of the test above for `count` peers.
#[cfg(all(wz_leaders, feature = "read-team", wz_leaves_declares))]
fn a_slow_watch_is_told_each_of(count: usize) {
    use wz_capi_port::DeclWatchSink;
    use wz_session_core::decl_watch::{DeclPlane, DeclWatchEvent, DeclWatchKey};
    const EACH: usize = 4;
    let ids: Vec<u8> = (0xc1..).take(count).collect();

    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = count;
        config.lease_ms = 60_000;
    });
    let peers: Vec<Stepped> = ids.iter().map(|&id| client(&endpoint, id)).collect();
    until("every peer's face", || listener.faces_up() == count);
    let told = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (into, session) = (told.clone(), EngineHold::downgrade(&listener.0));
    listener
        .declare_decl_watch(
            DeclPlane::Queryables,
            DeclWatchKey::default(),
            DeclWatchSink::shared(move |event: DeclWatchEvent<'_>| {
                into.lock().unwrap().push(match event {
                    DeclWatchEvent::Declared { keyexpr, .. } => keyexpr.to_owned(),
                    DeclWatchEvent::Lost { count, .. } => format!("lost {count}"),
                    _ => return,
                });
                if let Some(engine) = session.upgrade() {
                    let last = format!("demo/late/*/{}", EACH - 1);
                    until("a link to be left, or every other one read", || {
                        engine.links_behind() > 0 || engine.peers_answering(&last) + 1 >= count
                    });
                }
            }),
        )
        .expect("a watch of a kind this build hears");
    std::thread::scope(|threads| {
        for (id, peer) in ids.iter().zip(&peers) {
            threads.spawn(move || {
                for number in 0..EACH {
                    peer.declare_entity_on_wire(
                        &format!("demo/late/{id}/{number}"),
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::queryable(
                            Locality::Any,
                            false,
                            false,
                            wz_capi_port::QueryableSink::shared(|_, _, _| {}),
                        ),
                    )
                    .expect("the peer declares the queryable");
                }
            });
        }
    });
    until("every declaration told, or counted lost", || {
        let told = told.lock().unwrap();
        told.len() == count * EACH || told.iter().any(|one| one.starts_with("lost"))
    });
    let told = told.lock().unwrap();
    for id in ids {
        let of_peer = format!("demo/late/{id}/");
        assert!(
            told.iter()
                .filter(|key| key.starts_with(&of_peer))
                .cloned()
                .eq((0..EACH).map(|number| format!("{of_peer}{number}"))),
            "peer {id}'s of {count}, each once and in order: {told:?}"
        );
    }
    assert!(
        listener.takes.declares_left.load(Ordering::SeqCst) > 0,
        "CONTROL: a link of {count} was left"
    );
    drop(peers);
}

/// While a declaration watch is told what two peers held, during the call of the newer link's first
/// queryable, the peer of the older link declares one, or takes back the one the watch was told
/// already: the catch-up went past that link, so the watch is told either as it is heard, between
/// the held ones, each once and none lost. CONTROL: the listener read the change before the call
/// returned. Turned red by a watch that hears nothing till it is caught up (`Watch::hears`).
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
#[test]
fn what_an_older_link_changes_behind_a_catch_up_is_told_the_watch() {
    let (roof, held) = ("demo/walk/roof", ["demo/walk/a", "demo/walk/b"]);
    for taken_back in [false, true] {
        let told = told_beside_a_catch_up(roof, held, taken_back);
        let [a, b] = held.map(|key| format!("declared {key}"));
        let declared = format!("declared {roof}");
        let sent = if taken_back {
            vec![declared, a, format!("undeclared {roof}"), b]
        } else {
            vec![a, declared, b]
        };
        assert_eq!(told, sent, "taken back: {taken_back}");
    }
}

/// What a watch of queryables is told of the test above, up to the last held one and what one more
/// declaration after it finds told.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
fn told_beside_a_catch_up(
    roof: &'static str,
    held: [&'static str; 2],
    taken_back: bool,
) -> Vec<String> {
    use wz_capi_port::DeclWatchSink;
    use wz_session_core::decl_watch::{DeclPlane, DeclWatchEvent, DeclWatchKey};
    const LAST: &str = "demo/walk/last";

    let declares = |peer: &Stepped, key: &str| {
        peer.declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Any,
                false,
                false,
                wz_capi_port::QueryableSink::shared(|_, _, _| {}),
            ),
        )
        .expect("the peer declares the queryable")
    };
    let (listener, endpoint) = listening(|config| {
        config.max_faces = 2;
        config.lease_ms = 60_000;
    });
    let older = client(&endpoint, 0xc1);
    until("the older link", || listener.faces_up() == 1);
    let newer = client(&endpoint, 0xc2);
    until("the newer link", || listener.faces_up() == 2);
    let row = taken_back.then(|| declares(&older, roof));
    for key in held {
        declares(&newer, key);
    }
    until("what the peers hold", || {
        held.iter().all(|key| listener.peers_answering(key) == 1)
            && listener.peers_answering(roof) == usize::from(taken_back)
    });

    let told = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (into, session) = (told.clone(), EngineHold::downgrade(&listener.0));
    let (in_call, called) = std::sync::mpsc::channel();
    let first = held[0];
    let sink = DeclWatchSink::shared(move |event: DeclWatchEvent<'_>| {
        let (what, held_first) = match event {
            DeclWatchEvent::Declared { keyexpr, .. } => {
                (format!("declared {keyexpr}"), keyexpr == first)
            }
            DeclWatchEvent::Undeclared { keyexpr, .. } => (format!("undeclared {keyexpr}"), false),
            DeclWatchEvent::Lost { count, .. } => (format!("lost {count}"), false),
            DeclWatchEvent::Synced { .. } => return,
        };
        into.lock().unwrap().push(what);
        if let Some(engine) = session.upgrade().filter(|_| held_first) {
            let _ = in_call.send(());
            until("CONTROL: the older link's change to be read", || {
                engine.peers_answering(roof) == usize::from(!taken_back)
            });
        }
    });
    let has = |what: &str| told.lock().unwrap().iter().any(|one: &String| one == what);
    std::thread::scope(|threads| {
        // The declaration tells what the peers hold on the thread that makes it.
        threads.spawn(|| {
            listener
                .declare_decl_watch(DeclPlane::Queryables, DeclWatchKey::default(), sink)
                .expect("a watch of a kind this build hears");
        });
        called.recv().expect("the call of the first held one");
        match row {
            Some(row) => assert!(matches!(
                older.undeclare_entity(row.id),
                wz_capi_port::Retraction::Retracted
            )),
            None => drop(declares(&older, roof)),
        }
        let last_held = format!("declared {}", held[1]);
        until("the last held one", || has(&last_held));
    });
    declares(&newer, LAST);
    let after = format!("declared {LAST}");
    until("one declared after them", || has(&after));
    let mut told = told.lock().unwrap().clone();
    assert_eq!(told.pop(), Some(after), "told last");
    told
}

/// A link left behind a get's running call keeps neither the session nor its own sends: a put made
/// meanwhile, which takes both, reaches both peers before the call returns, as the KeepAlives of every
/// link do. CONTROL: the link is left as the put is made. Turned red by a read that keeps either while
/// its link is left.
#[cfg(all(wz_leaders, feature = "read-team"))]
#[test]
fn a_put_beside_a_link_left_behind_a_gets_call_reaches_every_peer() {
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 2;
        config.lease_ms = 60_000;
    });
    #[cfg(wz_owners)]
    two_owners(&listener);
    let count = u32::try_from(2 * wz_session_core::caps::MAX_PENDING_REPLIES).expect("a count");
    let reached = Arc::new(AtomicUsize::new(0));
    let into = reached.clone();
    let (peers, handed) = flooded(
        &listener,
        &endpoint,
        (count, 100),
        600_000,
        None,
        move |engine, heard, call| {
            if call != 0 {
                return;
            }
            engine
                .publish_on_wire_all(QUIET, &WireKey::literal(), b"q", &remote())
                .expect("a put the links carry");
            until("both peers to hear the put", || {
                heard.load(Ordering::SeqCst) == 2
            });
            into.store(engine.links_behind(), Ordering::SeqCst);
        },
    );
    until("the get to end", || handed.lock().unwrap().ended);
    assert_eq!(
        reached.load(Ordering::SeqCst),
        1,
        "the link was left while both peers heard the put"
    );
    drop(peers);
}

/// A link left behind a get's running call is read on once the get ends, however it ends, though that
/// call runs on: at the get's deadline, by its cancellation, by the session's close, the last two made
/// inside the call itself. The get is handed nothing more of the peers. CONTROL: the link is left as
/// each comes. Turned red by an end that reads no link on (`Session::hand_ended_gets`,
/// `Session::retire_gets_by`).
#[cfg(all(wz_leaders, feature = "read-team"))]
#[test]
fn a_link_left_behind_a_gets_call_is_read_on_at_the_gets_end() {
    use wz_capi_port::cancellation::CancellationToken;
    use wz_session_core::caps::MAX_PENDING_REPLIES;
    let count = u32::try_from(2 * MAX_PENDING_REPLIES).expect("a test's count");
    let gone = |engine: &Engine| {
        until("the link to be read on", || engine.links_behind() == 0);
    };
    for how in ["deadline", "cancel", "close"] {
        let (listener, endpoint) = listening_to_own(|config| {
            config.max_faces = 2;
            config.lease_ms = 60_000;
        });
        #[cfg(wz_owners)]
        two_owners(&listener);
        let token = CancellationToken::new().expect("a token place is free");
        let cancels = token.clone();
        let (peers, handed) = flooded(
            &listener,
            &endpoint,
            (count, 100),
            if how == "deadline" { 3_000 } else { 600_000 },
            super::get::under(&token),
            move |engine, _, call| {
                if call != 0 {
                    return;
                }
                match how {
                    "cancel" => {
                        cancels.cancel_without_waiting();
                    }
                    "close" => SessionDrive::close(engine),
                    _ => {}
                }
                gone(engine);
            },
        );
        until("the get to end", || handed.lock().unwrap().ended);
        let handed = handed.lock().unwrap();
        assert!(!handed.overlapped, "{how}: one call at a time");
        assert!(
            handed.numbers.iter().map(Vec::len).sum::<usize>() < 2 * count as usize,
            "{how}: CONTROL: the get ended before every reply came"
        );
        if how != "deadline" {
            assert_eq!(
                handed.numbers.iter().map(Vec::len).sum::<usize>(),
                1,
                "{how}: nothing after the call that ended it"
            );
        }
        drop(peers);
    }
}

/// A get of the latest value of each key that two peers answer, each with more keys than the session
/// has room to hold, is handed each key once, one call at a time: once the room is full a reply is
/// handed as it comes, and one that comes beside that call is left in its link. CONTROL: one was left,
/// in the first call. Turned red by a reply read beside a call begun after its read asked
/// (`SessionTables::place_answer`), which has neither the call nor a place.
#[cfg(all(wz_leaders, feature = "read-team"))]
#[test]
fn a_get_of_the_latest_of_more_keys_than_there_is_room_for_loses_none() {
    const ROOM: usize = 64;
    let count = 400;
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 2;
        config.lease_ms = 60_000;
        config.limits = super::entity_tables::lowered(|l| {
            l.select_max_pending_replies(wz_session_core::limit_binding::Quota::at_most(ROOM))
        });
    });
    #[cfg(wz_owners)]
    two_owners(&listener);
    let peers = flooding(&listener, &endpoint, (count, 100));
    let handed = ask_flooding(
        &listener,
        100,
        wz_session_core::query_mode::ConsolidationMode::Latest,
        600_000,
        None,
        |engine, call| {
            if call == 0 {
                until_one_is_left(engine);
            }
        },
    );
    until("the get to end", || handed.lock().unwrap().ended);
    let mut handed = handed.lock().unwrap();
    assert_eq!(handed.errors, Vec::<Vec<u8>>::new(), "nothing lost");
    assert!(!handed.overlapped, "one call at a time");
    for numbers in &mut handed.numbers {
        numbers.sort_unstable();
        assert!(
            numbers.iter().copied().eq(0..count),
            "each once: {numbers:?}"
        );
    }
    drop(peers);
}

/// Two gets of two peers that answer both at once share the session's room and lose nothing: each is
/// handed every reply of each peer once and in its order, its calls one at a time. Turned red by a link
/// left behind one get's call that the end of the other's leaves there.
#[cfg(all(wz_leaders, feature = "read-team"))]
#[test]
fn two_gets_two_peers_flood_at_once_are_handed_every_reply_of_each() {
    let count = 300;
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 2;
        config.lease_ms = 60_000;
        config.limits = super::entity_tables::lowered(|l| {
            l.select_max_pending_replies(wz_session_core::limit_binding::Quota::at_most(4))
        });
    });
    #[cfg(wz_owners)]
    two_owners(&listener);
    let peers = flooding(&listener, &endpoint, (count, 100));
    let gets = [0, 1].map(|get| {
        ask_flooding(
            &listener,
            100,
            wz_session_core::query_mode::ConsolidationMode::None,
            600_000,
            None,
            // The first get's first call returns once a link is left behind; the other owner reads on.
            move |engine, call| {
                if get == 0 && call == 0 {
                    until_one_is_left(engine);
                }
            },
        )
    });
    for handed in gets {
        until("the get to end", || handed.lock().unwrap().ended);
        let handed = handed.lock().unwrap();
        assert_eq!(handed.errors, Vec::<Vec<u8>>::new(), "nothing lost");
        assert!(!handed.overlapped, "one call of a get at a time");
        for numbers in &handed.numbers {
            assert!(
                numbers.iter().copied().eq(0..count),
                "each once and in order: {numbers:?}"
            );
        }
    }
    until("no link left", || listener.links_behind() == 0);
    drop(peers);
}

/// The peers of a get close while a call of it runs, one of their links left behind that call: once the
/// call is over the link is read to its end, the get ends with nothing told lost for want of room, and
/// both faces are free. CONTROL: a link is left as they close. Turned red by a link's end that waits
/// behind the answer its read left.
#[cfg(all(wz_leaders, feature = "read-team"))]
#[test]
fn a_link_left_behind_a_gets_call_ends_with_its_peer() {
    let count = u32::try_from(2 * wz_session_core::caps::MAX_PENDING_REPLIES).expect("a count");
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 2;
        config.lease_ms = 60_000;
    });
    #[cfg(wz_owners)]
    two_owners(&listener);
    let left = Arc::new(AtomicUsize::new(0));
    let (told, closed) = (left.clone(), Arc::new(AtomicUsize::new(0)));
    let gone = closed.clone();
    let (peers, handed) = flooded(
        &listener,
        &endpoint,
        (count, 100),
        600_000,
        None,
        move |engine, _, call| {
            if call == 0 {
                told.store(engine.links_behind(), Ordering::SeqCst);
                until("the peers to close", || gone.load(Ordering::SeqCst) == 1);
            }
        },
    );
    until("a link to be left", || left.load(Ordering::SeqCst) == 1);
    drop(peers);
    closed.store(1, Ordering::SeqCst);
    until("the get to end", || handed.lock().unwrap().ended);
    until("both faces free", || listener.faces_up() == 0);
    assert_eq!(listener.links_behind(), 0);
    let handed = handed.lock().unwrap();
    assert!(!handed.overlapped, "one call at a time");
    assert!(
        handed.errors.iter().all(|error| error != b"Reply lost"),
        "{:?}",
        handed.errors
    );
}

/// A third node's value reaches the program within the one call of a get it comes beside, whatever two
/// peers flood that get with: within its first call, with a link left behind it, and within those that
/// hand what waited for the first, which one thread makes one after another. The replies are short and
/// many, so most of what the get is handed waited. Turned red by a thread that waits for the
/// room of an answer, or that keeps the other links from being read till it has handed all that waited.
#[cfg(all(wz_leaders, feature = "read-team"))]
#[test]
fn a_third_nodes_value_comes_within_one_call_of_a_flooded_get() {
    const THIRD: &str = "demo/third";
    // Each number of the third node's is put inside one call and heard before that call returns.
    const BESIDE: [usize; 6] = [0, 1, 2, 40, 41, 400];
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 3;
        config.lease_ms = 60_000;
        config.limits = super::entity_tables::lowered(|l| {
            l.select_max_pending_replies(wz_session_core::limit_binding::Quota::at_most(64))
        });
    });
    #[cfg(wz_owners)]
    two_owners(&listener);
    let third = Arc::new(Stepped::new(open_with(
        client_config()
            .with(|config| CoopConfig {
                zid: config_zid(0xc3),
                ..config
            })
            .dial(vec![endpoint.to_owned()]),
    )));
    let values = Arc::new(AtomicUsize::new(0));
    let into = values.clone();
    listener
        .declare_entity_on_wire(
            THIRD,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    into.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the listener declares the subscriber");
    let puts = third.clone();
    let came = values.clone();
    let count = 1_200;
    let (peers, handed) = flooded(
        &listener,
        &endpoint,
        (count, 100),
        600_000,
        None,
        move |_, _, call| {
            if !BESIDE.contains(&call) {
                return;
            }
            let before = came.load(Ordering::SeqCst);
            puts.publish_on_wire_all(THIRD, &WireKey::literal(), b"t", &remote())
                .expect("the third node's link carries its put");
            until("the third node's value within the call", || {
                came.load(Ordering::SeqCst) == before + 1
            });
        },
    );
    until("the get to end", || handed.lock().unwrap().ended);
    let handed = handed.lock().unwrap();
    assert_eq!(handed.errors, Vec::<Vec<u8>>::new(), "nothing lost");
    for numbers in &handed.numbers {
        assert!(
            numbers.iter().copied().eq(0..count),
            "each once and in order: {numbers:?}"
        );
    }
    assert_eq!(
        values.load(Ordering::SeqCst),
        BESIDE.len(),
        "a value beside each call named"
    );
    drop((peers, third));
}

/// What waited for a call of a get is handed before the thread that made the call reads what its link
/// brings next: here a value for a subscriber that returns only once the get was handed a reply that
/// waited, which lies right behind the answer whose call the reply waited for. Turned red by a step
/// that reads on past such a call.
#[cfg(all(wz_leaders, feature = "read-team"))]
#[test]
fn what_waited_for_a_call_is_handed_before_a_value_behind_it() {
    const BEHIND: &str = "demo/behind";
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 2;
        config.lease_ms = 60_000;
        // One reply waits, and the next leaves its link behind.
        config.limits = super::entity_tables::lowered(|l| {
            l.select_max_pending_replies(wz_session_core::limit_binding::Quota::at_most(1))
        });
    });
    #[cfg(wz_owners)]
    two_owners(&listener);
    let handed: Arc<std::sync::OnceLock<Arc<std::sync::Mutex<Handed>>>> = Arc::default();
    let heard = Arc::new(AtomicUsize::new(0));
    let (into, waited) = (heard.clone(), handed.clone());
    listener
        .declare_entity_on_wire(
            BEHIND,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    until("a reply that waited to be handed", || {
                        waited
                            .get()
                            .is_some_and(|handed| !handed.lock().unwrap().numbers[1].is_empty())
                    });
                    into.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the listener declares the subscriber");
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    // The first peer's second reply and the value behind it leave while the first's call runs, so
    // one read takes both; the second peer answers inside the second's call.
    let (sent, calls) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let tell = sent.clone();
    answers_in_turn(&peers[0], 2, 100, move |engine, n| {
        if n == 2 {
            engine
                .publish_on_wire_all(BEHIND, &WireKey::literal(), b"v", &remote())
                .expect("the peer's link carries its put");
            tell.store(1, Ordering::SeqCst);
        }
    });
    let begun = calls.clone();
    answers_in_turn(&peers[1], 3, 101, move |_, n| {
        if n == 0 {
            until("the second call", || begun.load(Ordering::SeqCst) == 2);
        }
    });
    until("both peers' queryables heard", || {
        listener.peers_answering(FLOODED) == 2
    });
    let asked = ask_flooding(
        &listener,
        100,
        wz_session_core::query_mode::ConsolidationMode::None,
        600_000,
        None,
        move |engine, call| {
            if call > 1 {
                return;
            }
            calls.fetch_add(1, Ordering::SeqCst);
            if call == 0 {
                until("the value to leave", || sent.load(Ordering::SeqCst) == 1);
            } else {
                until_one_is_left(engine);
            }
        },
    );
    handed.set(asked.clone()).ok().expect("set once");
    until("the get to end", || asked.lock().unwrap().ended);
    until("the value to be heard", || {
        heard.load(Ordering::SeqCst) == 1
    });
    let asked = asked.lock().unwrap();
    assert_eq!(asked.errors, Vec::<Vec<u8>>::new(), "nothing lost");
    assert_eq!(asked.numbers, [vec![0, 1], vec![0, 1, 2]]);
    assert!(!asked.overlapped, "one call at a time");
    drop(peers);
}

/// What waited for a get's calls is handed in turns with the reads of the links, where the other owner
/// of the pool stands in a call of its own: a third node's value, put as the first of many replies that
/// waited is handed, is heard before half of them are. The other owner stands till then, so one thread
/// makes the calls and reads the links, and what is held to is their order: how many calls come first is
/// a few turns of its links, by which owner held the third node's. Turned red by an owner that hands
/// all that waits before it reads its links (`Session::hand_what_waited`), or that makes each call it
/// owes again before it reads them (`OwnerPool::owner_turn`).
#[cfg(all(wz_leaders, feature = "read-team", wz_owners))]
#[test]
fn what_waited_is_handed_in_turns_with_the_links_reads() {
    const STANDS: &str = "demo/stands";
    const THIRD: &str = "demo/third";
    const WAITING: usize = 64;
    // Past what a walk's calls may take (`left::CALLS_US`), and a turn seen twice is stuck by.
    const LASTS: Duration = Duration::from_millis(12);
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 4;
        config.lease_ms = 60_000;
        config.limits = super::entity_tables::lowered(|l| {
            l.select_max_pending_replies(wz_session_core::limit_binding::Quota::at_most(WAITING))
        });
    });
    two_owners(&listener);
    let (stood, heard) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    for key in [STANDS, THIRD] {
        let (standing, came) = (stood.clone(), heard.clone());
        listener
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                        if key == THIRD {
                            came.store(1, Ordering::SeqCst);
                        } else {
                            standing.store(1, Ordering::SeqCst);
                            until("the third node's value", || {
                                came.load(Ordering::SeqCst) == 1
                            });
                        }
                    }),
                ),
            )
            .expect("the listener declares the subscriber");
    }
    let count = 100;
    let peers = flooding(&listener, &endpoint, (count, 100));
    let others = [client(&endpoint, 0xc3), client(&endpoint, 0xc4)].map(Arc::new);
    until("every link up", || listener.faces_up() == 4);
    let calls_till_heard = Arc::new(AtomicUsize::new(0));
    let (puts, standing, came, told) = (
        others.clone(),
        stood.clone(),
        heard.clone(),
        calls_till_heard.clone(),
    );
    let handed = ask_flooding(
        &listener,
        100,
        wz_session_core::query_mode::ConsolidationMode::None,
        600_000,
        None,
        move |engine, call| {
            let put = |by: &Stepped, key| {
                by.publish_on_wire_all(key, &WireKey::literal(), b"v", &remote())
                    .expect("the node's link carries its put");
            };
            if call == 0 {
                until_one_is_left(engine);
                put(&puts[0], STANDS);
                until("the other owner to stand", || {
                    standing.load(Ordering::SeqCst) == 1
                });
                put(&puts[1], THIRD);
            } else if came.load(Ordering::SeqCst) == 0 {
                told.store(call, Ordering::SeqCst);
                lasted_at_least("a call longer than a walk's may be", LASTS, || {
                    wz_host_sync::sleep_ms(LASTS.as_millis() as u64)
                });
            }
        },
    );
    until("the get to end", || handed.lock().unwrap().ended);
    let handed = handed.lock().unwrap();
    assert_eq!(handed.errors, Vec::<Vec<u8>>::new(), "nothing lost");
    assert!(!handed.overlapped, "one call at a time");
    for numbers in &handed.numbers {
        assert!(
            numbers.iter().copied().eq(0..count),
            "each once and in order: {numbers:?}"
        );
    }
    let calls = calls_till_heard.load(Ordering::SeqCst);
    assert!(calls < WAITING / 2, "heard after {calls} calls");
    drop((peers, others));
}

/// What a listener's floods from two peers cost it: from the first put to the last heard, the
/// time and the takes of the session's lock by each site that takes it on the read's side.
struct Flood {
    took: Duration,
    /// The sits in the reader's seat, which take no lock (`Session::sits_in_the_seat`).
    seat: usize,
    /// The session's own turn at the end of a read's pass (`Takes::session_turns`).
    turns: usize,
    /// The waits gathered on the input of the session's links (`Takes::polls`).
    polls: usize,
    /// Every take through `Session::live` (`Takes::core`), the session's turns among them.
    core: usize,
    /// The Pushes a record's dispatch handed to their subscribers, each under a take through
    /// `Session::live` of its own (`Takes::pushes_handed`).
    pushes: usize,
    /// The Pushes the read handed, under a take of the session's lock or apart from it
    /// (`Takes::record_hands`).
    handed: usize,
    /// The faces turned whole (`Takes::face_turns`).
    face_turns: usize,
    /// The takes through `Session::live` by the file and line of the call (`Takes::live_sites`).
    live: Vec<((&'static str, u32), usize)>,
    /// The sites the session's lock was taken from, the most taken first
    /// (`Session::lock_sites`).
    lock: Vec<(&'static str, u32, usize)>,
    /// The takes of the first four sites above from the listener's open to the first put.
    #[cfg(wz_owners)]
    opened: [usize; 4],
}

impl Flood {
    fn sites(engine: &Engine) -> [usize; 4] {
        let takes = &engine.takes;
        [
            engine.sits_in_the_seat(),
            takes.session_turns.load(Ordering::SeqCst),
            takes.polls.load(Ordering::SeqCst),
            takes.core.load(Ordering::SeqCst),
        ]
    }
}

/// Two peers each put `puts` at once on threads of their own to a listener whose subscriber counts
/// them, each put blocking for room on its link, the listener in the team's form where its faces
/// go to the pool's owners ([`listening_to_own`]). CONTROL: every put heard once.
fn two_peers_flood(puts: u32) -> Flood {
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 2;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::Relaxed);
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    for peer in &peers {
        until_known(peer);
    }
    let opts = remote().with_congestion_control(CongestionControl::Block);
    let expected = usize::try_from(puts).expect("a count") * 2;
    listener.takes.live_sites.lock().clear();
    listener.takes.track_sites.store(true, Ordering::SeqCst);
    let before = Flood::sites(&listener);
    let pushes = listener.takes.pushes_handed.load(Ordering::SeqCst);
    let handed = || {
        listener.takes.record_hands[wz_session_core::driver_loop::RecordKind::Push as usize]
            .load(Ordering::SeqCst)
    };
    let handed_before = handed();
    let face_turns = listener.takes.face_turns.load(Ordering::SeqCst);
    listener.note_lock_sites(true);
    let started = Instant::now();
    std::thread::scope(|scope| {
        for peer in &peers {
            let opts = &opts;
            scope.spawn(move || {
                for n in 0..puts {
                    peer.publish_on_wire_all(QUIET, &WireKey::literal(), &n.to_be_bytes(), opts)
                        .expect("a put the link carries");
                }
            });
        }
    });
    until_reporting("every put heard", &[("listener", &*listener)], || {
        heard.load(Ordering::Relaxed) >= expected
    });
    let took = started.elapsed();
    let after = Flood::sites(&listener);
    listener.note_lock_sites(false);
    let handed = handed() - handed_before;
    let face_turns = listener.takes.face_turns.load(Ordering::SeqCst) - face_turns;
    let pushes = listener.takes.pushes_handed.load(Ordering::SeqCst) - pushes;
    listener.takes.track_sites.store(false, Ordering::SeqCst);
    let live = std::mem::take(&mut *listener.takes.live_sites.lock())
        .into_iter()
        .collect();
    let lock = listener.lock_sites();
    drop(peers);
    assert_eq!(
        heard.load(Ordering::SeqCst),
        expected,
        "CONTROL: each put heard once"
    );
    let [seat, turns, polls, core] =
        core::array::from_fn(|site| after[site].saturating_sub(before[site]));
    Flood {
        took,
        seat,
        turns,
        polls,
        core,
        pushes,
        handed,
        face_turns,
        live,
        lock,
        #[cfg(wz_owners)]
        opened: before,
    }
}

/// A measurement, not a verdict: how many puts a second a listener hears from two peers that
/// each put `PUTS` at once on threads of their own, from the first put to the last heard, and the
/// takes of the session's lock by each site meanwhile, printed for a run to compare one build of
/// the read path with another on the same host. CONTROL: every put heard once.
#[test]
#[ignore = "a measurement, run by name with --ignored --nocapture"]
fn two_peers_puts_heard_a_second() {
    const PUTS: u32 = 20_000;
    let flood = two_peers_flood(PUTS);
    let rate = f64::from(PUTS) * 2.0 / flood.took.as_secs_f64();
    println!(
        "two peers: {} puts heard in {:?}, {rate:.0} msgs/s; sits in the seat {}, session lock takes: \
         session turns {}, gathered waits {}, live {} ({} of them dispatches)",
        PUTS * 2,
        flood.took,
        flood.seat,
        flood.turns,
        flood.polls,
        flood.core,
        flood.pushes
    );
    for ((file, line), takes) in &flood.live {
        println!("  live {file}:{line} {takes}");
    }
    println!(
        "the session's lock taken at these sites over {} face turns, {} Pushes handed:",
        flood.face_turns, flood.handed
    );
    for (file, line, count) in flood.lock.iter().take(16) {
        println!("  {count:>7} {file}:{line}");
    }
}

/// Where the faces go to the pool's owners (`owners`), the puts two peers flood a listener with
/// take the session's lock at most once a put, for its dispatch where the face's turn hands the
/// Push to its subscribers under the session's lock (zenoh-pico takes its session's mutex to hand a
/// sample on, upstream reads its tables) and not apart from it (`repeats`),
/// and at no site of the read's own once a put: the reader's seat
/// waits on the session's own entries alone, an owner's pass ends in no turn of the session's,
/// its wait is its own set's, gathered by no read of the session's, and the takes through `live`
/// other than the dispatches are not one a put. Each of those sites, and every take through
/// `live` but the dispatches together, takes the lock at most once in `PER` puts, and nobody sits in
/// the reader's seat more often, a bound a site that does so once a put, or once a pass of a face
/// that read one put, passes by far. CONTROL: every put heard once and each handed once, under a
/// take of its own or apart, and the sits and the takes through `live` counted as the listener took its two faces before the flood. Turned
/// red by an owner's pass that tells the seat what it read or serves the session's own entry once
/// a put (`Session::own_pass`), or by a face the pool never takes, so the seat's reads step it.
#[cfg(wz_owners)]
#[test]
fn two_peers_puts_take_the_session_at_no_site_once_a_put() {
    const PUTS: u32 = 4_000;
    const PER: usize = 16;
    let flood = two_peers_flood(PUTS);
    let puts = usize::try_from(PUTS).expect("a count") * 2;
    let most = puts / PER;
    let [seat, _, _, live] = flood.opened;
    assert!(seat > 0, "CONTROL: the seat's sits are counted");
    assert!(live > 0, "CONTROL: the takes through live are counted");
    assert_eq!(flood.handed, puts, "CONTROL: each put handed once");
    assert!(
        flood.pushes <= puts,
        "CONTROL: {} dispatches under the session's lock for {puts} puts",
        flood.pushes
    );
    let sites = [
        ("the reader's seat", flood.seat),
        ("the session's turn", flood.turns),
        ("a gathered wait", flood.polls),
        (
            "the takes through live but the dispatches",
            flood.core.saturating_sub(flood.pushes),
        ),
    ];
    let over: Vec<_> = sites.iter().filter(|&&(_, takes)| takes > most).collect();
    assert!(
        over.is_empty(),
        "for {puts} puts, sites took the session more than {most} times: {over:?} \
         (the takes through live by their call: {:?})",
        flood.live
    );
}

/// The callbacks of two peers whose puts lie in the listener's links before the team starts run
/// at once with `read-team` even when the team's threads past the first come only after the
/// first of them: where reads lead and follow each other, a pass that claimed one face leaves the
/// next to whichever read leads the next pass, the thread that comes late held at its start by a
/// gate the first callback opens; where the faces go to the pool's owners (`owners`), the task is
/// its seat alone and the two faces go to two owners the pool makes as they come, the gate opened
/// by the test once the task started. CONTROL: both puts heard, a team of two threads that lead
/// and follow or a task of its seat alone, and in
/// a build of one read thread (no `read-team`) the two faces stepped in turn, the first callback
/// waiting out its bound before the second begins. Turned red by a pass that claims both faces
/// when no read waits for the seat yet, or a pool that gives both faces to one owner
/// (`OwnerPool::choose`).
#[cfg(wz_leaders)]
#[test]
fn two_peers_callbacks_meet_though_the_teams_second_thread_comes_late() {
    const BOUND: Duration = Duration::from_secs(5);
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 2;
        config.lease_ms = 60_000;
    });
    let gate = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let inside = Arc::new(AtomicUsize::new(0));
    let (most, heard) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (calls, highest, count, open) = (inside.clone(), most.clone(), heard.clone(), gate.clone());
    // When and on which thread each callback began, for a run that steps the faces in turn to
    // say whether one thread held both or the second came past the bound.
    let since = Instant::now();
    let entered = Arc::new(std::sync::Mutex::new(Vec::new()));
    let enters = entered.clone();
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    enters
                        .lock()
                        .unwrap()
                        .push((since.elapsed(), std::thread::current().id()));
                    let now = calls.fetch_add(1, Ordering::SeqCst) + 1;
                    highest.fetch_max(now, Ordering::SeqCst);
                    open.store(true, Ordering::SeqCst);
                    let bound = Instant::now() + BOUND;
                    while highest.load(Ordering::SeqCst) < 2 && Instant::now() < bound {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    calls.fetch_sub(1, Ordering::SeqCst);
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    for peer in &peers {
        until_known(peer);
    }
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    #[cfg(wz_owners)]
    listener.use_pool(pool_of(2));
    put(&peers[0]);
    put(&peers[1]);
    let mut members = 0usize;
    listener
        .start_reader(false, |body| {
            members += 1;
            let (late, gate) = (members > 1, gate.clone());
            wz_platform::os::spawn(move || {
                let stalled = Instant::now() + STALL;
                while late && !gate.load(Ordering::SeqCst) && Instant::now() < stalled {
                    std::thread::sleep(Duration::from_millis(1));
                }
                body.run();
            })
            .map_err(|_| wz_capi_port::ReadTaskStartRefused::NoThread)
        })
        .expect("the read task starts");
    // No callback runs before an owner's thread does, so the gate is the test's to open.
    #[cfg(wz_owners)]
    {
        std::thread::sleep(Duration::from_millis(50));
        gate.store(true, Ordering::SeqCst);
    }
    until("both puts heard", || heard.load(Ordering::SeqCst) == 2);
    drop(peers);
    assert_eq!(heard.load(Ordering::SeqCst), 2, "CONTROL: both puts heard");
    #[cfg(wz_owners)]
    assert_eq!(
        members, 1,
        "CONTROL: the task is its seat alone, the faces the pool's two owners'"
    );
    #[cfg(all(feature = "read-team", not(wz_owners)))]
    assert_eq!(members, 2, "CONTROL: the team is two threads");
    #[cfg(feature = "read-team")]
    {
        assert_eq!(
            most.load(Ordering::SeqCst),
            2,
            "the two peers' callbacks ran at once though the second thread came late \
             (callbacks began at {:?}; {})",
            entered.lock().unwrap(),
            read_state(&listener)
        );
    }
    #[cfg(not(feature = "read-team"))]
    {
        assert_eq!(members, 1, "CONTROL: one read thread");
        assert_eq!(
            most.load(Ordering::SeqCst),
            1,
            "CONTROL: one read thread steps the two faces in turn (callbacks began at {:?})",
            entered.lock().unwrap()
        );
    }
    assert_eq!(
        listener.takes.rows_stepped_twice.load(Ordering::SeqCst),
        0,
        "no face stepped by two reads at once"
    );
}

/// A face a read claims lies in its row's place of the session's room of claims, which holds the
/// face's read slot from the claim until the claims are cleared or dropped (`direct::ClaimRoom`),
/// so a read's own value holds no claim. CONTROL: the client's face's slot is free as the test
/// begins, the read task stopped. Turned red by a claim kept anywhere but its row's place, or by
/// claims that let go of no slot as they are cleared or dropped, which leaves the face to no read
/// again.
#[cfg(wz_leaders)]
#[test]
fn a_claim_lies_in_its_rows_place_and_holds_the_slot_until_let_go() {
    let (listener, endpoint) = listening(|_| {});
    let _client = client(&endpoint, 0xc1);
    until("the client's face", || listener.faces_up() == 1);
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    let [claimed, in_room, held, cleared, dropped] = listener
        .claim_in_room()
        .expect("CONTROL: the client's face's slot is free with no read");
    assert!(claimed, "the claim is taken");
    assert!(in_room, "the claim lies in its row's place of the room");
    assert!(held, "the claim holds the face's read slot");
    assert!(cleared, "a clear lets the slot go");
    assert!(dropped, "a drop of the claims lets the slot go");
}

/// With `read-team` the read task is a team only where the session's `concurrent-reads` policy is
/// on: off, as zenoh-pico runs one read task a session, it is one thread whatever the build
/// carries, on a stack that makes no readiness set, whose team would lead and follow on the seat.
/// CONTROL: the same session with the policy on has the team's two. Turned red by a start that
/// reads the build and not the session's policy (`Session::start_reader`).
#[cfg(wz_owners)]
#[test]
fn the_read_task_is_a_team_only_where_the_session_reads_concurrently() {
    let threads = |policy| {
        let engine = open_with_under(listener_config(|_| {}), policy);
        engine.takes.no_owner_sets.store(true, Ordering::SeqCst);
        Stepped::new(engine).read_task_threads()
    };
    assert_eq!(
        threads(reading_concurrently()),
        crate::engine::READ_TEAM,
        "CONTROL: the policy on makes the team"
    );
    assert_eq!(
        threads(SessionPolicy::defaults()),
        1,
        "the policy off leaves one read thread"
    );
}

/// With `read-team` the stop of the read task ends every thread of its team at once, however long
/// the session's waits are bounded: the thread in the seat by the stop's wake, and each thread
/// that sits after it by the run it reads over. CONTROL: the faces were up and the task running.
/// Turned red by a thread of the team that sits after the stop and waits on the links
/// (`Session::run_over`), which holds the stop for the whole wait bound.
#[cfg(all(wz_leaders, feature = "read-team"))]
#[test]
fn a_read_teams_stop_ends_every_thread_at_once() {
    let (listener, endpoint) = listening(|config| {
        config.max_faces = 2;
        config.idle_wait_ms = 60_000;
        config.lease_ms = 120_000;
    });
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    until("CONTROL: both faces up", || listener.faces_up() == 2);
    for _ in 0..3 {
        assert!(
            SessionDrive::read_task_is_running(&*listener),
            "CONTROL: the team runs"
        );
        let stopping = Instant::now();
        SessionDrive::stop_read_task(&*listener).expect("the read task stops");
        let took = stopping.elapsed();
        assert!(
            took < Duration::from_secs(5),
            "the team's stop took {took:?}, a thread waited on the links past it"
        );
        assert!(!SessionDrive::read_task_is_running(&*listener));
        SessionDrive::start_read_task(&*listener).expect("the team starts again");
    }
    drop(peers);
}

/// A read team whose stack makes it no readiness set owns no face (a host whose waits make none;
/// here the test has the listener's make none), so its two threads lead and follow each other,
/// and a link in its handshake opens while a callback of another face blocks one of them: the
/// thread left free reads the handshake. The listener's read is stopped while the first peer's
/// put and the second peer's first message come to lie in its links, the second link taken by a
/// read of the test's, so the team's first pass finds both faces owed a turn. CONTROL: the team
/// owned no face, and the callback blocked from before the open was looked for until after.
/// Turned red by a pass that claims both faces, whose one thread turns the second only once the
/// first's callback returned: the second peer's open then waits for the callback, and its
/// deadline ends it where the callback outlasts that.
#[cfg(wz_owners)]
#[test]
fn a_team_that_owns_no_face_opens_a_link_while_another_faces_callback_blocks() {
    /// How long the second peer's open may take once the callback blocks: its handshake is a few
    /// reads of a loopback link, and the callback blocks until the test lets it go.
    const OPENS: Duration = Duration::from_secs(3);
    let engine = open_with_under(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa5),
                lease_ms: 60_000,
                ..config
            })
            .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
        reading_concurrently(),
    );
    engine.takes.no_owner_sets.store(true, Ordering::SeqCst);
    let endpoint = crate::tests::listened(&engine)
        .pop()
        .expect("one port is bound");
    let listener = Stepped::new(engine);
    let entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (into, held) = (entered.clone(), release.clone());
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    into.store(true, Ordering::SeqCst);
                    let stalled = Instant::now() + STALL;
                    while !held.load(Ordering::SeqCst) && Instant::now() < stalled {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let first = client(&endpoint, 0xc1);
    until_known(&first);
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    let taken = listener.takes.links_taken.load(Ordering::SeqCst);
    std::thread::scope(|scope| {
        // Let go of at the scope's end, an unwind among the ways, so the callback returns.
        let releasing = Ending(&release);
        let second = scope.spawn(|| client(&endpoint, 0xc2));
        // A pass takes a link after it claimed its faces, so the read that takes the second
        // link reads nothing of it: its first message is left for the team.
        until("the listener to take the second link", || {
            SessionDrive::read(&*listener, false).expect("the session stays open");
            listener.takes.links_taken.load(Ordering::SeqCst) > taken
        });
        put(&first);
        // The margin lets the put and the second link's first message reach the listener's
        // sockets: a pass that found one of them alone would claim one face in any build.
        std::thread::sleep(Duration::from_millis(100));
        SessionDrive::start_read_task(&*listener).expect("the read task starts");
        until("the put's callback entered", || {
            entered.load(Ordering::SeqCst)
        });
        let bound = Instant::now() + OPENS;
        while !second.is_finished() && Instant::now() < bound {
            std::thread::sleep(Duration::from_millis(1));
        }
        let opened = second.is_finished();
        assert!(
            !release.load(Ordering::SeqCst),
            "CONTROL: the callback blocked until the open was looked for"
        );
        drop(releasing);
        let second = second.join().expect("the second peer's open");
        assert!(
            opened,
            "the second peer's open waited for the first peer's callback to return"
        );
        drop(second);
    });
    drop(first);
    assert_eq!(
        listener.takes.faces_owned.load(Ordering::SeqCst),
        0,
        "CONTROL: the team owned no face"
    );
    assert!(
        listener
            .takes
            .faces_left_to_followers
            .load(Ordering::SeqCst)
            > 0,
        "a pass left a face it owed a turn to the team's other thread"
    );
}

/// A subscriber of the listener's on [`QUIET`] that counts what it hears, its count returned.
#[cfg(any(wz_owners, all(feature = "udp-listen", wz_leaders)))]
fn hearing(listener: &Engine) -> Arc<AtomicUsize> {
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the listener declares the subscriber");
    heard
}

/// Whether a thread of `session`'s read team owns a face now: the faces given are read before
/// those given back, so a face counted given and not given back was owned across both reads.
#[cfg(wz_owners)]
fn owning(session: &Engine) -> bool {
    let given = session.takes.faces_owned.load(Ordering::SeqCst);
    given > session.takes.owned_given_back.load(Ordering::SeqCst)
}

/// How many of `session`'s owners wait on their sets now: the waits begun are read before those
/// ended, so a wait counted begun and not ended was under way across both reads.
#[cfg(wz_owners)]
fn owners_waiting(session: &Engine) -> usize {
    let begun = session.takes.owner_waits.load(Ordering::Acquire);
    begun.saturating_sub(session.takes.owner_waits_ended.load(Ordering::Acquire))
}

/// Put from `peer` until a thread of `listener`'s read team owns the face the puts come in on,
/// each put heard first: the seat gives the face to an owner as its pass walks it once its link
/// is up, which a put brings about if nothing else does.
#[cfg(wz_owners)]
fn until_owned(listener: &Engine, peer: &Engine, heard: &AtomicUsize) {
    let stalled = Instant::now() + STALL;
    while !owning(listener) {
        assert!(Instant::now() < stalled, "STALL: a face owned");
        let before = heard.load(Ordering::SeqCst);
        put(peer);
        until("the put heard", || heard.load(Ordering::SeqCst) > before);
        let looked = Instant::now() + Duration::from_millis(50);
        while !owning(listener) && Instant::now() < looked {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// The stop of the read task ends every owner's wait at once and gives its faces back to the
/// seat: the stop returns long before the wait bound, no face is owned once it returned, and the
/// team started again hears the face's next put. CONTROL: a thread owned the face as the stop
/// began. Turned red by a stop that wakes no owner's set (`Session::stop_reader`), which holds
/// it for the wait bound, or a face left owned by a thread that ended (`Session::back_unowned`),
/// whose input no read of the team started again waits on.
#[cfg(wz_owners)]
#[test]
fn the_read_tasks_stop_gives_every_owned_face_back() {
    let (listener, endpoint) = listening_to_own(|config| {
        config.idle_wait_ms = 60_000;
        config.lease_ms = 60_000;
    });
    let heard = hearing(&listener);
    let peer = client(&endpoint, 0xc1);
    until_known(&peer);
    until_owned(&listener, &peer, &heard);
    assert!(owning(&listener), "CONTROL: a thread owns the face");
    let stopping = Instant::now();
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    let took = stopping.elapsed();
    assert!(
        took < Duration::from_secs(5),
        "the stop took {took:?}, an owner waited past it"
    );
    assert!(
        !owning(&listener),
        "the face went back to the seat with the stop"
    );
    SessionDrive::start_read_task(&*listener).expect("the team starts again");
    let before = heard.load(Ordering::SeqCst);
    put(&peer);
    until("the put heard by the team started again", || {
        heard.load(Ordering::SeqCst) > before
    });
}

/// The close of a session one of whose faces a thread of the read team owns ends that owner's
/// wait at once: the close stops the read task, whose stop wakes the owner's set, and the owner
/// reads its run over. CONTROL: a thread owned the face as the close began. Turned red by an
/// owner woken by neither the stop nor the close (`Session::wake_owners`), which holds the
/// close, joining the team, for the wait bound.
#[cfg(wz_owners)]
#[test]
fn a_close_ends_an_owners_wait_at_once() {
    let (listener, endpoint) = listening_to_own(|config| {
        config.idle_wait_ms = 60_000;
        config.lease_ms = 60_000;
    });
    let heard = hearing(&listener);
    let peer = client(&endpoint, 0xc1);
    until_known(&peer);
    until_owned(&listener, &peer, &heard);
    assert!(owning(&listener), "CONTROL: a thread owns the face");
    let closing = Instant::now();
    drop(listener);
    let took = closing.elapsed();
    assert!(
        took < Duration::from_secs(5),
        "the close took {took:?}, an owner waited past it"
    );
    drop(peer);
}

/// A link comes up while every owner of the read team is blocked in a callback: the seat, which
/// owns no face whose link is up, accepts the third peer's connection and makes its handshake, as
/// upstream's acceptor runtime brings a link up beside the workers its receive tasks run on.
/// CONTROL: the two peers' faces are owned, one each, and both owners are inside the subscriber's
/// callback when the third peer dials. Turned red by a seat that steps a face whose link is up
/// (`Session::ownable`), or a stack that makes no readiness set (`LinkWaits::ready_set`), where
/// the team's reads lead and follow on the seat and a pass whose callback blocks holds the faces
/// it claimed, the third one's handshake among them.
#[cfg(wz_owners)]
#[test]
fn a_link_comes_up_while_every_owners_callback_is_blocked() {
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 3;
        config.lease_ms = 60_000;
    });
    let blocking = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let released = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (inside, heard) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (block, release, calls, count) = (
        blocking.clone(),
        released.clone(),
        inside.clone(),
        heard.clone(),
    );
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    if block.load(Ordering::SeqCst) {
                        calls.fetch_add(1, Ordering::SeqCst);
                        // Past the test's own stall, so a run that stalls fails there first.
                        let cap = Instant::now() + 2 * STALL;
                        while !release.load(Ordering::SeqCst) && Instant::now() < cap {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        calls.fetch_sub(1, Ordering::SeqCst);
                    }
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the listener declares the subscriber");
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    for peer in &peers {
        until_known(peer);
    }
    let owned = || {
        let given = listener.takes.faces_owned.load(Ordering::SeqCst);
        given.saturating_sub(listener.takes.owned_given_back.load(Ordering::SeqCst))
    };
    // A face goes to an owner as the seat's pass walks it once its link is up, which a put brings
    // about if nothing else does.
    let stalled = Instant::now() + STALL;
    while owned() < 2 {
        assert!(Instant::now() < stalled, "STALL: both faces owned");
        for peer in &peers {
            let before = heard.load(Ordering::SeqCst);
            put(peer);
            until("the put heard", || heard.load(Ordering::SeqCst) > before);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(owned(), 2, "CONTROL: the two faces are owned");
    // Let go of by the guard before any session closes, so no close waits on a blocked owner.
    let _let_go = Ending(&released);
    blocking.store(true, Ordering::SeqCst);
    for peer in &peers {
        put(peer);
    }
    until("both owners inside the callback", || {
        inside.load(Ordering::SeqCst) == 2
    });
    let third = client(&endpoint, 0xc3);
    until("the third peer's link up on both sides", || {
        listener.faces_up() == 3 && third.faces_up() == 1
    });
    assert_eq!(
        inside.load(Ordering::SeqCst),
        2,
        "the third link came up while both owners were still blocked"
    );
    released.store(true, Ordering::SeqCst);
    until("the blocked callbacks return", || {
        inside.load(Ordering::SeqCst) == 0
    });
}

/// A periodic job started on `listener` whose runs block, each until the test lets them go: the
/// runs inside one now, the flag that lets them go, and the job.
#[cfg(all(wz_owners, feature = "ticker"))]
fn blocking_job(
    listener: &Engine,
) -> (
    Arc<AtomicUsize>,
    Arc<std::sync::atomic::AtomicBool>,
    wz_capi_port::TickerId,
) {
    let released = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let inside = Arc::new(AtomicUsize::new(0));
    let (release, calls) = (released.clone(), inside.clone());
    let id = listener
        .start_ticker(
            5,
            Tick::shared(move || {
                calls.fetch_add(1, Ordering::SeqCst);
                // Past the test's own stall, so a run that stalls fails there first.
                let cap = Instant::now() + 2 * STALL;
                while !release.load(Ordering::SeqCst) && Instant::now() < cap {
                    std::thread::sleep(Duration::from_millis(1));
                }
                calls.fetch_sub(1, Ordering::SeqCst);
                true
            }),
        )
        .expect("the listener runs periodic jobs");
    (inside, released, id)
}

/// Dial `endpoint` while a run of `listener`'s blocking job (`blocking_job`) is inside its
/// call, and wait for the link to come up on both sides before the run returns.
#[cfg(all(wz_owners, feature = "ticker"))]
fn a_link_comes_up_while_its_job_blocks(listener: &Engine, endpoint: &str) {
    let (inside, released, id) = blocking_job(listener);
    // Let go of by the guard before the session closes, so no close waits on the blocked run.
    let _let_go = Ending(&released);
    until("CONTROL: the job inside its run", || {
        inside.load(Ordering::SeqCst) == 1
    });
    let peer = client(endpoint, 0xc1);
    until("the client's link up on both sides", || {
        listener.faces_up() == 1 && peer.faces_up() == 1
    });
    assert_eq!(
        inside.load(Ordering::SeqCst),
        1,
        "the link came up while the job's run still blocked"
    );
    released.store(true, Ordering::SeqCst);
    until("the blocked run returns", || {
        inside.load(Ordering::SeqCst) == 0
    });
    listener.stop_ticker(id);
}

/// A periodic job whose run blocks holds up no connection: where the faces go to the pool's owners
/// the seat makes no program call, and an owner runs the jobs that come due
/// (`Session::give_calls`), as upstream runs a timer's work on a runtime of its own beside its
/// acceptor. CONTROL: the job is inside its run when the client dials. Turned red by a seat that
/// runs the due jobs itself (`Session::make_seat_calls`), whose accept then waits for the run.
#[cfg(all(wz_owners, feature = "ticker"))]
#[test]
fn a_link_comes_up_while_a_due_job_blocks() {
    let (listener, endpoint) = listening_to_own(|config| {
        config.lease_ms = 60_000;
    });
    a_link_comes_up_while_its_job_blocks(&listener, &endpoint);
}

/// Where the read team's reads lead and follow each other (a stack that makes no readiness set;
/// here the test has the listener's make none), a periodic job whose run blocks holds up no
/// connection: the read that led the pass runs it once it stood up (`Session::lead_read`),
/// and the team's other thread leads the next pass and takes the connection. CONTROL: the job is
/// inside its run when the client dials, and the team owned no face. Turned red by a read that
/// runs the due jobs in the seat (`Session::session_turn`), where the other thread waits for
/// the seat.
#[cfg(all(wz_owners, feature = "ticker"))]
#[test]
fn a_link_comes_up_while_the_leader_runs_a_due_job() {
    let engine = open_with_under(
        listener_config(|config| {
            config.lease_ms = 60_000;
        }),
        reading_concurrently(),
    );
    engine.takes.no_owner_sets.store(true, Ordering::SeqCst);
    let endpoint = crate::tests::listened(&engine)
        .pop()
        .expect("one port is bound");
    let listener = Stepped::new(engine);
    a_link_comes_up_while_its_job_blocks(&listener, &endpoint);
    assert_eq!(
        listener.takes.faces_owned.load(Ordering::SeqCst),
        0,
        "CONTROL: the team owned no face"
    );
}

/// With `read-team` a callback refuses to start or stop the read task from any thread of its team,
/// not only from its first: a stop from a thread of the team would wait for that thread itself.
/// Two peers put in turn, so the callbacks run on both of the team's threads: one thread steps a
/// face the other does not hold, whether it leads the pass that claims it or owns the face.
/// CONTROL: callbacks ran on two threads. Turned red by a refusal that reads the first thread alone
/// (`ReadTask::team_runs_here`).
#[cfg(all(wz_leaders, feature = "read-team"))]
#[test]
fn a_callback_on_any_thread_of_the_team_is_refused_the_read_tasks_doors() {
    use wz_capi_port::ReadTaskStartRefused;

    let (listener, endpoint) = listening_to_own(|config| {
        config.lease_ms = 60_000;
    });
    #[cfg(wz_owners)]
    two_owners(&listener);
    // The engine outlives every callback: the close joins the team before the engine goes.
    let at = &*listener as *const Engine as usize;
    let seen = Arc::new(std::sync::Mutex::new(Vec::<(usize, bool)>::new()));
    let into = seen.clone();
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    // SAFETY: the listener's engine, alive while its read task runs.
                    let engine = unsafe { &*(at as *const Engine) };
                    let refused = SessionDrive::stop_read_task(engine).is_err()
                        && SessionDrive::start_read_task(engine)
                            == Err(ReadTaskStartRefused::CalledFromReadTask);
                    into.lock()
                        .unwrap()
                        .push((wz_platform::os::current_word(), refused));
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    for peer in &peers {
        until_known(peer);
    }
    let threads = || {
        let mut words: Vec<usize> = seen.lock().unwrap().iter().map(|(word, _)| *word).collect();
        words.sort_unstable();
        words.dedup();
        words.len()
    };
    let stalled = Instant::now() + STALL;
    for peer in peers.iter().cycle() {
        if threads() >= 2 {
            break;
        }
        assert!(Instant::now() < stalled, "STALL: callbacks on two threads");
        let before = seen.lock().unwrap().len();
        put(peer);
        until("the put heard", || seen.lock().unwrap().len() > before);
    }
    drop(peers);
    assert!(
        seen.lock().unwrap().iter().all(|(_, refused)| *refused),
        "every thread of the team refused: {:?}",
        seen.lock().unwrap()
    );
    assert!(SessionDrive::read_task_is_running(&*listener));
}

/// `run` while a thread waits on the sets of `owners` and turns each at every wait's end.
#[cfg(wz_owners)]
fn turned_beside<T>(
    owners: &mut [crate::engine::owners::HandTurned],
    run: impl FnOnce() -> T,
) -> T {
    let over = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|threads| {
        threads.spawn(|| {
            while !over.load(Ordering::SeqCst) {
                for owner in owners.iter_mut() {
                    owner.wait(1);
                    owner.turn();
                }
            }
        });
        let _over = Ending(&over);
        run()
    })
}

/// A row that left an owner in a long turn, had its link end and another placed in it, and came back
/// to that owner before the turn ended, is taken in as one given anew: the owner's set holds the new
/// link's socket from its next turn on, and what the new peer sends ends its wait. The owners are
/// turned by the test in the order that takes: the first in a callback that stands, the second taking
/// its other face as stuck and seeing that link end, the seat placing a new client's link in the
/// row and giving it back to the first, which holds as few faces as the second. The first is turned
/// once, which reads its share again, and then waits: no turn at a due of the link's hides a socket
/// its set does not hold. CONTROLs: the rows of each owner at each step, and the put of the client whose
/// callback stands heard. Turned red by an owner that reads its share again by the rows alone (`Owned::follow`):
/// the new client's Interest lies unread.
#[cfg(wz_owners)]
#[test]
fn a_row_that_comes_back_with_another_link_is_read_by_the_owner_that_held_the_last() {
    use crate::engine::owners::{HandTurned, PooledSession};

    let quiet = |config: &mut crate::tests::Stated| config.lease_ms = 240_000;
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 3;
        quiet(config);
    });
    let pool = pool_of(2);
    pool.turn_by_hand();
    in_pool(&listener, pool);
    let quiet_client = |id| {
        let mut config = client_config()
            .with(|config| CoopConfig {
                zid: config_zid(id),
                ..config
            })
            .dial(vec![endpoint.clone()]);
        quiet(&mut config);
        Stepped::new(open_with(config))
    };
    let rows_of = |member| -> Vec<usize> {
        let owners = PooledSession::owners(&*listener);
        (0..crate::arena::MAX_FACE_SETS)
            .filter(|&at| owners.owner_of(at) == Some(member))
            .collect()
    };
    let [stands, inside, open] =
        [(); 3].map(|()| Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let heard = Arc::new(AtomicUsize::new(0));
    let (standing, within, opened, count) =
        (stands.clone(), inside.clone(), open.clone(), heard.clone());
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    if standing.swap(false, Ordering::SeqCst) {
                        within.store(true, Ordering::SeqCst);
                        while !opened.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    }
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the listener declares the subscriber");

    // Two faces to the first owner, then one to the second.
    let mut owners = [HandTurned::new(pool, 0), HandTurned::new(pool, 1)];
    let one = core::num::NonZeroUsize::MIN;
    pool.name(Some(one)).expect("within the places");
    let (slow, slow_at) = turned_beside(&mut owners, || {
        let slow = quiet_client(0xc1);
        until_known(&slow);
        until("the first face owned", || rows_of(0).len() == 1);
        (slow, rows_of(0)[0])
    });
    let gone = turned_beside(&mut owners, || {
        let gone = quiet_client(0xc2);
        until_known(&gone);
        until("the second face owned", || rows_of(0).len() == 2);
        gone
    });
    let row = rows_of(0)
        .into_iter()
        .find(|&at| at != slow_at)
        .expect("CONTROL: a row beside the first client's");
    pool.name(core::num::NonZeroUsize::new(2))
        .expect("within the places");
    let _other = turned_beside(&mut owners, || {
        let other = quiet_client(0xc3);
        until_known(&other);
        until("the third face owned", || rows_of(1).len() == 1);
        other
    });
    let [mut first, mut second] = owners;

    // The first owner stands in the first client's callback.
    let _opens = Ending(&open);
    stands.store(true, Ordering::SeqCst);
    put(&slow);
    let turn = std::thread::spawn(move || {
        let stalled = Instant::now() + STALL;
        while !first.wait(1) {
            assert!(Instant::now() < stalled, "STALL: the first client's put");
        }
        first.turn();
        first
    });
    until("the callback standing", || inside.load(Ordering::SeqCst));
    // The second takes its other face, sees that link end and gives the row back to the seat.
    until("the other face taken", || {
        second.wait(1);
        second.turn();
        rows_of(1).contains(&row)
    });
    drop(gone);
    until("the row let go of", || {
        second.wait(1);
        second.turn();
        listener.links_up() == 2 && !rows_of(1).contains(&row)
    });
    // The seat takes a new client in the row and gives it to the first, still in its turn.
    let new = quiet_client(0xc4);
    until("the row back with the first owner", || {
        rows_of(0).contains(&row)
    });
    assert_eq!(heard.load(Ordering::SeqCst), 0, "CONTROL: still standing");

    open.store(true, Ordering::SeqCst);
    let mut first = turn.join().expect("the first owner's turn");
    assert_eq!(heard.load(Ordering::SeqCst), 1, "CONTROL: the slow put");
    first.turn();
    let filter = asking_on(&new, QUIET);
    let stalled = Instant::now() + STALL;
    while !first.wait(1) {
        assert!(
            Instant::now() < stalled,
            "STALL: the new link's input ends its owner's wait"
        );
    }
    turned_beside(core::slice::from_mut(&mut first), || {
        until("the new client to know the subscriber", || {
            !new.write_filter_active(filter)
        });
        put(&new);
        until("the new client's put", || heard.load(Ordering::SeqCst) == 2);
    });
}

/// A callback that marks its wait (`mark_wait_in_callback`) leaves the other face its
/// owner holds to another owner at once, one not in a turn, in a pool two owners wide holding
/// three faces: two of them are one owner's, which a put on each in turn finds by the thread its
/// callback ran on; the first of the two waits in its callback for the second's, which runs on the
/// other owner while the first waits. No owner is made for the wait: the pool's width stands from
/// the open. CONTROL: every put heard, two faces found on one owner, and the mark holds nothing on
/// the test's thread and an owner on the callback's. Turned red by a blocked owner whose other
/// faces no owner takes (`OwnerPool::block_here`, `OwnerPool::take_stuck`): the second face
/// waits out the first callback's bound on the blocked owner.
#[cfg(wz_owners)]
#[test]
fn a_callback_that_marks_its_wait_leaves_its_owners_other_face_to_another() {
    const BOUND: Duration = Duration::from_secs(5);
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 3;
        config.lease_ms = 60_000;
    });
    in_pool(&listener, pool_of(2));
    assert!(
        matches!(listener.mark_wait_in_callback(), CallbackWait::NoOwner),
        "CONTROL: the test's thread is no owner"
    );
    // The engine outlives every callback: the close joins the owners' turns before it goes.
    let at = &*listener as *const Engine as usize;
    let waits = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ran_on = Arc::new(std::sync::Mutex::new(Vec::<usize>::new()));
    let inside = Arc::new(AtomicUsize::new(0));
    let (most, heard, marked) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
    );
    let (waiting, words, calls, highest, count, marks) = (
        waits.clone(),
        ran_on.clone(),
        inside.clone(),
        most.clone(),
        heard.clone(),
        marked.clone(),
    );
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    words.lock().unwrap().push(wz_platform::os::current_word());
                    if !waiting.load(Ordering::SeqCst) {
                        count.fetch_add(1, Ordering::SeqCst);
                        return;
                    }
                    // SAFETY: the listener's engine, alive while its faces are read.
                    let engine = unsafe { &*(at as *const Engine) };
                    let now = calls.fetch_add(1, Ordering::SeqCst) + 1;
                    highest.fetch_max(now, Ordering::SeqCst);
                    let blocked = engine.mark_wait_in_callback();
                    if matches!(blocked, CallbackWait::Marked(_)) {
                        marks.fetch_add(1, Ordering::SeqCst);
                    }
                    let bound = Instant::now() + BOUND;
                    while highest.load(Ordering::SeqCst) < 2 && Instant::now() < bound {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    drop(blocked);
                    calls.fetch_sub(1, Ordering::SeqCst);
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let peers = [
        client(&endpoint, 0xc1),
        client(&endpoint, 0xc2),
        client(&endpoint, 0xc3),
    ];
    for peer in &peers {
        until_known(peer);
    }
    until("every face owned", || {
        listener.takes.faces_owned.load(Ordering::SeqCst) >= 3
    });
    let mut owner_of = Vec::new();
    for (puts, peer) in peers.iter().enumerate() {
        put(peer);
        until("the put heard", || heard.load(Ordering::SeqCst) > puts);
        owner_of.push(*ran_on.lock().unwrap().last().expect("a callback ran"));
    }
    let (first, second) = (0..peers.len())
        .flat_map(|one| (one + 1..peers.len()).map(move |other| (one, other)))
        .find(|&(one, other)| owner_of[one] == owner_of[other])
        .expect("CONTROL: two of three faces on one owner of two");
    waits.store(true, Ordering::SeqCst);
    ran_on.lock().unwrap().clear();
    let before = heard.load(Ordering::SeqCst);
    put(&peers[first]);
    until("the first callback running", || {
        inside.load(Ordering::SeqCst) == 1
    });
    put(&peers[second]);
    until_reporting("both puts heard", &[("listener", &*listener)], || {
        heard.load(Ordering::SeqCst) == before + 2
    });
    drop(peers);
    assert!(
        marked.load(Ordering::SeqCst) >= 1,
        "CONTROL: the callback's mark held its owner"
    );
    assert_eq!(
        most.load(Ordering::SeqCst),
        2,
        "the second callback ran while the first waited"
    );
    let ran = ran_on.lock().unwrap().clone();
    assert_eq!(ran.len(), 2, "both waiting callbacks ran: {ran:?}");
    assert_ne!(
        ran[0], ran[1],
        "the blocked owner's other face ran on another owner"
    );
    assert_eq!(
        listener.takes.rows_stepped_twice.load(Ordering::SeqCst),
        0,
        "no face stepped by two reads at once"
    );
}

/// A callback in a pool one owner wide is refused its mark, told that none may wait, since its wait
/// leaves its owner's other face waiting: no owner is made for it, as the pool's width stands from
/// the open, and the second face's callback runs on the same owner once the first returned. The
/// first callback blocks unmarked at a gate the test opens once the second put is sent. CONTROL:
/// both puts heard, and one owner ran before the wait. Turned red by a mark given to the only owner
/// (`OwnerPool::block_here`), or by an owner made past the width (`OwnerPool::choose`): two run,
/// the second callback runs while the first waits, on a thread of its own.
#[cfg(wz_owners)]
#[test]
fn a_callback_that_marks_its_wait_in_a_pool_one_wide_leaves_its_other_face_to_its_end() {
    let (listener, endpoint) = listening_to_own(|config| {
        config.max_faces = 2;
        config.lease_ms = 60_000;
    });
    let pool = pool_of(1);
    in_pool(&listener, pool);
    // The engine outlives every callback: the close joins the owners' turns before it goes.
    let at = &*listener as *const Engine as usize;
    let ran_on = Arc::new(std::sync::Mutex::new(Vec::<usize>::new()));
    let (inside, most, heard, marked) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
    );
    let (go, gate) = std::sync::mpsc::channel::<()>();
    let gate = std::sync::Mutex::new(gate);
    let (words, calls, highest, count, marks) = (
        ran_on.clone(),
        inside.clone(),
        most.clone(),
        heard.clone(),
        marked.clone(),
    );
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    // SAFETY: the listener's engine, alive while its faces are read.
                    let engine = unsafe { &*(at as *const Engine) };
                    words.lock().unwrap().push(wz_platform::os::current_word());
                    let now = calls.fetch_add(1, Ordering::SeqCst) + 1;
                    highest.fetch_max(now, Ordering::SeqCst);
                    let blocked = engine.mark_wait_in_callback();
                    let none = CallbackWaitRefused::Owners { waits: 0 };
                    if matches!(blocked, CallbackWait::Refused(refused) if refused == none) {
                        marks.fetch_add(1, Ordering::SeqCst);
                        let _ = gate.lock().unwrap().recv_timeout(STALL);
                    }
                    drop(blocked);
                    calls.fetch_sub(1, Ordering::SeqCst);
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    for peer in &peers {
        until_known(peer);
    }
    until("both faces owned", || {
        listener.takes.faces_owned.load(Ordering::SeqCst) >= 2
    });
    assert_eq!(pool.owners_now(), 1, "CONTROL: one owner before the wait");
    put(&peers[0]);
    until("the first callback refused its mark", || {
        marked.load(Ordering::SeqCst) == 1
    });
    put(&peers[1]);
    assert_eq!(
        heard.load(Ordering::SeqCst),
        0,
        "the second callback waits for the first"
    );
    assert_eq!(pool.owners_now(), 1, "no owner made for the wait");
    go.send(()).expect("the first callback waits at its gate");
    let _ = go.send(());
    until_reporting("both puts heard", &[("listener", &*listener)], || {
        heard.load(Ordering::SeqCst) == 2
    });
    drop(peers);
    assert!(
        marked.load(Ordering::SeqCst) >= 1,
        "the callback was refused its mark"
    );
    assert_eq!(most.load(Ordering::SeqCst), 1, "one callback ran at a time");
    let ran = ran_on.lock().unwrap().clone();
    assert_eq!(ran.len(), 2, "both callbacks ran: {ran:?}");
    assert_eq!(ran[0], ran[1], "the second face ran on the blocked owner");
    assert_eq!(
        pool.owners_now(),
        1,
        "the pool's width stood through the wait"
    );
}

/// In the one-lock form `read-team` keeps the read correct and gives no parallel step: the
/// session's lock is held across each step of a link, so the session has one reader and its task
/// one thread, and two peers' callbacks are handed out one after the other. Each callback waits a short while for the other's to begin, and both puts
/// arrive. CONTROL: both puts heard. Turned red by a step of the one-lock form on a second thread
/// beside the first.
#[cfg(all(wz_one_lock, feature = "read-team"))]
#[test]
fn in_the_one_lock_form_a_read_team_hands_two_peers_callbacks_out_in_turn() {
    let (listener, endpoint) = listening(|config| {
        config.max_faces = 2;
        config.lease_ms = 60_000;
    });
    let inside = Arc::new(AtomicUsize::new(0));
    let (most, heard) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (calls, highest, count) = (inside.clone(), most.clone(), heard.clone());
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let now = calls.fetch_add(1, Ordering::SeqCst) + 1;
                    highest.fetch_max(now, Ordering::SeqCst);
                    let waited = Instant::now() + Duration::from_millis(300);
                    while highest.load(Ordering::SeqCst) < 2 && Instant::now() < waited {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    calls.fetch_sub(1, Ordering::SeqCst);
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    for peer in &peers {
        until_known(peer);
    }
    put(&peers[0]);
    put(&peers[1]);
    until("both puts heard", || heard.load(Ordering::SeqCst) == 2);
    drop(peers);
    assert_eq!(heard.load(Ordering::SeqCst), 2, "CONTROL: both puts heard");
    assert_eq!(
        most.load(Ordering::SeqCst),
        1,
        "the one-lock form hands the two callbacks out one after the other"
    );
    let stopping = Instant::now();
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    assert!(
        stopping.elapsed() < Duration::from_secs(5),
        "the team's thread that waits for the seat gives the wait up at the stop"
    );
}

/// A peer's write filter on `key`, which holds the peer's writes back until a subscriber of the
/// other side's on the key is told to it: whether it was told.
#[cfg(all(wz_plans, debug_assertions, feature = "std"))]
fn told_of<'p>(peer: &'p Engine, key: &str) -> impl Fn() -> bool + 'p {
    let filter = filter_on(peer, key);
    move || !peer.write_filter_active(filter)
}

/// A subscriber of `session`'s on `key` that hears nothing it counts.
#[cfg(all(wz_plans, debug_assertions, feature = "std"))]
fn subscribe(session: &Engine, key: &str) {
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_sample: &SampleRef<'_>| {}),
            ),
        )
        .expect("the listener declares the subscriber");
}

/// A KeepAlive the listener's read owes its client while another thread holds the client's face's
/// send place is not written beside that hold: the read tries the place for it and, finding it
/// held, goes on with the KeepAlive owed, so the client, which hears nothing more of the listener,
/// ends the link within the lease. CONTROL: the read sent KeepAlives while the place was free.
/// Turned red by a read whose own writes take no face's place (`DirectSink::sends` left at its
/// default in the form whose faces keep their own places): its KeepAlive reaches the client beside
/// the hold, and the client keeps the link.
#[cfg(all(wz_face_places, debug_assertions, feature = "std"))]
#[test]
fn a_keep_alive_is_not_written_beside_a_hold_of_its_faces_send_place() {
    const LEASE_MS: u64 = 1_000;
    let (listener, endpoint) = listening(|config| config.lease_ms = LEASE_MS);
    let peer = Stepped::new(open_with(
        client_config()
            .with(|config| CoopConfig {
                zid: config_zid(0xc6),
                lease_ms: LEASE_MS,
                ..config
            })
            .dial(vec![endpoint]),
    ));
    until("the client's link up at both ends", || {
        peer.faces_up() == 1 && listener.faces_up() == 1
    });
    let at = (0..crate::arena::MAX_FACE_SETS)
        .find(|&at| listener.holding_the_send_place_of(at, || ()).is_some())
        .expect("the client's face holds its link");
    let engine: &Engine = &listener;
    let sent = engine.takes.keep_alives.load(Ordering::SeqCst);
    until("CONTROL: a KeepAlive sent while the place is free", || {
        engine.takes.keep_alives.load(Ordering::SeqCst) > sent
    });
    std::thread::scope(|scope| {
        let (held_tx, held) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        scope.spawn(move || {
            engine
                .holding_the_send_place_of(at, || {
                    held_tx.send(()).expect("the test waits for the hold");
                    let _ = released.recv_timeout(STALL);
                })
                .expect("the client's face holds its link");
        });
        held.recv().expect("the holder holds the place");
        until("the client to end a link silent past the lease", || {
            peer.faces_up() != 1
        });
        release.send(()).expect("the holder waits to let go");
    });
}

/// Run `beside` while another thread holds the send place of the listener's face at `at`, as a
/// send on that face holds it, and let it go once `beside` returns; the holder's answer, whether
/// it held one. Held once no face's replay is under way: a replay's first turn waits for its
/// face's place on the read task (`Session::replay_face`), which `beside` waits on in turn, while
/// a send of the session's own lets go of the place without the read.
#[cfg(all(wz_plans, debug_assertions, feature = "std"))]
fn holding_place_beside<'s>(
    scope: &'s std::thread::Scope<'s, '_>,
    listener: &'s Engine,
    at: usize,
    beside: impl FnOnce(),
) -> bool {
    until("every face to be told what the session holds", || {
        listener.declarations_synced()
    });
    let (held, holds) = std::sync::mpsc::channel();
    let (go, waits) = std::sync::mpsc::channel::<()>();
    let holder = scope.spawn(move || {
        listener.holding_the_send_place_of(at, || {
            let _ = held.send(());
            let _ = waits.recv();
        })
    });
    holds.recv().expect("the holder holds the place");
    beside();
    let _ = go.send(());
    holder.join().expect("the holder").is_some()
}

/// Run `beside` while another thread holds the send place of the listener's face at `at`, whose link
/// `end` has its peer end, as a send holds it that took the place after the read's step of that end
/// and before the read's look at it: a send that holds the place before holds the step back for its
/// write (`DirectSink::sends`). The look waits until `beside` calls what it is handed, so what
/// `beside` does before is decided with the face still up, and what it does after finds the face
/// gone and its place held. The holder's answer, whether it held one.
#[cfg(all(wz_plans, debug_assertions, feature = "std"))]
fn holding_an_ended_place_beside<'s>(
    scope: &'s std::thread::Scope<'s, '_>,
    listener: &'s Engine,
    at: usize,
    end: impl FnOnce(),
    beside: impl FnOnce(&dyn Fn()),
) -> bool {
    until("every face to be told what the session holds", || {
        listener.declarations_synced()
    });
    let look = super::ended_look::hold_the_ended_look(&listener.takes);
    end();
    look.ended();
    holding_place_beside(scope, listener, at, || beside(&|| look.goes_on()))
}

/// A declaration's leg to one face is written while another face's send place is held: the
/// operation decides under the session's lock, lets it go, and writes each face's leg under that
/// face's own place, so the free face's peer is told while the held face's sender holds on, and
/// the operation returns once the held face's leg is written after its place comes free. The
/// CONTROL is that no peer knew a subscriber before. Turned red by an operation that holds every
/// face's place across its decision (`Session::live_on_link`), which tells neither peer while
/// one place is held.
#[cfg(all(wz_plans, debug_assertions, feature = "std"))]
#[test]
fn a_declarations_leg_to_one_face_is_written_while_another_faces_place_is_held() {
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    until("both faces", || listener.faces_up() == 2);
    let told = [
        told_of(&peers[0], "demo/legs/x"),
        told_of(&peers[1], "demo/legs/x"),
    ];
    let count = || told.iter().filter(|told| told()).count();
    assert_eq!(count(), 0, "CONTROL: no peer knows a subscriber yet");
    std::thread::scope(|scope| {
        let mut declaring = None;
        let held = holding_place_beside(scope, &listener, 0, || {
            let started = scope.spawn(|| subscribe(&listener, "demo/legs/**"));
            until("the free face's peer to be told", || count() == 1);
            assert!(
                !started.is_finished(),
                "the operation waits for the held face's leg alone"
            );
            declaring = Some(started);
        });
        assert!(held, "a client's face holds its link at place 0");
        declaring
            .expect("the declaration began")
            .join()
            .expect("the declaration returns once the held face's leg is written");
    });
    until("the held face's peer to be told", || count() == 2);
}

/// Two declarations decided one after the other reach each face in that order, one face's send
/// place held by another send while both are decided: each peer's matching listeners hear the
/// earlier's subscriber, then the later's, by whatever way the session writes them, and neither
/// declaration returns while the held face is still owed it. The CONTROL is the free face's peer,
/// told each while the other face's place is held. Turned red by a face told out of the order of
/// the decisions, by a free face written behind a held face's place, or by a declaration that
/// returns before the held face is written.
#[cfg(all(
    wz_plans,
    debug_assertions,
    feature = "std",
    feature = "key-matching-listener"
))]
#[test]
fn a_face_is_told_two_declarations_in_the_order_of_their_decisions() {
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    until("both faces", || listener.faces_up() == 2);
    let heard: [Arc<std::sync::Mutex<Vec<char>>>; 2] = Default::default();
    for (peer, heard) in peers.iter().zip(&heard) {
        for (key, tag) in [("demo/order/a", 'a'), ("demo/order/b", 'b')] {
            let into = Arc::clone(heard);
            peer.declare_matching_listener(
                FilterPlane::Subscribers,
                key,
                wz_capi_port::MatchingSink::shared(move |matching| {
                    if matching {
                        into.lock().unwrap().push(tag);
                    }
                }),
                false,
            )
            .expect("the peer declares a matching listener");
        }
    }
    let told = |tag: char| {
        heard
            .iter()
            .filter(|heard| heard.lock().unwrap().contains(&tag))
            .count()
    };
    std::thread::scope(|scope| {
        let mut writers = Vec::new();
        let held = holding_place_beside(scope, &listener, 0, || {
            writers.push(scope.spawn(|| subscribe(&listener, "demo/order/a/**")));
            until("CONTROL: the earlier to reach the free face", || {
                told('a') == 1
            });
            writers.push(scope.spawn(|| subscribe(&listener, "demo/order/b/**")));
            until("CONTROL: the later to reach the free face", || {
                told('b') == 1
            });
            assert!(
                writers.iter().all(|writer| !writer.is_finished()),
                "neither declaration returns while the held face is owed it"
            );
        });
        assert!(held, "a client's face holds its link at place 0");
        for writer in writers {
            writer.join().expect("each declaration returns");
        }
    });
    until("both peers to be told both", || {
        told('a') == 2 && told('b') == 2
    });
    for heard in &heard {
        assert_eq!(
            *heard.lock().unwrap(),
            ['a', 'b'],
            "each peer heard the declarations in the order of their decisions"
        );
    }
}

/// A face that went between an operation's decision and its write is written nothing: what was
/// decided for it, a plan's leg or the change it was owed, meets a place that holds no link and is
/// counted once as reaching no link, while the face that stays is told and the operation returns
/// once the gone face's place comes free (`holding_an_ended_place_beside`). The CONTROL is the face that stays, told while the
/// other's place is held. Turned red by a write made on a link that went (`plan::Leg::is_on`,
/// `FaceGate::link`), by one not counted, or by a face held up by another face's place.
#[cfg(all(wz_plans, debug_assertions, feature = "std"))]
#[test]
fn a_write_to_a_face_that_went_before_it_reaches_no_link() {
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    let mut peers = vec![Some(client(&endpoint, 0xc1)), Some(client(&endpoint, 0xc2))];
    until("both faces", || listener.faces_up() == 2);
    let key = "demo/gone/x";
    let filters: Vec<wz_capi_port::FilterId> = peers
        .iter()
        .map(|peer| filter_on(peer.as_ref().expect("the peer stands"), key))
        .collect();
    let told = |peers: &[Option<Stepped>], at: usize| {
        peers[at]
            .as_ref()
            .is_some_and(|peer| !peer.write_filter_active(filters[at]))
    };
    let off_link = listener.takes.writes_off_link.load(Ordering::SeqCst);
    std::thread::scope(|scope| {
        let mut declaring = None;
        // The first client's link was taken into the first row.
        let gone = peers[0].take();
        let held = holding_an_ended_place_beside(
            scope,
            &listener,
            0,
            || drop(gone),
            |look| {
                declaring = Some(scope.spawn(|| subscribe(&listener, "demo/gone/**")));
                until("CONTROL: the free face's peer to be told", || {
                    told(&peers, 1)
                });
                // The gone peer's leg is still to be written.
                look();
                until("the held face to go", || listener.faces_up() == 1);
            },
        );
        assert!(held, "a client's face holds its link at place 0");
        declaring
            .expect("the declaration began")
            .join()
            .expect("the declaration returns once the gone face's place is free");
    });
    assert_eq!(
        listener.takes.writes_off_link.load(Ordering::SeqCst) - off_link,
        1,
        "the gone face's write reached no link, counted once"
    );
}

/// A link taken while a send holds the parts of the last link of the first free row is taken into
/// the next free row, the read waiting for no send: the face whose place is held goes, its row
/// still holding that link's parts, so it is not a free place yet (`Session::row_for`), and the
/// next client's link is taken into the second row and comes up while the first is still held.
/// The CONTROL is the first client's face up at the first row. Turned red by a taking that waits
/// for the held place (the next client never up while it is held), one that writes the link in the
/// held row (no row passed over), or one that refuses the link though a row is free.
#[cfg(all(wz_plans, debug_assertions, feature = "std"))]
#[test]
fn a_link_taken_while_a_send_holds_the_first_rows_last_parts_takes_the_next_row() {
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    let first = client(&endpoint, 0xc1);
    until("CONTROL: the first face", || listener.faces_up() == 1);
    let passed = listener.takes.rows_passed_over.load(Ordering::SeqCst);
    std::thread::scope(|scope| {
        let mut second = None;
        let held = holding_an_ended_place_beside(
            scope,
            &listener,
            0,
            || drop(first),
            |look| {
                look();
                until("the held face to go", || listener.faces_up() == 0);
                second = Some(client(&endpoint, 0xc2));
                until(
                    "the next client's face up while the first row is held",
                    || listener.faces_up() == 1,
                );
                assert!(
                    listener.takes.rows_passed_over.load(Ordering::SeqCst) > passed,
                    "the row holding the last link's parts passed over"
                );
            },
        );
        assert!(held, "the first client's face holds its link at place 0");
        drop(second);
    });
}

/// A get's leg to a face that went between the decision and the write is taken back by the face's
/// place: the get counts the staying face's leg alone as issued, is answered by it, and ends once,
/// at that face's Final, with no Final owed by the gone face's place. The CONTROL is the staying
/// face's reply. Turned red by a written-faces report that counts a leg its link never took
/// (`GetSend::told` from the request's write), by a write that waits for the held place before it
/// goes to the free one's peer (`Session::request_pass`), or by a gone face's place left owed in the get's
/// row, which keeps the get standing until its deadline.
#[cfg(all(wz_plans, debug_assertions, feature = "std"))]
#[test]
fn a_gets_leg_to_a_face_that_went_before_its_write_is_taken_back_by_place() {
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    let (mut peers, asked) = answering_peers(&endpoint);
    until("both peers' queryables heard", || {
        listener.peers_answering("demo/back/x") == 2
    });
    let (issued, leg) = std::thread::scope(|scope| {
        let mut asking = None;
        // The first client's link was taken into the first row.
        let gone = peers[0].take();
        let held = holding_an_ended_place_beside(
            scope,
            &listener,
            0,
            || drop(gone),
            |look| {
                asking = Some(scope.spawn(|| ask(&*listener, "demo/back/x", &remote_get(), None)));
                until("the free face's peer to be asked", || {
                    asked[1].load(Ordering::SeqCst) > 0
                });
                // The gone peer's leg is still to be written.
                look();
                until("the held face to go", || listener.faces_up() == 1);
            },
        );
        assert!(held, "a client's face holds its link at place 0");
        asking
            .expect("the get began")
            .join()
            .expect("the get returns once the gone face's place is free")
    });
    assert_eq!(issued, Ok(1), "the staying face's leg alone is issued");
    until("the get to end", || leg.lock().unwrap().ended);
    assert_eq!(
        super::get::errors_after(&leg.lock().unwrap().replies),
        (1, vec![&b"Link lost"[..]]),
        "CONTROL: the staying face's reply, then that the other's link was lost"
    );
    assert_eq!(leg.lock().unwrap().minted, 1, "one callback, ended once");
    assert_eq!(
        asked
            .iter()
            .map(|asked| asked.load(Ordering::SeqCst))
            .sum::<usize>(),
        1,
        "the gone face's peer was asked nothing"
    );
}

/// Two clients of `endpoint`, each answering a get on `demo/back/**` with one reply, and how many
/// gets each was asked.
#[cfg(all(wz_plans, debug_assertions, feature = "std"))]
fn answering_peers(endpoint: &str) -> ([Option<Stepped>; 2], [Arc<AtomicUsize>; 2]) {
    let peers = [Some(client(endpoint, 0xc1)), Some(client(endpoint, 0xc2))];
    let asked: [Arc<AtomicUsize>; 2] = Default::default();
    for (peer, asked) in peers.iter().zip(&asked) {
        let asked = Arc::clone(asked);
        let peer = peer.as_ref().expect("the peer stands");
        peer.declare_entity_on_wire(
            "demo/back/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Any,
                false,
                false,
                crate::tests::answering(&peer.0, move |query, out| {
                    asked.fetch_add(1, Ordering::SeqCst);
                    out.send(AnswerParts::keyed(query.keyexpr, b"b"))
                        .expect("a reply on the query's key");
                }),
            ),
        )
        .expect("the engine has queryables in this build");
    }
    (peers, asked)
}

/// A get's request goes to the face whose place comes free first while another's stays held,
/// though both were held at its first pass and the free one comes later in the table. CONTROL:
/// the first pass found both places held. Turned red by a pass after the first that waits for each
/// held place in the order of the table (`Session::request_pass` waiting while two are held),
/// which waits on the first while the second is free.
#[cfg(all(
    wz_request_after_take,
    not(wz_send_lock),
    debug_assertions,
    feature = "std"
))]
#[test]
fn a_gets_request_goes_to_the_place_that_comes_free_first_while_another_stays_held() {
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    let (_peers, asked) = answering_peers(&endpoint);
    until("both peers' queryables heard", || {
        listener.peers_answering("demo/back/x") == 2
    });
    let total = || {
        asked
            .iter()
            .map(|asked| asked.load(Ordering::SeqCst))
            .sum::<usize>()
    };
    let (issued, _leg) = std::thread::scope(|scope| {
        let mut asking = None;
        let held = holding_place_beside(scope, &listener, 0, || {
            let tried = listener.takes.place_tries.load(Ordering::SeqCst);
            let both = holding_place_beside(scope, &listener, 1, || {
                asking = Some(scope.spawn(|| ask(&*listener, "demo/back/x", &remote_get(), None)));
                until("the first pass to find both places held", || {
                    listener.takes.place_tries.load(Ordering::SeqCst) >= tried + 2
                });
                assert_eq!(
                    total(),
                    0,
                    "CONTROL: no peer was asked while both were held"
                );
            });
            assert!(both, "a client's face holds its link at place 1");
            until("the peer at the place let go of to be asked", || {
                total() == 1
            });
        });
        assert!(held, "a client's face holds its link at place 0");
        asking
            .expect("the get began")
            .join()
            .expect("the get returns once both places are free")
    });
    assert_eq!(issued, Ok(2), "both faces' legs are issued");
    until("both peers to be asked", || total() == 2);
}

/// The CPU time of the calling thread, in microseconds.
#[cfg(all(
    unix,
    wz_request_after_take,
    not(wz_send_lock),
    debug_assertions,
    feature = "std"
))]
fn thread_cpu_us() -> u64 {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `now` is a timespec the call writes, and the clock is one every POSIX host has.
    let read = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut now) };
    assert_eq!(read, 0, "the thread's CPU clock reads");
    u64::try_from(now.tv_sec).unwrap_or(0) * 1_000_000
        + u64::try_from(now.tv_nsec).unwrap_or(0) / 1_000
}

/// A get's request that finds two places held for a second waits for them at a look's pace and
/// spends far less of a CPU than the second on its tries: a tenth at most. CONTROL: it tried the
/// places again while both were held. Turned red by a pass that tries the held places again with
/// no pause between its tries (`Session::request_pass` spinning alone).
#[cfg(all(
    unix,
    wz_request_after_take,
    not(wz_send_lock),
    debug_assertions,
    feature = "std"
))]
#[test]
fn a_gets_request_behind_two_held_places_spends_little_cpu_waiting() {
    const HELD: Duration = Duration::from_secs(1);
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    let (_peers, asked) = answering_peers(&endpoint);
    until("both peers' queryables heard", || {
        listener.peers_answering("demo/back/x") == 2
    });
    let (spent_us, tries) = std::thread::scope(|scope| {
        let mut asking = None;
        let mut tries = 0;
        let held = holding_place_beside(scope, &listener, 0, || {
            let both = holding_place_beside(scope, &listener, 1, || {
                let tried = listener.takes.place_tries.load(Ordering::SeqCst);
                asking = Some(scope.spawn(|| {
                    let began = thread_cpu_us();
                    let _ = ask(&*listener, "demo/back/x", &remote_get(), None);
                    thread_cpu_us() - began
                }));
                std::thread::sleep(HELD);
                tries = listener.takes.place_tries.load(Ordering::SeqCst) - tried;
            });
            assert!(both, "a client's face holds its link at place 1");
        });
        assert!(held, "a client's face holds its link at place 0");
        let spent = asking
            .expect("the get began")
            .join()
            .expect("the get returns once both places are free");
        (spent, tries)
    });
    assert!(
        tries > 2,
        "CONTROL: the places were tried again while held ({tries} tries)"
    );
    let held_us = u64::try_from(HELD.as_micros()).unwrap_or(u64::MAX);
    assert!(
        spent_us * 10 < held_us,
        "the get spent {spent_us} us of CPU over {held_us} us held"
    );
    until("both peers to be asked", || {
        asked.iter().all(|asked| asked.load(Ordering::SeqCst) == 1)
    });
}

/// A peer's get whose one face went between the decision and the request's write asks nobody: the
/// session passes over a face whose link ended before the write, as over one whose link ended
/// under its send, so the get is answered as one that reached nobody and ends before it returns,
/// and is not refused for a link the face no longer holds. The CONTROL is the same get on that
/// face while it keeps its link and refuses the message at its write, which is the link's refusal
/// (`Refusal::Unavailable`). Turned red by a leg written on no link told to the get as one its
/// link refused (`SendTo::told_no_link`).
#[cfg(all(wz_plans, debug_assertions, feature = "std"))]
#[test]
fn a_peers_get_whose_one_face_went_before_its_write_asks_nobody() {
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    let peer = client(&endpoint, 0xc1);
    peer.declare_entity_on_wire(
        "demo/went/**",
        WireKey::literal(),
        None,
        wz_capi_port::ListenerAsk::queryable(
            Locality::Any,
            false,
            false,
            crate::tests::answering(&peer.0, |_query, _out| {}),
        ),
    )
    .expect("the engine has queryables in this build");
    until("the peer's queryable heard", || {
        listener.peers_answering("demo/went/x") == 1
    });
    // The face at place 0 refuses the get's message at its write and keeps its link.
    listener.takes.refuse_own_at.store(1, Ordering::SeqCst);
    let (refused, leg) = ask(&*listener, "demo/went/x", &remote_get(), None);
    listener.takes.refuse_own_at.store(0, Ordering::SeqCst);
    assert_eq!(
        refused,
        Err(wz_capi_port::Refusal::Unavailable),
        "CONTROL: the link's refusal"
    );
    assert!(
        leg.lock().unwrap().ended,
        "CONTROL: the refused get ended before it returned"
    );
    assert_eq!(listener.faces_up(), 1, "CONTROL: the face kept its link");

    let waits = listener.takes.plan_place_waits.load(Ordering::SeqCst);
    let off_link = listener.takes.writes_off_link.load(Ordering::SeqCst);
    let (issued, leg) = std::thread::scope(|scope| {
        let mut asking = None;
        let held = holding_an_ended_place_beside(
            scope,
            &listener,
            0,
            || drop(peer),
            |look| {
                asking = Some(scope.spawn(|| ask(&*listener, "demo/went/y", &remote_get(), None)));
                until("the get's writer to wait for the face's place", || {
                    listener.takes.plan_place_waits.load(Ordering::SeqCst) > waits
                });
                // The get's leg to the face is still to be written.
                look();
                until("the face to go", || listener.faces_up() == 0);
            },
        );
        assert!(held, "the client's face holds its link at place 0");
        asking
            .expect("the get began")
            .join()
            .expect("the get returns once the face's place is free")
    });
    assert_eq!(
        listener.takes.writes_off_link.load(Ordering::SeqCst) - off_link,
        1,
        "the face's leg reached no link"
    );
    assert_eq!(issued, Ok(0), "the get asked nobody");
    assert!(
        leg.lock().unwrap().ended,
        "the get ended before it returned"
    );
}

/// A get's leg the request's write finds refused while its face keeps its link is taken back by the
/// write's report alone, by the face's place: no loss of the face clears that place, so only the
/// report (`GetSend::told`, then `SessionTables::settle_get_issue`) lets the get end at the other
/// face's Final, long before its deadline; the get counts the other face's leg alone, ends once,
/// and the refused face's peer is asked nothing. The CONTROL is both faces still up after. Turned
/// red by a refused write left unreported (the get then stands until its deadline, past the wait),
/// or by a leg counted issued that its link refused.
// A plan's write, and the request's write after the take under each face's own place, are told
// no refusal by the test's, so the face keeps its link; the send lock's write reads it as its
// link's own, which ends the link where a refusal excludes.
#[cfg(all(wz_plans, debug_assertions, feature = "std"))]
#[test]
fn a_gets_leg_refused_at_its_write_is_taken_back_by_the_report_with_the_face_kept() {
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    let asked: [Arc<AtomicUsize>; 2] = Default::default();
    for (peer, asked) in peers.iter().zip(&asked) {
        let asked = Arc::clone(asked);
        peer.declare_entity_on_wire(
            "demo/kept/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Any,
                false,
                false,
                crate::tests::answering(&peer.0, move |query, out| {
                    asked.fetch_add(1, Ordering::SeqCst);
                    out.send(wz_session_core::query_sink::AnswerParts::keyed(
                        query.keyexpr,
                        b"k",
                    ))
                    .expect("a reply on the query's key");
                }),
            ),
        )
        .expect("the engine has queryables in this build");
    }
    until("both peers' queryables heard", || {
        listener.peers_answering("demo/kept/x") == 2
    });
    // The link of the face at place 0 refuses the get's message at its write.
    listener.takes.refuse_own_at.store(1, Ordering::SeqCst);
    // A deadline past the wait's bound: a leg left owed would keep the get standing past it.
    let mut opts = remote_get();
    opts.timeout_ms = 60_000;
    let (issued, leg) = ask(&*listener, "demo/kept/x", &opts, None);
    listener.takes.refuse_own_at.store(0, Ordering::SeqCst);
    assert_eq!(issued, Ok(1), "the other face's leg alone is issued");
    until("the get to end at the other face's Final", || {
        leg.lock().unwrap().ended
    });
    let leg = leg.lock().unwrap();
    assert_eq!(
        super::get::errors_after(&leg.replies),
        (1, vec![&b"Link full"[..]]),
        "the other face's reply, then that a peer was not asked"
    );
    assert_eq!(leg.minted, 1, "one callback, ended once");
    assert_eq!(
        asked
            .iter()
            .map(|asked| asked.load(Ordering::SeqCst))
            .sum::<usize>(),
        1,
        "the refused face's peer was asked nothing"
    );
    assert_eq!(
        listener.faces_up(),
        2,
        "CONTROL: both faces kept their links"
    );
}

/// A get's report names each face the get was asked of by the face's peer, with what became of
/// its send: the face whose link refused the message at its write after the hold (a plan's, or
/// the send lock's) is reported refused, and the other face's send taken, the walk having noted
/// both as decided. The CONTROL is the other face's reply. Turned red by an
/// entry left as its decision noted it once the write refused its send (`ReportedLegs::settle`
/// after the write), or by a face noted under another face's peer.
#[cfg(all(
    any(wz_plans, wz_send_lock),
    debug_assertions,
    feature = "std",
    feature = "link-report"
))]
#[test]
fn a_gets_report_names_the_link_that_refused_its_send_and_the_link_that_took_it() {
    use wz_session_core::link_report::LinkOutcome;
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    let ids = [0xc1, 0xc2];
    let peers = ids.map(|id| client(&endpoint, id));
    let asked: [Arc<AtomicUsize>; 2] = Default::default();
    for (peer, asked) in peers.iter().zip(&asked) {
        let asked = Arc::clone(asked);
        peer.declare_entity_on_wire(
            "demo/report/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Any,
                false,
                false,
                crate::tests::answering(&peer.0, move |query, out| {
                    asked.fetch_add(1, Ordering::SeqCst);
                    out.send(AnswerParts::keyed(query.keyexpr, b"r"))
                        .expect("a reply on the query's key");
                }),
            ),
        )
        .expect("the engine has queryables in this build");
    }
    until("both peers' queryables heard", || {
        listener.peers_answering("demo/report/x") == 2
    });
    // The link of the face at place 0 refuses the get's message at its write.
    listener.takes.refuse_own_at.store(1, Ordering::SeqCst);
    let reported = super::get::Reported::with_room(4);
    let opts: wz_session_core::query_options::QueryOptionsOf<'_> = remote_get();
    let (issued, leg) = ask(
        &*listener,
        "demo/report/x",
        &opts.with_link_report(&reported),
        None,
    );
    listener.takes.refuse_own_at.store(0, Ordering::SeqCst);
    assert_eq!(issued, Ok(1), "the other face's leg alone is issued");
    until("the get to end", || leg.lock().unwrap().ended);
    assert_eq!(
        super::get::errors_after(&leg.lock().unwrap().replies).0,
        1,
        "CONTROL: the other face's reply"
    );
    let entries = reported.entries();
    assert_eq!(entries.len(), 2, "one entry for each face: {entries:?}");
    assert_eq!(reported.past_room(), 0);
    let of = |outcome: fn(&LinkOutcome) -> bool| {
        entries
            .iter()
            .filter(|entry| outcome(&entry.2))
            .map(|entry| entry.1)
            .collect::<Vec<_>>()
    };
    // The peer asked nothing is the one behind the refusing link.
    let refused_peer = asked
        .iter()
        .position(|asked| asked.load(Ordering::SeqCst) == 0)
        .expect("one peer was asked nothing");
    assert_eq!(
        of(|outcome| matches!(outcome, LinkOutcome::Refused(_))),
        vec![config_zid(ids[refused_peer])],
        "the refusing link, by its peer"
    );
    assert_eq!(
        of(|outcome| *outcome == LinkOutcome::Sent),
        vec![config_zid(ids[1 - refused_peer])],
        "the link that took the send, by its peer"
    );
}

/// A peer's write filter on `key` ([`told_of`]), by its id.
#[cfg(all(wz_plans, debug_assertions, feature = "std"))]
fn filter_on(peer: &Engine, key: &str) -> wz_capi_port::FilterId {
    peer.declare_write_filter(
        FilterPlane::Subscribers,
        key,
        &WireKey::literal(),
        Some(InterestAsk {
            mapping_id: 0,
            suffix: Some(key),
            aggregate: false,
        }),
        Locality::Remote,
        None,
    )
    .expect("the peer declares a write filter")
    .id
}

/// Where reads do not run beside each other, the read task gives the reader's seat up with its
/// run: once the task stops, a program's step sits in the seat and reads the links itself, and the
/// put after it is heard by that step. CONTROL: the put before the stop is heard by the read task.
/// Turned red by a task that keeps the seat past its run (`ReaderBody::run`), whose step after the
/// stop is refused the seat (`seat_refusals` moved) and waits on no link.
#[cfg(not(wz_leaders))]
#[test]
fn a_step_after_the_read_task_stops_takes_the_seat() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 300;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc5);
    until_known(&peer);
    put(&peer);
    until("CONTROL: the put heard by the read task", || {
        heard.load(Ordering::SeqCst) == 1
    });
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    let refused = listener.takes.seat_refusals.load(Ordering::SeqCst);
    let polls = listener.takes.polls.load(Ordering::SeqCst);
    SessionDrive::step_once(&*listener, 10).expect("a step once the task stopped");
    assert_eq!(
        listener.takes.seat_refusals.load(Ordering::SeqCst),
        refused,
        "the step after the stop sits in the seat: the task gave it up"
    );
    assert!(
        listener.takes.polls.load(Ordering::SeqCst) > polls,
        "it waits on the links itself"
    );
    put(&peer);
    for _ in 0..200 {
        if heard.load(Ordering::SeqCst) == 2 {
            break;
        }
        SessionDrive::step_once(&*listener, 10).expect("the session stays open");
    }
    assert_eq!(
        heard.load(Ordering::SeqCst),
        2,
        "the put after the stop heard by the program's steps"
    );
    drop(peer);
}

/// A program's reads wait for input as the read task's passes do: a run of puts read by
/// a loop of the program's steps, with no read task, is waited for past a look, one wait so for
/// every two puts at least. Turned red by a step whose wait owes the session a look at every
/// pass, or, where reads lead and follow each other, by a give-back that owes the session a turn
/// (`Timing::left_due_us` reading the rows given back).
#[test]
fn the_programs_steps_wait_past_a_look_across_reads() {
    const PUTS: usize = 40;
    let listener = open_with(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa2),
                idle_wait_ms: 1_000,
                lease_ms: 60_000,
                ..config
            })
            .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
    );
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            QUIET,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let stop = std::sync::atomic::AtomicBool::new(false);
    let waited = std::thread::scope(|scope| {
        // The steps end with the test's thread however it leaves the scope: a failed wait below
        // fails the test instead of leaving the scope waiting for them.
        let _ending = Ending(&stop);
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
        let before = read(&takes.waits_past_look);
        for n in 1..=PUTS {
            put(&peer);
            until("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
        }
        let counted = read(&takes.waits_past_look) - before;
        stop.store(true, Ordering::SeqCst);
        stepping.join().expect("the program's steps");
        drop(peer);
        counted
    });
    SessionDrive::close(&*listener);
    assert!(
        waited * 2 >= PUTS,
        "{waited} waits past a look for {PUTS} batches"
    );
}

/// A reach of a face's slot made while the read task waits for that face's input takes the slot at
/// once, where reads lead and follow each other (the one reader of a session keeps every slot to
/// itself from its seat): the task, or the thread of its team that owns the face (`owners`), holds a face's slot
/// across the step of the face, not across its wait, so
/// the reach returns long before the task's bound, and the put after it is heard. CONTROL: the
/// reach finds the client's face. Turned red by a wait that holds the slots of the faces it waits
/// on (`Session::pump`'s held slot in a session that listens), which keeps the reach for the
/// task's bound, or by a pass that does not give the slot back, which hears no put.
#[cfg(all(wz_leaders, any(feature = "time-base", feature = "query")))]
#[test]
fn a_reach_of_a_faces_slot_beside_the_read_task_is_not_held_by_its_wait() {
    let (listener, endpoint) = listening_under(reading_concurrently(), |config| {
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
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
        )
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc6);
    until_known(&peer);
    until("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    #[cfg(not(wz_owners))]
    until("the read task waiting", || in_quiet_wait(&listener));
    // Where the team's threads own the faces, the face's owner waits on its set instead.
    #[cfg(wz_owners)]
    until_reporting(
        "the face's owner waiting",
        &[("listener", &listener)],
        || owning(&listener) && owners_waiting(&listener) == listener.owners_holding(),
    );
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

/// An open reads the process's runtime variable before it reserves anything, so past one the
/// process's pool holds what it read and reads it no more; a pool no open read reads it at once.
/// CONTROL: that fresh pool. Turned red by an open that does not read the variable
/// (`Session::assemble`).
#[cfg(wz_owners)]
#[test]
fn an_open_reads_the_processs_runtime_variable_before_it_goes_on() {
    use crate::engine::owners::{OwnerPool, PROCESS};
    use std::sync::atomic::AtomicBool;

    let read = AtomicBool::new(false);
    let fresh: &'static OwnerPool = Box::leak(Box::new(OwnerPool::new()));
    let _ = fresh.configure(|| {
        read.store(true, Ordering::SeqCst);
        Ok(None)
    });
    assert!(
        read.swap(false, Ordering::SeqCst),
        "CONTROL: a pool no open read"
    );
    let (listener, _) = listening(|_| {});
    let _ = PROCESS.configure(|| {
        read.store(true, Ordering::SeqCst);
        Ok(None)
    });
    assert!(
        !read.load(Ordering::SeqCst),
        "the open read the variable first"
    );
    drop(listener);
}

/// A key the listener on a path hears on a link outside the path, whose callback blocks.
#[cfg(all(feature = "link-tasks", wz_owners))]
const BLOCKING: &str = "demo/blocking/x";

/// The name of the path [`listening_on_a_path`] bundles its port under.
#[cfg(all(feature = "link-tasks", wz_owners))]
const OWN_PATH: &str = "own";

/// [`listening_to_own`] whose port's links are bundled under the path [`OWN_PATH`], which asks
/// the tasks `tasks` (`link-tasks`), with the endpoint it is bound to. `tune` states what a
/// test changes.
#[cfg(all(feature = "link-tasks", wz_owners))]
fn listening_on_a_path(
    tasks: wz_session_core::link_settings::PathTasks,
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> (Stepped, String) {
    listening_on_a_path_under(reading_concurrently(), tasks, tune)
}

/// [`listening_on_a_path`] of a session under `policy`.
#[cfg(all(feature = "link-tasks", wz_owners))]
fn listening_on_a_path_under(
    policy: SessionPolicy,
    tasks: wz_session_core::link_settings::PathTasks,
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> (Stepped, String) {
    use wz_session_core::link_settings::{LinkSettings, LinkStatements};

    let config = listener_config(tune);
    let port = config
        .listens()
        .first()
        .expect("the listener's port")
        .clone();
    let mut statements = LinkStatements::new();
    statements
        .state_path(OWN_PATH, &[port.as_str()], LinkSettings::default(), tasks)
        .expect("a path of the listener's port");
    let engine = Engine::open_made_in(
        super::host_links(super::LOOPBACK, wz_runtime_posix::host::TcpDial::DEFAULT)
            .waited_by_owner(),
        wz_runtime_posix::host::Clock,
        wz_runtime_posix::host::Entropy,
        config.stating(statements),
        policy,
        crate::OpenKeyIds::none(),
        crate::arena::OpenStorage {
            memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
            plan: crate::arena::PlanFrom::config(),
        },
    )
    .expect("the session opens");
    stepped_listener(engine)
}

/// The tasks of a path whose links a task of its own reads.
#[cfg(all(feature = "link-tasks", wz_owners))]
const RECEIVE: wz_session_core::link_settings::PathTasks =
    wz_session_core::link_settings::PathTasks {
        receive: true,
        ..wz_session_core::link_settings::PathTasks::NONE
    };

/// The threads the callbacks of a subscriber of `session`'s on `key` ran on.
#[cfg(all(feature = "link-tasks", wz_owners))]
type Threads = Arc<std::sync::Mutex<std::collections::BTreeSet<usize>>>;

/// Declare a subscriber of `session`'s on `key` that counts what it hears and notes the
/// thread each callback runs on.
#[cfg(all(feature = "link-tasks", wz_owners))]
fn hearing_on_threads(session: &Engine, key: &str) -> (Arc<AtomicUsize>, Threads) {
    let heard = Arc::new(AtomicUsize::new(0));
    let threads: Threads = Arc::default();
    let (count, into) = (heard.clone(), threads.clone());
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    into.lock().unwrap().insert(wz_platform::os::current_word());
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    (heard, threads)
}

/// One put from `peer` heard by the subscriber counting in `heard`.
#[cfg(all(feature = "link-tasks", wz_owners))]
fn put_heard(peer: &Engine, heard: &AtomicUsize) {
    let before = heard.load(Ordering::SeqCst);
    put(peer);
    until("the put heard", || heard.load(Ordering::SeqCst) > before);
}

/// A path that asks a receive task has its links read by a task of its own: the session counts
/// it and names it as the path, the face of a client's link taken on the path's port is the
/// task's and no owner of the pool's, and the subscriber's callback for the client's puts runs on
/// the task's thread. CONTROL: the same listener with no path gives the face to the pool. Turned
/// red by a path's face given to the pool (`Session::give_owner`), a link placed with no path
/// (`PathTaskTable::place`), or a path task the read task's start does not start
/// (`Session::start_path_tasks`).
#[cfg(all(feature = "link-tasks", wz_owners))]
#[test]
fn path_task_reads_its_links_and_no_owner_of_the_pool_does() {
    let (plain, plain_endpoint) = listening_to_own(|config| {
        config.zid = config_zid(0xa2);
        config.lease_ms = 60_000;
    });
    let (plain_heard, _) = hearing_on_threads(&plain, QUIET);
    let plain_peer = client_to_own(&plain_endpoint, 0xc2);
    until_known(&plain_peer);
    until_reporting(
        "CONTROL: the face owned by the pool",
        &[("plain", &plain)],
        || {
            put_heard(&plain_peer, &plain_heard);
            plain.owners_holding() > 0
        },
    );
    assert!(
        path_task_names(&plain).is_empty(),
        "CONTROL: no path, no task"
    );
    drop(plain_peer);
    drop(plain);

    let (listener, endpoint) = listening_on_a_path(RECEIVE, |config| config.lease_ms = 60_000);
    assert_eq!(path_task_names(&listener), [c"own"]);
    let (heard, threads) = hearing_on_threads(&listener, QUIET);
    let peer = client_to_own(&endpoint, 0xc1);
    until_known(&peer);
    // The seat reads a face until it is up and quiet, and hands it on then.
    until_reporting(
        "the path's face owned by its task",
        &[("listener", &listener)],
        || {
            put_heard(&peer, &heard);
            listener.rows_of_path_task(0) == 1
        },
    );
    threads.lock().unwrap().clear();
    for _ in 0..3 {
        put_heard(&peer, &heard);
    }
    let task = listener.path_task_thread(0);
    assert_ne!(task, 0, "the path's task runs");
    assert_eq!(
        *threads.lock().unwrap(),
        std::collections::BTreeSet::from([task]),
        "the path's puts are heard on its task's thread"
    );
    assert_eq!(
        listener.owners_holding(),
        0,
        "no owner of the pool holds a face"
    );
    drop(peer);
}

/// A callback that blocks on a link outside a path delays none of the path's: while the
/// listener's subscriber on a key its dialled link brings blocks, a client's puts on the path's
/// port are heard, each by the path's task. CONTROL: the blocking callback has begun and not
/// returned when the path's puts are heard. Turned red by a path's face read by the thread that
/// blocks (`Session::give_path`), or a path task that waits on more than its own faces.
#[cfg(all(feature = "link-tasks", wz_owners))]
#[test]
fn path_task_is_delayed_by_no_callback_blocked_outside_its_path() {
    use std::sync::{Condvar, Mutex};

    let (other, other_endpoint) = listening_to_own(|config| {
        config.zid = config_zid(0xb1);
        config.lease_ms = 60_000;
    });
    let (listener, endpoint) = listening_on_a_path(RECEIVE, |config| {
        config.lease_ms = 60_000;
        config.set_dial(vec![other_endpoint.clone()]);
    });
    // Entered, and released: the callback waits for the release, up to STALL.
    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let held = gate.clone();
    listener
        .declare_entity_on_wire(
            BLOCKING,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let (state, told) = &*held;
                    let mut state = state.lock().unwrap();
                    state.0 = true;
                    told.notify_all();
                    let _ = told
                        .wait_timeout_while(state, STALL, |state| !state.1)
                        .unwrap();
                }),
            ),
        )
        .expect("the listener declares the blocking subscriber");
    let (heard, threads) = hearing_on_threads(&listener, QUIET);
    let peer = client_to_own(&endpoint, 0xc1);
    until_known(&peer);
    until_reporting(
        "the path's face owned by its task",
        &[("listener", &listener)],
        || {
            put_heard(&peer, &heard);
            listener.rows_of_path_task(0) == 1
        },
    );
    until_known_on(&other, BLOCKING);
    put_on(&other, BLOCKING);
    {
        let (state, told) = &*gate;
        let state = state.lock().unwrap();
        let (state, _) = told
            .wait_timeout_while(state, STALL, |state| !state.0)
            .unwrap();
        assert!(state.0, "CONTROL: the blocking callback began");
    }
    threads.lock().unwrap().clear();
    for _ in 0..3 {
        put_heard(&peer, &heard);
    }
    {
        let (state, told) = &*gate;
        let mut state = state.lock().unwrap();
        assert!(!state.1, "CONTROL: the blocking callback has not returned");
        state.1 = true;
        told.notify_all();
    }
    assert_eq!(
        *threads.lock().unwrap(),
        std::collections::BTreeSet::from([listener.path_task_thread(0)]),
        "the path's puts are heard on its task's thread"
    );
    drop(peer);
    drop(listener);
    drop(other);
}

/// A path's lease task sends its links' keep-alives while the path's read blocks in a callback: a
/// client of a listener that says a short lease keeps its link across a callback of the path's
/// that blocks for two of those leases, and the listener's KeepAlives go on meanwhile; the
/// session's task doors name the task after its path. CONTROL: the blocking callback began and has
/// not returned when the KeepAlives are counted, and the same listener whose path asks no lease
/// task loses the client's link while the callback blocks. Turned red by a lease task the read
/// task's start does not start (`Session::start_path_tasks`), one that reaches no link of its path
/// (`Session::path_lease_turn`), or one that waits past the tick of a link that came up
/// (`Session::ring_path_leases`).
#[cfg(all(feature = "link-tasks", wz_owners))]
#[test]
fn path_task_lease_keeps_the_peers_while_the_paths_read_blocks() {
    use std::sync::{Condvar, Mutex};

    for lease_apart in [false, true] {
        let tasks = wz_session_core::link_settings::PathTasks {
            lease_apart,
            ..RECEIVE
        };
        #[cfg_attr(not(feature = "lease-beside-read"), allow(unused_mut))]
        let mut policy = reading_concurrently();
        // The session's own lease task would keep the link of the CONTROL's path too.
        #[cfg(feature = "lease-beside-read")]
        policy
            .select_lease_beside_read(wz_session_core::policy::LeaseBesideRead::Off)
            .expect("the build's domain holds it");
        let (listener, endpoint) =
            listening_on_a_path_under(policy, tasks, |config| config.lease_ms = 900);
        let mut names = vec![c"own"];
        names.extend(lease_apart.then_some(c"own/lease"));
        assert_eq!(path_task_names(&listener), names);
        // Entered, and released: the callback waits for the release, up to STALL.
        let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
        let held = gate.clone();
        listener
            .declare_entity_on_wire(
                BLOCKING,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                        let (state, told) = &*held;
                        let mut state = state.lock().unwrap();
                        state.0 = true;
                        told.notify_all();
                        let _ = told
                            .wait_timeout_while(state, STALL, |state| !state.1)
                            .unwrap();
                    }),
                ),
            )
            .expect("the listener declares the blocking subscriber");
        let (heard, _) = hearing_on_threads(&listener, QUIET);
        let peer = Stepped::new(open_with_under(
            client_config()
                .with(|config| CoopConfig {
                    zid: config_zid(0xc1),
                    lease_ms: 60_000,
                    ..config
                })
                .dial(vec![endpoint.clone()]),
            reading_concurrently(),
        ));
        until_known(&peer);
        until_reporting(
            "the path's face owned by its task",
            &[("listener", &listener)],
            || {
                put_heard(&peer, &heard);
                listener.rows_of_path_task(0) == 1
            },
        );
        until_known_on(&peer, BLOCKING);
        put_on(&peer, BLOCKING);
        {
            let (state, told) = &*gate;
            let state = state.lock().unwrap();
            let (state, _) = told
                .wait_timeout_while(state, STALL, |state| !state.0)
                .unwrap();
            assert!(state.0, "CONTROL: the blocking callback began");
        }
        if lease_apart {
            let sent = keep_alives(&listener);
            until(
                "six KeepAlives while the callback blocks, or a face lost",
                || keep_alives(&listener) >= sent + 6 || peer.faces_up() != 1,
            );
            assert_eq!(
                peer.faces_up(),
                1,
                "the lease the listener said ran out while the path's read blocked"
            );
        } else {
            until(
                "CONTROL: the client's link lost while the path's read blocks",
                || peer.faces_up() != 1,
            );
        }
        {
            let (state, told) = &*gate;
            let mut state = state.lock().unwrap();
            assert!(!state.1, "CONTROL: the blocking callback has not returned");
            state.1 = true;
            told.notify_all();
        }
        drop(peer);
        drop(listener);
    }
}

/// A path that asks a dispatch task beside its receive task runs its subscribers' callbacks on a
/// thread of its own, named `<path>/dispatch`, in the order the client put the samples; while a
/// callback blocks, the bytes waiting reach the lane's bound and the path's read waits for the task
/// to catch up, and once the callback returns every sample the client put is heard, in order.
/// CONTROL: the same listener whose path asks no dispatch task runs the callbacks on the receive
/// task's thread, and its read never waits for one. Turned red by a Push of the path handed where
/// it is read (`Session::dispatch_sample`), a read that does not wait for the lane
/// (`Session::wait_dispatched`), or a lane that loses or reorders what waited beside it
/// (`Session::run_dispatch`).
#[cfg(all(feature = "link-dispatch", wz_owners))]
#[test]
fn path_task_dispatch_runs_the_callbacks_apart_and_holds_back_the_read() {
    use std::sync::{Condvar, Mutex};

    /// The puts the CONTROL makes while its callback blocks.
    const CONTROL_PUTS: u32 = 8;
    /// The most puts the dispatched run makes before its read waits.
    const MOST_PUTS: u32 = 2_000;
    for dispatch in [false, true] {
        let tasks = wz_session_core::link_settings::PathTasks {
            dispatch_bytes: core::num::NonZeroUsize::new(96).filter(|_| dispatch),
            ..RECEIVE
        };
        let (listener, endpoint) = listening_on_a_path(tasks, |config| config.lease_ms = 60_000);
        let mut names = vec![c"own"];
        names.extend(dispatch.then_some(c"own/dispatch"));
        assert_eq!(path_task_names(&listener), names);
        // Entered, and released: the first callback waits for the release, up to STALL.
        let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
        let heard: Arc<Mutex<Vec<(usize, u32)>>> = Arc::default();
        let (held, into) = (gate.clone(), heard.clone());
        listener
            .declare_entity_on_wire(
                BLOCKING,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let n = <[u8; 4]>::try_from(sample.payload)
                            .map_or(u32::MAX, u32::from_le_bytes);
                        into.lock()
                            .unwrap()
                            .push((wz_platform::os::current_word(), n));
                        let (state, told) = &*held;
                        let mut state = state.lock().unwrap();
                        if !state.0 {
                            state.0 = true;
                            told.notify_all();
                            let _ = told
                                .wait_timeout_while(state, STALL, |state| !state.1)
                                .unwrap();
                        }
                    }),
                ),
            )
            .expect("the listener declares the blocking subscriber");
        let (quiet, _) = hearing_on_threads(&listener, QUIET);
        let peer = Stepped::new(open_with_under(
            client_config()
                .with(|config| CoopConfig {
                    zid: config_zid(0xc2),
                    lease_ms: 60_000,
                    ..config
                })
                .dial(vec![endpoint.clone()]),
            reading_concurrently(),
        ));
        until_known(&peer);
        until_reporting(
            "the path's face owned by its task",
            &[("listener", &listener)],
            || {
                put_heard(&peer, &quiet);
                listener.rows_of_path_task(0) == 1
            },
        );
        until_known_on(&peer, BLOCKING);
        let opts = remote().with_congestion_control(CongestionControl::Block);
        let put_n = |n: u32| {
            peer.publish_on_wire_all(BLOCKING, &WireKey::literal(), &n.to_le_bytes(), &opts)
                .expect("a put the link carries");
        };
        put_n(0);
        {
            let (state, told) = &*gate;
            let state = state.lock().unwrap();
            let (state, _) = told
                .wait_timeout_while(state, STALL, |state| !state.0)
                .unwrap();
            assert!(state.0, "CONTROL: the blocking callback began");
        }
        let waits = || listener.takes.dispatch_waits.load(Ordering::SeqCst);
        // The dispatched run puts until its read waits; the CONTROL, a few while its read blocks.
        let more = |puts: u32| {
            if dispatch {
                waits() == 0
            } else {
                puts < CONTROL_PUTS
            }
        };
        let mut puts = 1;
        while more(puts) {
            assert!(
                puts < MOST_PUTS,
                "the path's read went on past its dispatch task's bound"
            );
            put_n(puts);
            puts += 1;
            std::thread::sleep(Duration::from_millis(1));
        }
        if !dispatch {
            assert_eq!(
                waits(),
                0,
                "CONTROL: a path with no dispatch task waits for none"
            );
        }
        {
            let (state, told) = &*gate;
            let mut state = state.lock().unwrap();
            assert!(!state.1, "CONTROL: the blocking callback has not returned");
            state.1 = true;
            told.notify_all();
        }
        until_reporting("every put heard", &[("listener", &listener)], || {
            heard.lock().unwrap().len() >= puts as usize
        });
        let heard = heard.lock().unwrap();
        let order: Vec<u32> = heard.iter().map(|(_, n)| *n).collect();
        assert_eq!(
            order,
            (0..puts).collect::<Vec<_>>(),
            "heard once each, in order"
        );
        let hands = if dispatch { c"own/dispatch" } else { c"own" };
        let thread = listener.path_task_thread(path_door(&listener, hands));
        assert_ne!(thread, 0, "the task that hands the samples runs");
        assert!(
            heard.iter().all(|(on, _)| *on == thread),
            "every callback ran on {}",
            if dispatch {
                "the dispatch task"
            } else {
                "CONTROL: the receive task"
            }
        );
        drop(heard);
        drop(peer);
        drop(listener);
    }
}

/// A path whose dispatch lane admits one sample at once and refuses what it has no room for
/// (`reject`): while the first callback blocks, every later put of the client is refused and
/// counted, the path's read never waits for the task, and once the callback returns the lane takes
/// the next put again. Turned red by a lane admitted under `block` whatever the path states
/// (`Session::dispatch_sample`), a lane bounded by the session's events rather than the path's
/// (`DispatchHeld::of`), a refusal left uncounted (`Session::dispatch_dropped`), or a link's facts that
/// read another place's path (`Session::face_link_facts_at`).
#[cfg(all(feature = "link-dispatch", wz_owners))]
#[test]
fn path_task_dispatch_refuses_and_counts_past_its_events_and_never_holds_back_the_read() {
    use std::sync::{Condvar, Mutex};
    use wz_session_core::policy::SubscriberOverload;

    /// The puts the client makes while the first callback blocks.
    const PUTS: u32 = 24;
    let tasks = wz_session_core::link_settings::PathTasks {
        dispatch_bytes: core::num::NonZeroUsize::new(4_096),
        dispatch_events: core::num::NonZeroUsize::new(1),
        dispatch_overload: SubscriberOverload::Reject,
        ..RECEIVE
    };
    let (listener, endpoint) = listening_on_a_path(tasks, |config| config.lease_ms = 60_000);
    assert_eq!(path_task_names(&listener), [c"own", c"own/dispatch"]);
    assert_eq!(listener.dispatch_dropped(), 0);
    // Entered, and released: the first callback waits for the release, up to STALL.
    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let heard: Arc<Mutex<Vec<u32>>> = Arc::default();
    let (held, into) = (gate.clone(), heard.clone());
    listener
        .declare_entity_on_wire(
            BLOCKING,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let n =
                        <[u8; 4]>::try_from(sample.payload).map_or(u32::MAX, u32::from_le_bytes);
                    into.lock().unwrap().push(n);
                    let (state, told) = &*held;
                    let mut state = state.lock().unwrap();
                    if !state.0 {
                        state.0 = true;
                        told.notify_all();
                        let _ = told
                            .wait_timeout_while(state, STALL, |state| !state.1)
                            .unwrap();
                    }
                }),
            ),
        )
        .expect("the listener declares the blocking subscriber");
    let (quiet, _) = hearing_on_threads(&listener, QUIET);
    let peer = Stepped::new(open_with_under(
        client_config()
            .with(|config| CoopConfig {
                zid: config_zid(0xc3),
                lease_ms: 60_000,
                ..config
            })
            .dial(vec![endpoint.clone()]),
        reading_concurrently(),
    ));
    until_known(&peer);
    until_reporting(
        "the path's face owned by its task",
        &[("listener", &listener)],
        || {
            put_heard(&peer, &quiet);
            listener.rows_of_path_task(0) == 1
        },
    );
    until_known_on(&peer, BLOCKING);
    let opts = remote().with_congestion_control(CongestionControl::Block);
    let put_n = |n: u32| {
        peer.publish_on_wire_all(BLOCKING, &WireKey::literal(), &n.to_le_bytes(), &opts)
            .expect("a put the link carries");
    };
    put_n(0);
    {
        let (state, told) = &*gate;
        let state = state.lock().unwrap();
        let (state, _) = told
            .wait_timeout_while(state, STALL, |state| !state.0)
            .unwrap();
        assert!(state.0, "CONTROL: the blocking callback began");
    }
    for n in 1..=PUTS {
        put_n(n);
    }
    until_reporting(
        "every put past the first refused",
        &[("listener", &listener)],
        || listener.dispatch_dropped() == u64::from(PUTS),
    );
    // The listener's one link, the first of its rows, whose face no dial's place is.
    #[cfg(feature = "link-facts")]
    {
        let (_, _, facts) = listener.face_link_facts_at(0).expect("the client's link");
        assert_eq!(facts.dispatch_dropped, u64::from(PUTS));
        assert!(listener.face_link_facts_at(1).is_none(), "CONTROL: one row");
    }
    // What a lane let go of is in the session's counts apart from every other cause.
    #[cfg(feature = "session-counts")]
    {
        let counts = listener.session_counts().expect("the session is open");
        assert_eq!(
            (
                counts.messages_dropped,
                counts.dispatch_dropped,
                counts.unread_key_dropped
            ),
            (0, u64::from(PUTS), 0)
        );
    }
    assert_eq!(
        listener.takes.dispatch_waits.load(Ordering::SeqCst),
        0,
        "the path's read waited for a lane that refuses"
    );
    {
        let (state, told) = &*gate;
        let mut state = state.lock().unwrap();
        assert!(!state.1, "CONTROL: the blocking callback has not returned");
        state.1 = true;
        told.notify_all();
    }
    let after = PUTS + 1;
    until_reporting(
        "the put after the release heard",
        &[("listener", &listener)],
        || {
            if !heard.lock().unwrap().contains(&after) {
                put_n(after);
                std::thread::sleep(Duration::from_millis(20));
            }
            heard.lock().unwrap().contains(&after)
        },
    );
    let heard = heard.lock().unwrap();
    assert_eq!(heard.first(), Some(&0));
    assert!(
        heard.iter().all(|n| *n == 0 || *n == after),
        "a refused put was heard: {heard:?}"
    );
    // A put after the release that met the head not yet completed is refused and counted too.
    assert!(listener.dispatch_dropped() >= u64::from(PUTS));
    drop(heard);
    drop(peer);
    drop(listener);
}

/// The names of the tasks of `session`'s paths, in the order its doors have them: all it counts but
/// its own lease task, which is no path's.
#[cfg(all(feature = "link-tasks", wz_owners))]
fn path_task_names(session: &Engine) -> Vec<&core::ffi::CStr> {
    (0..session.path_task_count())
        .filter_map(|door| session.path_task_name(door))
        .filter(|name| *name != c"lease")
        .collect()
}

/// The door of `session`'s task named `name` ([`Engine::path_task_name`]).
#[cfg(all(feature = "link-tasks", wz_owners))]
fn path_door(session: &Engine, name: &core::ffi::CStr) -> usize {
    (0..session.path_task_count())
        .find(|door| session.path_task_name(*door) == Some(name))
        .expect("the session names the task")
}

/// A path bundles dialled endpoints as it bundles a listener's port: a session that dials four
/// peers, two of them under the path `pair` (which asks a lease task too) and one under the path
/// `one`, gives each path's faces to that path's task, whose thread runs the callbacks of their
/// puts, and the fourth peer's face to an owner of the pool. CONTROL: the fourth peer's puts are
/// heard on neither path's thread. Turned red by a dialled link placed with no path or with
/// another's (`PathTaskTable::place` given the dialled endpoint's text), or a path of several
/// endpoints whose task holds one of them alone.
#[cfg(all(feature = "link-tasks", wz_owners))]
#[test]
fn path_task_reads_the_dialled_links_it_bundles_one_or_several() {
    use std::collections::BTreeSet;
    use wz_session_core::link_settings::{LinkSettings, LinkStatements, PathTasks};

    let peers: Vec<(Stepped, String)> = (0..4u8)
        .map(|n| {
            listening_to_own(|config| {
                config.zid = config_zid(0xd1 + n);
                config.lease_ms = 60_000;
            })
        })
        .collect();
    let endpoints: Vec<String> = peers.iter().map(|(_, at)| at.clone()).collect();
    let config = listener_config(|config| {
        config.zid = config_zid(0xa3);
        config.lease_ms = 60_000;
        config.set_dial(endpoints.clone());
        // Each endpoint a peer of its own, so every one is dialled and none is an alternative.
        config.dial_set = crate::DialSet::Every;
    });
    let mut statements = LinkStatements::new();
    statements
        .state_path(
            "pair",
            &[endpoints[0].as_str(), endpoints[1].as_str()],
            LinkSettings::default(),
            PathTasks {
                lease_apart: true,
                ..RECEIVE
            },
        )
        .expect("a path of two dialled endpoints");
    statements
        .state_path(
            "one",
            &[endpoints[2].as_str()],
            LinkSettings::default(),
            RECEIVE,
        )
        .expect("a path of one dialled endpoint");
    let engine = Engine::open_made_in(
        super::host_links(super::LOOPBACK, wz_runtime_posix::host::TcpDial::DEFAULT)
            .waited_by_owner(),
        wz_runtime_posix::host::Clock,
        wz_runtime_posix::host::Entropy,
        config.stating(statements),
        reading_concurrently(),
        crate::OpenKeyIds::none(),
        crate::arena::OpenStorage {
            memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
            plan: crate::arena::PlanFrom::config(),
        },
    )
    .expect("the session opens");
    let (dialler, _) = stepped_listener(engine);
    assert_eq!(
        path_task_names(&dialler),
        [c"pair", c"one", c"pair/lease"],
        "two receive tasks and one lease task"
    );
    let pair = path_door(&dialler, c"pair");
    let one = path_door(&dialler, c"one");
    let lease = path_door(&dialler, c"pair/lease");
    let (heard, threads) = hearing_on_threads(&dialler, QUIET);
    for (peer, _) in &peers {
        until_known(peer);
    }
    until_reporting(
        "each path's faces owned by its task, the fourth by the pool",
        &[("dialler", &dialler)],
        || {
            for (peer, _) in &peers {
                put_heard(peer, &heard);
            }
            dialler.rows_of_path_task(pair) == 2
                && dialler.rows_of_path_task(one) == 1
                && dialler.owners_holding() > 0
        },
    );
    let (pair_thread, one_thread) = (
        dialler.path_task_thread(pair),
        dialler.path_task_thread(one),
    );
    assert!(
        pair_thread != 0 && one_thread != 0,
        "both receive tasks run"
    );
    assert_ne!(pair_thread, one_thread, "each path has a task of its own");
    until("the pair's lease task runs", || {
        dialler.path_task_thread(lease) != 0
    });
    let heard_on = |peer: &Engine| {
        threads.lock().unwrap().clear();
        for _ in 0..3 {
            put_heard(peer, &heard);
        }
        threads.lock().unwrap().clone()
    };
    assert_eq!(heard_on(&peers[0].0), BTreeSet::from([pair_thread]));
    assert_eq!(heard_on(&peers[1].0), BTreeSet::from([pair_thread]));
    assert_eq!(heard_on(&peers[2].0), BTreeSet::from([one_thread]));
    let outside = heard_on(&peers[3].0);
    assert!(
        !outside.contains(&pair_thread) && !outside.contains(&one_thread),
        "CONTROL: a link of no path is read by neither path's task"
    );
    drop(dialler);
    drop(peers);
}

/// A droppable put that finds a face's send place held by a hold of the session's own (a read's
/// look or step, a placing, an operation's leg) waits for the place and is sent once it is let go
/// of: no such hold drops a put. So it is behind another send, which waits for no room with the
/// place held; in a build whose sends wait there (`wz_put_marks`) the pico profile drops it on
/// that face at once, counted lost on its link, and it goes on as sent. Each put
/// is made on a thread of its own while this thread holds the place; its finding the place held is
/// the witness that the hold is let go of only after. CONTROL: a put with the place free is heard.
/// Turned red by a droppable leg dropped at a held place (`Session::place_in_turn`), or, where
/// sends wait in place, by one that does not read the row's mark (`Session::behind_held_place`)
/// or a publish's leg that leaves the row unmarked (`Session::face_leg`).
#[cfg(all(wz_face_places, debug_assertions, feature = "std"))]
#[test]
fn a_droppable_put_waits_out_the_sessions_own_hold_of_a_faces_place() {
    use std::sync::mpsc;

    const KEY: &str = "demo/held/face";
    let (listener, endpoint) = listening(|_| {});
    let peer = client(&endpoint, 0xc1);
    until("the face", || listener.faces_up() == 1);
    let heard = Arc::new(AtomicUsize::new(0));
    {
        let heard = Arc::clone(&heard);
        peer.declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    heard.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the peer declares the subscriber");
    }
    until_known_on(&listener, KEY);
    let engine: &Engine = &listener;
    let droppable = || {
        engine.publish_on_wire_all(
            KEY,
            &WireKey::literal(),
            b"q",
            &remote().with_congestion_control(CongestionControl::Drop),
        )
    };
    assert!(
        droppable().is_ok(),
        "CONTROL: a put with the place free is sent"
    );
    until("CONTROL: the peer to hear it", || {
        heard.load(Ordering::SeqCst) == 1
    });

    std::thread::scope(|scope| {
        let (answered, answer) = mpsc::channel();
        let found = engine.takes.puts_found_held.load(Ordering::SeqCst);
        engine
            .holding_the_send_place_of_as_its_read(0, || {
                scope.spawn(move || {
                    let _ = answered.send(droppable());
                });
                until("the put to find the face's place held", || {
                    engine.takes.puts_found_held.load(Ordering::SeqCst) > found
                });
                assert!(
                    answer.try_recv().is_err(),
                    "the put waits while the session's own hold has the place"
                );
            })
            .expect("the client's face holds its link at the first place");
        let sent = answer
            .recv_timeout(STALL)
            .expect("the put returns once the place is let go of");
        assert!(
            sent.is_ok(),
            "a put behind the session's own hold is sent, not dropped: {sent:?}"
        );
    });
    until(
        "the peer to hear the put made behind the session's hold",
        || heard.load(Ordering::SeqCst) == 2,
    );

    #[cfg(wz_put_marks)]
    std::thread::scope(|scope| {
        let (answered, answer) = mpsc::channel();
        let dropped = engine
            .holding_the_send_place_of(0, || {
                scope.spawn(move || {
                    let _ = answered.send(droppable());
                });
                answer.recv_timeout(STALL)
            })
            .expect("the client's face holds its link at the first place");
        assert_eq!(
            dropped,
            Ok(Ok(0)),
            "behind a publish's send the pico profile drops the put at once, on that link alone"
        );
        #[cfg(feature = "link-facts")]
        assert_eq!(
            wz_capi_port::SessionApi::session_link_counts(engine).messages_lost_this_life,
            1,
            "and the link counts it"
        );
    });
}

/// How long zenoh's router waits for room to push a message that may not be dropped before it
/// closes the link it could not push to (`commons/zenoh-config/src/defaults.rs` @
/// `wait_before_close: 5000000,`): the longest a client may leave its link unread while its
/// peer has input for it, or that peer ends the link.
const PEER_BLOCK_BOUND: Duration = Duration::from_secs(5);

/// The puts a subscriber of the tests below was handed, each its payload and when it arrived, shared
/// between the subscriber's callback and the test that reads them.
type HeardPuts = Arc<std::sync::Mutex<Vec<(Vec<u8>, Instant)>>>;

/// A client whose peer puts back to back, each put waiting for room, payloads cycling from a few
/// bytes to a message past its batch, sent in fragments, is handed every put whole and in order,
/// and its read never leaves the link unread for as long as zenoh's router waits for room before it
/// closes the link ([`PEER_BLOCK_BOUND`]). The client is the reader here, as a client below a router
/// is, and its read task is the thread that drains its link. What the run took and its longest
/// silence are printed as measures. CONTROL: a put heard before the run. Turned red by a read task
/// that waits on its link for a bound of its own while the stream holds the rest of a batch, or
/// that leaves its link while a fragment's message is under way.
#[test]
fn a_client_drains_a_peers_back_to_back_puts_of_every_size_without_a_silence_a_router_ends() {
    const PUTS: usize = 200;
    const KEY: &str = "demo/quiet/drain";
    let largest = wz_session_core::caps::PICO_FRAG_MAX_BYTES - 256;
    let sizes = [16, 200, 1400.min(largest), largest];
    let payload = |index: usize| {
        let mut bytes =
            vec![u8::try_from(index % 251).expect("below 251"); sizes[index % sizes.len()]];
        bytes[..2].copy_from_slice(&u16::try_from(index).expect("a put's index").to_le_bytes());
        bytes
    };
    let (listener, endpoint) = listening(|_| {});
    let reader = client(&endpoint, 0xc6);
    let heard: HeardPuts = Arc::default();
    let into = heard.clone();
    reader
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.payload.to_vec(), Instant::now()));
                }),
            ),
        )
        .expect("the client declares the subscriber");
    let count = || heard.lock().unwrap().len();
    until_known_on(&listener, KEY);
    put_on(&listener, KEY);
    until("CONTROL: a put heard", || count() == 1);
    heard.lock().unwrap().clear();

    let opts = remote().with_congestion_control(CongestionControl::Block);
    let started = Instant::now();
    for index in 0..PUTS {
        listener
            .publish_on_wire_all(KEY, &WireKey::literal(), &payload(index), &opts)
            .expect("a put that waits for room is sent");
    }
    let sent_in = started.elapsed();
    until_reporting(
        "every put heard",
        &[("client", &reader), ("listener", &listener)],
        || count() == PUTS,
    );
    let heard = heard.lock().unwrap();
    let mut last = started;
    let mut silence = Duration::ZERO;
    for (_, at) in heard.iter() {
        silence = silence.max(at.saturating_duration_since(last));
        last = *at;
    }
    std::eprintln!(
        "MEASURED: {PUTS} puts sent in {sent_in:?}, the last heard {:?} after the first sent, \
         the longest silence {silence:?}",
        last.saturating_duration_since(started)
    );
    let torn: Vec<usize> = (0..PUTS)
        .filter(|&index| heard[index].0 != payload(index))
        .collect();
    assert_eq!(
        torn,
        Vec::<usize>::new(),
        "puts not handed whole and in order"
    );
    assert!(
        silence < PEER_BLOCK_BOUND,
        "the client left its link unread for {silence:?} while its peer had input for it"
    );
}

/// [`a_client_drains_a_peers_back_to_back_puts_of_every_size_without_a_silence_a_router_ends`]
/// both ways at once: the client and its peer each put to the other back to back on a thread of
/// their own, each put waiting for room, while each session's read task drains its link. A put
/// that waits for room and the read of the same session then wait on the same link at once, as a
/// client's do below a router that forwards the other client's puts to it. Every put of each side
/// is handed to the other whole and in order, and neither read leaves its link unread for as long
/// as a router waits for room before it closes the link ([`PEER_BLOCK_BOUND`]). What the run took
/// and each side's longest silence are printed as measures. Turned red by a read that a send of its
/// own session waiting for room keeps from its link.
#[test]
fn two_sessions_putting_to_each_other_at_once_each_drain_their_link_without_a_silence_a_router_ends(
) {
    const PUTS: usize = 2000;
    const KEY: [&str; 2] = ["demo/quiet/both/a", "demo/quiet/both/b"];
    let largest = wz_session_core::caps::PICO_FRAG_MAX_BYTES - 256;
    let sizes = [16, 200, 1400.min(largest), largest];
    let payload = move |index: usize| {
        let mut bytes =
            vec![u8::try_from(index % 251).expect("below 251"); sizes[index % sizes.len()]];
        bytes[..2].copy_from_slice(&u16::try_from(index).expect("a put's index").to_le_bytes());
        bytes
    };
    let (listener, endpoint) = listening(|_| {});
    let dialler = client(&endpoint, 0xc7);
    let sides: [&Engine; 2] = [&listener, &dialler];
    let heard: [HeardPuts; 2] = Default::default();
    for (at, side) in sides.iter().enumerate() {
        let into = heard[at].clone();
        side.declare_entity_on_wire(
            KEY[at ^ 1],
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.payload.to_vec(), Instant::now()));
                }),
            ),
        )
        .expect("each side declares its subscriber");
    }
    let count = |at: usize| heard[at].lock().unwrap().len();
    for at in 0..2 {
        until_known_on(sides[at], KEY[at]);
        put_on(sides[at], KEY[at]);
        until("CONTROL: a put heard", || count(at ^ 1) == 1);
    }
    for side in &heard {
        side.lock().unwrap().clear();
    }

    let opts = remote().with_congestion_control(CongestionControl::Block);
    let started = Instant::now();
    let sent_in: Vec<Duration> = std::thread::scope(|scope| {
        let putters: Vec<_> = (0..2)
            .map(|at| {
                let (side, opts) = (sides[at], &opts);
                scope.spawn(move || {
                    for index in 0..PUTS {
                        side.publish_on_wire_all(
                            KEY[at],
                            &WireKey::literal(),
                            &payload(index),
                            opts,
                        )
                        .expect("a put that waits for room is sent");
                    }
                    started.elapsed()
                })
            })
            .collect();
        putters
            .into_iter()
            .map(|putter| putter.join().expect("a putter"))
            .collect()
    });
    until_reporting(
        "every put heard both ways",
        &[("listener", &listener), ("client", &dialler)],
        || count(0) == PUTS && count(1) == PUTS,
    );
    for at in 0..2 {
        let heard = heard[at].lock().unwrap();
        let mut last = started;
        let mut silence = Duration::ZERO;
        for (_, when) in heard.iter() {
            silence = silence.max(when.saturating_duration_since(last));
            last = *when;
        }
        std::eprintln!(
            "MEASURED: side {at}: the other's {PUTS} puts sent in {:?}, the last heard {:?} \
             after the first sent, the longest silence {silence:?}",
            sent_in[at ^ 1],
            last.saturating_duration_since(started)
        );
        let torn: Vec<usize> = (0..PUTS)
            .filter(|&index| heard[index].0 != payload(index))
            .collect();
        assert_eq!(
            torn,
            Vec::<usize>::new(),
            "side {at}: puts not handed whole and in order"
        );
        assert!(
            silence < PEER_BLOCK_BOUND,
            "side {at} left its link unread for {silence:?} while its peer had input for it"
        );
    }
}

/// What a thread has of all that a program may state of one, read back on the thread itself.
#[cfg(all(
    wz_owners,
    feature = "task-attributes",
    target_os = "linux",
    target_env = "gnu"
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ThreadHas {
    /// Its name, NUL-ended.
    name: [u8; crate::THREAD_NAME_BYTES],
    /// Its own nice value.
    nice: i32,
    /// The first 64 CPUs it may run on.
    cpus: u64,
    /// Its stack in MiB, to the nearest: the host counts its guard in some versions.
    stack_mib: usize,
}

#[cfg(all(
    wz_owners,
    feature = "task-attributes",
    target_os = "linux",
    target_env = "gnu"
))]
impl ThreadHas {
    /// What the calling thread has.
    fn here() -> Self {
        let mut name = [0u8; crate::THREAD_NAME_BYTES];
        // SAFETY: the calling thread's own handle and a buffer of the length passed.
        let read =
            unsafe { libc::pthread_getname_np(libc::pthread_self(), name.as_mut_ptr().cast(), 16) };
        assert_eq!(read, 0, "the thread's name is read");
        // SAFETY: no memory; the calling thread's own number.
        let nice = unsafe {
            let thread = libc::syscall(libc::SYS_gettid);
            libc::getpriority(libc::PRIO_PROCESS, thread as libc::id_t)
        };
        // SAFETY: a zeroed set is a valid one, which the call writes for the calling thread.
        let cpus = unsafe {
            let mut set: libc::cpu_set_t = core::mem::zeroed();
            let read = libc::sched_getaffinity(0, core::mem::size_of_val(&set), &mut set);
            assert_eq!(read, 0, "the thread's CPUs are read");
            (0..64usize)
                .filter(|&cpu| libc::CPU_ISSET(cpu, &set))
                .fold(0, |mask, cpu| mask | (1u64 << cpu))
        };
        // SAFETY: the call makes the attribute object of the calling thread, which is read once
        // and destroyed.
        let stack = unsafe {
            let mut attributes: libc::pthread_attr_t = core::mem::zeroed();
            let read = libc::pthread_getattr_np(libc::pthread_self(), &mut attributes);
            assert_eq!(read, 0, "the thread's attributes are read");
            let mut stack = 0usize;
            libc::pthread_attr_getstacksize(&attributes, &mut stack);
            libc::pthread_attr_destroy(&mut attributes);
            stack
        };
        Self {
            name,
            nice,
            cpus,
            stack_mib: (stack + (1 << 19)) >> 20,
        }
    }

    /// The attributes that state all four of it.
    fn stated(&self) -> crate::ThreadAttributes {
        let end = self.name.iter().position(|&byte| byte == 0);
        crate::ThreadAttributes {
            stack_bytes: self.stack_mib << 20,
            affinity: self.cpus,
            priority: Some(crate::ThreadPriority {
                policy: crate::SchedulingPolicy::System,
                level: self.nice,
            }),
            name: crate::ThreadName::new(&self.name[..end.expect("a NUL ends the name")])
                .expect("printable and short"),
        }
    }

    /// Whether each of `threads` has what this one names: a stack of its size or a larger one, as
    /// the host may give a thread the stack an ended one left.
    fn is_had_by(&self, threads: &[Self]) -> bool {
        threads.iter().all(|has| {
            has.stack_mib >= self.stack_mib
                && Self {
                    stack_mib: self.stack_mib,
                    ..*has
                } == *self
        })
    }

    /// This one with another name, `nicer` nice levels lower a priority, the CPUs `cpus`, and a
    /// stack of `stack_mib`.
    fn but(&self, name: &[u8], nicer: i32, cpus: u64, stack_mib: usize) -> Self {
        let mut named = [0u8; crate::THREAD_NAME_BYTES];
        named[..name.len()].copy_from_slice(name);
        Self {
            name: named,
            nice: (self.nice + nicer).min(19),
            cpus,
            stack_mib,
        }
    }
}

/// The callbacks of a subscriber of one session, each of which notes what its thread has and
/// returns once as many as the test asked for are in one at once: so each of them runs on a
/// thread of its own.
#[cfg(all(
    wz_owners,
    feature = "task-attributes",
    target_os = "linux",
    target_env = "gnu"
))]
#[derive(Default)]
struct CallsAtOnce {
    entered: AtomicUsize,
    returned: AtomicUsize,
    goal: AtomicUsize,
    had: std::sync::Mutex<Vec<ThreadHas>>,
}

#[cfg(all(
    wz_owners,
    feature = "task-attributes",
    target_os = "linux",
    target_env = "gnu"
))]
impl CallsAtOnce {
    /// Those of a subscriber of `session`'s on `key`.
    fn on(session: &Engine, key: &str) -> Arc<Self> {
        let calls = Arc::new(Self::default());
        let called = calls.clone();
        session
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        called.had.lock().unwrap().push(ThreadHas::here());
                        called.entered.fetch_add(1, Ordering::SeqCst);
                        until("the other callbacks begun", || {
                            called.entered.load(Ordering::SeqCst)
                                >= called.goal.load(Ordering::SeqCst)
                        });
                        called.returned.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        calls
    }

    /// What the threads had that the callbacks of one put on `key` from each of `peers` ran on,
    /// all of them in one at once.
    fn of_a_put_each(&self, peers: &[Stepped], key: &str) -> Vec<ThreadHas> {
        self.had.lock().unwrap().clear();
        let goal = self.goal.load(Ordering::SeqCst) + peers.len();
        self.goal.store(goal, Ordering::SeqCst);
        for peer in peers {
            put_on(peer, key);
        }
        until("every peer's put heard", || {
            self.returned.load(Ordering::SeqCst) == goal
        });
        self.had.lock().unwrap().clone()
    }
}

/// `session`'s read task started again as the program states it from here on.
#[cfg(all(
    wz_owners,
    feature = "task-attributes",
    target_os = "linux",
    target_env = "gnu"
))]
fn restarted_with(session: &Engine, attributes: crate::ThreadAttributes) {
    SessionDrive::stop_read_task(session).expect("the read task stops");
    session
        .set_read_task_attributes(attributes)
        .expect("the host takes what is stated");
    SessionDrive::start_read_task(session).expect("the host starts the threads stated");
}

/// Every thread that runs a session's callbacks has all that the program stated of its read task,
/// whatever another session states: two peers' callbacks are in one at once, each on a thread of
/// the name, the nice value, the CPU and the stack stated, on two sessions that state each
/// otherwise and beside one that states nothing, whose callbacks run on the process's owners. A
/// session stopped, told other attributes and started again runs its callbacks with those, and
/// one told the host's gives its faces to the owners again, those it left ended meanwhile.
/// CONTROL: the sessions gave their faces to the owners before anything was stated. Turned red by a
/// session that states attributes and gives its faces to the pool (`Session::start_reader`,
/// `Session::give_owner`), or that keeps the pool's owners for a read it makes itself
/// (`OwnerPool::close_owners` at its start).
#[cfg(all(
    wz_owners,
    feature = "task-attributes",
    target_os = "linux",
    target_env = "gnu"
))]
#[test]
fn stated_attributes_are_those_of_every_thread_that_runs_a_callback() {
    let here = ThreadHas::here();
    let (low, high) = (
        1u64 << here.cpus.trailing_zeros(),
        1u64 << (63 - here.cpus.leading_zeros()),
    );
    // Stacks past the host's default, which a thread left at it has not.
    let one = here.but(b"wz-one", 5, low, here.stack_mib.max(8) * 2);
    let two = here.but(b"wz-two", 7, high, here.stack_mib.max(8) * 3);
    let sessions = [0xa1u8, 0xa2, 0xa3].map(|id| {
        let (listener, endpoint) = listening_to_own(|config| {
            config.zid = config_zid(id);
            config.lease_ms = 60_000;
        });
        let pool = pool_of(2);
        SessionDrive::stop_read_task(&*listener).expect("the read task stops");
        listener.use_pool(pool);
        SessionDrive::start_read_task(&*listener).expect("the read task starts");
        let calls = CallsAtOnce::on(&listener, QUIET);
        let peers = [client(&endpoint, id + 0x10), client(&endpoint, id + 0x20)];
        for peer in &peers {
            until_known(peer);
        }
        (listener, pool, calls, peers)
    });
    let had = |at: usize| {
        let (_, _, calls, peers) = &sessions[at];
        calls.of_a_put_each(peers, QUIET)
    };
    let by_its_own = |at: usize, stated: &ThreadHas, when: &str| {
        let had = had(at);
        assert_eq!(had.len(), 2, "{when}");
        assert!(stated.is_had_by(&had), "{when}: {had:?} for {stated:?}");
    };
    let by_owners = |had: &[ThreadHas], when: &str| {
        assert_eq!(had.len(), 2, "{when}");
        for has in had {
            // A build that names no thread leaves each the name of the one that started it.
            let named = if cfg!(feature = "thread-names") {
                has.name.starts_with(b"zext-owner")
            } else {
                has.name == here.name
            };
            assert!(named, "{when}: {has:?}");
            assert_eq!(has.nice, here.nice, "{when}");
            assert_eq!(has.cpus, here.cpus, "{when}");
        }
    };
    for (at, (listener, pool, ..)) in sessions.iter().enumerate() {
        until("CONTROL: the session's faces owned", || {
            listener.owners_holding() == 2
        });
        assert_eq!(pool.owners_now(), 2);
        by_owners(&had(at), "CONTROL: nothing stated");
    }

    restarted_with(&sessions[0].0, one.stated());
    restarted_with(&sessions[1].0, two.stated());
    by_its_own(0, &one, "the first session's");
    by_its_own(1, &two, "the second session's");
    by_owners(&had(2), "a session that states nothing");
    for (listener, pool, ..) in &sessions[..2] {
        assert_eq!(listener.owners_holding(), 0, "no face is an owner's");
        until("the owners the session left ended", || {
            pool.owners_now() == 0
        });
    }

    restarted_with(&sessions[0].0, two.stated());
    restarted_with(&sessions[1].0, crate::ThreadAttributes::HOST);
    by_its_own(0, &two, "what was stated last");
    let (listener, pool, ..) = &sessions[1];
    until("the faces owned again", || listener.owners_holding() == 2);
    assert_eq!(pool.owners_now(), 2);
    by_owners(&had(1), "the host's stated again");
    by_its_own(0, &two, "beside the other's owners");
}

/// A path's receive task runs beside a read task that reads with threads of its own: the path's
/// face goes to its task, with what was stated of that task, and a face outside the path is read
/// by the read task's threads, with what was stated of them, neither by an owner of the pool.
/// Turned red by a path's face kept from its task where the read task's attributes are stated
/// (`Session::give_owner`), or a face outside it given to the pool.
#[cfg(all(
    wz_owners,
    feature = "link-tasks",
    feature = "task-attributes",
    target_os = "linux",
    target_env = "gnu"
))]
#[test]
fn stated_attributes_of_a_paths_task_and_the_read_tasks_stand_side_by_side() {
    let here = ThreadHas::here();
    let read = here.but(b"wz-read", 5, here.cpus, 16);
    let path = here.but(b"wz-path", 7, here.cpus, 24);
    let (other, other_endpoint) = listening_to_own(|config| {
        config.zid = config_zid(0xb1);
        config.lease_ms = 60_000;
    });
    let (listener, endpoint) = listening_on_a_path(RECEIVE, |config| {
        config.lease_ms = 60_000;
        config.set_dial(vec![other_endpoint.clone()]);
    });
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    listener
        .set_read_task_attributes(read.stated())
        .expect("the host takes the read task's");
    listener
        .set_path_task_attributes(0, path.stated())
        .expect("the host takes the path's task's");
    SessionDrive::start_read_task(&*listener).expect("the host starts the threads stated");
    let (outside, inside) = (
        CallsAtOnce::on(&listener, BLOCKING),
        CallsAtOnce::on(&listener, QUIET),
    );
    let peers = [client_to_own(&endpoint, 0xc1)];
    until_known(&peers[0]);
    until_known_on(&other, BLOCKING);
    // The read hands the path's face to its task once it is up and quiet.
    until("the path's face owned by its task", || {
        inside.of_a_put_each(&peers, QUIET);
        listener.rows_of_path_task(0) == 1
    });
    let had = inside.of_a_put_each(&peers, QUIET);
    assert!(path.is_had_by(&had), "the path's: {had:?} for {path:?}");
    let had = outside.of_a_put_each(&[other], BLOCKING);
    assert!(
        read.is_had_by(&had),
        "the face outside the path: {had:?} for {read:?}"
    );
    assert_eq!(listener.owners_holding(), 0, "no face is an owner's");
}

/// A driven team of a session that stated attributes of its read task's threads makes no owner of
/// the pool, whose threads have none of them: the program's driver reads every face, on its thread,
/// which is the program's to place. CONTROL: the same session told the host's makes the pool's.
/// Turned red by a team armed with the pool's owners whatever was stated (`Session::arm_driven`).
#[cfg(all(wz_owners, feature = "driven-reader", feature = "task-attributes"))]
#[test]
fn stated_attributes_give_a_driven_team_no_owner() {
    let (listener, _) = listening_to_own(|_| {});
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    let pool = pool_of(2);
    listener.use_pool(pool);
    let owners_of_a_team = |stack_bytes| {
        listener
            .set_read_task_attributes(crate::ThreadAttributes {
                stack_bytes,
                ..crate::ThreadAttributes::HOST
            })
            .expect("the host takes the stack");
        let run = listener.arm_driven_team().expect("no read task runs");
        let owners = pool.owners_now();
        listener.end_driven_reader(run);
        owners
    };
    assert_eq!(owners_of_a_team(1 << 20), 0, "a stack stated");
    assert_eq!(owners_of_a_team(0), 2, "CONTROL: nothing stated");
}

/// An attribute the host refuses as the thread sets it on itself refuses the start, which leaves no
/// read task running, and a start once the attribute is taken back starts one: a nice value under
/// the maker's own, which a process without the privilege may not set, answered as the host answers
/// a thread of the test's given the same. Turned red by a start that drops the refusal
/// (`Session::start_reader`).
#[cfg(all(
    wz_owners,
    feature = "task-attributes",
    target_os = "linux",
    target_env = "gnu"
))]
#[test]
fn stated_attributes_the_host_refuses_refuse_the_start() {
    use wz_capi_port::{AttributeRefusal, ReadTaskStartRefused};

    let (listener, _) = listening_to_own(|_| {});
    let stated = crate::ThreadAttributes {
        priority: Some(crate::ThreadPriority {
            policy: crate::SchedulingPolicy::System,
            level: -20,
        }),
        ..crate::ThreadAttributes::HOST
    };
    let host = wz_platform::os::spawn_attributed(None, &stated, || {});
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    listener
        .set_read_task_attributes(stated)
        .expect("a level of the host's scale");
    let started = SessionDrive::start_read_task(&*listener);
    match host {
        Ok((thread, _)) => {
            thread.join();
            assert_eq!(started, Ok(()), "a process with the privilege");
        }
        Err(refused) => {
            assert_eq!(refused, crate::AttributeRefused::NotPermitted);
            assert_eq!(
                started,
                Err(ReadTaskStartRefused::AttributesRefused(
                    AttributeRefusal::NotPermitted
                ))
            );
            assert!(!SessionDrive::read_task_is_running(&*listener));
        }
    }
    restarted_with(&listener, crate::ThreadAttributes::HOST);
    assert!(SessionDrive::read_task_is_running(&*listener));
}
