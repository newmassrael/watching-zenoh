// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a step's report says of the input the program handed in and the session has not read: the
//! session's links are the program's, so a program that sleeps for the report's due and is handed
//! nothing more is woken by nothing for the bytes a link's queue still holds. A link the session
//! can read at its next step makes the report due at once, and one whose read stopped does not,
//! whatever its queue holds, or the program would step it without rest.
//!
//! One thread steps every session: the one a test reports on, which listens, and the peers that
//! dial it, each over a transport of its own, with a program of the test's that hands in on one
//! side what the other sent. The clock is the simulated world's and stands still.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, InboundRefusal, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
use wz_session_core::limits::SessionLimits;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::program_storage::Loose;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{SeededEntropy, SetClock, Sim};
use super::{app_links, client_config, config_zid, AppLinks};
use crate::{CoopConfig, EngineHold, Session};

/// The seed of the sessions' entropy, which no test here reads.
const SEED: u64 = 0x5eed_57e9;

/// Where the session reported on listens: the program's, which no socket serves.
const AT: &str = "tcp/192.0.2.9:7447";

/// The key the peers put on and the session subscribes to.
const KEY: &str = "demo/held";

/// The most steps a test takes for what it waits for: past them the run stalled.
const STEPS: usize = 4_096;

/// How long a peer waits before it dials a lost link again.
const REDIAL_MS: u64 = 50;

/// The place of the session reported on among the sessions of a [`Net`]; each peer's follows it.
const SUBJECT: usize = 0;

type Engine = Session<AppLinks<SeededEntropy>, SetClock>;

/// The program between the sessions: each one's transport, the port of the one that listens, the
/// far end of each stream link, and how many more writes of a session's it takes.
#[derive(Default)]
struct Net {
    transports: Mutex<Vec<Option<Loose<AppTransport>>>>,
    port: Mutex<Option<LinkHandle>>,
    far: Mutex<HashMap<(usize, LinkHandle), (usize, LinkHandle)>>,
    /// Whether the program leaves a dial it is asked unanswered, and the last it left so: the
    /// session that asked and its link.
    late: Mutex<(bool, Option<(usize, LinkHandle)>)>,
    /// The writes the program still takes of a session that is not here without bound.
    writes_left: Mutex<HashMap<usize, usize>>,
}

impl Net {
    /// The far end of the dial `link` of `session`, accepted on the port of the session that
    /// listens: whether that session took it.
    fn joins(&self, session: usize, link: LinkHandle) -> bool {
        let port = self.port.lock().unwrap().expect("the session listens");
        let Ok(accepted) = self
            .transport(SUBJECT)
            .accepted(port, "tcp/198.51.100.3:50000")
        else {
            return false;
        };
        let mut far = self.far.lock().unwrap();
        far.insert((session, link), (SUBJECT, accepted));
        far.insert((SUBJECT, accepted), (session, link));
        true
    }

    fn transport(&self, session: usize) -> TransportHold {
        let transports = self.transports.lock().unwrap();
        // SAFETY: a session's place names its transport while its storage stands (`End`'s drop
        // empties it), and the lock is held until the hold is made.
        transports[session]
            .and_then(|loose| unsafe { loose.hold() })
            .expect("the session's transport")
    }

    /// Take `writes` more writes of `session`'s, and none past them, as a full socket takes none.
    #[cfg(any(
        all(feature = "query", wz_owes_answers),
        all(feature = "reassembly-router", not(feature = "grow-with-peers"))
    ))]
    fn take_only(&self, session: usize, writes: usize) {
        self.writes_left.lock().unwrap().insert(session, writes);
    }

    /// Take every write of `session`'s again, and say so of each of its links.
    #[cfg(any(
        all(feature = "query", wz_owes_answers),
        all(feature = "reassembly-router", not(feature = "grow-with-peers"))
    ))]
    fn take_again(&self, session: usize) {
        self.writes_left.lock().unwrap().remove(&session);
        let links: Vec<LinkHandle> = self
            .far
            .lock()
            .unwrap()
            .keys()
            .filter(|(of, _)| *of == session)
            .map(|(_, link)| *link)
            .collect();
        for link in links {
            let _ = self.transport(session).event(link, ProgramEvent::Writable);
        }
    }
}

