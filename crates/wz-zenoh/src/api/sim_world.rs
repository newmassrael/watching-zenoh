//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here is the simulated world this crate's tests open
// sessions in, over a transport of the program's; upstream has no file of
// it, and none of it is upstream's.

//! The simulated world behind this crate's cooperative engine: sessions opened for a driver
//! (`OpenBuilder::for_driver`) over a transport the program supplies (`Config::set_transport`),
//! whose program is this module's in-memory network of streams, and turned from the test's thread.
//!
//! The program's transport is the one seam a test of this crate has: the links over it are the
//! engine's own (`wz_capi_coop::app_link`), as a program with a stack of its own runs them, so
//! nothing of the subject is replaced. Every session of the world is turned by the world: its open
//! only begins its dial and starts no task, and a pass of the world turns each session once with
//! nothing waited for. A send only delivers, as no open waits on a peer. The world is at rest for
//! an instant when that is a fact of it ([`World::rests`]): no transport owes its sessions or the
//! program anything (no byte unread, no accepted stream untaken, no byte held for the program),
//! and no session's last turn asked to be turned again at once.
//!
//! The world's time is its own: every session runs on a time base the world supplies
//! (`Config::set_time_base`), which moves only when the world moves it, so no host clock is
//! read and a pass counts no time. At rest for an instant, the world moves its time on to the
//! nearest wait its sessions asked for, so what a timer of theirs does (a batching window, a
//! router's tick, a keep-alive) comes about in turn. It is settled ([`World::settled`]) once
//! [`QUIET_MS`] of its time passed with it at rest and nothing carried. Guards are counts of
//! passes.
//!
//! What a run does is a function of its script and the world's seed ([`World::seeded`]): the seed
//! draws the order the sessions are turned in at each pass, the zid of a session whose
//! configuration states none, and everything a session draws ([`Entropy`]). A test that runs under
//! each seed of the run (`wz_host_test_support::seeds::each_seed`) names the seed it failed under,
//! which is all a failure needs to be had again.
//!
//! A world listens on as many locators as its sessions state, each a stream listener of the
//! session that opened it; a dial of a locator no session listens on is refused at once.
//!
//! The tests of this crate have the world, and those of a crate above it do through the feature
//! `test-support` (`crate::test_support`), which leaves every session opened outside a world as it
//! was.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use wz_capi_coop::ClockSource;
use wz_session_core::entropy::{EntropyHolding, EntropySource, EntropyUnavailable, SharedDraw};
use wz_workload::mutation::splitmix64;
use zenoh_core::Wait;
use zenoh_result::ZResult;

use crate::api::builders::session::OpenBuilder;
use crate::api::config::Config;
use crate::config::{AppLinkKind, AppPort, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend};
use crate::config::{InboundRefusal, ProgramTime, ProgramTransport, TimeBase, TimeBaseStorage};
use crate::session::{DrivenRun, DrivenSession, DrivenTurn, Session, SessionDriver};
use crate::time::NTP64;

/// The most passes a turn makes: a script that never brings its outcome about fails rather than
/// hangs.
const TURNS: usize = 1_024;

/// The bound a turn is asked for, which the world never waits: it reads only whether the session
/// asks to be turned again at once.
const TURN_BOUND_MS: u32 = 1_000;

/// How long of its time the world passes at rest with nothing carried before it is settled: past
/// the timers that carry what a session was asked for (its batching window, its router's tick),
/// and short of the keep-alives of upstream's lease, which would carry something again. A world of
/// a shorter lease never settles.
const QUIET_MS: u64 = 1_000;

/// How many of the last sends a world keeps for the message of a failure, and how much of each: the
/// transport header, its number and the head of the first message in it.
const LAST_SENDS: usize = 12;
const LAST_SEND_BYTES: usize = 24;

/// The world's time when it is made, in nanoseconds: an epoch of its own, apart from zero.
const EPOCH_NS: u64 = 1_000_000_000;

/// The instant of the wall clock a world's time counts from: after any stamp a test makes of a few
/// seconds past the Unix epoch, and years before the host's clock, so neither is taken for a stamp
/// of the world's.
const WALL_NS: u64 = 1_000_000_000 * 1_000_000_000;

/// The world's stream for the order its passes turn the sessions in, apart from the ones its
/// sessions draw from.
const SCHEDULE_STREAM: u64 = 0x5343_4845_4455_4c45;

/// The step of a splitmix64 stream, by which the streams of a world's sessions are set apart.
const STREAM_STEP: u64 = 0x9e37_79b9_7f4a_7c15;

thread_local! {
    /// What the session this thread is opening in a world has of it.
    static OPENING: Cell<Option<OpenInWorld>> = const { Cell::new(None) };
}

/// What a session of a world has in place of the host's: the stream it draws from, and the world's
/// time, by which it stamps.
#[derive(Clone, Copy)]
struct OpenInWorld {
    stream: u64,
    now_ns: &'static AtomicU64,
}

/// Whether this thread is opening a session of a world, whose shared memory is then the world's.
#[cfg(all(feature = "shared-memory", feature = "unstable"))]
pub(crate) fn is_opening() -> bool {
    OPENING.get().is_some()
}

/// Run `open` with `lent` as what a session it opens draws from and stamps by. It is that open's
/// alone, however it ends: any other open of the process, on this thread later or on another now,
/// has the host's source and the host's clock.
fn lending<T>(lent: OpenInWorld, open: impl FnOnce() -> T) -> T {
    struct Closed;
    impl Drop for Closed {
        fn drop(&mut self) {
            OPENING.set(None);
        }
    }
    let _closed = Closed;
    OPENING.set(Some(lent));
    open()
}

/// What a session of a build with the world draws from: a session a world opens, a stream of
/// the world's seed, and any other the host's source. Either way it is drawn from through a shared
/// reference, as the host's source alone is, so a session of the world holds its source as a
/// program's session does.
pub enum Entropy {
    /// The host's source.
    Host,
    /// A splitmix64 stream, by its state.
    Seeded(AtomicU64),
}

impl Entropy {
    /// The source of the session this thread is opening.
    pub(crate) fn of_the_open() -> Self {
        OPENING
            .get()
            .map_or(Self::Host, |lent| Self::Seeded(AtomicU64::new(lent.stream)))
    }

    fn fill(&self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        let state = match self {
            Self::Host => return wz_runtime_posix::host::Entropy.try_fill_bytes(buf),
            Self::Seeded(state) => state,
        };
        for chunk in buf.chunks_mut(8) {
            // Each draw takes the state its step finds, so no two draws are of one state.
            let mut found = state.fetch_add(STREAM_STEP, Ordering::Relaxed);
            let word = splitmix64(&mut found).to_le_bytes();
            chunk.copy_from_slice(&word[..chunk.len()]);
        }
        Ok(())
    }
}

impl EntropySource for Entropy {
    fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        self.fill(buf)
    }
}

impl EntropyHolding for Entropy {
    const SHARED: Option<SharedDraw<Self>> = Some(SharedDraw::new(Self::fill));
}

