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

use std::cell::Cell;
use std::collections::HashMap;
#[cfg(feature = "app-transport-lend")]
use std::sync::atomic::AtomicBool;
#[cfg(any(
    feature = "app-transport-lend",
    all(feature = "query", feature = "queryable")
))]
use std::sync::atomic::AtomicUsize;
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
use crate::{CoopConfig, CoopLinks, EngineHold, Session};

// What a session sends on a datagram link whose program's stack is full.
#[cfg(feature = "udp-listen")]
mod datagrams;
// What a put answers and what each link counts where the program's stack of a link is full.
#[cfg(feature = "link-facts")]
mod drops;
// What a thread that does not drive the session sends, held for the drive thread's next step.
#[cfg(feature = "link-facts")]
mod elsewhere;
// A long put amid the declarations a link of the program's transport is told.
#[cfg(wz_keeps_puts)]
mod kept_puts;
// A put made as the program first sees a link.
mod seen_link;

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

/// How long a read of the session reported on may wait for input, where a test states nothing else.
const READ_MS: u32 = 100;

/// The place of the session reported on among the sessions of a [`Net`]; each peer's follows it.
const SUBJECT: usize = 0;

type Engine = Session<AppLinks<SeededEntropy>, SetClock>;

/// What the program calls from inside a write.
#[cfg(all(feature = "query", feature = "queryable"))]
type Inside = Box<dyn FnOnce() + Send>;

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
    /// What was written to each link whose far end is the test's own bytes, with its session: one the
    /// test dialled ([`Self::dials_by_hand`]) or answered ([`Self::answers_by_hand`]).
    by_hand: Mutex<HashMap<(usize, LinkHandle), Vec<u8>>>,
    /// Whether the test's own bytes answer each dial from here on.
    answers_by_hand: Mutex<bool>,
    /// The writes the program still takes of a session that is not here without bound.
    writes_left: Mutex<HashMap<usize, usize>>,
    /// The links the program's stack takes no write of, each with its session.
    #[cfg(feature = "link-facts")]
    full: Mutex<Vec<(usize, LinkHandle)>>,
    /// What the program calls once from inside the next write it is asked, and whose write.
    #[cfg(all(feature = "query", feature = "queryable"))]
    inside: Mutex<Option<(usize, Inside)>>,
    /// Whether the program's stack receives a stream's bytes in the places the session at the far
    /// end lends, and how many places it committed bytes in.
    #[cfg(feature = "app-transport-lend")]
    lends: AtomicBool,
    #[cfg(feature = "app-transport-lend")]
    committed: AtomicUsize,
}

impl Net {
    /// The far end of the dial `link` of `session`, accepted on the port of the session that
    /// listens: whether that session took it.
    fn joins(&self, session: usize, link: LinkHandle, kind: AppLinkKind) -> bool {
        let port = self.port.lock().unwrap().expect("the session listens");
        let from = match kind {
            AppLinkKind::Datagram => "udp/198.51.100.3:50000",
            _ => "tcp/198.51.100.3:50000",
        };
        let Ok(accepted) = self.transport(SUBJECT).accepted(port, from) else {
            return false;
        };
        let mut far = self.far.lock().unwrap();
        far.insert((session, link), (SUBJECT, accepted));
        far.insert((SUBJECT, accepted), (session, link));
        true
    }

    /// A dial from `from` whose far end is the test, accepted on the port of the session that
    /// listens: the test hands its bytes in, and reads what is written there ([`Self::by_hand`]).
    fn dials_by_hand(&self, from: &str) -> LinkHandle {
        let port = self.port.lock().unwrap().expect("the session listens");
        let link = self
            .transport(SUBJECT)
            .accepted(port, from)
            .expect("the port takes the link");
        self.by_hand
            .lock()
            .unwrap()
            .insert((SUBJECT, link), Vec::new());
        link
    }

    /// The far end of each dial from here on is the test, as that of one it dialled itself is.
    fn answers_by_hand(&self) {
        *self.answers_by_hand.lock().unwrap() = true;
    }

    /// The link of `session` whose far end is the test.
    fn link_by_hand(&self, session: usize) -> LinkHandle {
        let links = self.by_hand.lock().unwrap();
        let mut of_session = links.keys().filter(|(of, _)| *of == session);
        of_session
            .next()
            .expect("the session's link is the test's")
            .1
    }

    /// What `session` wrote to `link` so far.
    fn by_hand(&self, session: usize, link: LinkHandle) -> Vec<u8> {
        self.by_hand.lock().unwrap()[&(session, link)].clone()
    }

    /// The transport of the next session, which reads the calling thread's word by `thread` where its
    /// program drives the session.
    fn joined_by(self: &Arc<Self>, thread: Option<fn() -> usize>) -> TransportHold {
        let mut transports = self.transports.lock().unwrap();
        let end = End(Arc::clone(self), transports.len());
        let transport = AppTransport::over_port(AppLinkTable::new(), end, thread);
        transports.push(Some(TransportHold::loose(&transport)));
        drop(transports);
        transport
    }

    fn transport(&self, session: usize) -> TransportHold {
        let transports = self.transports.lock().unwrap();
        // SAFETY: a session's place names its transport while its storage stands (`End`'s drop
        // empties it), and the lock is held until the hold is made.
        transports[session]
            .and_then(|loose| unsafe { loose.hold() })
            .expect("the session's transport")
    }

    /// Call `run` once, from inside the next write of `session`'s.
    #[cfg(all(feature = "query", feature = "queryable"))]
    fn calls_inside(&self, session: usize, run: impl FnOnce() + Send + 'static) {
        *self.inside.lock().unwrap() = Some((session, Box::new(run)));
    }

    /// Make the call the next write of `session`'s is to be made with, if there is one.
    #[cfg(all(feature = "query", feature = "queryable"))]
    fn call_inside(&self, session: usize) {
        let asked = {
            let mut inside = self.inside.lock().unwrap();
            if inside.as_ref().is_some_and(|(of, _)| *of == session) {
                inside.take()
            } else {
                None
            }
        };
        if let Some((_, run)) = asked {
            run();
        }
    }

    /// Receive `bytes` for stream `at` of `transport`'s in the places its session lends, one after
    /// the other, as a stack handed its buffer ahead does, and give the last back unwritten.
    #[cfg(feature = "app-transport-lend")]
    fn receives_in_place(
        &self,
        transport: &AppTransport,
        at: LinkHandle,
        bytes: &[u8],
    ) -> ProgramSend {
        let mut lent = match transport.lend_place(at) {
            Ok(place) => Some(place),
            Err(InboundRefusal::Full) => return ProgramSend::WouldBlock,
            Err(_) => return ProgramSend::Closed,
        };
        let mut wrote = 0;
        while let Some(place) = lent {
            let part = bytes.len().min(wrote + place.len) - wrote;
            // SAFETY: the place is lent to this stack for `place.len` bytes, which `part` is within,
            // until the commit below, and `bytes` holds `part` more past `wrote`.
            unsafe {
                core::ptr::copy_nonoverlapping(bytes[wrote..].as_ptr(), place.at.as_ptr(), part)
            };
            wrote += part;
            self.committed
                .fetch_add(usize::from(part > 0), Ordering::SeqCst);
            match transport
                .commit_place(at, place.loan, part)
                .expect("the loan is out")
            {
                Ok(next) => lent = next,
                Err(_) => return ProgramSend::Closed,
            }
        }
        ProgramSend::Wrote(wrote)
    }

    /// Take `writes` more writes of `session`'s, and none past them, as a full socket takes none.
    #[cfg(any(
        feature = "udp-listen",
        all(feature = "query", wz_owes_answers),
        all(feature = "reassembly-router", not(feature = "grow-with-peers"))
    ))]
    fn take_only(&self, session: usize, writes: usize) {
        self.writes_left.lock().unwrap().insert(session, writes);
    }

    /// Take every write of `session`'s again, and say so of each of its links.
    #[cfg(any(
        feature = "udp-listen",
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
            AppLinkKind::StreamListen | AppLinkKind::DatagramListen => {
                *net.port.lock().unwrap() = Some(link);
                ProgramOpen::Up
            }
            AppLinkKind::StreamDial | AppLinkKind::Datagram => {
                if *net.answers_by_hand.lock().unwrap() {
                    net.by_hand
                        .lock()
                        .unwrap()
                        .insert((*session, link), Vec::new());
                    return ProgramOpen::Up;
                }
                let mut late = net.late.lock().unwrap();
                if late.0 {
                    late.1 = Some((*session, link));
                    return ProgramOpen::Pending;
                }
                if net.joins(*session, link, kind) {
                    ProgramOpen::Up
                } else {
                    ProgramOpen::Refused
                }
            }
            // The group's other members are the test, which reads what the session sends them.
            AppLinkKind::Group => {
                net.by_hand
                    .lock()
                    .unwrap()
                    .insert((*session, link), Vec::new());
                ProgramOpen::Up
            }
            _ => ProgramOpen::Refused,
        }
    }

    fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        let Self(net, session) = self;
        #[cfg(all(feature = "query", feature = "queryable"))]
        net.call_inside(*session);
        if let Some(left) = net.writes_left.lock().unwrap().get_mut(session) {
            if *left == 0 {
                return ProgramSend::WouldBlock;
            }
            *left -= 1;
        }
        #[cfg(feature = "link-facts")]
        if net.full.lock().unwrap().contains(&(*session, link)) {
            return ProgramSend::WouldBlock;
        }
        if let Some(written) = net.by_hand.lock().unwrap().get_mut(&(*session, link)) {
            written.extend_from_slice(bytes);
            return ProgramSend::Wrote(bytes.len());
        }
        let far = net.far.lock().unwrap().get(&(*session, link)).copied();
        let Some((to, at)) = far else {
            return ProgramSend::Closed;
        };
        #[cfg(feature = "app-transport-lend")]
        if net.lends.load(Ordering::SeqCst) {
            return net.receives_in_place(&net.transport(to), at, bytes);
        }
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
    /// Whether the thread poses to the program's transport as one that drives no session.
    static ELSEWHERE: Cell<bool> = const { Cell::new(false) };
}

/// The calling thread's word: the address of its own mark, which no other running thread shares,
/// or, while it poses as another ([`elsewhere()`]), a word no thread's mark is.
pub(super) fn this_thread() -> usize {
    if ELSEWHERE.with(Cell::get) {
        return usize::MAX;
    }
    MARK.with(|mark| core::ptr::from_ref(mark) as usize)
}

/// `run` as a thread that drives no session runs it: the program's transport is called by none of
/// it. The two threads of the program are one here, so a test says which goes first.
#[cfg(any(feature = "link-facts", all(feature = "group", wz_face_places)))]
pub(super) fn elsewhere<T>(run: impl FnOnce() -> T) -> T {
    ELSEWHERE.with(|poses| poses.set(true));
    let ran = run();
    ELSEWHERE.with(|poses| poses.set(false));
    ran
}