/// The program as one session's transport sees it.
struct End(Arc<Net>, usize);

impl Drop for End {
    fn drop(&mut self) {
        // The transport is going: its session's place names none after this, though a test failed
        // under a lock.
        self.0
            .transports
            .lock()
            .unwrap_or_else(PoisonError::into_inner)[self.1] = None;
    }
}

impl AppPort for End {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, _locator: &str) -> ProgramOpen {
        let Self(net, session) = self;
        match kind {
            AppLinkKind::StreamListen => {
                *net.port.lock().unwrap() = Some(link);
                ProgramOpen::Up
            }
            AppLinkKind::StreamDial => {
                let mut late = net.late.lock().unwrap();
                if late.0 {
                    late.1 = Some((*session, link));
                    return ProgramOpen::Pending;
                }
                if net.joins(*session, link) {
                    ProgramOpen::Up
                } else {
                    ProgramOpen::Refused
                }
            }
            _ => ProgramOpen::Refused,
        }
    }

    fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        let Self(net, session) = self;
        if let Some(left) = net.writes_left.lock().unwrap().get_mut(session) {
            if *left == 0 {
                return ProgramSend::WouldBlock;
            }
            *left -= 1;
        }
        let far = net.far.lock().unwrap().get(&(*session, link)).copied();
        let Some((to, at)) = far else {
            return ProgramSend::Closed;
        };
        match net.transport(to).received(at, bytes, None) {
            Ok(()) => ProgramSend::Wrote(bytes.len()),
            Err(InboundRefusal::Full) => ProgramSend::WouldBlock,
            Err(_) => ProgramSend::Closed,
        }
    }

    fn close(&self, link: LinkHandle) {
        let Self(net, session) = self;
        let mut far = net.far.lock().unwrap();
        if let Some(end) = far.remove(&(*session, link)) {
            far.remove(&end);
        }
    }

    // A link that refused bytes for being full was read down: its sender may write again.
    fn drained(&self, link: LinkHandle) {
        let Self(net, session) = self;
        let far = net.far.lock().unwrap().get(&(*session, link)).copied();
        if let Some((to, at)) = far {
            let _ = net.transport(to).event(at, ProgramEvent::Writable);
        }
    }
}

std::thread_local! {
    static MARK: u8 = const { 0 };
}

/// The calling thread's word: the address of its own mark, which no other running thread shares.
fn this_thread() -> usize {
    MARK.with(|mark| core::ptr::from_ref(mark) as usize)
}

/// A session the program drives, and the transport it is open over, which it keeps bound to the
/// test's thread.
struct Driven {
    engine: EngineHold<Engine>,
    transport: TransportHold,
}

impl Driven {
    /// A session of `config` under `policy` over a transport of its own on `net`, opened as an
    /// open the application drives opens it: its first dial begun and nothing waited for. Its links
    /// are waited for by their owner, or wait in their own loop.
    fn open(
        net: &Arc<Net>,
        sim: &Sim,
        config: crate::tests::Stated,
        policy: SessionPolicy,
        owner_waits: bool,
    ) -> Self {
        use crate::open_source::OpenSource;
        let transport = {
            let mut transports = net.transports.lock().unwrap();
            let end = End(Arc::clone(net), transports.len());
            let transport = AppTransport::over_port(AppLinkTable::new(), end, Some(this_thread));
            transports.push(Some(TransportHold::loose(&transport)));
            transport
        };
        transport.bind_drive().expect("the test's thread binds");
        let storage = crate::arena::OpenStorage {
            memory: &crate::arena::AllocatorMemory,
            plan: crate::arena::PlanFrom::config(),
        };
        let links = app_links(SessionTransport::new(transport.clone(), &config.limits));
        let links = if owner_waits {
            links.waited_by_owner()
        } else {
            links
        };
        let engine = config
            .open_with(|input| {
                Session::assemble(
                    links,
                    sim.clock(),
                    sim.entropy(),
                    input,
                    policy,
                    crate::OpenKeyIds::none(),
                    storage,
                )
            })
            .and_then(|engine| Session::open_assembled_until(engine, crate::OpenUntil::DialBegun))
            .expect("the session opens over the program's transport");
        Self { engine, transport }
    }