/// The clock of a session of a build with the world: the host's, and for a session a world opens
/// one that tells the world's wall clock. That session's timers run on the world's time base, so
/// what this clock adds to them is the time the session stamps by.
#[derive(Clone, Copy)]
pub enum Clock {
    /// The host's clock, whose wall clock is the host's.
    Host(wz_runtime_posix::host::Clock),
    /// A world's time.
    World(&'static AtomicU64),
}

impl Clock {
    /// The clock of the session this thread is opening.
    pub(crate) fn of_the_open() -> Self {
        OPENING
            .get()
            .map_or(Self::Host(wz_runtime_posix::host::Clock), |lent| {
                Self::World(lent.now_ns)
            })
    }
}

impl ClockSource for Clock {
    fn now_us(&self) -> u64 {
        match self {
            Self::Host(clock) => clock.now_us(),
            Self::World(now_ns) => now_ns.load(Ordering::Acquire) / 1_000,
        }
    }

    fn tells_the_wall() -> bool {
        true
    }

    fn wall_ns(&self) -> Option<u64> {
        match self {
            Self::Host(_) => None,
            Self::World(now_ns) => Some(WALL_NS + now_ns.load(Ordering::Acquire)),
        }
    }
}

/// The world's time, as its sessions' time base reads it.
struct WorldTime(&'static AtomicU64);

impl ProgramTime for WorldTime {
    fn now_ns(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

/// One end of a stream: the transport it is a link of, by the index the world made it under, and
/// the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct End {
    transport: usize,
    link: LinkHandle,
}

/// The transport index of the ends a test holds by hand, which no transport of the world has.
const BY_HAND: usize = usize::MAX;

/// What an end held by hand received and was not asked for, and whether its stream ended.
#[derive(Default)]
struct Held {
    unread: Vec<u8>,
    over: bool,
}

/// A session the world turns: its driver, the run the driver's turns name, and whether its last
/// turn asked to be turned again at once.
struct Turned {
    key: usize,
    driver: SessionDriver,
    run: DrivenRun,
    again: bool,
    /// What its last turn asked to wait, in milliseconds.
    waited_ms: u32,
    /// When its keep-alives' last turn asked to be turned again, in milliseconds: `None` for a
    /// session whose read sends them.
    lease_in_ms: Option<u64>,
}

#[derive(Default)]
struct State {
    /// Each transport the world made, by index.
    transports: Vec<ProgramTransport>,
    /// Each locator a session of the world listens on, and its listener.
    listeners: Vec<(String, End)>,
    /// The two ends of each stream the world carries.
    streams: Vec<[End; 2]>,
    /// The sessions a pass turns.
    turned: Vec<Turned>,
    /// The key the next session is turned by.
    next_key: usize,
    /// Streams a listener accepted, which names each one's remote end.
    accepted: u8,
    /// The locators a dial named that no session of the world listens on.
    refused_dials: Vec<String>,
    /// How many times the world carried something: bytes, a stream taken or a stream ended.
    moves: u64,
    /// The world's time since which it was at rest with nothing carried, in nanoseconds.
    quiet_from_ns: u64,
    /// When the world last carried bytes to each session it carried any to, by the session's
    /// transport, in nanoseconds of its time: when the session last heard anything.
    heard_at_ns: BTreeMap<usize, u64>,
    /// The state of the stream the order of each pass is drawn from.
    schedule: u64,
    /// A digest of everything the world carried, in order: to whom, at which instant of its time
    /// and which bytes.
    carried: u64,
    /// The ends a test holds by hand, each by its link less one: listeners among them, which
    /// receive nothing.
    held: Vec<Held>,
    /// The streams a listener held by hand accepted and was not asked for: the listener, and its
    /// end of the stream.
    held_accepted: Vec<(End, End)>,
    /// What each session wrote, by its transport, since the world was asked to keep it
    /// ([`World::keep_what_is_sent`]).
    written: Option<BTreeMap<usize, Vec<u8>>>,
    /// The last sends the world carried, the latest last, each as its sender and its first bytes:
    /// what a run that does not settle went on saying ([`World::reading`]).
    last_sends: std::collections::VecDeque<String>,
    /// What the world calls once from inside the next send of a session, and that session's
    /// transport ([`World::calls_inside`]).
    #[cfg(test)]
    inside: Option<(usize, Box<dyn FnOnce() + Send>)>,
    /// Whether the world drops what any session sends, as a network that falls silent does.
    silent: bool,
    /// The keys of the sessions whose run a turn found over, which the world turns no more.
    over: BTreeSet<usize>,
    /// The keys of the sessions whose run may end ([`Node::may_end`]).
    may_end: BTreeSet<usize>,
    /// The transports of the sessions the world turns no more, whose unread bytes no turn is owed.
    unturned: BTreeSet<usize>,
}

impl State {
    /// A new end a test holds by hand.
    fn hold(&mut self) -> End {
        self.held.push(Held::default());
        End {
            transport: BY_HAND,
            link: LinkHandle::try_from(self.held.len()).expect("a count of ends"),
        }
    }

    /// What `end` holds, for an end held by hand.
    fn held(&mut self, end: End) -> Option<&mut Held> {
        let at = usize::try_from(end.link).ok()?.checked_sub(1)?;
        self.held.get_mut(at).filter(|_| end.transport == BY_HAND)
    }

    /// The other end of the stream `end` is an end of.
    fn peer_of(&self, end: End) -> Option<End> {
        self.streams.iter().find_map(|[one, other]| {
            if *one == end {
                Some(*other)
            } else if *other == end {
                Some(*one)
            } else {
                None
            }
        })
    }
}

/// A network of streams between sessions of this crate, and the turns that turn them.
pub struct World {
    /// What every draw of the world and of its sessions comes from.
    seed: u64,
    state: Mutex<State>,
    /// The world's time, in nanoseconds.
    now_ns: &'static AtomicU64,
    /// The time base every session of the world runs on, which reads [`Self::now_ns`].
    time_base: TimeBase,
    /// The thread the world was made on, where no buffer is left to the host's watchdog.
    #[cfg(feature = "shared-memory")]
    _thread: zenoh_shm::api::provider::shm_provider::WorldThread,
}

/// The program's calls of one transport of the world: the world, held weakly as the world holds
/// the transport, and the transport's index in it.
struct Side {
    world: Weak<World>,
    transport: usize,
}

/// A session of the world. Dropped, the world lets go of its driver first, which ends its run, so
/// the close the session makes as it goes waits for nothing.
pub struct Node {
    world: Arc<World>,
    key: usize,
    /// The index of the transport its links are of.
    transport: usize,
    session: Option<Session>,
}

impl core::ops::Deref for Node {
    type Target = Session;

    fn deref(&self) -> &Session {
        self.session
            .as_ref()
            .expect("a node holds its session until it is dropped")
    }
}

impl Node {
    /// State that this session's run may end, as a client's does whose one dial is refused; the run
    /// of any other session found over fails the test.
    pub fn may_end(&self) {
        self.world.state().may_end.insert(self.key);
    }

    /// Whether a turn of this session found its run over.
    pub fn is_over(&self) -> bool {
        self.world.state().over.contains(&self.key)
    }

    /// The session, which the world turns no more, its driver's run ended.
    #[cfg(test)]
    pub(crate) fn into_session(mut self) -> Session {
        self.session
            .take()
            .expect("a node holds its session until it is dropped")
    }

    /// Take the driver of this session, which the world turns no more: what is sent to it stays
    /// unread, and what its driver does for it is not done. The driver is dropped before the node.
    #[cfg(all(test, feature = "unstable"))]
    pub(crate) fn turned_no_more(&self) -> SessionDriver {
        let mut state = self.world.state();
        let at = state
            .turned
            .iter()
            .position(|turned| turned.key == self.key)
            .expect("a session the world turns");
        state.unturned.insert(self.transport);
        state.turned.remove(at).driver
    }
}

/// The batches `stream` holds, each without the two bytes a stream link writes its length in, and
/// how many bytes they take; one not wholly there yet is left out.
fn batches_of(stream: &[u8]) -> (Vec<Vec<u8>>, usize) {
    let mut batches = Vec::new();
    let mut at = 0;
    while let Some((length, rest)) = stream[at..].split_first_chunk::<2>() {
        let length = usize::from(u16::from_le_bytes(*length));
        let Some(batch) = rest.get(..length) else {
            break;
        };
        batches.push(batch.to_vec());
        at += 2 + length;
    }
    (batches, at)
}

/// An end of a stream a test holds by hand, whose other end is a session's: what the test writes to
/// it the session reads as a peer's, and what the session answers the test reads. Dropped, its
/// stream ends.
pub struct Wire {
    world: Arc<World>,
    end: End,
}

impl Wire {
    /// Send `batch`, its length before it as a stream link writes one. The session reads it at its
    /// next turn.
    pub fn send(&self, batch: &[u8]) {
        let length = u16::try_from(batch.len()).expect("a batch's length fits its two bytes");
        let mut framed = length.to_le_bytes().to_vec();
        framed.extend_from_slice(batch);
        let sent = self.world.carry(self.end, &framed);
        assert_eq!(
            sent,
            ProgramSend::Wrote(framed.len()),
            "the session's end takes the batch"
        );
    }

    /// The next batch the session sends, its length taken off, the world turned until it is there.
    pub fn next_batch(&self) -> Vec<u8> {
        self.world.turns_until("the session sends a batch", || {
            self.world
                .state()
                .held(self.end)
                .is_some_and(|held| !batches_of(&held.unread).0.is_empty())
        });
        let mut state = self.world.state();
        let held = state.held(self.end).expect("an end held by hand");
        let batch = batches_of(&held.unread).0.swap_remove(0);
        held.unread.drain(..2 + batch.len());
        batch
    }

    /// Whether the session ended the stream.
    pub fn is_over(&self) -> bool {
        self.world
            .state()
            .held(self.end)
            .is_some_and(|held| held.over)
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.world.close_end(self.end);
    }
}

/// A listener a test holds by hand, which the world's sessions dial as they dial one another's.
/// Dropped, a dial of its locator is refused.
pub struct WireListener {
    world: Arc<World>,
    end: End,
}

impl WireListener {
    /// The next stream a session dialled to this listener, the world turned until there is one.
    pub fn next_dial(&self) -> Wire {
        let position = |state: &State| {
            state
                .held_accepted
                .iter()
                .position(|(listener, _)| *listener == self.end)
        };
        self.world.turns_until("a session dials the listener", || {
            position(&self.world.state()).is_some()
        });
        let mut state = self.world.state();
        let at = position(&state).expect("a stream a session dialled");
        let (_, end) = state.held_accepted.remove(at);
        Wire {
            world: Arc::clone(&self.world),
            end,
        }
    }
}

impl Drop for WireListener {
    fn drop(&mut self) {
        self.world.close_end(self.end);
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        let driver = {
            let mut state = self.world.state();
            let at = state
                .turned
                .iter()
                .position(|turned| turned.key == self.key);
            at.map(|at| state.turned.remove(at))
        };
        drop(driver);
        drop(self.session.take());
    }
}

impl World {
    /// A world of the first of the fixed seeds, for a test that runs under no other.
    #[cfg(test)]
    pub(crate) fn new() -> Arc<Self> {
        Self::seeded(wz_host_test_support::seeds::SEEDS[0])
    }

    /// A world of streams under `seed`, with no listener yet.
    pub fn seeded(seed: u64) -> Arc<Self> {
        // Read by the world's sessions to their end, as the storage of its time base is.
        let now_ns: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(EPOCH_NS)));
        Arc::new(Self {
            seed,
            state: Mutex::new(State {
                schedule: seed ^ SCHEDULE_STREAM,
                quiet_from_ns: EPOCH_NS,
                ..State::default()
            }),
            // A world's time base is read by its sessions to their end, so its storage is the
            // world's and outlives it.
            time_base: TimeBase::new(
                Box::leak(Box::new(TimeBaseStorage::new())),
                WorldTime(now_ns),
            )
            .expect("a storage of its own"),
            now_ns,
            #[cfg(feature = "shared-memory")]
            _thread: zenoh_shm::api::provider::shm_provider::WorldThread::hold(),
        })
    }

    /// A provider of `size` bytes of shared memory for the buffers a test sends in a world. The
    /// segments are the host's; the watchdog, which counts on the host's clock, gives up on no
    /// buffer of it, as on none of the world's sessions'.
    #[cfg(feature = "shared-memory")]
    pub fn shm_provider(
        size: usize,
    ) -> zenoh_shm::api::provider::shm_provider::ShmProvider<
        zenoh_shm::api::protocol_implementations::posix::posix_shm_provider_backend::PosixShmProviderBackend,
    >{
        zenoh_shm::api::provider::shm_provider::ShmProviderBuilder::default_backend(size)
            .wait()
            .expect("a provider")
            .unwatched()
    }

    /// The `n`th locator of the world: a stream listener's, as a session states it to listen on
    /// or to dial.
    pub fn locator(n: u16) -> String {
        format!("tcp/192.0.2.1:{}", 7447 + n)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A session opened from `config` over a transport of its own and on the world's time, for a
    /// driver the world's turns are, or why its open was refused. Its open only begins its dial, so
    /// its links come up in the turns that follow. The configuration scouts nothing, which the
    /// program's transport refuses. One that states no `id` is given one the world's seed draws, and
    /// what the session draws is drawn from a stream of that seed's of its own.
    pub fn open(self: &Arc<Self>, config: Config) -> ZResult<Node> {
        self.open_by(config, |open| open)
    }

    /// [`Self::open`], with what `state` states on the open beside the configuration.
    pub(crate) fn open_by(
        self: &Arc<Self>,
        mut config: Config,
        state: impl FnOnce(OpenBuilder<Config>) -> OpenBuilder<Config>,
    ) -> ZResult<Node> {
        config
            .insert_json5("scouting/multicast/enabled", "false")
            .expect("the configuration takes the key");
        let mut stream = self.stream_of_the_next();
        if config.get_json("id")? == "null" {
            // An id's text has no leading zero and no id is zero.
            let id = (u128::from(splitmix64(&mut stream) | 1 << 63) << 64)
                | u128::from(splitmix64(&mut stream));
            config.insert_json5("id", &format!(r#""{id:x}""#))?;
        }
        let (transport, program) = self.transport();
        config.set_transport(program);
        config.set_time_base(self.time_base.clone());
        let open = state(crate::open(config));
        let lent = OpenInWorld {
            stream,
            now_ns: self.now_ns,
        };
        let (session, driver) = lending(lent, || open.for_driver().wait())?;
        let run = driver.run();
        let mut state = self.state();
        let key = state.next_key;
        state.next_key += 1;
        state.turned.push(Turned {
            key,
            driver,
            run,
            again: true,
            waited_ms: 0,
            lease_in_ms: None,
        });
        Ok(Node {
            world: Arc::clone(self),
            key,
            transport,
            session: Some(session),
        })
    }

    /// [`Self::open`] of a configuration whose JSON5 is `json5`, which must open: `what` names
    /// the session in the message of a failure.
    pub fn opened(self: &Arc<Self>, json5: &str, what: &str) -> Node {
        let config = Config::from_json5(json5).expect("a configuration zenoh reads");
        match self.open(config) {
            Ok(node) => node,
            Err(refused) => panic!("{what}: {refused} ({})", self.reading()),
        }
    }

    /// The stream the next session opened in the world draws from: the seed's, by the transport
    /// it will be given.
    fn stream_of_the_next(&self) -> u64 {
        let nth = u64::try_from(self.state().transports.len()).expect("a count of transports");
        let mut state = self.seed ^ (nth + 1).wrapping_mul(STREAM_STEP);
        splitmix64(&mut state)
    }

    /// Two peers of the world with the link between them up and the world at rest: one that
    /// listens on the world's first locator, and one that dialled it there. Each states its own of
    /// `stated` beside its endpoint, JSON5 members of a configuration, or `""` for none.
    pub fn two_peers(self: &Arc<Self>, stated: [&str; 2]) -> [Node; 2] {
        let at = Self::locator(0);
        let [at_listening, at_dialling] = stated;
        let listening = self.opened(
            &format!(r#"{{ mode: "peer", listen: {{ endpoints: ["{at}"] }}, {at_listening} }}"#),
            "the listening peer opens",
        );
        let dialling = self.opened(
            &format!(r#"{{ mode: "peer", connect: {{ endpoints: ["{at}"] }}, {at_dialling} }}"#),
            "the dialling peer opens",
        );
        self.turns_to_rest();
        assert_eq!(self.streams(), (1, 1), "the two peers hold one stream");
        [listening, dialling]
    }

    /// An end of a stream dialled to `locator`, on which a session of the world listens, for the
    /// test to hold by hand.
    pub fn dialled_by_hand(self: &Arc<Self>, locator: &str) -> Wire {
        let end = self.state().hold();
        let dialled = self.dial(end, locator);
        assert_eq!(
            dialled,
            ProgramOpen::Up,
            "a session listens on {locator} ({})",
            self.reading()
        );
        Wire {
            world: Arc::clone(self),
            end,
        }
    }

    /// A listener on `locator` for the test to hold by hand, on which no session listens.
    pub fn listener_by_hand(self: &Arc<Self>, locator: &str) -> WireListener {
        let mut state = self.state();
        assert!(
            state.listeners.iter().all(|(at, _)| at != locator),
            "{locator} is listened on once"
        );
        let end = state.hold();
        state.listeners.push((locator.to_owned(), end));
        WireListener {
            world: Arc::clone(self),
            end,
        }
    }

    /// From here on the world keeps what each of its sessions sends ([`Self::batches_sent`]).
    pub fn keep_what_is_sent(&self) {
        self.state().written.get_or_insert_default();
    }

    /// Call `run` once from inside the next send of `node`'s, as a program that calls the session
    /// back from its own port does.
    #[cfg(test)]
    pub(crate) fn calls_inside(&self, node: &Node, run: impl FnOnce() + Send + 'static) {
        self.state().inside = Some((node.transport, Box::new(run)));
    }

    /// Make the call the next send of `transport` is to be made with, if there is one.
    #[cfg(test)]
    fn call_inside(&self, transport: usize) {
        let asked = {
            let mut state = self.state();
            if state
                .inside
                .as_ref()
                .is_some_and(|(of, _)| *of == transport)
            {
                state.inside.take()
            } else {
                None
            }
        };
        if let Some((_, run)) = asked {
            run();
        }
    }

    /// Each batch `node` sent since the world was asked to keep them, in the order it sent them. A
    /// session of several links has the batches of all of them here, so this is for one of a
    /// single link.
    pub fn batches_sent(&self, node: &Node) -> Vec<Vec<u8>> {
        let state = self.state();
        let written = state
            .written
            .as_ref()
            .expect("the world keeps what is sent");
        written
            .get(&node.transport)
            .map(|stream| batches_of(stream).0)
            .unwrap_or_default()
    }

    /// A transport whose program is the world, and its index.
    fn transport(self: &Arc<Self>) -> (usize, ProgramTransport) {
        let mut state = self.state();
        let index = state.transports.len();
        let transport = ProgramTransport::new(Side {
            world: Arc::downgrade(self),
            transport: index,
        });
        state.transports.push(transport.clone());
        (index, transport)
    }

    /// Transport `index`, while the world holds it.
    fn transport_at(&self, index: usize) -> Option<ProgramTransport> {
        self.state().transports.get(index).cloned()
    }

    /// The listener of `locator` takes a stream for `dial`, which is up at once; a locator no
    /// session listens on refuses it.
    fn dial(&self, dial: End, locator: &str) -> ProgramOpen {
        let (listener, accepted) = {
            let mut state = self.state();
            let Some(listener) = state
                .listeners
                .iter()
                .find_map(|(at, end)| (at == locator).then_some(*end))
            else {
                state.refused_dials.push(locator.to_owned());
                return ProgramOpen::Refused;
            };
            state.accepted += 1;
            state.moves += 1;
            if listener.transport == BY_HAND {
                let accepted = state.hold();
                state.streams.push([dial, accepted]);
                state.held_accepted.push((listener, accepted));
                return ProgramOpen::Up;
            }
            (listener, state.accepted)
        };
        let remote = format!("tcp/192.0.2.{}:7447", 10 + u16::from(accepted));
        let Some(transport) = self.transport_at(listener.transport) else {
            return ProgramOpen::Refused;
        };
        let Ok(link) = transport.accepted(listener.link, &remote) else {
            return ProgramOpen::Refused;
        };
        self.state().streams.push([
            dial,
            End {
                transport: listener.transport,
                link,
            },
        ]);
        ProgramOpen::Up
    }

    /// Carry `bytes` from `from` to the other end of its stream.
    fn carry(&self, from: End, bytes: &[u8]) -> ProgramSend {
        let to = {
            let mut state = self.state();
            // Before the stream is looked for: one its other end closed takes what is sent too.
            if state.silent {
                return ProgramSend::Wrote(bytes.len());
            }
            let Some(to) = state.peer_of(from) else {
                return ProgramSend::Closed;
            };
            state.moves += 1;
            let to_whom = u64::try_from(to.transport).expect("a count of transports");
            let at_ns = self.now_ns();
            state.heard_at_ns.insert(to.transport, at_ns);
            let digest = [to_whom, at_ns]
                .iter()
                .flat_map(|word| word.to_le_bytes())
                .chain(bytes.iter().copied())
                .fold(state.carried, |digest, byte| {
                    (digest ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
                });
            state.carried = digest;
            if let Some(held) = state.held(to) {
                held.unread.extend_from_slice(bytes);
            }
            if state.last_sends.len() == LAST_SENDS {
                state.last_sends.pop_front();
            }
            let head: String = bytes
                .iter()
                .take(LAST_SEND_BYTES)
                .map(|byte| format!("{byte:02x}"))
                .collect();
            state
                .last_sends
                .push_back(format!("{}:{}b {head}", from.transport, bytes.len()));
            to
        };
        if to.transport == BY_HAND {
            self.keep(from, bytes);
            return ProgramSend::Wrote(bytes.len());
        }
        let Some(transport) = self.transport_at(to.transport) else {
            return ProgramSend::Closed;
        };
        match transport.received(to.link, bytes) {
            Ok(()) => {
                self.keep(from, bytes);
                ProgramSend::Wrote(bytes.len())
            }
            // Nothing was taken: the sender waits until the other end is read down (`drained`).
            Err(InboundRefusal::Full) => ProgramSend::WouldBlock,
            Err(_) => ProgramSend::Closed,
        }
    }

    /// Keep `bytes`, which the other end of `from`'s stream took, if the world keeps what is sent.
    fn keep(&self, from: End, bytes: &[u8]) {
        if let Some(written) = self.state().written.as_mut() {
            written
                .entry(from.transport)
                .or_default()
                .extend_from_slice(bytes);
        }
    }

    /// The link `end` is closed: its stream ends, and the other end is told, unless the world fell
    /// silent.
    fn close_end(&self, end: End) {
        let peer = {
            let mut state = self.state();
            state.listeners.retain(|(_, listener)| *listener != end);
            let peer = state.peer_of(end).filter(|_| !state.silent);
            state.streams.retain(|stream| !stream.contains(&end));
            state.moves += 1;
            if let Some(held) = peer.and_then(|peer| state.held(peer)) {
                held.over = true;
            }
            peer
        };
        if let Some(peer) = peer {
            if let Some(transport) = self.transport_at(peer.transport) {
                // A link the transport no longer holds is refused, and there is nothing to tell.
                let _ = transport.event(peer.link, ProgramEvent::Closed);
            }
        }
    }

    /// The link `end`, which refused bytes for being full, was read down: its sender may write.
    fn drain(&self, end: End) {
        let Some(sender) = self.state().peer_of(end) else {
            return;
        };
        if let Some(transport) = self.transport_at(sender.transport) {
            let _ = transport.event(sender.link, ProgramEvent::Writable);
        }
    }

    /// One pass: each session of the world turned once, waiting for nothing, its keep-alives owed
    /// now sent beside the turn as its driver sends them. The order the sessions are turned in is
    /// drawn anew for each pass, which is the interleaving the read tasks of a host's sessions
    /// reach by the host's schedule.
    fn pass(&self) {
        let drivers = {
            let mut state = self.state();
            let mut drivers: Vec<(usize, SessionDriver, DrivenRun)> = state
                .turned
                .iter()
                .map(|turned| (turned.key, turned.driver.clone(), turned.run))
                .collect();
            for left in (2..=drivers.len()).rev() {
                let below = u64::try_from(left).expect("a count of sessions");
                let drawn = splitmix64(&mut state.schedule) % below;
                drivers.swap(left - 1, usize::try_from(drawn).expect("below a count"));
            }
            drivers
        };
        let mut waits = Vec::new();
        for (key, driver, run) in drivers {
            let turn = driver.turn(run, TURN_BOUND_MS, &mut waits);
            // The world's clock moves by whole milliseconds: a turn owed within one is owed at the
            // next.
            let lease_in_ms = driver.lease_turn().map(|in_us| in_us.div_ceil(1000));
            let mut state = self.state();
            match turn {
                DrivenTurn::Wait { ms } => {
                    if let Some(turned) = state.turned.iter_mut().find(|turned| turned.key == key) {
                        turned.again = ms == 0 || lease_in_ms == Some(0);
                        turned.waited_ms = ms;
                        turned.lease_in_ms = lease_in_ms;
                    }
                }
                DrivenTurn::Stopped => {
                    state.over.insert(key);
                    let at = state.turned.iter().position(|turned| turned.key == key);
                    let ended = at.map(|at| state.turned.remove(at));
                    // What the driver lets go of asks the world to close its links.
                    drop(state);
                    drop(ended);
                }
            }
        }
    }

    /// Whether the world rests: no transport owes anything, and no session the world turns asked
    /// to be turned again at once.
    pub fn rests(&self) -> bool {
        let state = self.state();
        state
            .transports
            .iter()
            .enumerate()
            .filter(|(index, _)| !state.unturned.contains(index))
            .all(|(_, transport)| transport.shared().with(|table| table.rests()))
            && state.turned.iter().all(|turned| !turned.again)
    }

    /// Turn the world until `done` holds, at most [`TURNS`] passes, its time standing still;
    /// whether it holds.
    #[cfg(test)]
    fn turn_until(&self, done: impl Fn() -> bool) -> bool {
        for _ in 0..TURNS {
            if done() {
                return true;
            }
            self.pass();
        }
        done()
    }

    /// The world's time, in nanoseconds.
    pub(crate) fn now_ns(&self) -> u64 {
        self.now_ns.load(Ordering::Acquire)
    }

    /// The time of the world's wall clock, by which its sessions stamp.
    pub fn wall_time(&self) -> NTP64 {
        Duration::from_nanos(WALL_NS + self.now_ns()).into()
    }

    /// Move the world's time on by `ms`, and tell its sessions' time base.
    fn advance_ms(&self, ms: u64) {
        self.now_ns
            .fetch_add(ms.saturating_mul(1_000_000), Ordering::AcqRel);
        self.time_base.advanced();
    }

    /// The nearest wait a session of the world asked for at its last turn, its read's or its
    /// keep-alives', as its driver waits for whichever comes first, in milliseconds: at least one,
    /// and at most [`QUIET_MS`].
    fn nearest_wait_ms(&self) -> u64 {
        self.state()
            .turned
            .iter()
            .flat_map(|turned| [Some(u64::from(turned.waited_ms)), turned.lease_in_ms])
            .flatten()
            .filter(|ms| *ms > 0)
            .min()
            .unwrap_or(1)
            .clamp(1, QUIET_MS)
    }

    /// Turn the world until `done` holds, at most [`TURNS`] passes: a pass that leaves the world
    /// at rest with nothing carried moves its time on to the nearest wait its sessions asked for,
    /// and any other starts its quiet afresh. Whether `done` holds.
    fn run_until(&self, done: impl Fn() -> bool) -> bool {
        for _ in 0..TURNS {
            if done() {
                return true;
            }
            let moves = self.state().moves;
            self.pass();
            let carried = self.state().moves != moves;
            if !carried && self.rests() {
                self.advance_ms(self.nearest_wait_ms());
            } else {
                let now = self.now_ns();
                self.state().quiet_from_ns = now;
            }
        }
        done()
    }

    /// Whether the world is settled: at rest ([`Self::rests`]), and so with nothing carried for
    /// [`QUIET_MS`] of its time.
    pub fn settled(&self) -> bool {
        let quiet_from = self.state().quiet_from_ns;
        self.rests() && self.now_ns().saturating_sub(quiet_from) >= QUIET_MS * 1_000_000
    }

    /// Turn the world until it is settled ([`Self::settled`]), its quiet counted from now, so
    /// what a session was asked for since the last turn is carried first; past [`TURNS`] passes
    /// the run stalled, and a run of the world found over fails the test here too.
    pub fn turns_to_rest(&self) {
        let now = self.now_ns();
        self.state().quiet_from_ns = now;
        self.turns_until("the world settles", || self.settled());
    }

    /// Turn the world until `what` holds, its time moved on as [`Self::run_until`] moves it;
    /// past [`TURNS`] passes the run stalled. A run of the world found over fails the test here
    /// too, unless its session may end ([`Node::may_end`]). `done` is read before each pass: one
    /// that asks a session something gives it work for its next turn, so the world rests only once
    /// it holds, and its time moves on only then.
    pub fn turns_until(&self, what: &str, done: impl Fn() -> bool) {
        let reached = self.run_until(done);
        let ended = {
            let state = self.state();
            !state.over.is_subset(&state.may_end)
        };
        assert!(
            !ended,
            "a session of the world found its run over ({})",
            self.reading()
        );
        assert!(
            reached,
            "STALL: {what} after {TURNS} turns ({})",
            self.reading()
        );
    }

    /// From here on the world drops what any session sends, as a network that falls silent does:
    /// each send is taken whole and reaches no one, and a link closed at one end is not told to the
    /// other.
    pub fn fall_silent(&self) {
        self.state().silent = true;
    }

    /// How many streams the world's listeners accepted, and how many of them are still up.
    pub fn streams(&self) -> (u8, usize) {
        let state = self.state();
        (state.accepted, state.streams.len())
    }

    /// The digest of everything the world carried so far, in order, and how many times it moved.
    #[cfg(test)]
    fn trace(&self) -> (u64, u64) {
        let state = self.state();
        (state.carried, state.moves)
    }

    /// What the world holds, for the message of a failure.
    pub fn reading(&self) -> String {
        let state = self.state();
        let owing = state
            .transports
            .iter()
            .filter(|transport| !transport.shared().with(|table| table.rests()))
            .count();
        let again = state.turned.iter().filter(|turned| turned.again).count();
        format!(
            "{} listeners, {} streams, {owing} of {} transports owing, {again} sessions to be \
             turned again at once, dials refused {:?}, waits {:?} ms, keep-alive waits {:?} ms, \
             bytes last carried at {} ms, {} ms of its time, the last sends {:?}",
            state.listeners.len(),
            state.streams.len(),
            state.transports.len(),
            state.refused_dials,
            state
                .turned
                .iter()
                .map(|turned| turned.waited_ms)
                .collect::<Vec<_>>(),
            state
                .turned
                .iter()
                .map(|turned| turned.lease_in_ms)
                .collect::<Vec<_>>(),
            state
                .heard_at_ns
                .values()
                .max()
                .map_or(0, |at| (at - EPOCH_NS) / 1_000_000),
            (self.now_ns() - EPOCH_NS) / 1_000_000,
            state.last_sends,
        )
    }
}

impl AppPort for Side {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
        let Some(world) = self.world.upgrade() else {
            return ProgramOpen::Refused;
        };
        let end = End {
            transport: self.transport,
            link,
        };
        match kind {
            AppLinkKind::StreamListen => {
                let mut state = world.state();
                // A locator is listened on once, as a port is bound once; port 0 asks for one that
                // is free, which each listener is given.
                let bound = state.listeners.iter().any(|(at, _)| at == locator);
                if bound && !locator.ends_with(":0") {
                    return ProgramOpen::Refused;
                }
                state.listeners.push((locator.to_owned(), end));
                ProgramOpen::Up
            }
            AppLinkKind::StreamDial => world.dial(end, locator),
            _ => ProgramOpen::Refused,
        }
    }

    fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        let Some(world) = self.world.upgrade() else {
            return ProgramSend::Closed;
        };
        #[cfg(test)]
        world.call_inside(self.transport);
        world.carry(
            End {
                transport: self.transport,
                link,
            },
            bytes,
        )
    }

    fn close(&self, link: LinkHandle) {
        if let Some(world) = self.world.upgrade() {
            world.close_end(End {
                transport: self.transport,
                link,
            });
        }
    }

    fn drained(&self, link: LinkHandle) {
        if let Some(world) = self.world.upgrade() {
            world.drain(End {
                transport: self.transport,
                link,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use wz_host_test_support::seeds::{each_seed, SEEDS};

    use super::*;

    /// Only the open of a world's session draws from the world's seed and stamps by its time:
    /// whatever else opens in a build that has the world has the host's source and clock, before a
    /// world stands, beside one, and once a session of it opened, was refused or panicked. A seeded
    /// source in any of them would make a real session's cookies and nonces a function of a
    /// constant, and a world's clock its stamps. What is lent is a value of the thread that opens,
    /// so an open on another thread has none. CONTROL: within the open the source is the stream and
    /// the clock the world's. Turned red by a source or a clock chosen by the build alone, and by
    /// what an open that ended left behind.
    #[test]
    fn an_open_outside_a_world_draws_from_the_hosts_source_and_stamps_by_its_clock() {
        let is_hosts = || {
            matches!(Entropy::of_the_open(), Entropy::Host)
                && Clock::of_the_open().wall_ns().is_none()
        };
        assert!(is_hosts(), "before a world stands");
        let world = World::new();
        assert!(is_hosts(), "beside a world");
        let listening = format!(
            r#"{{ mode: "peer", listen: {{ endpoints: ["{}"] }} }}"#,
            World::locator(0)
        );
        let _node = world.opened(&listening, "a peer of the world opens");
        assert!(is_hosts(), "after a session of the world opened");
        let datagram = Config::from_json5(
            r#"{ mode: "peer", listen: { endpoints: ["udp/192.0.2.1:7447"] } }"#,
        )
        .expect("a configuration zenoh reads");
        assert!(world.open(datagram).is_err(), "a datagram is refused");
        assert!(is_hosts(), "after an open of the world was refused");
        let lent = OpenInWorld {
            stream: 7,
            now_ns: world.now_ns,
        };
        lending(lent, || {
            assert!(
                matches!(Entropy::of_the_open(), Entropy::Seeded(ref stream) if stream.load(Ordering::Relaxed) == 7),
                "CONTROL: within an open of the world"
            );
            assert_eq!(
                Clock::of_the_open().wall_ns(),
                Some(WALL_NS + world.now_ns()),
                "CONTROL: within an open of the world"
            );
        });
        let unwound =
            std::panic::catch_unwind(|| lending::<()>(lent, || panic!("an open that panics")));
        assert!(unwound.is_err(), "CONTROL: the open panicked");
        assert!(is_hosts(), "after an open that panicked");
    }

    /// What the world says of a run that does not settle names its last sends, the latest last and no
    /// more than [`LAST_SENDS`] of them. Turned red by a send left out, and by a world that keeps
    /// every send.
    #[test]
    fn the_reading_of_a_world_names_its_last_sends() {
        let world = World::new();
        assert!(world.reading().ends_with("the last sends []"));
        let [_listening, dialling] = world.two_peers(["", ""]);
        for _ in 0..LAST_SENDS {
            dialling.put("lab/world/last", "a").wait().expect("puts");
            world.turns_to_rest();
        }
        let last = world.state().last_sends.clone();
        assert_eq!(last.len(), LAST_SENDS);
        assert!(last
            .iter()
            .any(|send| send.starts_with(&format!("{}:", dialling.transport))));
        assert!(world
            .reading()
            .ends_with(&format!("the last sends {last:?}")));
    }

    /// A run is a function of its script and its seed: everything the world carried, the cookies,
    /// the initial sequence numbers and the zids among it, is the same in two runs of one seed, and
    /// no two of the fixed seeds carry the same. Turned red by a session of the world that draws from
    /// the host's source or takes a zid of the host's, by a pass whose order anything but the seed
    /// decides, or by anything a session sends that reads the host's clock, the stamp of the node
    /// that puts among it.
    #[test]
    fn a_run_of_one_seed_carries_the_same_bytes_and_another_seed_others() {
        let run = |seed: u64| {
            let world = World::seeded(seed);
            // The segment a session offers its peers shared memory by is the host's to name.
            let stamping = "transport: { shared_memory: { enabled: false } }, \
                            timestamping: { enabled: true }";
            let [listening, dialling] = world.two_peers([stamping, stamping]);
            let _subscriber = listening
                .declare_subscriber("lab/world/run")
                .callback(|_| {})
                .wait()
                .expect("declares");
            world.turns_to_rest();
            dialling
                .put("lab/world/run", vec![7u8; 100_000])
                .wait()
                .expect("puts");
            world.turns_to_rest();
            world.trace()
        };
        let mut traces = std::collections::BTreeSet::new();
        for seed in SEEDS {
            let trace = run(seed);
            assert_eq!(trace, run(seed), "seed {seed:#x} gave two runs");
            traces.insert(trace);
        }
        assert_eq!(traces.len(), SEEDS.len(), "each seed is a run of its own");
    }

    /// Whether `stamp` is one a session of `world` made since `from`, by the world's wall clock: not
    /// before it, and no more than what a clock counts within one reading past the world's time now.
    fn made_since(world: &World, from: NTP64, stamp: NTP64) -> bool {
        from.as_secs() <= stamp.as_secs()
            && stamp.to_duration() <= world.wall_time().to_duration() + Duration::from_millis(1)
    }

    /// A session of the world stamps by the world's wall clock whether its node holds a clock or
    /// not: one that holds none gives the time itself. Turned red by a node clock, or by a session's
    /// stamp without one, that reads the host's.
    #[test]
    fn a_session_of_the_world_stamps_by_the_worlds_clock() {
        let world = World::new();
        let [stamping, bare] = world.two_peers(["timestamping: { enabled: true }", ""]);
        let from = world.wall_time();
        assert_eq!(*bare.new_timestamp().get_time(), from);
        let first = *stamping.new_timestamp().get_time();
        assert!(made_since(&world, from, first), "{first:?} from {from:?}");
        world.advance_ms(3_000);
        let later = world.wall_time();
        assert_eq!(later.as_secs(), from.as_secs() + 3);
        assert_eq!(*bare.new_timestamp().get_time(), later);
        let second = *stamping.new_timestamp().get_time();
        assert!(
            made_since(&world, later, second),
            "{second:?} from {later:?}"
        );
    }

    /// A router of the world stamps what it forwards by the world's wall clock. CONTROL: the client
    /// that put it holds no clock, so the stamp is the router's. Turned red by a router whose clock
    /// is over the host's time.
    #[test]
    fn a_router_of_the_world_stamps_what_it_forwards_by_the_worlds_clock() {
        each_seed(|seed| {
            let world = World::seeded(seed);
            let at = World::locator(0);
            let router = world.opened(
                &format!(r#"{{ mode: "router", listen: {{ endpoints: ["{at}"] }} }}"#),
                "the router opens",
            );
            let [putting, hearing] = ["the putting client", "the hearing client"].map(|what| {
                world.opened(
                    &format!(r#"{{ mode: "client", connect: {{ endpoints: ["{at}"] }} }}"#),
                    what,
                )
            });
            let heard = Arc::new(Mutex::new(Vec::new()));
            let _subscriber = hearing
                .declare_subscriber("lab/world/stamped")
                .callback({
                    let heard = Arc::clone(&heard);
                    move |sample| {
                        let stamp = sample.timestamp().copied();
                        heard.lock().expect("no callback panicked").push(stamp);
                    }
                })
                .wait()
                .expect("declares");
            world.turns_to_rest();
            let from = world.wall_time();
            putting
                .put("lab/world/stamped", "bare")
                .wait()
                .expect("puts");
            world.turns_to_rest();
            let heard = heard.lock().expect("no callback panicked");
            let [Some(stamp)] = heard[..] else {
                panic!("one stamped sample is heard: {heard:?}");
            };
            assert_eq!(
                stamp.get_id().to_le_bytes(),
                router.zid().to_le_bytes(),
                "CONTROL: the stamp is the router's"
            );
            let time = *stamp.get_time();
            assert!(made_since(&world, from, time), "{time:?} from {from:?}");
        });
    }

    /// A stream the listener's transport accepted is no rest while its session has not taken it,
    /// nor once taken while bytes on it are unread; taken with nothing to read, the world rests.
    /// CONTROL: the listener alone rests. Turned red by a rest that leaves out a stream accepted
    /// and not taken or bytes unread (`AppLinkTable::rests`).
    #[test]
    fn a_stream_accepted_and_not_read_is_no_rest() {
        let world = World::new();
        let at = World::locator(0);
        let _listening = world.opened(
            &format!(r#"{{ mode: "peer", listen: {{ endpoints: ["{at}"] }} }}"#),
            "the listener opens",
        );
        world.turns_to_rest();
        assert!(world.rests(), "CONTROL: the listener alone rests");
        // A dial from an end of no session's: the world pairs it with the stream the listener's
        // transport accepts, and nothing turns the dialling end.
        let dialling = End {
            transport: usize::MAX,
            link: 1,
        };
        assert_eq!(world.dial(dialling, &at), ProgramOpen::Up);
        assert_eq!(world.streams(), (1, 1));
        assert!(!world.rests(), "a stream accepted and not taken");
        assert!(
            world.turn_until(|| world.rests()),
            "taken, with nothing to read, the world rests"
        );
        assert_eq!(world.carry(dialling, b"\x00\x01"), ProgramSend::Wrote(2));
        assert!(!world.rests(), "a stream taken with bytes unread");
    }

    /// A dial of a locator no session of the world listens on is refused at once, with no stream
    /// made. Turned red by a world that pairs a dial with a listener of another locator, which
    /// would carry a test's dial to a port it did not name.
    #[test]
    fn a_dial_reaches_the_listener_of_its_locator_alone() {
        let world = World::new();
        let dialling = End {
            transport: usize::MAX,
            link: 1,
        };
        assert_eq!(
            world.dial(dialling, &World::locator(9)),
            ProgramOpen::Refused
        );
        assert_eq!(world.streams(), (0, 0));
    }

    /// An end a test holds by hand is a peer's to the session at the other end: a session that
    /// dials a listener held by hand sends it its InitSyn, that InitSyn written to a session that
    /// listens is answered with an InitAck, and what each session sent is kept in its own order. An
    /// end dropped is a link its session lost, and a session dropped ends the end it was linked to.
    /// Turned red by a held end that hands out a batch with its length, twice or out of turn, and
    /// by a record that mixes two sessions' batches.
    #[test]
    fn an_end_held_by_hand_is_a_peers_to_the_session_at_its_other_end() {
        const INIT: u8 = 0x01;
        const ACK: u8 = 0x20;
        let kind = |batch: &[u8]| batch[0] & 0x3f;
        each_seed(|seed| {
            let world = World::seeded(seed);
            world.keep_what_is_sent();
            let listener = world.listener_by_hand(&World::locator(1));
            let dialling = world.opened(
                &format!(
                    r#"{{ mode: "peer", connect: {{ endpoints: ["{}"] }} }}"#,
                    World::locator(1)
                ),
                "the dialling peer opens",
            );
            let listening = world.opened(
                &format!(
                    r#"{{ mode: "peer", listen: {{ endpoints: ["{}"] }} }}"#,
                    World::locator(0)
                ),
                "the listening peer opens",
            );

            let dialled = listener.next_dial();
            let syn = dialled.next_batch();
            assert_eq!(kind(&syn), INIT, "a dialler's first message is its InitSyn");
            let accepted = world.dialled_by_hand(&World::locator(0));
            accepted.send(&syn);
            let ack = accepted.next_batch();
            assert_eq!(kind(&ack), INIT | ACK, "which is answered with an InitAck");
            dialled.send(&ack);
            let open = dialled.next_batch();
            assert_eq!(kind(&open), 0x02, "and that with an OpenSyn");
            assert_eq!(world.batches_sent(&dialling), [syn, open]);
            assert_eq!(world.batches_sent(&listening), [ack]);

            assert!(!dialled.is_over());
            drop(dialling);
            assert!(dialled.is_over(), "a session dropped ends its stream");
            assert_eq!(world.streams(), (2, 1));
            drop(accepted);
            assert_eq!(world.streams(), (2, 0), "and an end dropped ends its own");
        });
    }

    /// An open over the program's transport is refused by name for what the transport cannot
    /// carry: a scout, and a locator that names no stream. CONTROL: the same peer with a stream
    /// locator opens. Turned red by an open that makes such a link on the system's sockets, or
    /// that takes a scout it would make there.
    #[test]
    fn an_open_over_the_transport_refuses_what_it_cannot_carry() {
        let world = World::new();
        let _control = world.opened(
            &format!(
                r#"{{ mode: "peer", listen: {{ endpoints: ["{}"] }} }}"#,
                World::locator(0)
            ),
            "CONTROL: a peer that listens on a stream opens",
        );
        let datagram = Config::from_json5(
            r#"{ mode: "peer", listen: { endpoints: ["udp/192.0.2.1:7447"] } }"#,
        )
        .expect("a configuration zenoh reads");
        let refused = world.open(datagram).err().map(|error| error.to_string());
        assert!(
            refused
                .as_deref()
                .is_some_and(|refused| refused.contains("carries streams alone")),
            "{refused:?}"
        );
        let mut scouting = Config::from_json5(r#"{ mode: "peer" }"#).expect("a configuration");
        scouting.set_transport(world.transport().1);
        scouting
            .insert_json5("scouting/multicast/enabled", "true")
            .expect("the configuration takes the key");
        let refused = crate::open(scouting)
            .for_driver()
            .wait()
            .err()
            .map(|error| error.to_string());
        assert!(
            refused
                .as_deref()
                .is_some_and(|refused| refused.contains("scouts on nothing")),
            "{refused:?}"
        );
    }

    /// The sessions of the world run on its time alone: once the world falls silent, a dialler
    /// keeps its peer through as many passes as a run allows while the world's time stands still
    /// (THE CONTROL: a pass counts no time, and no host clock is read), and lets go of it once a
    /// whole lease of the world's time has passed since it last heard the peer, which may be before
    /// the silence. The listener lets go of the dialler by the same lease, in an order the seed
    /// draws, and the silent world does not tell of it. Turned red by a session whose lease reads the
    /// host's clock (it would never expire here, the world's time aside), a lease judged shorter than
    /// stated, a world that moves its time in a pass, or a session whose closing, a handshake's
    /// deadline, leaves its link's due to be read anew at every turn, so the world never rests and
    /// its time stands still.
    #[test]
    fn a_peer_fallen_silent_is_let_go_of_on_the_worlds_time_alone() {
        const LEASE_MS: u64 = 1_000;
        each_seed(|seed| {
            let world = World::seeded(seed);
            let at = World::locator(0);
            let node = |endpoints: &str| {
                format!(
                    r#"{{ mode: "peer", {endpoints},
                      transport: {{ link: {{ tx: {{ lease: {LEASE_MS} }} }} }} }}"#
                )
            };
            let _listening = world.opened(
                &node(&format!(r#"listen: {{ endpoints: ["{at}"] }}"#)),
                "the listener opens",
            );
            let dialling = world.opened(
                &node(&format!(r#"connect: {{ endpoints: ["{at}"] }}"#)),
                "the dialler opens",
            );
            let peers = || dialling.info().peers_zid().wait().count();
            // Its keep-alives carry something more often than the world's quiet, so it never settles.
            world.turns_until("the dialler to hold the listener as its peer", || {
                peers() == 1
            });
            world.turns_until("the world at rest", || world.rests());
            world.fall_silent();
            let dialler_at = 1;
            let heard = world.state().heard_at_ns[&dialler_at];
            let still = world.now_ns();
            for _ in 0..TURNS {
                world.pass();
            }
            assert_eq!(
                (world.streams().1, world.now_ns()),
                (1, still),
                "CONTROL: passes with the world's time standing still keep the stream"
            );
            // Asked of the world at rest alone: a question to a session is work of its turn, which
            // would keep the world from resting and its time from moving on.
            world.turns_until("the dialler to let go of its silent peer", || {
                world.rests() && peers() == 0
            });
            assert!(
                world.now_ns() - heard >= LEASE_MS * 1_000_000,
                "the peer was let go of before a lease passed since it was last heard ({})",
                world.reading()
            );
        });
    }
}