/// A session the test steps, and the transport it is open over, which it keeps bound to the test's
/// thread where the program drives it.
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
        Self::driven_by(net, sim, config, policy, owner_waits, Some(this_thread))
    }

    /// [`Self::open`], of a session the calling thread drives where `thread` reads its word, and the
    /// library otherwise, whose sends wait for room.
    fn driven_by(
        net: &Arc<Net>,
        sim: &Sim,
        config: crate::tests::Stated,
        policy: SessionPolicy,
        owner_waits: bool,
        thread: Option<fn() -> usize>,
    ) -> Self {
        use crate::open_source::OpenSource;
        let transport = net.joined_by(thread);
        let storage = crate::arena::OpenStorage {
            memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
            plan: crate::arena::PlanFrom::config(),
        };
        let session = SessionTransport::new(transport.clone(), &config.limits);
        let (links, until) = match thread {
            Some(word) => (session.driven_on(word()), crate::OpenUntil::DialBegun),
            None => (session, crate::OpenUntil::LinkUp),
        };
        let links = app_links(links);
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
            .and_then(|engine| Session::open_assembled_until(engine, until))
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
    /// waits for no room, so a put no link took is told so (`FanoutError::HeldConduit`), one that may
    /// not be dropped refused (`FanoutError::NoRoom`), at the fragment its link has no room for,
    /// and the same put made again goes on from there.
    fn try_put(&self, payload: &[u8]) -> bool {
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        match self
            .engine
            .publish_on_wire_all(KEY, &WireKey::literal(), payload, &remote)
        {
            Ok(_) => true,
            Err(wz_capi_port::FanoutError::HeldConduit | wz_capi_port::FanoutError::NoRoom) => {
                false
            }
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
        self.transport.end_drive(this_thread());
    }
}

/// The session a test reports on and the peers that dialled it, every link up and every session at
/// rest.
struct World {
    /// Where the session reported on listens.
    at: &'static str,
    net: Arc<Net>,
    subject: Driven,
    peers: Vec<Driven>,
    /// The limits a peer opens under from here on.
    peer_limits: SessionLimits,
    clock: SetClock,
    sim: Sim,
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
        Self::with_room([peers; 2], limits, policy, owner_waits, moves)
    }

    /// As [`Self::on_clock`], of a session with room for `room` peers, `peers` of them there.
    fn with_room(
        peers_and_room: [usize; 2],
        limits: SessionLimits,
        policy: SessionPolicy,
        owner_waits: bool,
        moves: impl Fn() -> Option<crate::ClockMovesWord>,
    ) -> Self {
        Self::of(peers_and_room, limits, policy, owner_waits, moves, READ_MS)
    }

    /// Two peers beside a session under `policy` whose reads the config bounds at `idle_wait_ms`.
    fn reading_for(idle_wait_ms: u32, policy: SessionPolicy) -> Self {
        Self::of(
            [2; 2],
            client_config().limits,
            policy,
            true,
            || None,
            idle_wait_ms,
        )
    }

    /// As [`Self::with_room`], the reads of the session reported on bounded at `idle_wait_ms`.
    fn of(
        peers_and_room: [usize; 2],
        limits: SessionLimits,
        policy: SessionPolicy,
        owner_waits: bool,
        moves: impl Fn() -> Option<crate::ClockMovesWord>,
        idle_wait_ms: u32,
    ) -> Self {
        let mut world = Self::listening(
            AT,
            peers_and_room[1],
            limits,
            policy,
            owner_waits,
            moves(),
            idle_wait_ms,
        );
        for _ in 0..peers_and_room[0] {
            world.joins(moves());
        }
        world
    }

    /// The session reported on alone, listening at `at` with room for `room` peers.
    fn listening(
        at: &'static str,
        room: usize,
        limits: SessionLimits,
        policy: SessionPolicy,
        owner_waits: bool,
        clock_moves: Option<crate::ClockMovesWord>,
        idle_wait_ms: u32,
    ) -> Self {
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                max_faces: room + 1,
                idle_wait_ms,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa0),
                clock_moves,
                ..asks
            })
            .under(limits)
            .listen([at]);
        Self::alone(at, config, policy, owner_waits)
    }

    /// The session reported on beside `peers` peers, the first of which made it a node.
    #[cfg(all(feature = "router", feature = "link-facts"))]
    fn of_a_node(peers: usize, policy: SessionPolicy) -> Self {
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                max_faces: peers + 1,
                idle_wait_ms: READ_MS,
                node_at_south: Some(super::router_role::node_ask()),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa0),
                ..asks
            })
            .listen([AT]);
        let mut world = Self::alone(AT, config, policy, true);
        for _ in 0..peers {
            world.joins(None);
        }
        assert!(world.subject.engine.router_made(), "CONTROL: it is a node");
        world
    }

    /// The session reported on alone, of `config`, which listens at `at`.
    fn alone(
        at: &'static str,
        config: crate::tests::Stated,
        policy: SessionPolicy,
        owner_waits: bool,
    ) -> Self {
        let sim = Sim::new(SEED);
        let net = Arc::new(Net::default());
        let subject = Driven::open(&net, &sim, config, policy, owner_waits);
        Self {
            at,
            net,
            subject,
            peers: Vec::new(),
            peer_limits: client_config().limits,
            clock: sim.clock(),
            sim,
        }
    }

    /// One more peer dials the session reported on, whose link comes up.
    fn joins(&mut self, clock_moves: Option<crate::ClockMovesWord>) {
        self.dials(clock_moves);
        let peers = self.peers.len();
        self.settles("a peer's link to come up", |world| {
            world.subject.engine.faces_up() == peers
        });
    }

    /// One more peer opens and dials the session reported on, which takes no step meanwhile.
    fn dials(&mut self, clock_moves: Option<crate::ClockMovesWord>) {
        let peer = self.peers.len();
        self.peers.push(Driven::open(
            &self.net,
            &self.sim,
            client_config()
                .with(|config| CoopConfig {
                    redial_ms: core::num::NonZeroU64::new(REDIAL_MS),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1 + peer as u8),
                    clock_moves,
                    ..asks
                })
                .under(self.peer_limits)
                .dial([self.at]),
            SessionPolicy::defaults(),
            true,
        ));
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
        let heard = hears(&self.subject.engine);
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

/// Subscribe `engine` to [`KEY`]: the first byte of each sample it is handed, in the order handed.
fn hears<L: CoopLinks + 'static>(engine: &Session<L, SetClock>) -> Arc<Mutex<Vec<u8>>> {
    let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
    let into = Arc::clone(&heard);
    engine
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
    heard
}