    /// One step with nothing waited for, and how long the report says the session can go
    /// unstepped.
    fn step(&self) -> u32 {
        self.engine
            .step_reported(0)
            .expect("a session the program drives steps")
            .next_due_ms
    }

    /// Step as a program that sleeps for the report's due does with nothing more handed in: until
    /// a report is not due at once.
    fn steps_until_not_due(&self, what: &str) {
        for _ in 0..STEPS {
            if self.step() != 0 {
                return;
            }
        }
        panic!("STALL: {what}: every one of {STEPS} reports was due at once");
    }

    /// Put `payload` on [`KEY`].
    fn put(&self, payload: &[u8]) {
        assert!(self.try_put(payload), "a put the link carries");
    }

    /// Put `payload` on [`KEY`]: whether the link took all of it. A session its program drives
    /// waits for no room, so a put is refused at the fragment its link has no room for, and the
    /// same put made again goes on from there.
    fn try_put(&self, payload: &[u8]) -> bool {
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        match self
            .engine
            .publish_on_wire_all(KEY, &WireKey::literal(), payload, &remote)
        {
            Ok(_) => true,
            Err(wz_capi_port::FanoutError::NoRoom) => false,
            Err(refused) => panic!("a put the link carries: {refused:?}"),
        }
    }

    /// Make the refused put of `payload` again, stepping before each, until the link took the
    /// rest of it.
    #[cfg(all(feature = "reassembly-router", not(feature = "grow-with-peers")))]
    fn put_again(&self, payload: &[u8], what: &str) {
        for _ in 0..STEPS {
            self.steps_until_not_due(what);
            if self.try_put(payload) {
                return;
            }
        }
        panic!("STALL: {what}: every one of {STEPS} puts made again was refused");
    }
}

impl Drop for Driven {
    fn drop(&mut self) {
        wz_capi_port::SessionDrive::close(&*self.engine);
        self.transport.release_drive(this_thread());
    }
}

/// The session a test reports on and the peers that dialled it, every link up and every session at
/// rest.
struct World {
    net: Arc<Net>,
    subject: Driven,
    peers: Vec<Driven>,
    clock: SetClock,
}

impl World {
    fn new(peers: usize, limits: SessionLimits, policy: SessionPolicy, owner_waits: bool) -> Self {
        Self::on_clock(peers, limits, policy, owner_waits, || None)
    }

    /// As [`Self::new`], each session with the word `moves` makes it that its clock moved on.
    fn on_clock(
        peers: usize,
        limits: SessionLimits,
        policy: SessionPolicy,
        owner_waits: bool,
        moves: impl Fn() -> Option<crate::ClockMovesWord>,
    ) -> Self {
        let sim = Sim::new(SEED);
        let net = Arc::new(Net::default());
        let subject = Driven::open(
            &net,
            &sim,
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(0xa0),
                    max_faces: peers + 1,
                    clock_moves: moves(),
                    ..config
                })
                .under(limits)
                .listen([AT]),
            policy,
            owner_waits,
        );
        let mut world = Self {
            net,
            subject,
            peers: Vec::new(),
            clock: sim.clock(),
        };
        for peer in 0..peers {
            world.peers.push(Driven::open(
                &world.net,
                &sim,
                client_config()
                    .with(|config| CoopConfig {
                        zid: config_zid(0xc1 + peer as u8),
                        redial_ms: core::num::NonZeroU64::new(REDIAL_MS),
                        clock_moves: moves(),
                        ..config
                    })
                    .dial([AT]),
                SessionPolicy::defaults(),
                true,
            ));
            world.settles("a peer's link to come up", |world| {
                world.subject.engine.faces_up() == peer + 1
            });
        }
        world
    }

    /// Whether bytes the program handed the session reported on wait in a link's queue.
    fn queued(&self) -> bool {
        let far = self.net.far.lock().unwrap();
        far.keys()
            .filter(|(of, _)| *of == SUBJECT)
            .any(|(_, link)| {
                self.subject
                    .transport
                    .with(|table| table.queued_bytes(*link))
                    > 0
            })
    }

    /// Step every session until `done` holds and none is due at once.
    fn settles(&self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..STEPS {
            let mut rests = self.subject.step() != 0;
            for peer in &self.peers {
                rests &= peer.step() != 0;
            }
            if rests && done(self) {
                return;
            }
        }
        panic!("STALL: {what} never came about");
    }

    /// Step the session reported on as a program that sleeps for its report's due does, and then
    /// each peer, until `done` holds, which is asked each time that session's report is not due
    /// at once.
    #[cfg(all(feature = "query", wz_owes_answers))]
    fn steps_as_reported(&self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..STEPS {
            self.subject.steps_until_not_due(what);
            if done(self) {
                return;
            }
            for peer in &self.peers {
                peer.steps_until_not_due(what);
            }
        }
        panic!("STALL: {what} never came about");
    }

    /// Subscribe the session reported on to [`KEY`]: the first byte of each sample it is handed,
    /// in the order handed, once each peer's first put was heard.
    fn subscribed(&self) -> Arc<Mutex<Vec<u8>>> {
        let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
        let into = Arc::clone(&heard);
        self.subject
            .engine
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock()
                            .unwrap()
                            .push(sample.payload.first().copied().unwrap_or(0));
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        self.settles("the declaration to cross", |_| true);
        for peer in &self.peers {
            peer.put(b"first");
        }
        self.settles("CONTROL: each peer's first put", |world| {
            heard.lock().unwrap().len() == world.peers.len()
        });
        heard.lock().unwrap().clear();
        heard
    }
}