/// Whatever a peer sent while the session was not stepped, a program that steps until a report is
/// not due at once has had every sample of it: more than the link's receive buffer takes of the
/// queue in one read, and few enough to fit it, whoever waits for the link's input. CONTROL: at
/// rest, before the puts, the report is not due at once. Turned red by a link that answers for its
/// own buffer alone (`AppStreamSocket::holds_unread` left to the provided answer), whose queue the
/// report passes over, and by one asked only where its owner waits (`StreamFlow::input_held`).
#[test]
fn a_step_report_is_due_at_once_while_a_links_queue_holds_what_the_next_step_reads() {
    /// What the most of the puts below come to on the wire, and more.
    const QUEUE: usize = 64 * 1024;
    /// More than a put's key and headers add to its payload.
    const HEAD: usize = 64;
    // A build whose links queue one batch, as zenoh-pico's do, is stated the queue the puts need,
    // and one that keeps its own bound is asked for the puts that fit it.
    let mut limits = client_config().limits;
    let mut queue = wz_session_core::caps::APP_LINK_QUEUE_BYTES;
    if queue < QUEUE
        && limits
            .select_app_link_queue_bytes(wz_session_core::limit_binding::Quota::at_most(QUEUE))
            .is_ok()
    {
        queue = QUEUE;
    }
    for owner_waits in [true, false] {
        for (puts, bytes) in [(16_usize, 1_400_usize), (4, 20), (40, 1_400)] {
            if puts * (bytes + HEAD) > queue {
                continue;
            }
            let world = World::new(1, limits, SessionPolicy::defaults(), owner_waits);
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

/// A step of no wait returns though its clock stands still and the link holds more than a step takes:
/// the clock is the program's to move, and it moves it in no step. What the step leaves is reported
/// due at once, and the steps after it read it. CONTROL: the put behind the batches is heard once
/// they are read. Turned red by a step that only time ends (`HELD_AT_MOST`).
#[test]
fn a_step_of_a_clock_that_stands_still_leaves_what_a_step_does_not_take() {
    /// Four times the most a step of no wait takes.
    const KEEP_ALIVES: usize = 4 * 4_096;
    /// A KeepAlive as a stream carries it, under its length.
    const KEEP_ALIVE: [u8; 3] = [1, 0, wz_codecs::wire_const::T_MID_KEEP_ALIVE];
    /// More than the put behind them comes to on the wire.
    const PUT: usize = 64;
    const QUEUE: usize = KEEP_ALIVES * KEEP_ALIVE.len() + PUT;
    let mut limits = client_config().limits;
    if wz_session_core::caps::APP_LINK_QUEUE_BYTES < QUEUE
        && limits
            .select_app_link_queue_bytes(wz_session_core::limit_binding::Quota::at_most(QUEUE))
            .is_err()
    {
        // A build that keeps its own bound of a link's queue holds no more than a step takes.
        return;
    }
    let world = World::new(1, limits, SessionPolicy::defaults(), true);
    let heard = world.subscribed();
    let link = {
        let far = world.net.far.lock().unwrap();
        let mut of_subject = far.keys().filter(|(of, _)| *of == SUBJECT);
        of_subject.next().expect("the peer's link").1
    };
    world
        .subject
        .transport
        .received(link, &KEEP_ALIVE.repeat(KEEP_ALIVES), None)
        .expect("the queue holds them");
    world.peers[0].put(b"behind");
    assert_eq!(world.subject.step(), 0, "it left input, due at once");
    assert!(
        heard.lock().unwrap().is_empty(),
        "one step read {KEEP_ALIVES} batches and the put behind them"
    );
    world.subject.steps_until_not_due("the rest is read");
    assert_eq!(*heard.lock().unwrap(), *b"b", "CONTROL");
}

/// What the program's stack receives in the places a session lends is heard whole and in the order
/// it was sent, in every form the session's locks take: puts that fit one place, puts that fill
/// both, and more than both hold, whose sender is told once there is room. CONTROL: the bytes came
/// by the places. Turned red by a place's bytes read twice or never, and by a sender told full and
/// never told it drained.
#[cfg(feature = "app-transport-lend")]
#[test]
fn what_a_stack_receives_in_a_lent_place_is_heard_in_order() {
    for (puts, bytes) in [(4_usize, 20_usize), (16, 1_400), (200, 1_400)] {
        let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
        world.net.lends.store(true, Ordering::SeqCst);
        let heard = world.subscribed();
        let before = world.net.committed.load(Ordering::SeqCst);
        let case = format!("{puts} puts of {bytes} bytes");
        for at in 0..puts {
            let payload = vec![at as u8; bytes];
            let mut tries = 0;
            while !world.peers[0].try_put(&payload) {
                tries += 1;
                assert!(tries < STEPS, "STALL: {case}: put {at} was never taken");
                world.subject.steps_until_not_due(&case);
                world.peers[0].steps_until_not_due(&case);
            }
        }
        world.settles("every put to be heard", |_| {
            heard.lock().unwrap().len() >= puts
        });
        assert_eq!(
            *heard.lock().unwrap(),
            (0..puts).map(|at| at as u8).collect::<Vec<_>>(),
            "{case}"
        );
        assert!(
            world.net.committed.load(Ordering::SeqCst) > before,
            "CONTROL: {case}: the bytes came by the places"
        );
    }
}

/// A link whose read stopped for room (the program takes nothing the session sends, and the
/// Requests read meanwhile fill what the session keeps of them) holds queries in its queue and is
/// not due at once for them, step after step, so a program that sleeps for the report rests; once
/// the program takes bytes again the same steps read every query. Turned red by a report that asks
/// the link's queue apart from whether the link is read (`DirectFace::tell_facts`, `stopped`), and
/// by a step that reads nothing of a stopped link telling the link holds nothing once it is let go
/// (`face_read`'s walk of `ThroughInput::Serve`, whose end answers `Walked::Held`).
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

/// A query over a link that reads into a buffer of the pool the session's links share is one unit
/// of the link's receive: the buffer it lies in stays the link's until the query is handed, and it
/// is not read again. The buffer then goes back: the other link of a pool of one reads its put. The
/// CONTROL is that put, a unit of its own. Turned red by a take that keeps a unit it read to its end
/// (`InputTurn::ends_datagram`), which reads each query twice, and by a link that does not let go of
/// the unit's buffer (`StreamFlow::unit_over`), whose other link reads nothing again.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_query_over_a_link_of_a_shared_pool_is_read_once() {
    use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
    use wz_session_core::reply_sink::ReplyRef;

    let limits = super::entity_tables::lowered(|limits| limits.select_rx_pool_buffers(1));
    let world = World::new(2, limits, SessionPolicy::defaults(), true);
    let heard = world.subscribed();
    super::queryable::declare(&world.subject.engine, KEY, |engine, query, row| {
        let _ = super::queryable::reply_own(engine, query, row, b"q");
    });
    world.settles("the queryable to cross", |_| true);
    let units = || -> u32 {
        // The dial role's row holds no link of this world's.
        (0..=world.peers.len())
            .filter_map(|row| world.subject.engine.face_rx_paths(row))
            .map(|paths| paths.in_place)
            .sum()
    };
    let replies: Arc<Mutex<usize>> = Arc::default();
    for asked in 1..=3 {
        let before = units();
        let count = Arc::clone(&replies);
        let opts = super::get::remote_get();
        let issued = world.peers[0].engine.issue_get(
            &GetOrder::plain(KEY, &WireKey::literal(), GetOf::Query(opts.ask())),
            None,
            ReplyCallback::shared(move |_: &ReplyRef<'_>| *count.lock().unwrap() += 1),
        );
        assert_eq!(issued, Ok(1), "query {asked} is asked of the session");
        world.settles("the query's reply", |_| *replies.lock().unwrap() == asked);
        assert_eq!(units() - before, 1, "query {asked}");
        world.peers[1].put(b"put");
        world.settles("the other link's put", |_| {
            heard.lock().unwrap().len() == asked
        });
        assert_eq!(units() - before, 2, "CONTROL: the put after query {asked}");
    }
}

/// A write of the session's the program answers a query from inside of: what makes it, and how.
#[cfg(all(feature = "query", feature = "queryable"))]
type MakesWrite = (&'static str, fn(&World));

/// What a program's transport is written to under: the session's lock or its send lock, which a put
/// is sent under, and the link's own transmit half alone, which the read's KeepAlive is.
#[cfg(all(feature = "query", feature = "queryable"))]
const WRITES: [MakesWrite; 2] = [
    ("a put", |world| world.subject.put(b"put")),
    ("a KeepAlive", |world| {
        for _ in 0..STEPS {
            if world.net.inside.lock().unwrap().is_none() {
                return;
            }
            world.clock.advance_ms(QUIET_MS);
            world.subject.step();
            world.peers[0].step();
        }
        panic!("STALL: no KeepAlive was written");
    }),
];

/// How long both sessions rest between two steps while a KeepAlive is waited for: a small part of a
/// link's lease.
#[cfg(all(feature = "query", feature = "queryable"))]
const QUIET_MS: u64 = 250;

/// Whether the query comes on the session's own link, or from the router it runs over that link.
#[cfg(all(feature = "query", feature = "queryable"))]
const ROUTED: &[bool] = if cfg!(feature = "router") {
    &[false, true]
} else {
    &[false]
};

/// A world of one peer whose get of [`KEY`] the session reported on keeps, handed it by the router
/// it runs where `routed`: the query's row, the first byte of each reply the peer is handed, and
/// what its get holds until it ends.
#[cfg(all(feature = "query", feature = "queryable"))]
fn asked(routed: bool) -> (World, wz_capi_port::QueryRow, Arc<Mutex<Vec<u8>>>) {
    use wz_capi_port::{GetOf, GetOrder, QueryRow, ReplyCallback};
    use wz_session_core::reply_sink::ReplyRef;

    let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    if routed {
        // A router sends a put to who subscribes alone, and a test has one written.
        let _heard = hears(&world.peers[0].engine);
        world.settles("the subscriber to cross", |_| true);
        #[cfg(feature = "router")]
        assert_eq!(world.subject.engine.route_faces(), 1, "the router's face");
    }
    let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
    let slot = Arc::clone(&kept);
    super::queryable::declare(&world.subject.engine, KEY, move |engine, _query, row| {
        *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
    });
    world.settles("the queryable to cross", |_| true);
    let replies: Arc<Mutex<Vec<u8>>> = Arc::default();
    let handed = Arc::clone(&replies);
    let opts = super::get::remote_get();
    let issued = world.peers[0].engine.issue_get(
        &GetOrder::plain(KEY, &WireKey::literal(), GetOf::Query(opts.ask())),
        None,
        ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
            let first = reply
                .payload
                .flat()
                .and_then(|bytes| bytes.first().copied());
            handed.lock().unwrap().push(first.unwrap_or(0));
        }),
    );
    assert_eq!(issued, Ok(1), "the get is asked of the session");
    world.settles("the query to be kept", |_| kept.lock().unwrap().is_some());
    let row = kept.lock().unwrap().take().expect("the kept query");
    (world, row, replies)
}

/// Answer the kept query `row` names with `payload`.
#[cfg(all(feature = "query", feature = "queryable"))]
fn answers(
    engine: &Engine,
    row: wz_capi_port::QueryRow,
    payload: &[u8],
) -> Result<(), wz_session_core::query_sink::ReplyError> {
    use wz_session_core::query_sink::{AnswerParts, ReplyFrom};
    engine.reply_query(
        row,
        KEY,
        &(&AnswerParts::keyed(KEY, payload)).into(),
        ReplyFrom::default(),
    )
}

/// A reply the program makes from inside its own transport's send, whose link is out on that send,
/// is refused to it: written there, it waits for good on what the send it is made inside of holds.
/// The get is told that its answer was cut unless the program makes the same reply again once the
/// send returned, as one refused for want of room anywhere else. CONTROL: that reply is taken then,
/// and is all the get is handed. So whether the query came on the session's own link or from its
/// router. Turned red by `Session::send_reply` asking nothing of the call it is made inside of, or by
/// a refusal there that the query's row is told nothing of.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_reply_made_inside_the_transports_own_send_is_refused() {
    use wz_session_core::query_sink::ReplyError;

    // The reply made once the send returned, and the first bytes of what the get is handed, in the
    // order of the alphabet: an Err's are "the answer was cut short".
    let after: [(Option<&[u8]>, &[u8]); 3] = [
        (Some(b"inside"), b"i"),
        (Some(b"after"), b"at"),
        (None, b"t"),
    ];
    let each = WRITES
        .into_iter()
        .flat_map(|of| after.map(|made| (of, made)));
    for (((what, write), (made, heard)), &routed) in
        each.flat_map(|case| ROUTED.iter().map(move |routed| (case, routed)))
    {
        let (world, row, replies) = asked(routed);
        let said: Arc<Mutex<Option<Result<(), ReplyError>>>> = Arc::default();
        let into = Arc::clone(&said);
        let session = EngineHold::downgrade(&world.subject.engine);
        world.net.calls_inside(SUBJECT, move || {
            let engine = session.upgrade().expect("the session that sends");
            *into.lock().unwrap() = Some(answers(&engine, row, b"inside"));
        });
        write(&world);
        assert_eq!(
            said.lock().unwrap().take(),
            Some(Err(ReplyError::NoRoom)),
            "a reply made inside {what}, routed {routed}"
        );
        if let Some(made) = made {
            assert_eq!(answers(&world.subject.engine, row, made), Ok(()));
        }
        world.subject.engine.release_query(row);
        world.settles("the get to end", |_| Arc::strong_count(&replies) == 1);
        let mut told = replies.lock().unwrap().clone();
        told.sort_unstable();
        assert_eq!(told, heard, "{what}, then {made:?}, routed {routed}");
    }
}

/// A reply to the session's own get refused inside its transport's own send, and made again with its
/// payload a buffer of shared memory its maker gives, leaves the answer whole: the get is handed it and
/// told of no cut. CONTROL: another reply given in its place, behind which the get is told that its
/// answer was cut. Turned red by a reply given whose row is not told that it went, or is told of one
/// read once the buffer was gone (`Session::give_own_get`).
#[cfg(all(feature = "local-queryable", feature = "transport-shm"))]
#[test]
fn a_reply_refused_inside_a_send_and_given_again_leaves_its_own_get_whole() {
    use wz_capi_port::{GetOf, GetOrder, ListenerAsk, QueryRow, QueryableSink, ReplyCallback};
    use wz_session_core::query_mode::ConsolidationMode;
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::query_sink::{AnswerParts, ReplyError, ReplyFrom};
    use wz_session_core::reply_sink::ReplyRef;
    use wz_shm_host::shm_buffer::IssuedBuffer;

    // The reply given once the send returned, and the first bytes of what the get is handed, in the
    // order of the alphabet: an Err's are "the answer was cut short".
    let cases: [(&[u8], &[u8]); 2] = [(b"inside", b"i"), (b"after", b"at")];
    for (given, heard) in cases {
        let policy = super::delivering_locally(&client_config());
        let world = World::new(1, client_config().limits, policy, true);
        let engine = &world.subject.engine;
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = Arc::clone(&kept);
        let session = EngineHold::downgrade(engine);
        engine
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                ListenerAsk::queryable(
                    Locality::SessionLocal,
                    false,
                    false,
                    QueryableSink::shared(move |_, row, _| {
                        let engine = session.upgrade().expect("the session answering its query");
                        *slot.lock().unwrap() =
                            engine.keep_query(row).expect("room to keep the query");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        world.settles("the declaration to be told", |_| true);
        let replies: Arc<Mutex<Vec<u8>>> = Arc::default();
        let handed = Arc::clone(&replies);
        let opts = QueryOptions::get()
            .with_consolidation(ConsolidationMode::None)
            .with_allowed_destination(Locality::SessionLocal);
        let issued = engine.issue_get(
            &GetOrder::plain(KEY, &WireKey::literal(), GetOf::Query(opts.ask())),
            None,
            ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                let first = reply.payload.to_vec().first().copied();
                handed.lock().unwrap().push(first.unwrap_or(0));
            }),
        );
        assert_eq!(issued, Ok(1), "the get is asked of the session itself");
        let row = kept.lock().unwrap().take().expect("the kept query");

        let said: Arc<Mutex<Option<Result<(), ReplyError>>>> = Arc::default();
        let into = Arc::clone(&said);
        let session = EngineHold::downgrade(engine);
        world.net.calls_inside(SUBJECT, move || {
            let engine = session.upgrade().expect("the session that sends");
            *into.lock().unwrap() = Some(answers(&engine, row, b"inside"));
        });
        world.subject.put(b"put");
        let refused = said.lock().unwrap().take();
        assert_eq!(refused, Some(Err(ReplyError::NoRoom)), "inside the send");

        let mut buffer = IssuedBuffer::alloc(given.len()).expect("the host gives a buffer");
        buffer.write(given);
        let from = ReplyFrom {
            buffer: Some(IssuedBuffer::into_send_handle(Arc::new(buffer))),
            ..ReplyFrom::default()
        };
        let answer = AnswerParts::keyed(KEY, b"");
        let told = engine.reply_query(row, KEY, &(&answer).into(), from);
        assert_eq!(told, Ok(()));
        engine.release_query(row);
        world.settles("the get to end", |_| Arc::strong_count(&replies) == 1);
        let mut told = replies.lock().unwrap().clone();
        told.sort_unstable();
        assert_eq!(told, heard, "{given:?}");
    }
}

/// A reply of a session its program steps waits for no room, made in the callback of its query or outside
/// every callback: only the program's own steps make the room, so it is refused at once and the program
/// goes on. The CONTROL is that the link took no write. Turned red by a wait that does not ask who drives
/// the session (`Session::reply_waits`).
#[cfg(all(
    feature = "query",
    feature = "queryable",
    wz_owes_answers,
    wz_send_waits,
    not(wz_one_link)
))]
#[test]
fn a_reply_of_a_session_its_program_steps_waits_for_nothing() {
    use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::query_sink::ReplyError;
    use wz_session_core::reply_sink::ReplyRef;

    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 1000;
    const INSIDE: &str = "demo/inside";

    let (world, row, _replies) = asked(false);
    let engine = &world.subject.engine;
    let told: Arc<Mutex<Option<ReplyError>>> = Arc::default();
    let into = Arc::clone(&told);
    super::queryable::declare(engine, INSIDE, move |engine, query, row| {
        *into.lock().unwrap() = (0..REPLIES_AT_MOST)
            .find_map(|_| super::queryable::reply_own(engine, query, row, &[0x5a; 512]).err());
    });
    world.settles("the queryable to cross", |_| true);
    let spent = || {
        let waits = engine.takes.room_waits.load(Ordering::SeqCst);
        (waits, world.clock.now_us())
    };
    let before = spent();
    world.net.take_only(SUBJECT, 0);
    let opts = super::get::remote_get();
    let issued = world.peers[0].engine.issue_get(
        &GetOrder::plain(INSIDE, &WireKey::literal(), GetOf::Query(opts.ask())),
        None,
        ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
    );
    assert_eq!(issued, Ok(1), "the get is asked of the session");
    world.steps_as_reported("the callback to return", |_| told.lock().unwrap().is_some());
    assert_eq!(*told.lock().unwrap(), Some(ReplyError::NoRoom), "CONTROL");
    assert_eq!(spent(), before, "in the callback");
    let refused = (0..REPLIES_AT_MOST).find_map(|_| answers(engine, row, &[0xa5; 512]).err());
    assert_eq!(refused, Some(ReplyError::NoRoom), "CONTROL");
    assert_eq!(spent(), before, "outside every callback");
    world.net.take_again(SUBJECT);
    engine.release_query(row);
}

/// A query the program lets go of from inside its own transport's send has its Final: left in the
/// query's row by a call that can write no link, and sent by the steps after it. So whether the query
/// came on the session's own link or from its router. Turned red by an end of an answer that takes what
/// the send it is made inside of holds, by one that leaves the Final and makes no look at its face due
/// (`Session::arm_life`), whose steps stay short, and by a routed query let go of there and then
/// (`LetGoLater::Routed`).
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_query_let_go_of_inside_the_transports_own_send_has_its_final() {
    for ((what, write), &routed) in WRITES
        .into_iter()
        .flat_map(|of| ROUTED.iter().map(move |routed| (of, routed)))
    {
        let what = format!("{what}, routed {routed}");
        let (world, row, replies) = asked(routed);
        let session = EngineHold::downgrade(&world.subject.engine);
        world.net.calls_inside(SUBJECT, move || {
            let engine = session.upgrade().expect("the session that sends");
            engine.release_query(row);
        });
        assert!(
            Arc::strong_count(&replies) > 1,
            "CONTROL: {what}: the get stands"
        );
        write(&world);
        assert!(
            world.net.inside.lock().unwrap().is_none(),
            "CONTROL: {what} was written"
        );
        world.settles("the get to end", |_| Arc::strong_count(&replies) == 1);
        assert_eq!(*replies.lock().unwrap(), b"", "{what}: no reply was made");
    }
}

/// A door of the session's called from inside its own transport's send is refused there and waits for
/// nothing, whatever the send holds, and the session is none the worse: it reads as open, holds what
/// it held, and takes the same calls once the send returned. CONTROL: the calls made after it.
/// Turned red, or hung, by a door that takes a lock before it asks `Session::shut`.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_door_called_inside_the_transports_own_send_is_refused_and_waits_for_nothing() {
    use wz_capi_port::{GetOf, GetOrder, Refusal, ReplyCallback, SessionApi};
    use wz_session_core::reply_sink::ReplyRef;

    /// What each door answers: the put, the declaration, the get, the declarations told again, the
    /// id, the place and the step, and how the session reads itself.
    #[derive(Debug, PartialEq)]
    struct Said {
        put: bool,
        declared: Option<Refusal>,
        asked: Option<Refusal>,
        numbered: bool,
        placed: bool,
        stepped: bool,
        shut: Option<crate::Shut>,
        closed: bool,
    }
    fn says(engine: &Engine) -> Said {
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        let opts = super::get::remote_get();
        let silent = SubscriberSink::shared(|_: &SampleRef<'_>| {});
        Said {
            put: engine
                .publish_on_wire_all(KEY, &WireKey::literal(), b"door", &remote)
                .is_ok(),
            declared: SessionApi::declare_entity_on_wire(
                engine,
                "demo/door",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, silent),
            )
            .err(),
            asked: SessionApi::issue_get(
                engine,
                &GetOrder::plain(KEY, &WireKey::literal(), GetOf::Query(opts.ask())),
                None,
                ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
            )
            .err(),
            numbered: SessionApi::next_entity_id(engine).is_some(),
            placed: engine.with_places((), |_, ()| ()).is_some(),
            // One that would wait: one of no wait ends at its door where nothing is due, wherever
            // it is called from.
            stepped: engine.step_reported(1).is_ok(),
            shut: engine.shut(),
            closed: engine.is_closed(),
        }
    }

    for (what, write) in WRITES {
        let (world, row, _replies) = asked(false);
        let links = world.subject.engine.links_held();
        let said: Arc<Mutex<Option<Said>>> = Arc::default();
        let into = Arc::clone(&said);
        let session = EngineHold::downgrade(&world.subject.engine);
        world.net.calls_inside(SUBJECT, move || {
            let engine = session.upgrade().expect("the session that sends");
            *into.lock().unwrap() = Some(says(&engine));
        });
        write(&world);
        assert_eq!(
            said.lock().unwrap().take(),
            Some(Said {
                put: false,
                declared: Some(Refusal::Closed),
                asked: Some(Refusal::Unavailable),
                numbered: false,
                placed: false,
                stepped: false,
                shut: Some(crate::Shut::InCall),
                closed: false,
            }),
            "inside {what}"
        );
        assert_eq!(
            world.subject.engine.links_held(),
            links,
            "{what}: a step refused inside it lets go of no link"
        );
        assert_eq!(
            says(&world.subject.engine),
            Said {
                put: true,
                declared: None,
                asked: None,
                numbered: true,
                placed: true,
                stepped: true,
                shut: None,
                closed: false,
            },
            "CONTROL: after {what}"
        );
        world.subject.engine.release_query(row);
    }
}

/// What the program lets go of from inside its own transport's send is left there and gone with the
/// session's next step, in the order it was let go of: the subscriber with its sink, the face watch,
/// the job, the gets of an owner and a place of the ABI's. CONTROL: each is still held once the send
/// returned. Turned red, or hung, by a let-go that takes a lock inside the send
/// (`Session::leaves`), and by a step that waits before it does what was left
/// (`Session::do_left`).
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn what_is_let_go_of_inside_the_transports_own_send_goes_with_the_next_step() {
    use wz_capi_port::{Retraction, SessionApi};

    for (what, write) in WRITES {
        let (world, row, _replies) = asked(false);
        let engine = &world.subject.engine;
        let held: Arc<()> = Arc::default();
        let count = |more: usize, when: &str| {
            assert_eq!(Arc::strong_count(&held), 1 + more, "{when}: {what}");
        };
        let with = Arc::clone(&held);
        let subscriber = SessionApi::declare_entity_on_wire(
            &**engine,
            "demo/left",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    let _ = &with;
                }),
            ),
        )
        .expect("the session declares the subscriber")
        .id;
        #[cfg(feature = "ticker")]
        let (job, jobs) = {
            let with = Arc::clone(&held);
            let tick = wz_capi_port::Tick::shared(move || {
                let _ = &with;
                true
            });
            let job = wz_capi_port::Tickers::start_ticker(&**engine, 3_600_000, tick);
            (job.expect("a job starts"), 1)
        };
        #[cfg(not(feature = "ticker"))]
        let jobs = 0;
        let places = Arc::new(AtomicUsize::new(0));
        let place = Arc::clone(&places);
        world.settles("the declaration to cross", |_| true);
        count(1 + jobs, "CONTROL: what the session was given");

        let told: Arc<Mutex<Option<Retraction>>> = Arc::default();
        let into = Arc::clone(&told);
        let session = EngineHold::downgrade(engine);
        world.net.calls_inside(SUBJECT, move || {
            let engine = session.upgrade().expect("the session that sends");
            *into.lock().unwrap() = Some(SessionApi::undeclare_entity(&*engine, subscriber));
            #[cfg(feature = "ticker")]
            wz_capi_port::Tickers::stop_ticker(&*engine, job);
            engine.give_back_place(place_of(&place), counts);
        });
        write(&world);
        assert_eq!(
            told.lock().unwrap().take(),
            Some(Retraction::Unsent),
            "the undeclaration made inside {what}"
        );
        count(1 + jobs, "CONTROL: once the send returned");
        assert_eq!(places.load(Ordering::SeqCst), 0, "CONTROL: {what}");
        world.subject.step();
        count(0, "after the next step");
        assert_eq!(places.load(Ordering::SeqCst), 1, "{what}: the place");
        engine.release_query(row);
    }
}

/// What was let go of inside a send that no step followed goes with the session: a place given back
/// there goes back once, as the session's last holder lets it go. Turned red by an engine that goes
/// with what was left to it undone (`Session::retire_children`).
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn what_no_step_followed_goes_with_the_session() {
    let (world, row, _replies) = asked(false);
    let places = Arc::new(AtomicUsize::new(0));
    let place = Arc::clone(&places);
    let session = EngineHold::downgrade(&world.subject.engine);
    world.net.calls_inside(SUBJECT, move || {
        let engine = session.upgrade().expect("the session that sends");
        engine.give_back_place(place_of(&place), counts);
    });
    world.subject.put(b"put");
    world.subject.engine.release_query(row);
    assert_eq!(
        places.load(Ordering::SeqCst),
        0,
        "CONTROL: no step was made"
    );
    drop(world);
    assert_eq!(places.load(Ordering::SeqCst), 1);
}

/// A place whose giving back counts in `count`, which the test keeps past every step of it.
#[cfg(all(feature = "query", feature = "queryable"))]
fn place_of(count: &Arc<AtomicUsize>) -> crate::LeftPlace {
    let at = core::ptr::NonNull::from(&**count).cast();
    (at, at)
}