/// Whatever a peer sent while the session was not stepped, a program that steps until a report is
/// not due at once has had every sample of it: more than the link's receive buffer takes of the
/// queue in one read, and few enough to fit it, whoever waits for the link's input. CONTROL: at
/// rest, before the puts, the report is not due at once. Turned red by a link that answers for its
/// own buffer alone (`AppStreamSocket::holds_unread` left to the provided answer), whose queue the
/// report passes over, and by one asked only where its owner waits (`StreamFlow::input_held`).
#[test]
fn a_step_report_is_due_at_once_while_a_links_queue_holds_what_the_next_step_reads() {
    for owner_waits in [true, false] {
        for (puts, bytes) in [(16_usize, 1_400_usize), (4, 20), (40, 1_400)] {
            let world = World::new(
                1,
                client_config().limits,
                SessionPolicy::defaults(),
                owner_waits,
            );
            let heard = world.subscribed();
            assert_ne!(world.subject.step(), 0, "CONTROL: nothing is held at rest");
            for at in 0..puts {
                world.peers[0].put(&vec![at as u8; bytes]);
            }
            let case = format!("{puts} puts of {bytes} bytes, owner waits {owner_waits}");
            assert!(
                world.queued(),
                "CONTROL: {case}: the puts wait in the link's queue"
            );
            world.subject.steps_until_not_due(&case);
            assert_eq!(
                *heard.lock().unwrap(),
                (0..puts).map(|at| at as u8).collect::<Vec<_>>(),
                "{case}: a report not due at once left what the program handed in unread"
            );
        }
    }
}

/// A link whose read stopped for room (the program takes nothing the session sends, and the
/// Requests read meanwhile fill what the session keeps of them) holds queries in its queue and is
/// not due at once for them, step after step, so a program that sleeps for the report rests; once
/// the program takes bytes again the same steps read every query. Turned red by a report that asks
/// the link's queue apart from whether the link is read (`DirectFace::tell_facts`, `stopped`), and
/// by a step that reads nothing of a stopped link telling the link holds nothing once it is let go
/// (`ReadFacts::after_step`).
#[cfg(all(feature = "query", wz_owes_answers))]
#[test]
fn a_link_whose_read_stopped_is_not_due_at_once_for_what_its_queue_holds() {
    use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
    use wz_session_core::reply_sink::ReplyRef;

    /// The most queries sent for the read to stop and leave some in the queue.
    const MOST: usize = 2_048;
    let answer: &'static [u8] = &[0x7a; 16_000];
    let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    let asked: Arc<Mutex<usize>> = Arc::default();
    let count = Arc::clone(&asked);
    super::queryable::declare(&world.subject.engine, KEY, move |engine, query, row| {
        *count.lock().unwrap() += 1;
        let _ = super::queryable::reply_own(engine, query, row, answer);
    });
    world.settles("the queryable to cross", |_| true);
    world.net.take_only(SUBJECT, 0);
    let mut sent = 0;
    while !(world.subject.engine.reads_stopped_for_room() && world.queued()) {
        assert!(sent < MOST, "the read stops with a query in the queue");
        let mut opts = super::get::remote_get().with_payload(vec![0x71; 600]);
        opts.timeout_ms = 300_000;
        let issued = world.peers[0].engine.issue_get(
            &GetOrder::plain(KEY, &WireKey::literal(), GetOf::Query(opts.ask())),
            None,
            ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
        );
        assert_eq!(issued, Ok(1), "query {sent} is asked of the session");
        sent += 1;
        world
            .subject
            .steps_until_not_due("a link whose read stops for room");
    }
    let before = *asked.lock().unwrap();
    for at in 0..20 {
        assert_ne!(
            world.subject.step(),
            0,
            "step {at}: a link that reads nothing is not due at once"
        );
    }
    assert!(world.queued(), "the queries stay queued");
    assert_eq!(*asked.lock().unwrap(), before, "and are not handed");
    world.net.take_again(SUBJECT);
    world.steps_as_reported("every query to be handed", |world| {
        assert!(
            !world.queued() || world.subject.engine.reads_stopped_for_room(),
            "a report not due at once left queries a link reads in its queue"
        );
        *asked.lock().unwrap() == sent
    });
}