/// Count the giving back of a place [`place_of`] made.
#[cfg(all(feature = "query", feature = "queryable"))]
fn counts<P>(_: &mut P, (at, _): crate::LeftPlace) {
    // SAFETY: the count the test keeps past every step of the session.
    unsafe { at.cast::<AtomicUsize>().as_ref() }.fetch_add(1, Ordering::SeqCst);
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
        assert!(
            !world.queued(),
            "holder {holder}: a report not due at once left what the waiting face was sent unread"
        );
        // A put is taken with the end of its message still in its sender's link, for room the
        // session's queue had none of: the sender's own steps send it.
        world.peers[waiter].steps_until_not_due("the rest of what the waiting face is sent");
        world
            .subject
            .steps_until_not_due("the rest of the waiting face's message");
        let mut expected: Vec<u8> = (0..sent).collect();
        let heard = heard.lock().unwrap();
        assert!(heard.contains(&0xff), "{holder}'s message is rejoined");
        expected.retain(|of| !heard.contains(of));
        assert!(
            expected.is_empty(),
            "holder {holder}: {expected:?} of the waiting face came whole and is not handed"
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
    looks_stand(&world.subject);
    looks_stand(&world.peers[0]);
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
/// Turned red by a step that gathers its wait to find nothing (`Session::look_stands` left out), by
/// one that reads no mark of its links, whose sample never comes, and by one that leaves a due of
/// the rows out of what it reports.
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

/// How many of `steps` steps of `session` ended with nothing asked of its rows, and how many asked
/// its links' stack.
fn short(session: &Driven, steps: usize) -> [usize; 2] {
    let takes = &session.engine.takes;
    let read =
        || [&takes.short_steps, &takes.links_asked].map(|count| count.load(Ordering::SeqCst));
    let before = read();
    for _ in 0..steps {
        let _ = session.step();
    }
    let after = read();
    core::array::from_fn(|at| after[at] - before[at])
}

/// Step `session` until a step asks nothing: a link that came up owes its session a look for the
/// port held through its handshake and let go of after it (`Links::hold_ports`), in a build that
/// takes one handshake at once, and the wait gathered anew. No more than [`LOOKS`], or the
/// session never rests.
#[cfg(any(feature = "time-base", feature = "threads"))]
fn looks_stand(session: &Driven) {
    const LOOKS: usize = 4;
    assert!(
        (0..=LOOKS).any(|_| short(session, 1) == [1, 0]),
        "a session at rest looks again at each of {LOOKS} steps"
    );
}

/// A token of `engine` on [`KEY`], the row its undeclaration names.
#[cfg(feature = "liveliness")]
fn lives(engine: &Engine) -> wz_capi_port::EntityRow {
    engine
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::token(()),
        )
        .map(|token| token.id)
        .expect("the engine has liveliness")
}

/// What a liveliness subscriber of `engine` on [`KEY`] is handed: `true` for a token that came,
/// `false` for one that went.
#[cfg(feature = "liveliness")]
fn watches(engine: &Engine) -> Arc<Mutex<Vec<bool>>> {
    use wz_capi_port::LivelinessSink;
    use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
    let heard: Arc<Mutex<Vec<bool>>> = Arc::default();
    let into = Arc::clone(&heard);
    engine
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::liveliness_subscriber(
                false,
                LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                    into.lock()
                        .unwrap()
                        .push(sample.kind == LivelinessSampleKind::Put);
                }),
            ),
        )
        .expect("the engine has liveliness");
    heard
}

/// A session that told its links a declaration of its own, or a retraction, owes them nothing: the
/// step after it ends with nothing asked of the rows, as the one before it did. The CONTROL is the
/// peer, which hears each. Turned red by a telling of a settled face counted as a move of the links
/// (`Replays::tell_owed`).
#[cfg(feature = "liveliness")]
#[test]
fn a_step_after_the_sessions_own_declaration_is_as_short_as_before_it() {
    let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    let _heard = world.subscribed();
    let watched = watches(&world.peers[0].engine);
    world.settles("the peer's Interest to cross", |_| true);
    let _ = world.subject.step();
    assert_eq!(short(&world.subject, 2), [2, 0], "CONTROL: nothing moved");
    let token = lives(&world.subject.engine);
    assert_eq!(short(&world.subject, 2), [2, 0], "a token declared");
    world.settles("CONTROL: the peer to hear the token", |_| {
        *watched.lock().unwrap() == [true]
    });
    let _ = world.subject.step();
    assert_eq!(short(&world.subject, 2), [2, 0], "CONTROL: nothing moved");
    world.subject.engine.undeclare_entity(token);
    assert_eq!(short(&world.subject, 2), [2, 0], "a token undeclared");
    world.settles("CONTROL: the peer to hear it go", |_| {
        *watched.lock().unwrap() == [true, false]
    });
}

/// A declaration its link had no room for is the reader's to tell: the step after it looks at the
/// rows, and once the link takes bytes again the peer hears it. The link still holds bytes to write
/// here, which alone has the step look: that the telling counts its move is held by
/// `a_declaration_the_link_left_is_counted_and_one_it_took_is_not`. Turned red by a step that
/// passes over a link with bytes to write.
#[cfg(all(feature = "liveliness", feature = "query", wz_owes_answers))]
#[test]
fn a_step_after_a_declaration_the_link_had_no_room_for_looks_at_the_rows() {
    let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    let _heard = world.subscribed();
    let watched = watches(&world.peers[0].engine);
    world.settles("the peer's Interest to cross", |_| true);
    let _ = world.subject.step();
    assert_eq!(short(&world.subject, 2), [2, 0], "CONTROL: nothing moved");
    world.net.take_only(SUBJECT, 0);
    let _token = lives(&world.subject.engine);
    assert_eq!(short(&world.subject, 1)[0], 0, "a face is owed the token");
    assert!(watched.lock().unwrap().is_empty(), "CONTROL: not told yet");
    world.net.take_again(SUBJECT);
    world.settles("the peer to hear the token", |_| {
        *watched.lock().unwrap() == [true]
    });
}

/// A declaration its link had no room for is counted as a reach of its face, as one the link took is
/// not, those included whose bytes the link holds unwritten: how many it holds is the build's, so the
/// face is what says which declaration was left. The CONTROL is the peer, which hears each once the
/// link takes bytes. Turned red by a write
/// that leaves a change owed and counts nothing, or counts one the link took (`Replays::tell_owed`).
#[cfg(all(
    feature = "std",
    feature = "liveliness",
    feature = "query",
    wz_owes_answers,
    not(wz_told_at_once)
))]
#[test]
fn a_declaration_the_link_left_is_counted_and_one_it_took_is_not() {
    let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    let _heard = world.subscribed();
    let watched = watches(&world.peers[0].engine);
    world.settles("the peer's Interest to cross", |_| true);
    let engine = &world.subject.engine;
    let left = || !engine.owing_read_both_ways(false).1.is_empty();
    let moves = engine.link_moves();
    let mut token = Some(lives(engine));
    assert_eq!(engine.link_moves(), moves, "one the link took");
    world.settles("CONTROL: the peer to hear the token", |_| {
        *watched.lock().unwrap() == [true]
    });
    let moves = engine.link_moves();
    world.net.take_only(SUBJECT, 0);
    let mut told = 1;
    while !left() {
        assert_eq!(engine.link_moves(), moves, "{told} the link took");
        assert!(told < STEPS, "the link has room without end");
        match token.take() {
            Some(row) => {
                engine.undeclare_entity(row);
            }
            None => token = Some(lives(engine)),
        }
        told += 1;
    }
    assert!(told > 2, "CONTROL: the link held the bytes of one");
    assert_ne!(engine.link_moves(), moves, "one the link left");
    world.net.take_again(SUBJECT);
    world.settles("CONTROL: the peer to hear each", |_| {
        watched
            .lock()
            .unwrap()
            .iter()
            .copied()
            .eq((0..told).map(|at| at % 2 == 0))
    });
}

/// A step after one that found nothing ends with nothing asked of the rows or of the links' stack,
/// whether the session dialled or listens, and the one after a put hands the sample out and leaves
/// what the steps after it end by. The CONTROL is the sample. Turned red by a look kept nowhere, by a
/// step that asks no mark of its links (`Session::door`), whose sample never comes, and by a
/// turning step that leaves no look.
#[test]
fn a_short_step_finds_what_came_since_the_last() {
    const STEPS: usize = 50;
    let world = World::new(2, client_config().limits, SessionPolicy::defaults(), true);
    let heard = world.subscribed();
    let _ = (world.subject.step(), world.peers[0].step());
    for (who, session) in [("listens", &world.subject), ("dialled", &world.peers[0])] {
        assert_eq!(short(session, STEPS), [STEPS, 0], "{who}: {STEPS} steps");
    }
    for sample in 1..=3_u8 {
        world.peers[usize::from(sample) % 2].put(&[sample]);
        assert_eq!(short(&world.subject, 1)[0], 0, "a link holds the sample");
        assert_eq!(
            heard.lock().unwrap().last(),
            Some(&sample),
            "CONTROL: the step hands it out"
        );
        assert_eq!(
            short(&world.subject, STEPS),
            [STEPS, 0],
            "the steps after sample {sample}"
        );
    }
}

/// How many of `reads` reads the program makes with no bound of its own (`zp_spin_once`) of
/// `session` ended with nothing asked of its rows, how many gathered a wait, and how many asked its
/// links' stack.
fn read_ends(session: &Driven, reads: usize) -> [usize; 3] {
    let takes = &session.engine.takes;
    let read = || {
        [
            &takes.short_steps,
            &takes.pass_wait_dues,
            &takes.links_asked,
        ]
        .map(|count| count.load(Ordering::SeqCst))
    };
    let before = read();
    for _ in 0..reads {
        assert!(session.engine.spin_once(), "a session that stands");
    }
    let after = read();
    core::array::from_fn(|at| after[at] - before[at])
}

/// A read the program makes of a session whose config waits for nothing ends as a step bounded at
/// nothing does: with nothing asked where nothing came, and with the marked link's row turned where
/// a sample did, which it hands out. The CONTROL is the sample. Turned red by a read that takes its
/// bound from its caller alone (`Session::read_for_program`), which gathers a wait each time.
#[test]
fn a_read_of_a_session_that_waits_for_nothing_ends_as_a_step_does() {
    const READS: usize = 50;
    let world = World::reading_for(0, SessionPolicy::defaults());
    let heard = world.subscribed();
    let _ = world.subject.step();
    assert_eq!(read_ends(&world.subject, READS), [READS, 0, 0], "quiet");
    for sample in 1..=3_u8 {
        let before = turned_or_asked(&world.subject);
        world.peers[usize::from(sample) % 2].put(&[sample]);
        assert_eq!(
            read_ends(&world.subject, 1),
            [0; 3],
            "a link holds sample {sample}"
        );
        assert_eq!(
            heard.lock().unwrap().last(),
            Some(&sample),
            "CONTROL: the read hands it out"
        );
        let after = turned_or_asked(&world.subject);
        assert_eq!(after[0] - before[0], 1, "by its link's mark");
        assert_eq!(
            read_ends(&world.subject, READS),
            [READS, 0, 0],
            "after sample {sample}"
        );
    }
}

/// A read the program makes of a session whose config bounds its wait makes that wait each time,
/// though a step before it left word that nothing is there, and hands out what comes. The CONTROL
/// is the step that ends at that word. Turned red by a program's read that ends by the word whatever
/// its config waits (`Session::program_wait_us` at nothing), which a program that polls by its
/// socket's timeout spins on.
#[test]
fn a_read_of_a_session_that_waits_makes_its_wait_though_a_step_found_nothing() {
    const READS: usize = 5;
    let world = World::reading_for(READ_MS, SessionPolicy::defaults());
    let heard = world.subscribed();
    let _ = world.subject.step();
    assert_eq!(
        short(&world.subject, 1)[0],
        1,
        "CONTROL: a step ends at once"
    );
    let [short, waited, _] = read_ends(&world.subject, READS);
    assert_eq!([short, waited], [0, READS], "each read waits");
    world.peers[0].put(&[7]);
    let _ = read_ends(&world.subject, 1);
    assert_eq!(
        heard.lock().unwrap().last(),
        Some(&7),
        "the read hands it out"
    );
}

/// A step made inside a callback the session's own put runs reads nothing: with nothing there it ends
/// as any step does, and where a peer's sample came it is told a read is under way and hands the
/// sample to no callback inside another; the next step hands it out. The CONTROL is that next step.
/// Turned red by a door that turns a marked row whose reader is a callback (`Session::read_direct`
/// asked nothing), or that looks where nothing is there.
#[cfg(feature = "local-subscriber")]
#[test]
fn a_step_inside_the_callback_of_the_sessions_own_put_reads_nothing() {
    let world = World::reading_for(0, super::delivering_locally(&client_config()));
    let heard = world.subscribed();
    let answers: Arc<Mutex<Vec<_>>> = Arc::default();
    let (told, session) = (
        Arc::clone(&answers),
        EngineHold::downgrade(&world.subject.engine),
    );
    world
        .subject
        .engine
        .declare_entity_on_wire(
            "demo/own",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::SessionLocal,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    if let Some(engine) = session.upgrade() {
                        told.lock().unwrap().push(engine.step_once(0));
                    }
                }),
            ),
        )
        .expect("the session declares the subscriber");
    let own = || {
        world
            .subject
            .engine
            .publish_on_wire_all(
                "demo/own",
                &WireKey::literal(),
                &[1],
                &PublishOptions::put().with_locality(Locality::SessionLocal),
            )
            .expect("a put to the session itself");
    };
    world.settles("the declarations to cross", |_| true);
    let _ = world.subject.step();
    own();
    world.peers[0].put(&[7]);
    own();
    assert!(heard.lock().unwrap().is_empty(), "read by no callback");
    let answers = answers.lock().unwrap();
    assert_eq!(answers.len(), 2, "CONTROL: each put ran the callback");
    assert_eq!(answers[1], Err(wz_capi_port::StepRefused::ReadUnderWay));
    let _ = world.subject.step();
    assert_eq!(*heard.lock().unwrap(), [7], "CONTROL: the next step reads");
}

/// The steps of `session` that turned the rows their door found marked, and those that asked its
/// links' stack.
fn turned_or_asked(session: &Driven) -> [usize; 2] {
    let takes = &session.engine.takes;
    [&takes.marked_turns, &takes.links_asked].map(|count| count.load(Ordering::SeqCst))
}

/// The steps of `session` that read a link's session for what its row tells of it.
fn sessions_read(session: &Driven) -> usize {
    session.engine.takes.sessions_read.load(Ordering::SeqCst)
}

/// Once a look asked each link, a step that hands a sample out turns its link's row with no look
/// before or after, and with nothing read of its session, until a link comes: the next look names
/// it too, and its samples are handed out the same. The CONTROLs are the samples, and the sessions
/// the later link's handshake had read. Turned red by a step that looks again before its turn
/// (`Session::rows_named`) or after it (`Session::leaves_look`), by bits kept past a wait gathered anew
/// (`SessionWaits::MARKED` in `Session::seat_wait`), by a look that names no later link, and by a
/// step that reads a session no mark says moved (`stands` in `DirectFace::tell_facts`).
#[test]
fn a_step_that_finds_a_link_marked_turns_its_row_with_no_look() {
    let mut world = World::with_room(
        [1, 2],
        client_config().limits,
        SessionPolicy::defaults(),
        true,
        || None,
    );
    let heard = world.subscribed();
    let hands_out = |world: &World, peer: usize, sample: u8| {
        let before = turned_or_asked(&world.subject);
        let sessions = sessions_read(&world.subject);
        world.peers[peer].put(&[sample]);
        let next_ms = world.subject.step();
        assert_eq!(
            heard.lock().unwrap().last(),
            Some(&sample),
            "sample {sample}"
        );
        assert_ne!(next_ms, 0, "sample {sample} leaves nothing due at once");
        let after = turned_or_asked(&world.subject);
        let made: [usize; 2] = core::array::from_fn(|at| after[at] - before[at]);
        assert_eq!(made, [1, 0], "sample {sample}");
        // A build that ends a link by its peer's certificate asks the session for that date at each
        // step of the row (`Session::walk`).
        if !cfg!(feature = "link-expiry") {
            assert_eq!(
                sessions_read(&world.subject),
                sessions,
                "sample {sample} reads no session"
            );
        }
        assert_eq!(short(&world.subject, 5), [5, 0], "after sample {sample}");
    };
    let _ = short(&world.subject, 2);
    for sample in 1..=3 {
        hands_out(&world, 0, sample);
    }
    let asked = turned_or_asked(&world.subject)[1];
    let sessions = sessions_read(&world.subject);
    world.joins(None);
    world.settles("the later link's declarations", |_| true);
    assert!(
        sessions_read(&world.subject) > sessions,
        "CONTROL: the later link's handshake is read"
    );
    assert!(
        turned_or_asked(&world.subject)[1] > asked,
        "a later link is asked by itself"
    );
    let _ = short(&world.subject, 2);
    for sample in 4..=7 {
        hands_out(&world, usize::from(sample) % 2, sample);
    }
}

/// A step whose own look finds a link holding input hands it out and leaves its look to the steps
/// after it: one wait gathered in all, the steps after it end at their door, and the next sample is
/// handed out by its link's mark, the other link's row not reached. The CONTROLs are the look and
/// the samples. Turned red by a step that looks again once its rows were turned, by one that leaves
/// nothing (`Session::leaves_look`), and by a turn by the marks that walks every row
/// (`Session::pump`).
#[cfg(feature = "push")]
#[test]
fn a_step_that_looked_leaves_its_look_past_its_turn() {
    let world = World::new(2, client_config().limits, SessionPolicy::defaults(), true);
    let heard = world.subscribed();
    let _ = short(&world.subject, 2);
    world.subject.engine.tell_input_held(false);
    let before = turned_or_asked(&world.subject);
    world.peers[0].put(&[1]);
    let (came, next_ms) = counted(&world.subject, 1);
    assert_eq!(heard.lock().unwrap().last(), Some(&1), "CONTROL: the look");
    assert_eq!(came[0], 1, "one wait gathered");
    assert_ne!(next_ms, 0, "nothing is left due at once");
    assert_eq!(
        turned_or_asked(&world.subject),
        [before[0], before[1] + 1],
        "CONTROL: the step looked"
    );
    assert_eq!(short(&world.subject, 5), [5, 0], "after the look");
    world.peers[1].put(&[2]);
    let (came, _) = counted(&world.subject, 1);
    assert_eq!(heard.lock().unwrap().last(), Some(&2), "CONTROL: the mark");
    assert_eq!((came[0], came[2]), (0, 1), "no wait, and the one row");
    assert_eq!(turned_or_asked(&world.subject)[0], before[0] + 1);
}

/// A step whose door found a link marked and a connection waiting on its port beside it looks for
/// itself, hands the sample out, and the connection is taken after it. The CONTROL is the step
/// with the link alone marked. Turned red by a read that turns the marked rows and leaves a port's
/// mark to nobody (`ReaderOwn::others` in `Session::rows_named`).
#[test]
fn a_step_that_finds_a_port_marked_beside_a_link_looks() {
    let mut world = World::with_room(
        [1, 2],
        client_config().limits,
        SessionPolicy::defaults(),
        true,
        || None,
    );
    let heard = world.subscribed();
    let _ = short(&world.subject, 2);
    world.peers[0].put(&[1]);
    let before = turned_or_asked(&world.subject);
    let _ = world.subject.step();
    assert_eq!(
        turned_or_asked(&world.subject)[0],
        before[0] + 1,
        "CONTROL: the link alone"
    );
    let _ = short(&world.subject, 2);
    world.peers[0].put(&[2]);
    world.dials(None);
    let before = turned_or_asked(&world.subject);
    let _ = world.subject.step();
    let after = turned_or_asked(&world.subject);
    assert_eq!(after[0], before[0], "no row is turned by the marks alone");
    assert!(after[1] > before[1], "the step looks");
    assert_eq!(heard.lock().unwrap().last(), Some(&2), "and hands it out");
    world.settles("the later link to come up", |world| {
        world.subject.engine.faces_up() == 2
    });
}

/// A step handed its thread's word reads and reports as one that reads the word itself, and leaves
/// the seat free for the next. Turned red by a step that reads nothing for the word it was handed,
/// or one that never stands up.
#[cfg(all(feature = "query", feature = "queryable", feature = "threads"))]
#[test]
fn a_step_handed_its_threads_word_reads_as_any_other() {
    let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    let heard = world.subscribed();
    let _ = short(&world.subject, 2);
    let engine = &world.subject.engine;
    let me = core::num::NonZeroUsize::new(wz_platform::os::current_word());
    assert!(me.is_some(), "CONTROL: a thread has a word");
    for sent in 1..=2u8 {
        world.peers[0].put(&[sent]);
        let report = engine.step_reported_by(0, me).expect("the step reads");
        assert_eq!(report.faces_up, 1);
        assert_eq!(
            heard.lock().unwrap().last(),
            Some(&sent),
            "and hands it out"
        );
    }
}

/// A step whose door found a link marked, and which sits only once another step read that link's
/// end, looks for itself: no row is turned by the old marks, and the steps after it end at the door.
/// The CONTROL is the same step with nothing between. Turned red by a read that turns rows by what
/// its door read before another sat (`Session::pump_wait`).
#[cfg(all(feature = "query", feature = "queryable", feature = "threads"))]
#[test]
fn a_step_that_sits_after_another_read_turns_no_row_by_its_old_marks() {
    // A step bounded at nothing whose seat is taken only after `between` ran, its door having
    // looked before: what another thread's step does beside it.
    fn steps_after(engine: &Engine, between: impl FnOnce()) {
        let mut at = engine.door();
        between();
        if !at.is_quiet() {
            let _ = engine.read_direct(0, &mut at, None);
        }
    }

    let mut world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    let heard = world.subscribed();
    let _ = short(&world.subject, 2);
    let engine = &world.subject.engine;
    world.peers[0].put(&[1]);
    let before = turned_or_asked(&world.subject);
    steps_after(engine, || {});
    assert_eq!(*heard.lock().unwrap(), [1], "CONTROL: its own turn");
    assert_eq!(
        turned_or_asked(&world.subject),
        [before[0] + 1, before[1]],
        "CONTROL: by the door's marks"
    );
    drop(world.peers.pop());
    let turned = turned_or_asked(&world.subject)[0];
    let engine = &world.subject.engine;
    steps_after(engine, || {
        for _ in 0..STEPS {
            let _ = engine.step_reported(0);
            if engine.faces_up() == 0 {
                return;
            }
        }
        panic!("STALL: the link's end was never read");
    });
    assert_eq!(
        turned_or_asked(&world.subject)[0],
        turned + 1,
        "the step between turned the row, and no other did"
    );
}