/// A face whose read waits for the one buffer fragmented messages are rejoined in, which another
/// face's message holds, has input in its queue and is not due at once for it, step after step,
/// whichever face's row the steps read first; once the message that holds the buffer is whole, the
/// steps that bring it bring the other face's messages too. CONTROL: the pool has no buffer left.
/// Turned red by a report that asks the link's queue apart from whether the link is read
/// (`DirectFace::tell_facts`, `LinkRx::waits_for_chain_buffer`), and by a buffer given back after
/// the waiting face was read whose return no report tells.
///
/// Not where chains grow (`grow-with-peers`): there the session's chain table keeps more buffers
/// than the one chain the test leaves each Router, so the holder's chain leaves one free (what the
/// CONTROL reads) and no face's chain waits for another's.
#[cfg(all(feature = "reassembly-router", not(feature = "grow-with-peers")))]
#[test]
fn a_face_waiting_for_a_chain_buffer_is_not_due_at_once_for_what_its_queue_holds() {
    use wz_session_core::limit_binding::Quota;

    /// Longer than the sessions' batch, so it crosses in fragments.
    const LONG: usize = 2_500;
    /// The most messages sent for some to stay in the queue.
    const MOST: u8 = 200;
    for holder in [0_usize, 1] {
        let waiter = 1 - holder;
        let mut limits = client_config().limits;
        if let Err(refused) = limits.select_reassembly_chains(Quota::at_most(1)) {
            panic!("this build refuses the limit the test lowers: {refused}");
        }
        let world = World::new(
            2,
            limits,
            super::in_routers(SessionPolicy::defaults()),
            true,
        );
        let heard = world.subscribed();
        // The far end of the holder's first fragment is the session; the rest waits for room, the
        // put refused there.
        world.net.take_only(1 + holder, 1);
        let held = [0xff; LONG];
        let whole = world.peers[holder].try_put(&held);
        world.subject.steps_until_not_due("the first fragment");
        let buffers = || {
            world
                .subject
                .engine
                .with_face_chain_router(0, |router, _| router.staging_available())
        };
        assert_eq!(buffers(), Some(0), "CONTROL: {holder} holds the one buffer");
        let mut sent = 0;
        while !world.queued() {
            assert!(
                sent < MOST,
                "some of what the waiting face is sent stays queued"
            );
            // A put the session's full queue refuses leaves its chain cut, and is not counted.
            if world.peers[waiter].try_put(&[sent; LONG]) {
                sent += 1;
            } else {
                assert!(world.queued(), "only a full queue refuses the waiter's put");
            }
            world
                .subject
                .steps_until_not_due("a face that waits for the buffer");
        }
        for at in 0..20 {
            assert_ne!(
                world.subject.step(),
                0,
                "step {at}: a face that waits for a buffer is not due at once"
            );
        }
        assert!(world.queued(), "what the waiting face is sent stays queued");
        assert!(heard.lock().unwrap().is_empty(), "and is not handed");
        world.net.take_again(1 + holder);
        if !whole {
            world.peers[holder].put_again(&held, "the rest of the holder's message");
        }
        world.peers[holder].steps_until_not_due("the rest of the holder's message");
        world.subject.steps_until_not_due("the buffer given back");
        let mut expected: Vec<u8> = (0..sent).collect();
        let heard = heard.lock().unwrap();
        assert!(heard.contains(&0xff), "{holder}'s message is rejoined");
        expected.retain(|of| !heard.contains(of));
        assert!(
            expected.is_empty(),
            "holder {holder}: a report not due at once left {expected:?} of the waiting face unread"
        );
    }
}