/// A step that finds nothing takes no seat, so it neither waits for a read nor turns one away. The
/// CONTROL is the step that hands a sample out, which sits. Turned red by a step that sits before it
/// asks whether the last look stands (`Session::step_at`).
#[cfg(all(feature = "query", feature = "queryable", feature = "threads"))]
#[test]
fn a_short_step_takes_no_seat() {
    let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    let _heard = world.subscribed();
    let _ = world.subject.step();
    let engine = &world.subject.engine;
    let sits = engine.sits_in_the_seat();
    assert_eq!(
        short(&world.subject, 5),
        [5, 0],
        "CONTROL: they find nothing"
    );
    assert_eq!(engine.sits_in_the_seat(), sits, "no sit in five steps");
    world.peers[0].put(b"one");
    let _ = world.subject.step();
    assert_eq!(engine.sits_in_the_seat(), sits + 1, "CONTROL: the sample's");
}

/// A due a send wrote anew on its link's row, with nothing of the session held, is read by the next
/// step, which asks everything once, and the steps after it end by that look. Turned red by a step
/// that reads no due of the rows (`Session::door`).
#[cfg(all(
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "connectivity",
    not(wz_owners)
))]
#[test]
fn a_short_step_reads_a_due_a_send_brought_forward() {
    let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    let _heard = world.subscribed();
    let _ = world.subject.step();
    assert_eq!(short(&world.subject, 2), [2, 0], "CONTROL: nothing moved");
    world.subject.engine.leave_due_words_stale();
    assert_eq!(short(&world.subject, 1)[0], 0, "a due to be read anew");
    world.subject.steps_until_not_due("the due to be read");
    assert_eq!(short(&world.subject, 2), [2, 0], "and it was");
}

/// A row whose life is made due beside the seat, though it rested, is turned by the next step.
/// Turned red by a writer of a row's due that leaves it unsaid (`Session::arm_life` without
/// `QuietKept::stir`).
#[cfg(all(feature = "query", feature = "queryable", feature = "threads"))]
#[test]
fn a_short_step_ends_at_a_life_made_due_beside_the_seat() {
    let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    let _heard = world.subscribed();
    let _ = world.subject.step();
    assert_eq!(short(&world.subject, 2), [2, 0], "CONTROL: nothing moved");
    world.subject.engine.look_at_the_first_face_next();
    let (came, _) = counted(&world.subject, 1);
    assert!(came[2] > 0, "the step walks the rows");
}

/// An end asked of a link with no read told, as a call that lets go of another face's link asks it,
/// is carried out by the next step. Turned red by an end asked that leaves the row's due word
/// standing (`DirectEnd::abort` without `due_word::rearm_lent`).
#[test]
fn a_short_step_ends_at_a_links_end_asked_with_no_read_told() {
    let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    let dialled = &world.peers[0];
    let _ = dialled.step();
    assert_eq!(short(dialled, 2), [2, 0], "CONTROL: nothing moved");
    dialled.engine.end_dial_unwoken();
    let (came, _) = counted(dialled, 1);
    assert!(came[2] > 0, "the step walks the rows");
}

/// A step after a read task began is refused for the task, and one after the session's close as
/// closed, though the step before each found nothing to do. Turned red by a task begun
/// (`Session::begin_run`) or a close that leaves the look of that step standing
/// (`QuietKept::stir`).
#[cfg(feature = "threads")]
#[test]
fn a_short_step_ends_at_a_read_task_begun_and_at_the_sessions_close() {
    use wz_capi_port::{SessionDrive, StepRefused};
    let world = World::new(1, client_config().limits, SessionPolicy::defaults(), true);
    // What the peer sent as the session last stepped is read before the steps are counted.
    world.settles("what the peer sent to be read", |world| !world.queued());
    let engine = &world.subject.engine;
    looks_stand(&world.subject);
    assert_eq!(short(&world.subject, 2), [2, 0], "CONTROL: nothing moved");
    engine.arm_program_reader().expect("the task is armed");
    assert_eq!(
        engine.step_reported(0).err(),
        Some(StepRefused::ReadTaskRuns)
    );
    engine
        .cancel_program_reader()
        .expect("the task is withdrawn");
    world
        .subject
        .steps_until_not_due("the look after the task's");
    assert_eq!(short(&world.subject, 2), [2, 0], "CONTROL: nothing moved");
    SessionDrive::close(&**engine);
    assert_eq!(engine.step_reported(0).err(), Some(StepRefused::Closed));
}

/// In the one-lock form a put dropped on a face whose send holds the session is kept for the other
/// face, and the next step sends it there, though the step before the put found nothing to do.
/// Turned red by a put kept that leaves the look of that step standing (`Session::hand_off`
/// without `QuietKept::stir`).
#[cfg(all(
    feature = "query",
    feature = "queryable",
    feature = "threads",
    wz_one_lock
))]
#[test]
fn a_short_step_ends_at_a_put_kept_for_another_face() {
    use wz_session_core::policy::HeldPublishDrop;
    let mut policy = SessionPolicy::defaults();
    policy
        .select_held_publish_drop(HeldPublishDrop::HeldFaces)
        .expect("the build's domain holds the value");
    let world = World::new(2, client_config().limits, policy, true);
    let heard: Vec<_> = world.peers.iter().map(|peer| hears(&peer.engine)).collect();
    world.settles("the declarations to cross", |_| true);
    let session = &world.subject.engine;
    // A put that may be dropped waits in a session its program drives, and is kept for no face.
    session.driven_by_the_library();
    assert_eq!(short(&world.subject, 2), [2, 0], "CONTROL: nothing moved");
    let options = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(wz_session_core::qos::CongestionControl::Drop);
    let mut put = None;
    // The put only tries the session it finds held, so the holder's own thread makes it.
    session.holding_as_a_send_on(0, || {
        put = Some(session.publish_on_wire_all(KEY, &WireKey::literal(), &[7], &options));
    });
    assert_eq!(
        (put, session.handed_owed()),
        (Some(Ok(0)), true),
        "CONTROL: the put is kept"
    );
    assert_eq!(short(&world.subject, 1)[0], 0, "the step sends it");
    world.settles("the put to cross", |_| {
        heard.iter().any(|each| !each.lock().unwrap().is_empty())
    });
}

/// A due that came is served by the step that finds it come, and no step before it walks a row:
/// steps made a millisecond short of the reported due do nothing, and the one past it turns the
/// rows. The CONTROL is the due the next report gives, which is later again. Turned red by a step
/// that is over by its links' marks alone (`Session::door` without the rows' dues).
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
/// (`SessionWaits::DIALS_NAMED`), by one that passes the entry over, whose dial is asked only at its
/// own time, on a clock that stands still here, and by one that puts the entries anew once the dial is
/// answered (`Session::rows_named`).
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
    assert!(
        world.net.joins(session, link, AppLinkKind::StreamDial),
        "the far end is taken"
    );
    let _ = world
        .net
        .transport(PEER)
        .event(link, ProgramEvent::Connected);
    world.settles("the link to come up again", |world| {
        world.peers[0].engine.faces_up() == 1
    });
}

/// Steps of sessions whose build holds the system's sockets and the program's transport as one
/// type, which only the transport tells of with no call of the system's.
#[cfg(feature = "link-settings")]
mod two_stacks {
    use core::net::{IpAddr, Ipv4Addr};

    use wz_session_core::link_settings::{LinkCarrier, LinkSettings, LinkStatements};

    use super::*;
    use crate::either_links::EitherLinks;
    use crate::tests::sim::{SimIpLinks, SESSION_HOST};
    use crate::tests::Stated;
    use crate::ComposedLinks;

    /// The place every socket of the two stacks fits.
    type Place = crate::OneOf<<SimIpLinks as ComposedLinks>::Place, crate::app_link::AppSockets>;
    type Sockets = <SimIpLinks as ComposedLinks>::PlacedIn<Place>;
    type Program = crate::app_link::AppLinks<crate::LinkCount, Place, SeededEntropy>;
    type Engine = Session<EitherLinks<Sockets, Program>, SetClock>;

    /// Where the session reported on listens on the world's sockets.
    const ON_SOCKETS: &str = "tcp/10.0.0.2:7447";

    /// The steps each count is read over.
    const IDLE_STEPS: usize = 50;

    fn open(sim: &Sim, config: Stated, links: EitherLinks<Sockets, Program>) -> EngineHold<Engine> {
        use crate::open_source::OpenSource;
        let storage = crate::arena::OpenStorage {
            memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
            plan: crate::arena::PlanFrom::config(),
        };
        config
            .open_with(|input| {
                Session::assemble(
                    links,
                    sim.clock(),
                    sim.entropy(),
                    input,
                    SessionPolicy::defaults(),
                    crate::OpenKeyIds::none(),
                    storage,
                )
            })
            .and_then(|engine| Session::open_assembled_until(engine, crate::OpenUntil::DialBegun))
            .expect("the session opens")
    }

    fn sockets(sim: &Sim, host: IpAddr) -> Sockets {
        sim.ip_links::<SeededEntropy>(host).placed_in::<Place>()
    }