/// A program's time that stands still.
#[cfg(feature = "time-base")]
struct Stands;

#[cfg(feature = "time-base")]
impl wz_node_time::time_base::ProgramTime for Stands {
    fn now_ns(&self) -> u64 {
        0
    }
}

/// A session whose links are up and quiet turns no row at a step, whatever its links carried last,
/// though the program says before each that its clock moved on: after the open, after a put it
/// sent, and after one it was sent. The CONTROLs are the link up and the sample handed. Turned red
/// by a look that has the rows turned for the session's wake alone
/// (`Session::pump_wait`).
#[cfg(feature = "time-base")]
#[test]
fn a_step_of_a_quiet_session_turns_no_row_though_its_clock_moved_on() {
    const STEPS: usize = 20;
    let time = wz_node_time::time_base::TimeBaseHold::new(
        Box::leak(Box::new(wz_node_time::time_base::TimeBaseStorage::new())),
        Box::new(Stands),
    )
    .expect("a storage of its own");
    let world = World::on_clock(
        1,
        client_config().limits,
        SessionPolicy::defaults(),
        true,
        || Some(time.clone()),
    );
    let heard = world.subscribed();
    let mut turned = Vec::new();
    let mut quiet = |what: &'static str| {
        for (who, session) in [
            ("the subject", &world.subject),
            ("its peer", &world.peers[0]),
        ] {
            let takes = &session.engine.takes;
            let read = || {
                (
                    takes.face_passes.load(Ordering::SeqCst),
                    takes.core.load(Ordering::SeqCst),
                )
            };
            let before = read();
            for _ in 0..STEPS {
                time.advanced();
                let _ = session.step();
            }
            let after = read();
            if after != before {
                turned.push((who, what, after.0 - before.0, after.1 - before.1));
            }
        }
    };
    assert_eq!(world.subject.engine.faces_up(), 1, "CONTROL");
    quiet("after the open");
    world.peers[0].put(b"one");
    world.settles("the sample", |_| heard.lock().unwrap().len() == 1);
    quiet("after a put of the peer's");
    assert!(
        turned.is_empty(),
        "the passes over the rows and the holds in {STEPS} steps: {turned:?}"
    );
}

/// What a session's steps came to since the counts were last read: the waits gathered, the holds of
/// the session, and the rows its passes walked.
fn step_counts(engine: &Engine) -> [usize; 3] {
    let takes = &engine.takes;
    [&takes.pass_gathers, &takes.core, &takes.face_passes].map(|count| count.load(Ordering::SeqCst))
}

/// What `steps` steps of `session` came to (`step_counts`), and the last one's due.
fn counted(session: &Driven, steps: usize) -> ([usize; 3], u32) {
    let before = step_counts(&session.engine);
    let mut due_ms = 0;
    for _ in 0..steps {
        due_ms = session.step();
    }
    let after = step_counts(&session.engine);
    (
        core::array::from_fn(|at| after[at].saturating_sub(before[at])),
        due_ms,
    )
}

/// A step of a session with nothing to do gathers no wait, takes the session not once and walks no
/// row, whether the session dialled or listens, and reports the due a report read off every row
/// reports. The one that reads what was brought between two such steps gathers none either, and
/// hands it out. The CONTROLs are the rows that step walks and a due that is neither now nor never.
/// Turned red by a step that gathers its wait to find nothing (`Session::step_asks` left out, or
/// answering `Asked::Untold`), by one that reads no mark of its links, whose sample never comes, and
/// by one that leaves a due of the rows out of what it reports.
#[test]
fn a_step_with_nothing_to_do_gathers_no_wait_and_misses_nothing_brought_between_two() {
    const STEPS: usize = 50;
    let world = World::new(2, client_config().limits, SessionPolicy::defaults(), true);
    let heard = world.subscribed();
    // The wait that names what the session waits on beside its links' input is gathered once.
    let _ = (world.subject.step(), world.peers[0].step());
    for (who, session) in [("listens", &world.subject), ("dialled", &world.peers[0])] {
        let (came, due_ms) = counted(session, STEPS);
        assert_eq!(
            came, [0; 3],
            "{who}: waits, holds and rows in {STEPS} steps"
        );
        let (whole_ms, _) = session.engine.report_read(Default::default());
        assert_eq!(due_ms, whole_ms, "{who}: the due read off every row");
        assert!(
            due_ms != 0 && due_ms != u32::MAX,
            "CONTROL: {who}: a link is due its keep-alive: {due_ms}"
        );
    }
    for sample in 1..=3_u8 {
        world.peers[usize::from(sample) % 2].put(&[sample]);
        let (came, _) = counted(&world.subject, 1);
        assert_eq!(
            heard.lock().unwrap().last(),
            Some(&sample),
            "the step after the put hands it out"
        );
        assert_eq!(came[0], 0, "and gathers no wait");
        assert!(came[2] > 0, "CONTROL: it walks the rows");
        world.settles("the sample's step to be over", |_| true);
    }
}

/// A due that came is served by the step that finds it come, and no step before it walks a row:
/// steps made a millisecond short of the reported due do nothing, and the one past it turns the
/// rows. The CONTROL is the due the next report gives, which is later again. Turned red by a step
/// that asks its links' marks alone (`Session::step_asks` without the rows' dues).
#[test]
fn a_step_serves_a_due_once_it_came_and_walks_no_row_before() {
    let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    let _heard = world.subscribed();
    let due_ms = world.subject.step();
    assert!(due_ms > 1 && due_ms != u32::MAX, "CONTROL: {due_ms}");
    let moves = |ms: u32| {
        world
            .clock
            .0
            .fetch_add(u64::from(ms) * 1_000, Ordering::SeqCst)
    };
    moves(due_ms - 1);
    let (came, left_ms) = counted(&world.subject, 5);
    assert_eq!((came, left_ms), ([0; 3], 1), "a millisecond short of it");
    moves(1);
    let (came, _) = counted(&world.subject, 1);
    assert!(came[2] > 0, "the step past it turns no row");
    world.subject.steps_until_not_due("the due to be served");
}

/// While a dial the program has not answered is under way, a step gathers no wait and walks no row,
/// and the one after the program answers takes the link. The CONTROLs are the dial asked and the
/// link down until then. Turned red by a step that gathers its wait anew for the dial's entry
/// (`ReaderOwn::dials_named`), and by one that passes the entry over, whose dial is asked only at
/// its own time, on a clock that stands still here.
#[test]
fn a_step_beside_a_dial_not_answered_gathers_no_wait_and_takes_the_answer() {
    const STEPS: usize = 50;
    const PEER: usize = 1;
    let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    let peer = &world.peers[0];
    world.net.late.lock().unwrap().0 = true;
    let link = world
        .net
        .far
        .lock()
        .unwrap()
        .keys()
        .find(|(of, _)| *of == PEER)
        .map(|(_, link)| *link)
        .expect("the peer's link");
    let _ = world.net.transport(PEER).event(link, ProgramEvent::Closed);
    for _ in 0..STEPS {
        let _ = peer.step();
        world.clock.0.fetch_add(REDIAL_MS * 1_000, Ordering::SeqCst);
        if world.net.late.lock().unwrap().1.is_some() {
            break;
        }
    }
    let asked = world.net.late.lock().unwrap().1;
    let (session, link) = asked.expect("CONTROL: the lost link is dialled again");
    assert_eq!(session, PEER, "CONTROL: by the peer");
    peer.steps_until_not_due("the dial to be begun");
    let _ = peer.step();
    let (came, _) = counted(peer, STEPS);
    assert_eq!(came, [0; 3], "waits, holds and rows in {STEPS} steps");
    assert_eq!(peer.engine.faces_up(), 0, "CONTROL: the link is down");
    assert!(world.net.joins(session, link), "the far end is taken");
    let _ = world
        .net
        .transport(PEER)
        .event(link, ProgramEvent::Connected);
    world.settles("the link to come up again", |world| {
        world.peers[0].engine.faces_up() == 1
    });
}