    /// The session reported on: it listens on `at`, for `faces` peers.
    fn listening(faces: usize, at: &[&str]) -> Stated {
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                max_faces: faces + 1,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa0),
                ..asks
            })
            .listen(at.iter().copied())
    }

    /// Peer `peer`, which dials the session reported on over the world's sockets.
    fn dialler(sim: &Sim, peer: u8) -> EngineHold<Engine> {
        let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9 + peer));
        let config = client_config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xd1 + peer),
                ..asks
            })
            .dial([ON_SOCKETS]);
        open(sim, config, EitherLinks::Left(sockets(sim, host)))
    }

    fn step(engine: &Engine) -> u32 {
        engine
            .step_reported(0)
            .expect("a session the program drives steps")
            .next_due_ms
    }

    fn put(engine: &Engine, payload: u8) {
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        engine
            .publish_on_wire_all(KEY, &WireKey::literal(), &[payload], &remote)
            .expect("a put the link carries");
    }

    /// Step `engines`, and `beside`, until `done` holds and none is due at once.
    fn settles(engines: &[&Engine], beside: Option<&Driven>, what: &str, done: impl Fn() -> bool) {
        for _ in 0..STEPS {
            let mut rests = beside.is_none_or(|driven| driven.step() != 0);
            for engine in engines {
                rests &= step(engine) != 0;
            }
            if rests && done() {
                return;
            }
        }
        panic!("STALL: {what} never came about");
    }

    /// What [`IDLE_STEPS`] steps of `engine` with nothing to do came to: the rows its passes
    /// walked, the reads of the world's streams, the steps that asked its links' stack, and the
    /// walks of its rows for their dues alone, which a report makes where its step left it none.
    fn idle(sim: &Sim, engine: &Engine) -> [usize; 4] {
        let read = || {
            [
                engine.takes.face_passes.load(Ordering::SeqCst),
                sim.stream_reads(),
                engine.takes.links_asked.load(Ordering::SeqCst),
                engine.takes.dues_walked.load(Ordering::SeqCst),
            ]
        };
        // The wait that names what the session waits on is gathered, and its links asked, once.
        for _ in 0..2 {
            let _ = step(engine);
        }
        let before = read();
        for _ in 0..IDLE_STEPS {
            let _ = step(engine);
        }
        let after = read();
        core::array::from_fn(|at| after[at] - before[at])
    }

    /// A step with nothing to do of a session over sockets turns no row, reads no socket and does
    /// not ask again what the stack cannot tell, whether it dialled or listens, with one link and
    /// with several. The CONTROL is the put each peer sends after, which the listener's steps read
    /// off its socket and hand out. Turned red by a wait that finds what it cannot tell ready,
    /// whose every step reads every socket, by a session that counts such an entry as asked
    /// (`Session::entries_marked`), and by a look that leaves the report to read the rows' dues
    /// again (`StepRead::left_us`).
    #[test]
    fn an_idle_step_over_sockets_turns_no_row_and_reads_no_socket() {
        for faces in [1_u8, 4] {
            let sim = Sim::new(SEED);
            let subject = open(
                &sim,
                listening(usize::from(faces), &[ON_SOCKETS]),
                EitherLinks::Left(sockets(&sim, SESSION_HOST)),
            );
            let peers: Vec<_> = (0..faces).map(|peer| dialler(&sim, peer)).collect();
            let heard = hears(&subject);
            let all: Vec<&Engine> = core::iter::once(&*subject)
                .chain(peers.iter().map(|peer| &**peer))
                .collect();
            settles(&all, None, "every link to come up", || {
                subject.faces_up() == usize::from(faces)
            });
            for (who, engine) in [("listens", all[0]), ("dialled", all[1])] {
                assert_eq!(
                    idle(&sim, engine),
                    [0; 4],
                    "{who}, {faces} peers: rows, reads, asks and dues in {IDLE_STEPS} steps"
                );
            }
            let reads = sim.stream_reads();
            for (peer, engine) in (0..faces).zip(&all[1..]) {
                put(engine, peer);
            }
            settles(&all, None, "CONTROL: each peer's put", || {
                heard.lock().unwrap().len() == usize::from(faces)
            });
            assert!(sim.stream_reads() > reads, "CONTROL: read off the sockets");
            for engine in all {
                wz_capi_port::SessionDrive::close(engine);
            }
        }
    }

    /// The listener and `faces` sessions that dial it, none stepped yet, on a listener that holds no
    /// face more and takes `pending` of them in their handshake at once.
    fn dialled_at_once(
        sim: &Sim,
        faces: u8,
        pending: usize,
    ) -> (EngineHold<Engine>, Vec<EngineHold<Engine>>) {
        let config = listening(usize::from(faces), &[ON_SOCKETS]).with(|config| CoopConfig {
            max_faces: usize::from(faces),
            accept_pending: pending,
            ..config
        });
        let subject = open(sim, config, EitherLinks::Left(sockets(sim, SESSION_HOST)));
        let peers = (0..faces).map(|peer| dialler(sim, peer)).collect();
        (subject, peers)
    }

    /// Those of `counts`, handshakes at once, that the build admits: one alone at zenoh-pico's
    /// preset, over which a session is refused its open.
    fn admitted<const N: usize>(counts: [usize; N]) -> impl Iterator<Item = usize> {
        counts
            .into_iter()
            .filter(|count| *count <= wz_session_core::caps::MAX_ACCEPT_PENDING)
    }

    /// Step the listener and its peers in turn, `pass_ms` between two rounds, until every peer is a
    /// face of the listener's: the rounds it took, `None` where [`STEPS`] of them did not do.
    fn rounds_to_attach(
        sim: &Sim,
        subject: &Engine,
        peers: &[EngineHold<Engine>],
        pass_ms: u64,
    ) -> Option<usize> {
        (0..STEPS).find(|_| {
            let _ = step(subject);
            for peer in peers {
                let _ = step(peer);
            }
            sim.advance_ms(pass_ms);
            subject.faces_up() == peers.len() && peers.iter().all(|peer| peer.faces_up() == 1)
        })
    }

    /// Every session that dials a listener at the same time becomes a face of it, up to as many as
    /// it holds, whether it takes one handshake at once, some or all of them, with the clock
    /// standing still and with time passing between the steps. Turned red by a step that answers
    /// it has nothing to do while a connection waits on its port (`Session::look_stands`).
    #[test]
    fn as_many_as_a_listener_holds_attach_when_they_dial_at_once() {
        for faces in [2_u8, 9, 10] {
            for pending in admitted([1, usize::from(faces) / 2, usize::from(faces)]) {
                for pass_ms in [0, 1, 40] {
                    let sim = Sim::new(SEED);
                    let (subject, peers) = dialled_at_once(&sim, faces, pending);
                    let rounds = rounds_to_attach(&sim, &subject, &peers, pass_ms);
                    assert!(
                        rounds.is_some(),
                        "{} of {faces} attached, {pending} handshakes at once, {pass_ms} ms a round",
                        subject.faces_up()
                    );
                    for engine in core::iter::once(&subject).chain(&peers) {
                        wz_capi_port::SessionDrive::close(&**engine);
                    }
                }
            }
        }
    }

    /// From every order in which a listener and two sessions that dial it take their first steps,
    /// both attach: no order leaves a step of the listener's answering that nothing is to do while
    /// one is still to attach. Every order of [`FIRST_STEPS`] steps among the three is run, then
    /// the three in turn. Turned red as
    /// [`as_many_as_a_listener_holds_attach_when_they_dial_at_once`] is, by the orders that reach
    /// it.
    #[test]
    fn from_every_order_of_the_first_steps_each_that_dials_attaches() {
        const FIRST_STEPS: u32 = 6;
        for pending in admitted([1, 2]) {
            for order in 0..3_usize.pow(FIRST_STEPS) {
                let sim = Sim::new(SEED);
                let (subject, peers) = dialled_at_once(&sim, 2, pending);
                let mut left = order;
                for _ in 0..FIRST_STEPS {
                    let _ = match left % 3 {
                        0 => step(&subject),
                        peer => step(&peers[peer - 1]),
                    };
                    left /= 3;
                }
                assert!(
                    rounds_to_attach(&sim, &subject, &peers, 0).is_some(),
                    "order {order}, {pending} handshakes at once: {} attached",
                    subject.faces_up()
                );
                for engine in core::iter::once(&subject).chain(&peers) {
                    wz_capi_port::SessionDrive::close(&**engine);
                }
            }
        }
    }

    /// A session with a link of each stack turns no row and reads no socket at a step with nothing
    /// to do, and hands out what comes on either. Turned red by a socket's untold answer read as
    /// input beside a program's link that tells.
    #[test]
    fn an_idle_step_over_both_stacks_turns_no_row_and_hands_out_what_either_brings() {
        let sim = Sim::new(SEED);
        let net = Arc::new(Net::default());
        let transport = net.joined_by(Some(this_thread));
        let mut statements = LinkStatements::new();
        statements
            .state(
                ON_SOCKETS,
                LinkSettings::default().with_carrier(LinkCarrier::System),
            )
            .expect("a carrier");
        let config = listening(2, &[AT, ON_SOCKETS]).stating(statements);
        let program = crate::app_link::AppLinks::new(
            SessionTransport::new(transport.clone(), &config.limits).driven_on(this_thread()),
        )
        .counted_by::<crate::LinkCount>()
        .drawing::<SeededEntropy>()
        .waited_by_owner()
        .placed_in::<Place>();
        let subject = open(
            &sim,
            config,
            EitherLinks::both(sockets(&sim, SESSION_HOST), program),
        );
        let near = Driven::open(
            &net,
            &sim,
            client_config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial([AT]),
            SessionPolicy::defaults(),
            true,
        );
        let far = dialler(&sim, 0);
        let heard = hears(&subject);
        settles(
            &[&subject, &far],
            Some(&near),
            "both links to come up",
            // Each end knows of its own link by a step of its own.
            || subject.faces_up() == 2 && near.engine.faces_up() == 1 && far.faces_up() == 1,
        );
        assert_eq!(
            idle(&sim, &subject),
            [0; 4],
            "rows, reads, asks and dues in {IDLE_STEPS} steps"
        );
        near.put(&[1]);
        settles(&[&subject, &far], Some(&near), "the program's put", || {
            *heard.lock().unwrap() == [1]
        });
        put(&far, 2);
        settles(&[&subject, &far], Some(&near), "the socket's put", || {
            *heard.lock().unwrap() == [1, 2]
        });
        for engine in [&subject, &far] {
            wz_capi_port::SessionDrive::close(&**engine);
        }
        drop(near);
        transport.end_drive(this_thread());
    }
}

/// A read asked for one unit takes one batch of one link: a batch lying behind it in the link, and
/// another link's, are left to the reads after it, each handed once, and a read of none left says
/// so. CONTROL: a whole read takes every link's. Turned red by a link's row read after the read took
/// its unit (`Took::full`), or by a look that stands past the input left (`Session::pump`).
#[cfg(not(feature = "threads"))]
#[test]
fn a_read_of_one_unit_leaves_the_other_links_input_to_the_reads_after() {
    use crate::ReadTook;
    const PEERS: usize = 2;
    const PUTS: usize = 2;
    let world = World::new(
        PEERS,
        client_config().limits,
        SessionPolicy::defaults(),
        true,
    );
    let heard = world.subscribed();
    let read = |single| world.subject.engine.read_took(single).expect("it reads");
    for single in [true, false] {
        heard.lock().unwrap().clear();
        for put in 0..PUTS {
            for (at, peer) in world.peers.iter().enumerate() {
                peer.put(&[(PUTS * at + put) as u8]);
            }
        }
        for at in 1..=PEERS * PUTS {
            assert_eq!(read(single), ReadTook::Input, "single {single}: read {at}");
            let handed = if single { at } else { PEERS * PUTS };
            assert_eq!(heard.lock().unwrap().len(), handed, "single {single}");
            if !single {
                break;
            }
        }
        assert_eq!(
            read(single),
            ReadTook::Nothing,
            "single {single}: none left"
        );
        let mut samples = heard.lock().unwrap().clone();
        samples.sort_unstable();
        assert_eq!(samples, [0, 1, 2, 3], "single {single}: each sample once");
    }
}

/// A read asked for one unit comes to each link in turn: a link whose peer sends on and on, a batch
/// before each read, keeps none of the others' input from the reads for more than one read of each
/// row. CONTROL: the loud link's batches are read meanwhile, one a read. Turned red by a read that
/// begins its pass at the first row whatever row the reads before it began at (`Session::pass_past`).
#[cfg(not(feature = "threads"))]
#[test]
fn reads_of_one_unit_come_to_every_link_beside_one_that_never_runs_dry() {
    use crate::ReadTook;
    const PEERS: usize = 3;
    const QUIET: u8 = 100;
    for loud in 0..PEERS {
        let world = World::new(
            PEERS,
            client_config().limits,
            SessionPolicy::defaults(),
            true,
        );
        let heard = world.subscribed();
        for (at, peer) in world.peers.iter().enumerate() {
            if at != loud {
                peer.put(&[QUIET + at as u8]);
            }
        }
        // A pass begins at each row once in as many reads as the table has rows: the dial role's and
        // one for each peer.
        let most = PEERS + 1;
        let quiet = |heard: &Mutex<Vec<u8>>| {
            let heard = heard.lock().unwrap();
            heard.iter().filter(|&&sample| sample >= QUIET).count()
        };
        // The loud link holds a batch past the one each read may take.
        world.peers[loud].put(&[0]);
        for read in 1..=2 * most {
            world.peers[loud].put(&[read as u8]);
            assert_eq!(
                world.subject.engine.read_took(true).expect("it reads"),
                ReadTook::Input,
                "loud {loud}: read {read}"
            );
            assert_eq!(heard.lock().unwrap().len(), read, "loud {loud}: one a read");
        }
        assert_eq!(
            quiet(&heard),
            PEERS - 1,
            "loud {loud}: the other links' input is read beside it"
        );
        assert!(
            heard.lock().unwrap().len() > PEERS - 1,
            "loud {loud}: CONTROL: the loud link is read too"
        );
    }
}
