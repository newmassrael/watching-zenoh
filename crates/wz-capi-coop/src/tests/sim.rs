// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The simulated world a unit test of the engine runs in (`docs/deterministic-tests.md`): an
//! in-memory network of datagram ends, a clock that moves only when the test moves it, entropy
//! drawn from the test's seed, and a router stand-in that runs on the test's own thread.
//!
//! The stand-in runs when the session under test waits on its links, or when the test turns the
//! world. A wait takes no time: it turns the world when the seed's schedule says, and then finds
//! ready exactly the links whose ends hold a datagram, as the host's poll would have. The seed
//! decides that schedule, which stand-in turns first, and on a network the test has disorder the
//! order and the loss of datagrams; a test runs a fixed list of seeds (`wz_host_test_support::seeds`). Nothing here reads the host's clock, binds
//! a socket or starts a thread, so a test is a function of its script and its seed, and a failure
//! is the same failure on every run.
//!
//! The session's links are waited on by their owner (`SessionDatagramLink::input_wait`), as the
//! host's links the engine opens are (`waited_by_owner`): the engine's reads that trust a wait to
//! tell them which links to read run here as they run on a host. The stand-in's end waits in its
//! own loop, as the stand-in of the host tests does.
//!
//! An end receives as the host's datagram link does (`StreamFlow` over a datagram socket): it
//! hands each datagram in a buffer of its own, where the datagram lies until the session is done
//! with it, and hands one it was told to keep again from there, as the session reads a record's
//! parts where its link holds them (`tests::in_place`).
//!
//! A datagram end names no wait for its room and has room at once, as the UDP link it stands in
//! for does: a socket takes a datagram whole. A stream has room unless the test withholds the room
//! of the streams to a peer (`Sim::withhold_room`), as a stream to a peer that reads nothing
//! fills: a wait for that room spends its whole bound of the clock and finds none, and what a test
//! runs beside a sender held waiting runs inside that sender's wait (`Sim::beside_withheld_room`).
//! A test can also cut the next write to a peer (`Sim::cut_the_next_write`): it takes part of what
//! it is offered, and the room is withheld after it, as a non-blocking send that writes part of a
//! batch and then answers that it would block.
//!
//! The world rests by facts, not by passes that moved nothing: a session rests when it holds no
//! input its next step takes at once, its links owe their stacks no write, and nothing waits for
//! it at its host; a stand-in when nothing waits for it at its address and its session holds no
//! input, no parked remainder and no request from outside its loop. A rest is reached by a step,
//! or a turn, made while those facts held that leaves them holding (`Sim::rest`,
//! `Sim::turns_to_rest`).
//!
//! The network is also a platform's datagram sockets (`SimUdpSocket`) and its TCP stack
//! (`SimTcpDial`: connections made at once to what listens, two byte queues each), which the
//! engine's own IP links are made over (`Sim::open_ip`) as the host's links are made over the
//! host's: a test whose subject is what those links do (the buffers and slots the session's arena
//! lends them) runs the links' own code here, where the world's ends would stand in for it.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::c_int;
use std::hash::{Hash, Hasher};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::panic::AssertUnwindSafe;
use std::rc::{Rc, Weak};
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Wake, Waker};

#[cfg(feature = "model")]
use wz_host_sync::model::Handover;

#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    any(
        all(
            wz_face_joins,
            feature = "connectivity",
            not(feature = "close-scope-link"),
            any(all(feature = "query", feature = "queryable"), feature = "push")
        ),
        all(
            feature = "query",
            feature = "queryable",
            feature = "push",
            feature = "std"
        )
    )
))]
use wz_capi_port::DrivenRun;
use wz_capi_port::SessionDrive;
use wz_capi_port::StepRefused;
use wz_capi_port::SubscriberSink;
use wz_capi_port::WireKey;
#[cfg(all(wz_owners, feature = "driven-reader"))]
use wz_capi_port::{DriveHandle, DrivenOwner, DrivenTurn};
pub(super) use wz_host_test_support::seeds::each_seed;
use wz_host_test_support::seeds::{run_seeds, splitmix};
use wz_runtime_coop::datagram_loss::DatagramLoss;
use wz_runtime_coop::group_transport::NoGroups;
use wz_runtime_coop::ip_stack::IpLinks;
use wz_runtime_coop::link_cells::{CellRc, CountKind, OneTask};
use wz_runtime_coop::link_storage::TxRegion;
#[cfg(any(
    feature = "queryable",
    all(feature = "declaration-refusal-excludes", feature = "query"),
    feature = "push",
    feature = "listen",
    wz_initial_final
))]
use wz_runtime_coop::session_drive::LinkListener;
use wz_runtime_coop::session_drive::{
    AfterUnit, BodyPlace, Dialled, HeapBody, HeldDial, HeldUnit, KeepDial, LinkProto, LinkWait,
    LinkWaits, Locator, OpenedLink, PendingDial, SessionDatagramLink, SessionLinks, SessionRole,
    StackWake, WaitOn, WalkedBy, LOOK_US,
};
#[cfg(all(wz_owners, feature = "driven-reader"))]
use wz_runtime_coop::session_drive::{AnySet, ReadySet};
use wz_runtime_coop::stream_link::{
    NoDial, StreamDial, StreamEnds, StreamListen, StreamSocket, Taken, WriteWake,
};
use wz_runtime_coop::udp_link::{DatagramSocket, Received};
use wz_runtime_coop::ClockSource;
use wz_session_core::datagram_peer::PeerBinding;
use wz_session_core::entropy::{EntropySource, EntropyUnavailable};
use wz_session_core::link::{
    BoxedLinkDriver, LinkDropCause, LinkEnds, LinkRoom, LinkSendOutcome, LinkSubject, LostCause,
    RoomAnswer, RoomWait, TxLent, TxSlot, DEFAULT_LINK_MTU, SESSION_TX_SLOTS,
};
use wz_session_core::locality::Locality;
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;
use wz_session_core::sink::SampleRef;
use wz_session_core::transport_refusal::LinkOpenError;
use wz_session_core::WhatAmI;

use super::redial_heap::uncounted;
#[cfg(any(
    feature = "push",
    feature = "listen",
    feature = "queryable",
    all(feature = "declaration-refusal-excludes", feature = "query"),
    wz_initial_final
))]
use super::ROUTER_TX_SLOTS;
use super::{
    client_config, CatchAll, Command, Seen, StandInNode, StandInSession, ROUTER_LEASE_MS,
    ROUTER_ZID, STAND_IN_IDS,
};
use crate::{CoopConfig, CoopLinks, EngineHold, Session};

/// Where the router stand-in accepts, which the session under test dials.
pub(super) const STAND_IN_AT: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 7447);

/// A second router's place, beside [`STAND_IN_AT`].
#[cfg(all(wz_beats_wait, wz_face_places, feature = "listen", feature = "push"))]
pub(super) const BESIDE_STAND_IN_AT: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)), 7447);

/// The host the session under test opens its links on.
pub(super) const SESSION_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));

/// The first port a dial is given: the start of the dynamic range.
const FIRST_EPHEMERAL_PORT: u16 = 49_152;

/// The most steps a test's wait for an outcome makes: a bound against a script that never
/// brings the outcome about, which no outcome a test waits for comes near.
const STEPS: usize = 4_096;

/// The passes of its local set the stand-in makes in one turn at most, past one for each datagram that
/// waited for it as the turn began: a pass reads one. A turn ends once a pass made while the stand-in
/// rested leaves it resting ([`StandInInner::rests`]); one that never does is a defect of the script.
const TURN_PASSES: usize = 1_024;

/// The waits in a row on a world that moved nothing, after which the session is waiting for
/// something the script never sends: a test that would otherwise spin for ever fails.
const QUIET_WAITS: u32 = 100_000;

/// The waits for room that end at once asked in a row, after which the session is spinning on
/// them with the clock standing (`Sim::end_room_waits_at_once`).
const SPINS: usize = 1_000;

/// The time in all the waits for a wake no thread makes may be asked for (`Sim::no_wake_comes`):
/// more than any session waits for a holder.
#[cfg(wz_close_waits_place)]
const NEVER_WAITED_US: u64 = 1_000_000_000;

/// A seed's second stream, so the stand-in's draws are not the session's.
const STAND_IN_STREAM: u64 = 0x5354_414e_445f_494e;

/// A seed's stream for the schedule of the world's turns.
const SCHEDULE_STREAM: u64 = 0x5343_4845_4455_4c45;

/// A seed's stream for the order and the loss of datagrams on a network that disorders.
const DISORDER_STREAM: u64 = 0x4449_534f_5244_4552;

/// The most waits in a row the schedule lets pass before one turns the world.
const MOST_DEFERRED_WAITS: u64 = 2;

/// One read of the clock in this many moves it, where the test has reads move it.
#[cfg(all(feature = "push", feature = "listen"))]
const CLOCK_MOVES_IN: u64 = 4;

/// Below how many microseconds such a read moves the clock.
#[cfg(all(feature = "push", feature = "listen"))]
const CLOCK_MOVES_US: u64 = 30_000;

/// The most datagrams queued at an end that one arriving on a network that disorders goes ahead of.
const MOST_OVERTAKEN: u64 = 2;

/// One datagram in this many is lost on a network that disorders.
const LOSS_IN: u64 = 16;

/// Search the schedules of `test`, a test of a world whose threads call a session beside one
/// another: every schedule of one preemption, then a drawn sample of those of three orderings
/// (`wz_host_sync::model::Sampled`). A call of a session passes some hundred points of the model,
/// so the schedules of two preemptions are a hundredfold those of one; a wait that returns early or
/// is never woken, what these tests are of, is a fault of one. The world is the first seed's: what
/// the seeds draw is the links' delivery, which the threads do not wait on. The sessions of each run
/// give their faces to a pool of owners made for it ([`owned_in_the_search`]). They still take the
/// process's own locks, which have no second one to give a run (the rows of the engines,
/// `engine::reach`; the pool's reading of its variable at each open): one that a test beside the
/// search holds is waited for on the host's time, which is no step of the schedule.
#[cfg(all(feature = "threads", feature = "model"))]
pub(super) fn every_schedule(test: impl Fn(&Sim) + Sync + Send + 'static) {
    search_schedules(true, in_a_world(test));
}

/// The drawn sample of [`every_schedule`] alone: of a scenario whose sessions pass so many points
/// that every schedule of one preemption takes minutes, which a test run by name searches whole.
#[cfg(all(
    feature = "threads",
    feature = "model",
    any(
        feature = "router",
        feature = "local-queryable",
        all(feature = "push", feature = "listen", feature = "lease-beside-read")
    )
))]
pub(super) fn drawn_schedules(test: impl Fn(&Sim) + Sync + Send + 'static) {
    search_schedules(false, in_a_world(test));
}

/// The sample [`drawn_schedules`] draws, of a test whose sessions are on the host's clock and a
/// transport of its own. No world is made: a send of the thread that made one spends the world's
/// clock in its sleep ([`passes_in_the_world`]), and so would look for room again and again with the
/// model's clock standing and no other thread run.
#[cfg(all(
    feature = "threads",
    feature = "model",
    wz_atomic_tx,
    feature = "group",
    feature = "app-transport",
    any(feature = "multicast-beside-unicast", feature = "multicast-send-hold")
))]
pub(super) fn drawn_schedules_of_the_host(test: impl Fn() + Sync + Send + 'static) {
    search_schedules(false, test);
}

/// [`in_one_order_of`] the first seed's world.
/// Built where its users are (`close_told::calls::orders`, `local_query::searches`,
/// `group_congested::laid`, `group_congested::closing`, `congestion`).
#[cfg(all(
    feature = "model",
    feature = "threads",
    any(
        all(
            feature = "listen",
            feature = "query",
            feature = "queryable",
            any(
                feature = "local-queryable",
                all(
                    wz_lays_on_groups,
                    feature = "app-transport",
                    feature = "lease-beside-read",
                    feature = "link-facts",
                    feature = "liveliness",
                    feature = "push"
                ),
                all(
                    feature = "app-transport",
                    feature = "declare",
                    feature = "interest-answer",
                    feature = "lease-beside-read",
                    feature = "liveliness",
                    feature = "push"
                )
            )
        ),
        all(
            wz_kept_out,
            any(
                all(feature = "std", debug_assertions, wz_dial_alone),
                all(feature = "group", wz_face_places, not(wz_lays_on_groups))
            )
        )
    )
))]
pub(super) fn in_one_order<T: Send + 'static>(test: impl FnOnce(&Sim) -> T + Send + 'static) -> T {
    in_one_order_of(wz_host_test_support::seeds::SEEDS[0], test)
}

/// Run `test` in a world of `seed` once, its threads' turns in the one order it names
/// (`wz_host_sync::model::stand_back_after`): what it answered.
/// Built where its users are ([`in_one_order`], `ends_in_the_call::beside_a_close`).
#[cfg(all(
    feature = "model",
    feature = "threads",
    any(
        all(
            feature = "listen",
            feature = "queryable",
            any(
                all(feature = "query", feature = "local-queryable"),
                all(
                    wz_lays_on_groups,
                    feature = "app-transport",
                    feature = "lease-beside-read",
                    feature = "link-facts",
                    feature = "liveliness",
                    feature = "push",
                    feature = "query"
                ),
                all(
                    feature = "app-transport",
                    feature = "declare",
                    feature = "interest-answer",
                    feature = "lease-beside-read",
                    feature = "liveliness",
                    feature = "push",
                    feature = "query"
                ),
                all(feature = "push", wz_in_place, wz_send_lock, not(wz_runtime_link_owes))
            )
        ),
        all(
            wz_kept_out,
            any(
                all(feature = "std", debug_assertions, wz_dial_alone),
                all(feature = "group", wz_face_places, not(wz_lays_on_groups))
            )
        )
    )
))]
pub(super) fn in_one_order_of<T: Send + 'static>(
    seed: u64,
    test: impl FnOnce(&Sim) -> T + Send + 'static,
) -> T {
    let answered = Arc::new(wz_host_sync::Mutex::new(None));
    let answer = Arc::clone(&answered);
    wz_host_sync::model::simulate(move || {
        #[cfg(wz_owners)]
        search_owners();
        let sim = Sim::new(seed);
        wz_host_sync::model::in_one_order();
        *answer.lock() = Some(test(&sim));
    });
    let answered = answered.lock().take();
    answered.expect("a run that ended answered")
}

/// Give the calling thread's run a pool of owners of its own (`owned_in_the_search`).
#[cfg(all(wz_owners, feature = "threads", feature = "model"))]
pub(super) fn search_owners() {
    WORLD.with(|world| {
        let pool = Box::leak(Box::new(crate::engine::owners::OwnerPool::new()));
        world.searched_pool.set(Some(pool));
    });
}

/// `test` of a world made for the run.
#[cfg(all(feature = "threads", feature = "model"))]
fn in_a_world(test: impl Fn(&Sim) + Sync + Send + 'static) -> impl Fn() + Sync + Send + 'static {
    use wz_host_test_support::seeds::SEEDS;

    move || test(&Sim::searched(SEEDS[0]))
}

/// The search of [`every_schedule`], or its drawn sample alone where not `bounded`.
#[cfg(all(feature = "threads", feature = "model"))]
fn search_schedules(bounded: bool, test: impl Fn() + Sync + Send + 'static) {
    use wz_host_sync::model::{check_with, Sampled, Search};
    use wz_host_test_support::seeds::SEEDS;

    let search = Search {
        preemptions: 1,
        sampled: Some(Sampled {
            seed: SEEDS[0],
            runs: 256,
            depth: 3,
        }),
        bounded,
        ..Search::default()
    };
    check_with(search, move || {
        #[cfg(wz_owners)]
        search_owners();
        test();
    });
}

/// Have `engine`, opened on a run's thread of [`every_schedule`], give its faces to the run's own
/// pool of owners; a session opened on any other thread keeps the process's. A session's close walks
/// the pool's places, and the sessions of the tests that run beside the search fill and empty those
/// of the process's, so a run that read them would not reproduce the one it replays.
#[cfg(all(wz_owners, feature = "threads", feature = "model"))]
pub(super) fn owned_in_the_search<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: wz_capi_port::EngineCallbacks,
>(
    engine: &Session<L, C, Abi>,
) {
    if let Some(pool) = WORLD.with(|world| world.searched_pool.get()) {
        engine.use_pool(pool);
    }
}

/// The engine a simulated test opens.
pub(super) type SimEngine = Session<SimLinks, SetClock>;

/// The engine a simulated test opens over links whose dials it plans ([`Sim::open_dialling`]).
pub(super) type DialEngine = Session<DialLinks, SetClock>;

/// A clock that reads what the test set, in microseconds, and moves only when the test moves it,
/// or a wait of the world spends its bound.
#[derive(Clone, Default)]
pub(super) struct SetClock(pub(super) Arc<AtomicU64>);

/// Past the last of the JOINs a session of a group says close together: 1,550 ms behind the first it
/// says, and 1,400 ms behind one that answers a member met.
#[cfg(feature = "group")]
pub(super) const OPENING_MS: u64 = 1_600;

impl SetClock {
    /// What the clock reads, asked by the world of its own: it moves nothing (`Self::move_as_read`), as
    /// the world asks with the state of its network held, which a turn of the world would take again.
    fn shown_us(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }

    pub(super) fn advance_ms(&self, ms: u64) {
        self.advance_us(ms.saturating_mul(1000));
    }

    pub(super) fn advance_us(&self, us: u64) {
        self.0.fetch_add(us, Ordering::SeqCst);
    }

    /// Move the clock on to `at_us`, where it is not there yet: threads that each let the same time
    /// pass move it once.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        feature = "lease-beside-read",
        feature = "model"
    ))]
    pub(super) fn reach_us(&self, at_us: u64) {
        self.0.fetch_max(at_us, Ordering::SeqCst);
    }

    /// Where the test has reads of the clock move it (`Sim::move_clock_as_read`): one read in
    /// `CLOCK_MOVES_IN` that the session under test makes finds up to `CLOCK_MOVES_US` gone, in
    /// which the rest of the world went on, as a thread of a loaded host finds its clock after
    /// another took its processor.
    #[cfg(all(feature = "push", feature = "listen"))]
    fn move_as_read(&self) {
        let by = WORLD.with(|world| {
            let moved = world.clock_moved.get().filter(|_| !world.turning.get())?;
            if world.draw(CLOCK_MOVES_IN) > 0 {
                return None;
            }
            let by = world.draw(CLOCK_MOVES_US);
            world.clock_moved.set(Some(moved + by));
            Some(by)
        });
        if let Some(by) = by {
            self.advance_us(by);
            answer_inside_the_write();
        }
    }

    /// Where the test has one read of the clock find its thread kept from running
    /// (`Sim::stall_at_read`): the rest of the world went on before the time passed and after it.
    #[cfg(all(
        wz_group_beside,
        wz_keeps_between,
        feature = "keep-alive-after-send",
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "query-replies-with-final",
        feature = "multicast-beside-unicast"
    ))]
    fn stall_as_read(&self) {
        let stall = WORLD.with(|world| {
            if world.turning.get() {
                return None;
            }
            let mut held = world.stall.borrow_mut();
            let stall = held.as_mut()?;
            if stall.reads_before == 0 {
                return held.take();
            }
            stall.reads_before -= 1;
            None
        });
        if let Some(stall) = stall {
            answer_inside_the_write();
            self.advance_ms(stall.ms);
            answer_inside_the_write();
            (stall.after)();
        }
    }
}

/// A time a read of the clock finds gone (`Sim::stall_at_read`).
#[cfg(all(
    wz_group_beside,
    wz_keeps_between,
    feature = "keep-alive-after-send",
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "query-replies-with-final",
    feature = "multicast-beside-unicast"
))]
struct Stall {
    reads_before: usize,
    ms: u64,
    after: Box<dyn FnOnce()>,
}

impl ClockSource for SetClock {
    fn now_us(&self) -> u64 {
        #[cfg(all(
            wz_group_beside,
            wz_keeps_between,
            feature = "keep-alive-after-send",
            feature = "push",
            feature = "listen",
            feature = "query",
            feature = "queryable",
            feature = "query-replies-with-final",
            feature = "multicast-beside-unicast"
        ))]
        self.stall_as_read();
        #[cfg(all(feature = "push", feature = "listen"))]
        self.move_as_read();
        self.shown_us()
    }
}

/// Entropy drawn from a seed (splitmix64): the cookies and nonces of a run are the seed's.
pub(super) struct SeededEntropy(u64);

impl EntropySource for SeededEntropy {
    fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        for chunk in buf.chunks_mut(8) {
            let bytes = splitmix(&mut self.0).to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
        Ok(())
    }
}

impl wz_session_core::entropy::EntropyHolding for SeededEntropy {}

/// What the network orders for a run of the checker (`wz_host_sync::model::Handover`): nothing in a build
/// without it.
#[cfg(not(feature = "model"))]
#[derive(Default)]
struct Handover(());

#[cfg(not(feature = "model"))]
impl Handover {
    fn give(&mut self) {}
    fn take(&self) {}
}

/// One datagram waiting at an end: who sent it, what it carries, and what its sender did before.
struct Datagram {
    from: SocketAddr,
    bytes: Vec<u8>,
    carried: Handover,
}

impl Datagram {
    fn sent(from: SocketAddr, bytes: &[u8]) -> Self {
        let mut carried = Handover::default();
        carried.give();
        Self {
            from,
            bytes: bytes.to_vec(),
            carried,
        }
    }
}

/// Where an end is bound.
enum Claim {
    /// At this address and port.
    At(SocketAddr),
    /// On this host, at a port of the dynamic range nobody holds.
    Ephemeral(IpAddr),
}

/// The addresses a claim is made among: those of the datagram ends, or those of the streams.
#[derive(Clone, Copy)]
enum Space {
    Datagram,
    Stream,
}

/// One end of a connected stream: its address and its peer's, the other end's handle, the bytes
/// written to it and not yet read, whether the stream has ended, after which a read past those
/// bytes reads the end, and whether a read has found that end.
struct StreamEnd {
    local: SocketAddr,
    peer: SocketAddr,
    other: usize,
    inbox: VecDeque<u8>,
    ended: bool,
    end_read: bool,
    /// Whether this end's own sending half was ended (`StreamSocket::shutdown`), which wakes a
    /// wait for its room as a host's stack does: the wait then finds the end, not room.
    shut: bool,
    /// Whether its peer ended its sending half alone ([`Sim::end_sends_to`]): a read finds the
    /// stream's end, and a write goes on to the peer, which reads still.
    peer_shut: bool,
    /// The bytes of its writes that reached its peer's stack, which acknowledges each as it comes.
    acked: u32,
    /// Those whose acknowledgement never came ([`Sim::lose_acknowledgements`]).
    held: u32,
    /// What was done before the last bytes, or the end, came here.
    carried: Handover,
}

impl StreamEnd {
    fn new(local: SocketAddr, peer: SocketAddr, other: usize) -> Self {
        Self {
            local,
            peer,
            other,
            inbox: VecDeque::new(),
            ended: false,
            end_read: false,
            shut: false,
            peer_shut: false,
            acked: 0,
            held: 0,
            carried: Handover::default(),
        }
    }

    /// Whether something waits here for the end's reader: bytes, or the end of the stream no read
    /// has found yet.
    fn unread(&self) -> bool {
        !self.inbox.is_empty() || (self.sends_ended() && !self.end_read)
    }

    /// Whether a read past the bytes that wait finds the stream's end.
    fn sends_ended(&self) -> bool {
        self.ended || self.peer_shut
    }

    /// Whether a read finds something: bytes, or the end of the stream, as a host's poll finds a
    /// socket whose peer closed it readable.
    fn readable(&self) -> bool {
        self.sends_ended() || !self.inbox.is_empty()
    }
}

/// A listener: where it is bound, and the handles of the connections made to it and not yet taken.
struct Listening {
    at: SocketAddr,
    backlog: VecDeque<usize>,
}

/// Why a stream of the world's network failed a call: it has ended, so it takes no more bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StreamReset;

/// What the world's hosts number a failed stream by: Linux's `ECONNRESET`.
const ECONNRESET: i32 = 104;

/// A fault the network puts on a dialled stream (`Sim::fault_stream_from`).
#[cfg(all(
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StreamFault {
    /// Both ends read what was written to them, then the end.
    BothEnds,
    /// The dialler's end reads the end; the listener's is told nothing, and what it writes is
    /// taken and reaches nothing until it ends the stream itself.
    DiallerEnd,
    /// As `DiallerEnd`, the dialler's end reset: its reads fail and what waited there is gone.
    DiallerReset,
    /// What the dialler's end writes is taken and reaches nothing; what the listener's writes
    /// still reaches it, and neither end is told.
    DiallerSendsLost,
}

/// The stream dials one host made to one address ([`Sim::dialled`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct DialCount {
    /// The dials begun, refused and ended unanswered ones among them.
    pub(super) begun: usize,
    /// The dials a listener took: the links made.
    pub(super) made: usize,
    /// The dials begun once one was made: what an endpoint answered is dialled again for.
    pub(super) after_made: usize,
}

/// The datagrams a host's sockets refuse (`Sim::refuse_datagrams_of`): of those longer than `past`
/// bytes, `times` past the first `after`, each for the host's number `errno`.
#[cfg(any(
    all(
        feature = "push",
        feature = "query",
        feature = "queryable",
        any(feature = "threads", feature = "link-facts", feature = "connectivity"),
        feature = "udp-listen"
    ),
    all(
        feature = "query",
        feature = "declaration-refusal-excludes",
        not(wz_told_at_once)
    )
))]
struct Refusals {
    past: usize,
    after: usize,
    times: usize,
    errno: i32,
}

/// A socket that sends to a multicast group: the group, and what a full one still takes. A
/// datagram it has no room for is refused at once, as a host's non-blocking send is.
#[cfg(feature = "group")]
#[derive(Clone, Copy)]
struct GroupSends {
    group: SocketAddr,
    /// The bytes of the longest datagram a full one still takes.
    fits: usize,
    /// The host the socket is on.
    #[cfg(all(
        feature = "group",
        feature = "push",
        feature = "listen",
        feature = "multicast-beside-unicast",
        wz_face_places,
        wz_peer_progress
    ))]
    from: IpAddr,
}

/// The network's state: the datagrams waiting at each bound end, the handle each end is waited
/// on by, what was sent to each address, bound or not, and the peers the datagram ends' writes to
/// which are lost (`Sim::lose_writes_to`); its streams: the ends of each connection, the
/// listeners, the stream addresses held, and the peers the streams to which take no more
/// (`Sim::withhold_room`). It holds the world's clock, which a wait for room that finds none
/// spends.
#[derive(Default)]
struct NetState {
    clock: SetClock,
    queues: BTreeMap<SocketAddr, VecDeque<Datagram>>,
    ends: BTreeMap<usize, SocketAddr>,
    /// The most datagrams each end holds, one past them lost (`Sim::hold_at_most`).
    #[cfg(all(
        feature = "connectivity",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "udp-listen"
    ))]
    rooms: BTreeMap<SocketAddr, usize>,
    /// The ends each multicast group's datagrams reach (`SimUdpSocket::receive_group`).
    members: BTreeMap<SocketAddr, BTreeSet<SocketAddr>>,
    /// The times a socket began to receive each group (`Sim::joins_of_group`).
    #[cfg(all(
        feature = "group",
        any(
            all(feature = "app-transport", feature = "std"),
            all(feature = "session-counts", feature = "udp-listen")
        ),
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    joins_of_groups: BTreeMap<SocketAddr, usize>,
    /// The receives each host's datagram sockets made that found nothing (`Sim::empty_receives`).
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "std",
        feature = "threads",
        feature = "udp-listen"
    ))]
    empty_receives: BTreeMap<IpAddr, usize>,
    /// The sockets that send to a group (`SimUdpSocket::send_to_group_of`), by handle.
    #[cfg(feature = "group")]
    senders: BTreeMap<usize, GroupSends>,
    /// The groups whose senders' sockets are full, each with the time of the clock they have room
    /// again at (`Sim::fill_group_for`).
    #[cfg(feature = "group")]
    full_groups: BTreeMap<SocketAddr, u64>,
    /// The group whose senders' sockets fill once they took so many datagrams more, and for how
    /// long they then are full, in microseconds (`Sim::fill_group_behind`).
    #[cfg(all(
        feature = "group",
        feature = "push",
        feature = "query",
        any(
            wz_request_waits,
            all(
                feature = "queryable",
                any(feature = "threads", feature = "link-facts", feature = "connectivity"),
                feature = "udp-listen"
            )
        )
    ))]
    fills_behind: Option<(SocketAddr, usize, u64)>,
    /// The hosts whose datagram sockets have no room for a datagram, each with the time of the clock
    /// they have room again at (`Sim::fill_datagrams_for`).
    #[cfg(feature = "push")]
    full_hosts: BTreeMap<IpAddr, u64>,
    /// The datagrams each group's senders sent, whoever received them (`Sim::sent_to_group`).
    #[cfg(feature = "group")]
    sent_to_groups: BTreeMap<SocketAddr, usize>,
    /// The datagrams the full sockets that send to each group were offered and refused
    /// (`Sim::refused_of_group`).
    #[cfg(feature = "group")]
    refused_of_groups: BTreeMap<SocketAddr, usize>,
    /// The hosts the resolver of the world answers, each with its addresses in the order it answers
    /// them, behind how many askings it answers with none first (`Sim::name_host_after`).
    named: BTreeMap<String, (usize, Vec<IpAddr>)>,
    streams: BTreeMap<usize, StreamEnd>,
    listeners: BTreeMap<usize, Listening>,
    /// The dialled stream ends whose connection is still being made (`Sim::answer_dials_late`): none
    /// has room until the world next turns, as a host's stack answers a connect it has not made yet.
    opening: BTreeSet<usize>,
    /// Whether a dial's connection is still being made as the dial returns
    /// (`Sim::answer_dials_late`).
    answers_late: bool,
    /// How often the network has moved: a datagram sent or taken, a connection made, taken or
    /// ended, bytes written or read. What a turn reads to tell whether an engine it stepped moved.
    moves: u64,
    /// The stream address each listener and each dialled stream end holds, by its handle. An
    /// accepted end holds none: it shares its listener's address, as a host's accepted socket does.
    stream_claims: BTreeMap<usize, SocketAddr>,
    addressed: BTreeMap<SocketAddr, usize>,
    /// The dials each host made to each stream address, by the pair: how many it began, and how
    /// many of them a listener there took.
    dialled: BTreeMap<(IpAddr, SocketAddr), DialCount>,
    /// The hosts and the stream addresses a dial of the one to the other is taken and ended at
    /// once with nothing sent (`Sim::end_dials_unanswered`).
    unanswered: BTreeSet<(IpAddr, SocketAddr)>,
    /// The hosts and the stream addresses a dial of the one to the other is answered at, and
    /// ended by the listener's end once its first write left (`Sim::end_dials_after_answer`).
    ended_after_answer: BTreeSet<(IpAddr, SocketAddr)>,
    /// The accepted stream ends that end their stream once their first write left.
    end_after_write: BTreeSet<usize>,
    writes_lost: BTreeSet<SocketAddr>,
    /// The zids of the keys the hosts' streams prove (`Sim::prove`).
    #[cfg(feature = "session-close-ingress")]
    proven: BTreeMap<IpAddr, [u8; 16]>,
    withheld: BTreeSet<SocketAddr>,
    /// Whether no stack counts anything of its peer ([`Sim::count_nothing_of_peers`]).
    #[cfg(all(
        feature = "push",
        wz_peer_progress,
        any(feature = "listen", all(wz_drop_marks, feature = "link-facts"))
    ))]
    counts_nothing: bool,
    /// How often a stream was asked what its peer took ([`Sim::take_peer_asks`]).
    #[cfg(all(
        feature = "push",
        feature = "listen",
        wz_owes_answers,
        wz_peer_progress
    ))]
    peer_asks: usize,
    /// The peer whose stack is full and read at a pace of its own (`Sim::fill_stack_of`).
    #[cfg(wz_owes_answers)]
    full_stack: Option<FullStack>,
    /// The peers the datagram ends have no room to send to (`Sim::withhold_datagram_room`).
    withheld_datagrams: BTreeSet<SocketAddr>,
    /// The hosts whose sockets refuse datagrams, each with those it refuses
    /// (`Sim::refuse_next_datagram_of`, `Sim::refuse_datagrams_of`).
    #[cfg(any(
        all(
            feature = "push",
            feature = "query",
            feature = "queryable",
            any(feature = "threads", feature = "link-facts", feature = "connectivity"),
            feature = "udp-listen"
        ),
        all(
            feature = "query",
            feature = "declaration-refusal-excludes",
            not(wz_told_at_once)
        )
    ))]
    refused: BTreeMap<IpAddr, Refusals>,
    /// Each datagram sent since `Sim::time_datagrams`: the clock when it was sent, where to, and
    /// its first byte, the header of the transport message it begins with.
    #[cfg(feature = "fragment-pacing")]
    timed: Option<Vec<(u64, SocketAddr, u8)>>,
    /// The peers whose withheld room takes one write more (`room_for_one_write`).
    one_write: BTreeSet<SocketAddr>,
    /// The peers whose withheld room is given once the clock reaches the time beside each, not
    /// reached yet, and whether for good (`Sim::room_again_at`) or for one write more
    /// (`Sim::room_for_one_write_at`).
    rooms_at: Vec<(u64, SocketAddr, bool)>,
    /// The peers whose streams take at most the bytes beside each in their next write, and nothing
    /// after it (`Sim::cut_the_next_write`).
    cuts: BTreeMap<SocketAddr, usize>,
    /// Each write a cut ended, in order: the bytes it was offered and the bytes it took.
    cut_writes: Vec<(usize, usize)>,
    /// Whether a wait for room ends at once, as the waits of a stack that makes none do
    /// (`Sim::end_room_waits_at_once`), and the session's sleeps spend the clock.
    room_waits_at_once: bool,
    /// How many waits for room were asked while they ended at once.
    room_asked_at_once: usize,
    /// How many of what a wait named were closed before it ended, whose names a host gives to what
    /// its programs open next ([`names_closed`]).
    names_closed: usize,
    /// How often the sockets that send to a group were asked for room by a wait that waits for none.
    #[cfg(all(
        feature = "app-transport",
        feature = "group",
        feature = "multicast-beside-unicast",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        wz_face_places,
        wz_peer_progress
    ))]
    group_room_looks: usize,
    /// The bytes the next datagram that carries them is to carry others in the place of, beside
    /// those (`Sim::rewrite_next`).
    #[cfg(feature = "query")]
    rewrites: Vec<(Vec<u8>, Vec<u8>)>,
    /// What is to befall one `Fragment` a datagram end sends (`Sim::fault_fragment`); `None`
    /// once it befell.
    #[cfg(all(feature = "push", feature = "listen"))]
    fragment_fault: Option<FaultedFragment>,
    /// How often a link waited on its own stream for its peer's input, which an engine's waits,
    /// made by its owner over every link, never do (`Sim::waits_on_one_stream`).
    stream_waits: usize,
    /// Whether a stream ends as a host's TCP ends it (`Sim::close_as_tcp`).
    #[cfg(all(feature = "listen", feature = "push", not(feature = "threads")))]
    closes_as_tcp: bool,
    /// Whether a stream reset takes from its peer what that peer had not read, though its stack had
    /// it (`Sim::reset_takes_unread`).
    #[cfg(feature = "push")]
    reset_takes_unread: bool,
    /// Whether a stream its peer ended takes one write more (`Sim::takes_a_write_past_an_end`).
    #[cfg(all(feature = "listen", feature = "push"))]
    takes_past_an_end: bool,
    /// Whether no acknowledgement of what a stream writes comes back
    /// ([`Sim::lose_acknowledgements`]).
    acknowledgements_lost: bool,
    /// What the test runs inside the session's next look at its links' input, on whichever thread
    /// looks (`Sim::beside_the_next_look`).
    beside_look: Option<Box<dyn FnOnce() + Send>>,
    /// How often a stream was read, whether or not anything waited on it (`Sim::stream_reads`).
    stream_reads: usize,
    /// The stream ends whose next write reaches the other end only in the bytes beside each,
    /// though its writer is told of the whole, by the address each is bound at
    /// (`Sim::tear_the_next_write_of`).
    tears: BTreeMap<SocketAddr, usize>,
    /// Each write a tear took part of, in order: the bytes it was answered and the bytes that went.
    torn_writes: Vec<(usize, usize)>,
    /// The most bytes a stream end holds unread before the stream to it takes no more
    /// (`Sim::bound_streams`); `None` holds any.
    window: Option<usize>,
    /// The stream ends whose input the network holds in flight (`Sim::hold_input_at`): their
    /// reader finds neither bytes nor the end of the stream.
    in_flight: BTreeSet<usize>,
    /// The stream ends whose other end alone was ended (`Sim::fault_stream_from`): nothing tells
    /// them of it, and what they write is taken and reaches nothing, as a host takes a write to
    /// a peer that went without a word.
    silenced: BTreeSet<usize>,
    /// The stream ends whose socket outlives the session over it (`Sim::keeps_its_socket`).
    #[cfg(all(feature = "listen", feature = "push"))]
    outlives: BTreeSet<usize>,
    /// The stream ends a reset ended (`Sim::fault_stream_from`): a read fails.
    reset: BTreeSet<usize>,
    /// The stream ends whose writes are taken and reach nothing (`Sim::fault_stream_from`).
    sends_lost: BTreeSet<usize>,
    /// The listeners whose descriptor broke for good (`Sim::break_port_at`): each wait finds one
    /// ready, as a host's poll finds a bad descriptor, and each accept fails.
    broken_ports: BTreeSet<usize>,
    /// The addresses of the stream ends whose writes fail while their reads go on
    /// (`Sim::fail_writes_of`), as a socket whose sending half the stack shut.
    failed_writes: BTreeSet<SocketAddr>,
    /// The host whose stream ends' writes are kept (`Sim::record_writes_from`), and what each of
    /// its streams carried away from it, by the stream end's handle, write by write, each with when
    /// it was made, in microseconds of the world's clock.
    recorded_from: Option<IpAddr>,
    recorded: Vec<(usize, u64, Vec<u8>)>,
    next_id: usize,
    next_port: u16,
    /// The draws of a network that disorders ([`Sim::disorder`]); `None`: every datagram arrives,
    /// in the order it was sent.
    disorder: Option<u64>,
    /// How many datagrams are carried before the one that is lost ([`Sim::lose_datagram`]).
    #[cfg(any(wz_two_ways, all(feature = "push", feature = "udp-listen")))]
    loses: Option<usize>,
    /// What the network does with each datagram ([`Sim::carry_by`]).
    #[cfg(all(feature = "push", feature = "udp-listen", feature = "connectivity"))]
    carrier: Option<Carrier>,
    /// The one address a host's datagrams come from ([`Sim::relay`]).
    #[cfg(all(feature = "push", feature = "udp-listen", feature = "connectivity"))]
    relay: Option<Relay>,
    /// How many datagrams were sent, lost ones among them, and the bytes of them all
    /// ([`Sim::datagrams_sent`]).
    #[cfg(all(
        feature = "push",
        feature = "udp-listen",
        feature = "query",
        feature = "queryable",
        feature = "connectivity",
        feature = "liveliness",
        feature = "interest-answer",
        feature = "lost-declarations-asked"
    ))]
    datagrams: (usize, usize),
    /// Every datagram sent since the test asked for them, as it was sent ([`Sim::keep_datagrams`]).
    #[cfg(any(
        all(feature = "link-dtls", feature = "push"),
        all(
            feature = "push",
            feature = "udp-listen",
            feature = "query",
            feature = "queryable",
            feature = "connectivity"
        )
    ))]
    kept_datagrams: Option<Vec<KeptDatagram>>,
    /// Whether every datagram arrives twice ([`Sim::double_datagrams`]).
    #[cfg(any(
        all(feature = "link-dtls", feature = "push"),
        all(
            feature = "push",
            feature = "udp-listen",
            feature = "query",
            feature = "queryable",
            feature = "connectivity"
        )
    ))]
    doubles: bool,
    /// The end the network's datagrams are late to, and those held for it (`Sim::hold_datagrams_at`).
    #[cfg(wz_two_ways)]
    late: Option<(SocketAddr, Vec<Datagram>)>,
    /// The dials planned to answer once the test tells them ([`DialPlan::MadeWhenTold`]) by
    /// their handles, each `true` once told ([`answer_told_dials`]): what a wait on a dial's
    /// answer finds as its room, as a program's link that its report brings up.
    told: BTreeMap<usize, bool>,
    /// The wakes of the stack ([`SimWaits`]'s `LinkWaits::wake`) by their handles, each entered
    /// at its making and `true` from its waking until a wait finds it ready. A waking only sets
    /// the flag: a get wakes the session's wake while its allocations are counted, and a host's
    /// wake, a write to its descriptor, allocates nothing. A woken wake is no input and nothing
    /// waiting at a host (`Net::waiting_on`): it ends its session's next wait at once, which a
    /// step bounded at nothing does not make, so the wait it ends finds it and the world's rest
    /// does not read it.
    wakes: BTreeMap<usize, bool>,
    /// Those of them the sends that wait for room share (`LinkWaits::bell`), which no read names.
    sends_wakes: std::collections::BTreeSet<usize>,
    /// What each thread asleep on a wake alone is woken by, with the wake's handle, in the order they
    /// slept.
    #[cfg(wz_close_waits_place)]
    bells: Vec<(usize, Arc<Bell>)>,
    /// The time the waits for a wake alone ran out, in microseconds, where no wake comes
    /// ([`Sim::no_wake_comes`]).
    #[cfg(wz_close_waits_place)]
    ran_out_us: Option<u64>,
    /// Whether the stack makes readiness sets (`LinkWaits::ready_set`), which a session's read
    /// gives its faces to a pool's owners over: set for a session the world reads as a team
    /// (`Sim::hand_team`).
    #[cfg(all(wz_owners, feature = "driven-reader"))]
    makes_sets: bool,
    /// The readiness sets of the stack by their handles: what each holds, and whether its wake
    /// was made since a wait took it.
    #[cfg(all(wz_owners, feature = "driven-reader"))]
    sets: BTreeMap<usize, SetHeld>,
    /// The bytes the streams of a tapped stream address carried, both ways ([`Sim::tap_streams_at`]).
    #[cfg(all(
        any(
            feature = "transport-lowlatency",
            all(feature = "transport-compression", not(feature = "tx-lend-only")),
            feature = "transport-multilink"
        ),
        feature = "listen",
        feature = "connectivity"
    ))]
    tapped: Option<StreamTap>,
}

/// A datagram the network was given ([`Sim::keep_datagrams`]).
#[cfg(any(
    all(feature = "link-dtls", feature = "push"),
    all(
        feature = "push",
        feature = "udp-listen",
        feature = "query",
        feature = "queryable",
        feature = "connectivity"
    )
))]
#[derive(Clone)]
pub(super) struct KeptDatagram {
    pub(super) from: SocketAddr,
    pub(super) to: SocketAddr,
    pub(super) bytes: Vec<u8>,
}

/// How often a datagram arrives ([`Sim::carry_by`]).
#[cfg(all(feature = "push", feature = "udp-listen", feature = "connectivity"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Carried {
    /// Never.
    Lost,
    /// Once.
    Once,
    /// Twice, the second right after the first.
    Twice,
    /// Never, and the end that sent it hears this from the one it was for.
    Answered([u8; 2]),
    /// Once, and the end that sent it hears this from the one it is for, ahead of what that one says.
    Behind([u8; 2]),
}

/// What a network does with each datagram, by the end that sent it and its bytes.
#[cfg(all(feature = "push", feature = "udp-listen", feature = "connectivity"))]
type Carrier = Box<dyn FnMut(SocketAddr, &[u8]) -> Carried + Send>;

/// The one address a host's datagrams come from ([`Sim::relay`]).
#[cfg(all(feature = "push", feature = "udp-listen", feature = "connectivity"))]
struct Relay {
    host: IpAddr,
    seen: SocketAddr,
    /// The end of the host that sent last.
    behind: Option<SocketAddr>,
}

#[cfg(all(feature = "push", feature = "udp-listen", feature = "connectivity"))]
impl Relay {
    /// The two ends of a datagram `from` sent `to`, as they are past the relay.
    fn carry(&mut self, from: SocketAddr, to: SocketAddr) -> (SocketAddr, SocketAddr) {
        if from.ip() == self.host {
            self.behind = Some(from);
            return (self.seen, to);
        }
        match self.behind {
            Some(behind) if to == self.seen => (from, behind),
            _ => (from, to),
        }
    }
}

/// What befalls one datagram on its way, as UDP may deliver it (`Sim::fault_fragment`).
#[cfg(all(feature = "push", feature = "listen"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FragmentFault {
    /// It reaches nothing.
    Lost,
    /// It arrives twice, the second right after the first.
    Twice,
    /// It arrives right after the next datagram to the same end.
    AfterTheNext,
}

/// The `Fragment` a fault is to befall (`Sim::fault_fragment`).
#[cfg(all(feature = "push", feature = "listen"))]
struct FaultedFragment {
    /// The address of the end that sends it.
    from: SocketAddr,
    /// How many `Fragment`s that end sends before it.
    before: usize,
    fault: FragmentFault,
    /// It, once sent, while it waits for the datagram it arrives after.
    held: Option<Vec<u8>>,
}

/// What the streams of one stream address carried since the test tapped it ([`Sim::tap_streams_at`]):
/// the bytes written to the end that holds the address, and those its peers were written, each
/// in the order the stream took them.
#[cfg(all(
    any(
        feature = "transport-lowlatency",
        all(feature = "transport-compression", not(feature = "tx-lend-only")),
        feature = "transport-multilink"
    ),
    feature = "listen",
    feature = "connectivity"
))]
#[derive(Clone, Debug, Default)]
pub(super) struct StreamTap {
    /// The address the tap is on.
    at: Option<SocketAddr>,
    /// The bytes the ends at the address were written.
    pub(super) towards: Vec<u8>,
    /// The bytes the ends at the address wrote to their peers.
    pub(super) from: Vec<u8>,
}

/// The stack between the streams to one peer and the peer's reads, as a host's holds what the peer
/// has not read (`Sim::fill_stack_of`): it takes bytes until it holds as many as it may, and then
/// none until the peer has read a part of them, so its room comes in lumps, however evenly the
/// peer reads.
#[cfg(wz_owes_answers)]
struct FullStack {
    at: SocketAddr,
    /// What it holds, the oldest first.
    held: VecDeque<u8>,
    /// How long the peer takes to read a byte; `None` for one that reads nothing.
    us_a_byte: Option<u64>,
    /// When the peer began on the oldest byte held.
    read_to_us: u64,
    /// Whether it filled and the peer has not read [`Self::ROOM_AGAIN`] of it since.
    full: bool,
    /// The bytes it took since it was filled, and those the peer read of it.
    took: usize,
    read: u32,
    /// The KeepAlives its peer sent the session since it was told to (`Sim::signal_beside_the_stack`),
    /// one at each turn; `None` for a peer that sends none so.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        wz_plans,
        wz_owes_answers,
        wz_runtime_link_owes
    ))]
    signals: Option<usize>,
    /// The bytes the peer read since the stack was last told of it, where it tells of its room a lump
    /// at a time (`Sim::fill_stack_in_lumps_of`); `None` for one that is told as each byte is read.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        wz_owes_answers,
        wz_peer_progress
    ))]
    untold: Option<u32>,
}

#[cfg(wz_owes_answers)]
impl FullStack {
    /// The most bytes it holds, and how many of them are read before it has room again once it is
    /// full: a host's send and receive buffers together, and the third of them such a host waits for
    /// before it tells a writer of room.
    const HOLDS: usize = 262_144;
    /// What it still takes once a writer is told of no room, as a host's does: a few short frames.
    const PAST_ROOM: usize = 256;
    const ROOM_AGAIN: usize = 87_381;
    /// A KeepAlive as a stream carries it, behind its length: what the stack is filled with, so its
    /// peer hears of the session for as long as it reads.
    const KEEP_ALIVE: [u8; 3] = [1, 0, wz_codecs::wire_const::T_MID_KEEP_ALIVE];

    /// Take what it has room for of `bytes`: how many.
    fn take(&mut self, bytes: &[u8], now_us: u64) -> usize {
        if self.held.is_empty() {
            self.read_to_us = now_us;
        }
        #[cfg(all(
            feature = "push",
            feature = "listen",
            wz_owes_answers,
            wz_peer_progress
        ))]
        if self.full && self.untold.is_some() {
            return 0;
        }
        let took = bytes.len().min(Self::HOLDS.saturating_sub(self.held.len()));
        self.held.extend(&bytes[..took]);
        self.full |= self.held.len() + Self::PAST_ROOM >= Self::HOLDS;
        self.took += took;
        took
    }

    /// The bytes the peer has read by `now_us` since it was last asked.
    fn read_by(&mut self, now_us: u64) -> Vec<u8> {
        let Some(us_a_byte) = self.us_a_byte else {
            return Vec::new();
        };
        let due = now_us.saturating_sub(self.read_to_us) / us_a_byte;
        let read = usize::try_from(due).map_or(self.held.len(), |due| due.min(self.held.len()));
        self.read_to_us += us_a_byte * read as u64;
        let bytes = self.held.drain(..read).collect();
        self.full &= self.held.len() > Self::HOLDS - Self::ROOM_AGAIN;
        #[cfg(all(
            feature = "push",
            feature = "listen",
            wz_owes_answers,
            wz_peer_progress
        ))]
        let read = match self.untold.as_mut() {
            None => read as u32,
            Some(untold) => {
                *untold += read as u32;
                if self.full {
                    0
                } else {
                    core::mem::take(untold)
                }
            }
        };
        #[cfg(not(all(
            feature = "push",
            feature = "listen",
            wz_plans,
            wz_owes_answers,
            wz_runtime_link_owes
        )))]
        let read = read as u32;
        self.read = self.read.wrapping_add(read);
        bytes
    }
}

impl NetState {
    /// Hand the peer whose stack is full (`Sim::fill_stack_of`) what it read of it by now.
    #[cfg(wz_owes_answers)]
    fn read_full_stack(&mut self) {
        let now_us = self.clock.shown_us();
        let Some(stack) = self.full_stack.as_mut() else {
            return;
        };
        let read = stack.read_by(now_us);
        let at = stack.at;
        #[cfg(all(
            feature = "push",
            feature = "listen",
            wz_plans,
            wz_owes_answers,
            wz_runtime_link_owes
        ))]
        if let Some(signals) = stack.signals.as_mut() {
            *signals += 1;
            if let Some(end) = self.streams.values_mut().find(|end| end.peer == at) {
                end.inbox.extend(FullStack::KEEP_ALIVE);
            }
        }
        if read.is_empty() {
            return;
        }
        if let Some(end) = self.streams.values_mut().find(|end| end.local == at) {
            end.inbox.extend(read);
            self.moves += 1;
        }
    }

    /// Whether `on` is a stream end whose peer reads the stack that is full for it, or says beside it
    /// that it lives.
    #[cfg(wz_owes_answers)]
    fn peer_acts_behind_a_stack(&self, on: WaitOn) -> bool {
        let WaitOn::Socket(id) = on else {
            return false;
        };
        self.full_stack
            .as_ref()
            .zip(self.streams.get(&id))
            .is_some_and(|(stack, end)| {
                #[cfg(all(
                    feature = "push",
                    feature = "listen",
                    wz_plans,
                    wz_owes_answers,
                    wz_runtime_link_owes
                ))]
                let signals = stack.signals.is_some();
                #[cfg(not(all(
                    feature = "push",
                    feature = "listen",
                    wz_plans,
                    wz_owes_answers,
                    wz_runtime_link_owes
                )))]
                let signals = false;
                stack.at == end.peer && (stack.us_a_byte.is_some() || signals)
            })
    }

    /// Whether a wait on `wait` finds it ready: room where the end has it ([`Self::has_room`]) or
    /// the write after the wait fails ([`Self::fails_writes`]), and, where the wait asks for input,
    /// a datagram waiting at the end the handle names.
    fn finds_ready(&self, wait: &LinkWait) -> bool {
        if wait.room && (self.has_room(wait.on) || self.fails_writes(wait.on)) {
            return true;
        }
        if !wait.input && matches!(wait.on, WaitOn::Socket(_)) {
            return false;
        }
        match wait.on {
            WaitOn::Socket(id) => {
                self.ends
                    .get(&id)
                    .and_then(|at| self.queues.get(at))
                    .is_some_and(|queue| !queue.is_empty())
                    || (self.streams.get(&id).is_some_and(StreamEnd::readable)
                        && !self.in_flight.contains(&id))
                    || self
                        .listeners
                        .get(&id)
                        .is_some_and(|listening| !listening.backlog.is_empty())
                    || self.broken_ports.contains(&id)
            }
            WaitOn::Wake(id) => self.wakes.get(&id).is_some_and(|&woken| woken),
            _ => false,
        }
    }

    /// Whether a wait on the readiness set `id` would end now: a link it holds is ready for what
    /// it is held for, or its wake was made.
    #[cfg(all(wz_owners, feature = "driven-reader"))]
    fn set_ready(&self, id: usize) -> bool {
        self.sets.get(&id).is_some_and(|set| {
            set.woken
                || set
                    .held
                    .iter()
                    .any(|&(on, _, room)| self.finds_ready(&held_wait(on, room)))
        })
    }

    /// Whether a driver's wait on `wait`, a handle a driven read named (`Session::driven_turn`),
    /// would end now: a socket ready for what it is waited on for, a wake made, a set that would
    /// end its owner's wait. A handle the stack does not name is waited on for a millisecond at
    /// most (the host driver's `DriveHandle::Unnamed`), so it ends the wait at once here.
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        any(
            all(
                wz_face_joins,
                feature = "connectivity",
                not(feature = "close-scope-link"),
                any(all(feature = "query", feature = "queryable"), feature = "push")
            ),
            all(
                feature = "query",
                feature = "queryable",
                feature = "push",
                feature = "std"
            )
        )
    ))]
    fn drive_ready(&self, wait: DriveHandle) -> bool {
        match wait {
            DriveHandle::Socket { handle, room } => {
                self.finds_ready(&held_wait(WaitOn::Socket(handle), room))
            }
            DriveHandle::Room { handle } => {
                self.finds_ready(&LinkWait::room(WaitOn::Socket(handle)))
            }
            DriveHandle::Wake { handle } => {
                self.finds_ready(&LinkWait::input(WaitOn::Wake(handle)))
            }
            DriveHandle::Set { handle } => self.set_ready(handle),
            _ => true,
        }
    }

    /// Whether the sockets that send to `group` are full at the clock's reading.
    #[cfg(feature = "group")]
    fn group_is_full(&self, group: SocketAddr) -> bool {
        let until = self.full_groups.get(&group);
        until.is_some_and(|&until| self.clock.shown_us() < until)
    }

    /// How long the group the socket `id` sends to is full for yet, and for ever for a socket whose
    /// group is not: what such a one waits for no time gives.
    #[cfg(feature = "group")]
    fn group_full_for_us(&self, id: usize) -> u64 {
        (self.senders.get(&id))
            .and_then(|sender| self.full_groups.get(&sender.group))
            .map(|until| until.saturating_sub(self.clock.shown_us()))
            .filter(|&left_us| left_us > 0)
            .unwrap_or(u64::MAX)
    }

    /// How long the datagram sockets of `host` are full for yet (`Sim::fill_datagrams_for`): no time
    /// for one whose sockets have room.
    #[cfg(feature = "push")]
    fn host_full_for_us(&self, host: IpAddr) -> u64 {
        let until = self.full_hosts.get(&host).copied().unwrap_or_default();
        until.saturating_sub(self.clock.shown_us())
    }

    /// How long the datagram end `on` names has no room for a datagram yet, where it has none.
    #[cfg(feature = "push")]
    fn end_full_for_us(&self, on: WaitOn) -> Option<u64> {
        let WaitOn::Socket(id) = on else {
            return None;
        };
        let end = self.ends.get(&id)?;
        Some(self.host_full_for_us(end.ip())).filter(|&left_us| left_us > 0)
    }

    /// Whether the stream end `on` names takes more bytes: every one does but one to a peer the
    /// test withholds the room of, as a stream to a peer that reads nothing stops taking them. A
    /// datagram end takes one unless its host's sockets are full.
    fn has_room(&self, on: WaitOn) -> bool {
        #[cfg(feature = "push")]
        if self.end_full_for_us(on).is_some() {
            return false;
        }
        // A dial's answer (`PendingDial::answer_wait`) is the room of its handle: none until the
        // test told it, and at once for a handle that names no dial under way any more.
        if let WaitOn::AppLink(dial) = on {
            return usize::try_from(dial)
                .ok()
                .and_then(|dial| self.told.get(&dial))
                .is_none_or(|&told| told);
        }
        let WaitOn::Socket(id) = on else {
            return true;
        };
        #[cfg(feature = "group")]
        if let Some(sender) = self.senders.get(&id) {
            return !self.group_is_full(sender.group);
        }
        if self.opening.contains(&id) {
            return false;
        }
        #[cfg(wz_owes_answers)]
        if let (Some(stack), Some(end)) = (&self.full_stack, self.streams.get(&id)) {
            if stack.at == end.peer {
                return !stack.full;
            }
        }
        self.streams.get(&id).is_none_or(|end| {
            self.failed_writes.contains(&end.local)
                || (!self.withheld(end.peer) && self.unread_room(end.other) > 0)
        })
    }

    /// How many bytes more the stream end `other` holds unread before its window is full
    /// (`Sim::bound_streams`): any number where no window is set.
    fn unread_room(&self, other: usize) -> usize {
        match (self.window, self.streams.get(&other)) {
            (Some(window), Some(end)) => window.saturating_sub(end.inbox.len()),
            _ => usize::MAX,
        }
    }

    /// Whether the streams to `peer` take no bytes now: its room is withheld and not given for a
    /// write.
    fn withheld(&self, peer: SocketAddr) -> bool {
        self.withheld.contains(&peer) && !self.one_write.contains(&peer)
    }

    /// Whether something waits for what is bound at `at`: a datagram at its end, bytes or an end
    /// not yet read at a stream end there, or a connection its listener there has not taken.
    fn waiting_at(&self, at: SocketAddr) -> bool {
        self.queues.get(&at).is_some_and(|queue| !queue.is_empty())
            || self
                .streams
                .iter()
                .any(|(id, end)| end.local == at && end.unread() && !self.in_flight.contains(id))
            || self.listeners.iter().any(|(id, listening)| {
                listening.at == at
                    && (!listening.backlog.is_empty() || self.broken_ports.contains(id))
            })
    }

    /// Where the newest stream `host` dialled to `to` is bound on `host`: the address the
    /// dialling end is read at, which the stack gave it from its dynamic range.
    #[cfg(feature = "listen")]
    fn dialled_from(&self, host: IpAddr, to: SocketAddr) -> Option<SocketAddr> {
        self.streams
            .values()
            .rev()
            .find(|end| end.local.ip() == host && end.peer == to)
            .map(|end| end.local)
    }

    /// The datagram address of `host` bound last: where a dial `host`'s stack just made reads.
    #[cfg(feature = "udp-listen")]
    fn bound_last_on(&self, host: IpAddr) -> Option<SocketAddr> {
        self.ends.values().rev().find(|at| at.ip() == host).copied()
    }

    /// The datagram address `claim` names, registered with a handle of its own; `None` when it
    /// is held, or when the dynamic range of its host is full.
    fn claim(&mut self, claim: Claim) -> Option<(usize, SocketAddr)> {
        let at = self.address(Space::Datagram, claim)?;
        let id = self.handle();
        self.queues.insert(at, VecDeque::new());
        self.ends.insert(id, at);
        Some((id, at))
    }

    /// The address `claim` names in `space`, if nothing there holds it; for an ephemeral claim
    /// the next port of its host's dynamic range that nothing there holds. `None` when it is
    /// held, or when the range is full.
    fn address(&mut self, space: Space, claim: Claim) -> Option<SocketAddr> {
        match claim {
            Claim::At(at) => (!self.holds(space, at)).then_some(at),
            Claim::Ephemeral(host) => {
                let span = u16::MAX - FIRST_EPHEMERAL_PORT;
                (0..=span).find_map(|_| {
                    let port = self.next_port.max(FIRST_EPHEMERAL_PORT);
                    self.next_port = port.checked_add(1).unwrap_or(FIRST_EPHEMERAL_PORT);
                    let at = SocketAddr::new(host, port);
                    (!self.holds(space, at)).then_some(at)
                })
            }
        }
    }

    /// Whether something of `space` holds `at`: a datagram end, or a listener or dialled
    /// stream end. The two spaces are apart, as a host's UDP and TCP ports are.
    fn holds(&self, space: Space, at: SocketAddr) -> bool {
        match space {
            Space::Datagram => self.queues.contains_key(&at),
            Space::Stream => self.stream_claims.values().any(|held| *held == at),
        }
    }

    /// How many of what `on` names are closed.
    fn closed_of(&self, on: &[LinkWait]) -> usize {
        let closed = on.iter().filter(|wait| {
            matches!(wait.on, WaitOn::Socket(id) if !self.ends.contains_key(&id)
                && !self.streams.contains_key(&id)
                && !self.listeners.contains_key(&id))
        });
        closed.count()
    }

    /// A handle no end of the network has been given.
    fn handle(&mut self) -> usize {
        let id = self.next_id;
        self.next_id = id.wrapping_add(1);
        id
    }

    /// A listener at the stream address `claim` names, with a handle of its own; `None` when
    /// it is held, or when the dynamic range of its host is full.
    fn listen(&mut self, claim: Claim) -> Option<(usize, SocketAddr)> {
        let at = self.address(Space::Stream, claim)?;
        let id = self.handle();
        self.stream_claims.insert(id, at);
        self.listeners.insert(
            id,
            Listening {
                at,
                backlog: VecDeque::new(),
            },
        );
        Some((id, at))
    }

    /// A connection from a port of `host`'s dynamic range to the listener at `to`, made at once
    /// and queued on the listener until it is taken, as a host's stack completes a connection
    /// before the program accepts it: the dialled end's handle and address. Refused when nothing
    /// listens at `to`. The connect counts as sent to `to`, made or refused.
    fn connect(
        &mut self,
        host: IpAddr,
        to: SocketAddr,
    ) -> Result<(usize, SocketAddr), LinkOpenError> {
        *self.addressed.entry(to).or_default() += 1;
        let count = self.dialled.entry((host, to)).or_default();
        count.begun += 1;
        if count.made > 0 {
            count.after_made += 1;
        }
        if self.unanswered.contains(&(host, to)) {
            return self.end_unanswered(host, to);
        }
        let Some(listener) = self
            .listeners
            .iter()
            .find_map(|(id, listening)| (listening.at == to).then_some(*id))
        else {
            return Err(LinkOpenError::Refused);
        };
        self.dialled.entry((host, to)).or_default().made += 1;
        let local = self
            .address(Space::Stream, Claim::Ephemeral(host))
            .ok_or(LinkOpenError::Exhausted)?;
        let (dialled, accepted) = (self.handle(), self.handle());
        self.stream_claims.insert(dialled, local);
        self.streams
            .insert(dialled, StreamEnd::new(local, to, accepted));
        let mut end = StreamEnd::new(to, local, dialled);
        end.carried.give();
        self.streams.insert(accepted, end);
        if let Some(listening) = self.listeners.get_mut(&listener) {
            listening.backlog.push_back(accepted);
        }
        if self.ended_after_answer.contains(&(host, to)) {
            self.end_after_write.insert(accepted);
        }
        if self.answers_late {
            self.opening.insert(dialled);
        }
        self.moves += 1;
        Ok((dialled, local))
    }

    /// A dial of `to` from `host` taken by what stands in front of `to` and ended at once with
    /// nothing sent: the dialler's end and its address, which reads the end of the stream and whose
    /// writes are refused, as a connection reset.
    fn end_unanswered(
        &mut self,
        host: IpAddr,
        to: SocketAddr,
    ) -> Result<(usize, SocketAddr), LinkOpenError> {
        let local = self
            .address(Space::Stream, Claim::Ephemeral(host))
            .ok_or(LinkOpenError::Exhausted)?;
        let (dialled, taken) = (self.handle(), self.handle());
        self.stream_claims.insert(dialled, local);
        self.streams
            .insert(dialled, StreamEnd::new(local, to, taken));
        self.streams
            .insert(taken, StreamEnd::new(to, local, dialled));
        self.release_stream(taken);
        self.moves += 1;
        Ok((dialled, local))
    }

    /// `bytes` as the first rewrite whose bytes they carry makes them, which is then done
    /// ([`Sim::rewrite_next`]); `None` where they carry none's.
    #[cfg(feature = "query")]
    fn rewritten(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
        let (rewrite, at) = self.rewrites.iter().enumerate().find_map(|(i, (of, _))| {
            let at = bytes.windows(of.len()).position(|run| run == &of[..])?;
            Some((i, at))
        })?;
        let (of, into) = self.rewrites.remove(rewrite);
        let mut bytes = bytes.to_vec();
        bytes[at..at + of.len()].copy_from_slice(&into);
        Some(bytes)
    }

    /// Queue `bytes` from `from` at the end bound at `to`, ahead of at most `ahead` datagrams
    /// queued there. A datagram for an end nobody bound is lost, as one for an end that is full is.
    fn arrive(&mut self, from: SocketAddr, to: SocketAddr, bytes: &[u8], ahead: u64) {
        #[cfg(wz_two_ways)]
        if let Some((_, held)) = self.late.as_mut().filter(|(at, _)| *at == to) {
            held.push(Datagram::sent(from, bytes));
            return;
        }
        if let Some(queue) = self.queues.get_mut(&to) {
            #[cfg(all(
                feature = "connectivity",
                feature = "push",
                feature = "query",
                feature = "queryable",
                feature = "udp-listen"
            ))]
            if self.rooms.get(&to).is_some_and(|room| queue.len() >= *room) {
                return;
            }
            let at = queue
                .len()
                .saturating_sub(usize::try_from(ahead).unwrap_or(usize::MAX));
            queue.insert(at, Datagram::sent(from, bytes));
        }
    }

    /// Deliver `bytes` as the fault set for its sender's fragments has it (`Sim::fault_fragment`):
    /// whether the fault took it, which is then not delivered otherwise.
    #[cfg(all(feature = "push", feature = "listen"))]
    fn faulted(&mut self, from: SocketAddr, to: SocketAddr, bytes: &[u8]) -> bool {
        use wz_session_core::wire_const::T_MID_FRAGMENT;
        let Some(faulted) = self
            .fragment_fault
            .as_mut()
            .filter(|faulted| faulted.from == from)
        else {
            return false;
        };
        if let Some(held) = faulted.held.take() {
            self.fragment_fault = None;
            self.arrive(from, to, bytes, 0);
            self.arrive(from, to, &held, 0);
            return true;
        }
        if bytes
            .first()
            .is_none_or(|head| head & 0x1f != T_MID_FRAGMENT)
        {
            return false;
        }
        if faulted.before > 0 {
            faulted.before -= 1;
            return false;
        }
        match faulted.fault {
            FragmentFault::AfterTheNext => {
                faulted.held = Some(bytes.to_vec());
                return true;
            }
            FragmentFault::Lost => {}
            FragmentFault::Twice => {
                self.arrive(from, to, bytes, 0);
                self.arrive(from, to, bytes, 0);
            }
        }
        self.fragment_fault = None;
        true
    }

    /// The connection first in line at the listener `listener`: its end's handle and its two
    /// addresses. `None` when none waits.
    fn accept(&mut self, listener: usize) -> Option<(usize, SocketAddr, SocketAddr)> {
        let id = self.listeners.get_mut(&listener)?.backlog.pop_front()?;
        let end = self.streams.get(&id)?;
        end.carried.take();
        self.moves += 1;
        Some((id, end.local, end.peer))
    }

    /// What each stream of the recorded host carried away from it, in the order the streams were
    /// made.
    #[cfg(all(feature = "listen", feature = "push"))]
    fn recorded_streams(&self) -> Vec<Vec<u8>> {
        let mut streams = BTreeMap::<usize, Vec<u8>>::new();
        for (id, _, bytes) in &self.recorded {
            streams.entry(*id).or_default().extend_from_slice(bytes);
        }
        streams.into_values().collect()
    }

    /// Write `bytes` from the stream end `id` to the other end: how many the stream took, as
    /// many as the other end's window holds (all of them where no window is set), no more than a
    /// cut of its peer allows (after which the peer's room is withheld), or none while the room of
    /// its peer is withheld. A write a tear took part of is answered whole all the same. A stream either end has ended takes nothing more, as a connection
    /// reset fails its writes.
    fn write(&mut self, id: usize, bytes: &[u8]) -> Result<usize, StreamReset> {
        let (ended, other) = self
            .streams
            .get(&id)
            .map(|end| (end.ended, end.other))
            .ok_or(StreamReset)?;
        // The stack takes the bytes, and the reset that answers them takes what this end had unread.
        #[cfg(feature = "push")]
        if self.reset_takes_unread && !self.streams.contains_key(&other) {
            self.reset_stream(id);
            return Ok(bytes.len());
        }
        #[cfg(all(feature = "listen", feature = "push"))]
        if ended && self.takes_past_an_end {
            let end = self.streams.get_mut(&id).filter(|end| !end.shut);
            if let Some(end) = end.filter(|_| !self.reset.contains(&id)) {
                end.held = end.held.wrapping_add(bytes.len() as u32);
                if self.recorded_from == Some(end.local.ip()) {
                    self.recorded
                        .push((id, self.clock.shown_us(), bytes.to_vec()));
                }
                self.reset_stream(id);
                return Ok(bytes.len());
            }
        }
        if ended
            || self
                .streams
                .get(&id)
                .is_some_and(|end| self.failed_writes.contains(&end.local))
        {
            return Err(StreamReset);
        }
        #[cfg(wz_owes_answers)]
        if let (Some(stack), Some(end)) = (&mut self.full_stack, self.streams.get(&id)) {
            if stack.at == end.peer {
                let took = stack.take(bytes, self.clock.shown_us());
                self.moves += u64::from(took > 0);
                return Ok(took);
            }
        }
        if !self.has_room(WaitOn::Socket(id)) {
            return Ok(0);
        }
        if self.silenced.contains(&id) || self.sends_lost.contains(&id) {
            self.moves += 1;
            return Ok(bytes.len());
        }
        let peer = self.streams.get(&id).map(|end| end.peer);
        if let Some(peer) = peer {
            self.one_write.remove(&peer);
        }
        let mut take = bytes.len().min(self.unread_room(other));
        if let Some((peer, cut)) =
            peer.and_then(|peer| self.cuts.remove(&peer).map(|cut| (peer, cut)))
        {
            take = take.min(cut);
            self.withheld.insert(peer);
            self.cut_writes.push((bytes.len(), take));
        }
        let torn = self
            .streams
            .get(&id)
            .and_then(|end| self.tears.remove(&end.local));
        let went = torn.map_or(take, |kept| kept.min(take));
        if torn.is_some() {
            self.torn_writes.push((take, went));
        }
        let bytes = &bytes[..went];
        if let Some(end) = self.streams.get_mut(&id) {
            let count = if self.acknowledgements_lost {
                &mut end.held
            } else {
                &mut end.acked
            };
            *count = count.wrapping_add(went as u32);
        }
        if let Some(end) = self.streams.get(&id) {
            if self.recorded_from == Some(end.local.ip()) {
                self.recorded
                    .push((id, self.clock.shown_us(), bytes.to_vec()));
            }
        }
        let other = self.streams.get_mut(&other).ok_or(StreamReset)?;
        other.inbox.extend(bytes);
        other.carried.give();
        #[cfg(all(
            any(
                feature = "transport-lowlatency",
                all(feature = "transport-compression", not(feature = "tx-lend-only")),
                feature = "transport-multilink"
            ),
            feature = "listen",
            feature = "connectivity"
        ))]
        if let Some(tap) = self.tapped.as_mut() {
            if tap.at == Some(other.local) {
                tap.towards.extend_from_slice(bytes);
            } else if tap.at == Some(other.peer) {
                tap.from.extend_from_slice(bytes);
            }
        }
        self.moves += 1;
        if went > 0 && self.end_after_write.remove(&id) {
            self.end_stream(id);
        }
        Ok(take)
    }

    /// The bytes waiting at the stream end `id`, as many as `buf` holds, written into its front:
    /// `Some(n)` for `n` of them, `Some(0)` once the stream has ended and none are left,
    /// `None` while none wait.
    fn read(&mut self, id: usize, buf: &mut [u8]) -> Option<usize> {
        if self.in_flight.contains(&id) {
            return None;
        }
        let end = self.streams.get_mut(&id)?;
        if end.readable() {
            end.carried.take();
        }
        if end.inbox.is_empty() {
            end.end_read |= end.sends_ended();
            return end.sends_ended().then_some(0);
        }
        let len = end.inbox.len().min(buf.len());
        for (into, byte) in buf.iter_mut().zip(end.inbox.drain(..len)) {
            *into = byte;
        }
        self.moves += 1;
        Some(len)
    }

    /// End the stream of the end `id` both ways: each end reads what was written to it, then
    /// the end, and takes no more writes.
    fn end_stream(&mut self, id: usize) {
        let Some(end) = self.streams.get_mut(&id) else {
            return;
        };
        let was_ended = std::mem::replace(&mut end.ended, true);
        let other = end.other;
        // A silenced end was told nothing of the end that went, and is told nothing of this one.
        let told = !self.silenced.contains(&other);
        if let Some(other) = self.streams.get_mut(&other).filter(|_| told) {
            other.ended = true;
            other.carried.give();
        }
        if !was_ended {
            self.moves += 1;
        }
    }

    /// End the stream at its end `id`'s own shutdown (`StreamSocket::shutdown`): ended as
    /// [`Self::end_stream`] ends it, the end marked shut.
    fn shut_stream(&mut self, id: usize) {
        #[cfg(all(feature = "listen", feature = "push"))]
        if self.outlives.contains(&id) {
            return;
        }
        if let Some(end) = self.streams.get_mut(&id) {
            end.shut = true;
        }
        #[cfg(feature = "push")]
        if self.reset_takes_unread {
            let other = self.streams.get(&id).map(|end| end.other);
            if let Some(other) = other.and_then(|other| self.streams.get_mut(&other)) {
                other.peer_shut = true;
                other.carried.give();
                self.moves += 1;
            }
            return;
        }
        #[cfg(all(feature = "listen", feature = "push", not(feature = "threads")))]
        if self.closes_as_tcp {
            let other = self.streams.get(&id).map(|end| end.other);
            if let Some(other) = other.and_then(|other| self.streams.get_mut(&other)) {
                other.ended = true;
                other.carried.give();
                self.moves += 1;
            }
            return;
        }
        self.end_stream(id);
    }

    /// Reset the stream end `id`: what waited there is gone, and a read of it fails.
    #[cfg(feature = "push")]
    fn reset_stream(&mut self, id: usize) {
        if let Some(end) = self.streams.get_mut(&id) {
            end.inbox.clear();
        }
        self.reset.insert(id);
        self.moves += 1;
    }

    /// Whether a write on the end `id` fails: its own side shut it, or its stream ended.
    fn takes_no_more(&self, id: usize) -> bool {
        self.streams
            .get(&id)
            .is_some_and(|end| end.shut || end.ended)
    }

    /// What a wait to write on the end `id`, for its input too where `input`, is told now
    /// (`StreamSocket::wait_to_write`): `Spent` for nothing yet.
    fn told_to_write(&self, id: usize, input: bool) -> WriteWake {
        let Some(end) = self.streams.get(&id) else {
            return WriteWake::Room;
        };
        if self.has_room(WaitOn::Socket(id)) || end.shut || self.reset.contains(&id) {
            WriteWake::Room
        } else if end.sends_ended() {
            WriteWake::PeerLeft
        } else if input && !end.inbox.is_empty() && !self.in_flight.contains(&id) {
            WriteWake::Input
        } else {
            WriteWake::Spent
        }
    }

    /// Whether `on` names a stream end a write on which fails: shut by its own side, ended or reset.
    /// A host's stack ends a wait for its room then, as its poll tells an error or a hang-up whatever
    /// it was asked for.
    fn fails_writes(&self, on: WaitOn) -> bool {
        matches!(on, WaitOn::Socket(id) if self.takes_no_more(id) || self.reset.contains(&id))
    }

    /// Let go of the stream end `id`: its stream is ended, and the address it held is free.
    fn release_stream(&mut self, id: usize) {
        #[cfg(all(feature = "listen", feature = "push"))]
        if self.outlives.contains(&id) {
            return;
        }
        #[cfg(feature = "push")]
        if self.reset_takes_unread {
            let unread = self
                .streams
                .get(&id)
                .filter(|end| !end.inbox.is_empty())
                .map(|end| end.other);
            if let Some(other) = unread {
                self.reset_stream(other);
            }
        }
        #[cfg(all(feature = "listen", feature = "push", not(feature = "threads")))]
        if self.closes_as_tcp {
            let unread = self
                .streams
                .get(&id)
                .filter(|end| !end.inbox.is_empty())
                .map(|end| end.other);
            if let Some(end) = unread.and_then(|other| self.streams.get_mut(&other)) {
                end.inbox.clear();
            }
            self.reset.extend(unread);
        }
        self.end_stream(id);
        self.streams.remove(&id);
        self.stream_claims.remove(&id);
        self.silenced.remove(&id);
        self.reset.remove(&id);
        self.sends_lost.remove(&id);
        self.opening.remove(&id);
    }

    /// Make the connections still being made (`Sim::answer_dials_late`): whether there was one.
    fn answer_opening(&mut self) -> bool {
        let answered = !self.opening.is_empty();
        self.opening.clear();
        self.moves += u64::from(answered);
        answered
    }

    /// Let go of the listener `listener`: its address is free, and the connections it had not
    /// taken are ended, as a host's stack resets them when their listener closes.
    fn release_listener(&mut self, listener: usize) {
        self.stream_claims.remove(&listener);
        self.broken_ports.remove(&listener);
        if let Some(listening) = self.listeners.remove(&listener) {
            for waiting in listening.backlog {
                self.release_stream(waiting);
            }
        }
    }

    /// Let go of the end `id` bound at `at`: what waits there is lost, and the address is free.
    fn release(&mut self, id: usize, at: SocketAddr) {
        self.queues.remove(&at);
        self.ends.remove(&id);
        #[cfg(feature = "group")]
        self.senders.remove(&id);
        for members in self.members.values_mut() {
            members.remove(&at);
        }
    }
}

/// The in-memory network, shared by every end bound on it.
#[derive(Clone, Default)]
struct Net(Arc<Mutex<NetState>>);

impl Net {
    fn state(&self) -> MutexGuard<'_, NetState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// An end bound where `claim` says, sending to `peer` (`None`: it learns its peer from the
    /// first `InitSyn` it takes), in a cell of the heap counted as `N` counts. `owner_waits`:
    /// its owner waits for its input rather than its own loop.
    fn bound_end<N: CountKind>(
        &self,
        claim: Claim,
        peer: Option<SocketAddr>,
        owner_waits: bool,
    ) -> Result<CellRc<SimEnd, N>, LinkOpenError> {
        let (id, local) = self
            .state()
            .claim(claim)
            .ok_or(LinkOpenError::AddressInUse)?;
        let end = SimEnd {
            net: self.clone(),
            local,
            id,
            binding: match peer {
                Some(peer) => PeerBinding::dialled(peer),
                None => PeerBinding::accepting(),
            },
            owner_waits,
            tx: TxRegion::heap(SESSION_TX_SLOTS, DEFAULT_LINK_MTU),
            rx: RefCell::new(Vec::new()),
            out: Cell::new(false),
            kept: Cell::new(false),
        };
        CellRc::<SimEnd, N>::try_on_heap(end).ok_or(LinkOpenError::Exhausted)
    }

    /// [`Self::bound_end`] held by one owner, its sink, and read as its own type through a
    /// reference: an end a test reads as a [`SimEnd`].
    fn bind<N: CountKind>(
        &self,
        claim: Claim,
        peer: Option<SocketAddr>,
        owner_waits: bool,
    ) -> Result<OpenedLink<wz_runtime_coop::ip_link::OwnedLink<SimEnd, N>, N>, LinkOpenError> {
        // Made just now, the cell has the one handle.
        wz_runtime_coop::ip_link::owned_link(self.bound_end::<N>(claim, peer, owner_waits)?)
            .map_err(|_| LinkOpenError::Exhausted)
    }

    /// [`Self::bound_end`] as a session's link of an open set: held by one owner, its sink, sent
    /// through behind the driver's table and read behind the link's, as the engine's form holds a
    /// link of a stack of several types.
    fn bind_open<N: CountKind>(
        &self,
        claim: Claim,
        peer: Option<SocketAddr>,
        owner_waits: bool,
    ) -> Result<wz_runtime_coop::ip_link::OwnedOpenLink<N>, LinkOpenError> {
        // Made just now, the cell has the one handle.
        wz_runtime_coop::ip_link::owned_behind_tables(self.bound_end::<N>(
            claim,
            peer,
            owner_waits,
        )?)
        .map_err(|_| LinkOpenError::Exhausted)
    }

    /// `bytes` from `from` to the end at `to`; a datagram for an end nobody bound is lost, as
    /// UDP loses it. One for a group reaches each of its members but those on its sender's host.
    fn deliver(&self, from: SocketAddr, to: SocketAddr, bytes: &[u8]) {
        uncounted(|| {
            let members = self.state().members.get(&to).cloned();
            let Some(members) = members else {
                return self.deliver_counted_by_none(from, to, bytes);
            };
            for member in members.iter().filter(|member| member.ip() != from.ip()) {
                self.deliver_counted_by_none(from, *member, bytes);
            }
        });
    }

    /// [`Self::deliver`], whose allocations are the world's.
    fn deliver_counted_by_none(&self, from: SocketAddr, to: SocketAddr, bytes: &[u8]) {
        let mut state = self.state();
        state.moves += 1;
        *state.addressed.entry(to).or_default() += 1;
        #[cfg(all(
            feature = "push",
            feature = "udp-listen",
            feature = "query",
            feature = "queryable",
            feature = "connectivity",
            feature = "liveliness",
            feature = "interest-answer",
            feature = "lost-declarations-asked"
        ))]
        {
            state.datagrams.0 += 1;
            state.datagrams.1 += bytes.len();
        }
        #[cfg(feature = "fragment-pacing")]
        {
            let now_us = state.clock.shown_us();
            if let Some(timed) = state.timed.as_mut() {
                timed.push((now_us, to, bytes.first().copied().unwrap_or(0)));
            }
        }
        #[cfg(any(
            all(feature = "link-dtls", feature = "push"),
            all(
                feature = "push",
                feature = "udp-listen",
                feature = "query",
                feature = "queryable",
                feature = "connectivity"
            )
        ))]
        if let Some(kept) = state.kept_datagrams.as_mut() {
            kept.push(KeptDatagram {
                from,
                to,
                bytes: bytes.to_vec(),
            });
        }
        let (lost, ahead) = match state.disorder.as_mut() {
            Some(draws) => (
                splitmix(draws).is_multiple_of(LOSS_IN),
                splitmix(draws) % (MOST_OVERTAKEN + 1),
            ),
            None => (false, 0),
        };
        if lost {
            return;
        }
        #[cfg(any(wz_two_ways, all(feature = "push", feature = "udp-listen")))]
        {
            let loses = state.loses;
            state.loses = loses.and_then(|before| before.checked_sub(1));
            if loses == Some(0) {
                return;
            }
        }
        #[cfg(feature = "query")]
        let rewritten = state.rewritten(bytes);
        #[cfg(feature = "query")]
        let bytes = rewritten.as_deref().unwrap_or(bytes);
        #[cfg(all(feature = "push", feature = "listen"))]
        if state.faulted(from, to, bytes) {
            return;
        }
        #[cfg(all(feature = "push", feature = "udp-listen", feature = "connectivity"))]
        let carried = match state.carrier.as_mut() {
            Some(carrier) => carrier(from, bytes),
            None => Carried::Once,
        };
        #[cfg(all(feature = "push", feature = "udp-listen", feature = "connectivity"))]
        match carried {
            Carried::Lost => return,
            Carried::Answered(answer) => return state.arrive(to, from, &answer, 0),
            Carried::Behind(answer) => state.arrive(to, from, &answer, 0),
            Carried::Once | Carried::Twice => {}
        }
        #[cfg(all(feature = "push", feature = "udp-listen", feature = "connectivity"))]
        let (from, to) = match state.relay.as_mut() {
            Some(relay) => relay.carry(from, to),
            None => (from, to),
        };
        state.arrive(from, to, bytes, ahead);
        #[cfg(all(feature = "push", feature = "udp-listen", feature = "connectivity"))]
        if carried == Carried::Twice {
            state.arrive(from, to, bytes, 0);
        }
        #[cfg(any(
            all(feature = "link-dtls", feature = "push"),
            all(
                feature = "push",
                feature = "udp-listen",
                feature = "query",
                feature = "queryable",
                feature = "connectivity"
            )
        ))]
        if state.doubles {
            state.arrive(from, to, bytes, 0);
        }
    }

    /// The datagram first in line at `at`, written into the front of `buf` (cut to it, as a
    /// datagram socket cuts one longer than the buffer it reads into): its length there and who
    /// sent it. `None` when none waits.
    fn take(&self, at: SocketAddr, buf: &mut [u8]) -> Option<Received> {
        let datagram = {
            let mut state = self.state();
            let datagram = state.queues.get_mut(&at)?.pop_front()?;
            datagram.carried.take();
            state.moves += 1;
            datagram
        };
        let got = Received::copied(datagram.bytes.len(), buf.len(), datagram.from);
        buf[..got.len].copy_from_slice(&datagram.bytes[..got.len]);
        Some(got)
    }

    /// How often the network has moved so far.
    fn moves(&self) -> u64 {
        self.state().moves
    }

    /// Spend `us` of the world's clock: what a wait for room that finds none takes, as a host's
    /// wait on a full stream takes its whole bound. A room given on the clock
    /// (`Sim::room_again_at`, `Sim::room_for_one_write_at`) whose time the clock reaches is given.
    fn spend_us(&self, us: u64) {
        uncounted(|| {
            let mut state = self.state();
            state.clock.advance_us(us);
            let now = state.clock.shown_us();
            let mut given = Vec::new();
            state.rooms_at.retain(|&(at, peer, lasts)| {
                let due = at <= now;
                if due {
                    given.push((peer, lasts));
                }
                !due
            });
            for (peer, lasts) in given {
                if lasts {
                    state.withheld.remove(&peer);
                } else {
                    state.one_write.insert(peer);
                }
            }
        });
    }

    /// A wait on `on`, an end whose peer acts behind its full stack
    /// ([`NetState::peer_acts_behind_a_stack`]), with a bound of `us`: the world turns as the clock
    /// passes, until the stack has room, a write on the end fails or the bound is spent. Whether one
    /// of the first two ended it.
    #[cfg(wz_owes_answers)]
    fn wait_beside_its_peer(&self, on: WaitOn, us: u64) -> bool {
        const TURN_US: u64 = 20_000;
        let ends = || {
            let state = self.state();
            state.has_room(on) || state.fails_writes(on)
        };
        let mut left_us = us;
        while left_us != 0 && !ends() {
            let turn_us = left_us.min(TURN_US);
            self.spend_us(turn_us);
            left_us -= turn_us;
            turn_beside();
        }
        ends()
    }

    /// A wait on `on` with a bound of `us` that found no room: it spends the clock to the first
    /// room given on the clock to the peer of a stream end it waits on, or to a datagram end's host,
    /// where one falls within its bound, and its whole bound where none does, as a host's wait ends on the room it waits for
    /// or at its bound. Whether such a room ended it. Where the peer of one of them acts behind its
    /// full stack, it does so beside the wait (`Self::wait_beside_its_peer`).
    fn spend_waiting(&self, on: &[WaitOn], us: u64) -> bool {
        #[cfg(wz_owes_answers)]
        {
            let mut of = on.iter().copied();
            let beside = of.find(|on| self.state().peer_acts_behind_a_stack(*on));
            if let Some(on) = beside {
                return self.wait_beside_its_peer(on, us);
            }
        }
        let first = uncounted(|| {
            let state = self.state();
            let until = state.clock.shown_us().saturating_add(us);
            let peers: Vec<SocketAddr> = on
                .iter()
                .filter_map(|on| match on {
                    WaitOn::Socket(id) => state.streams.get(id).map(|end| end.peer),
                    _ => None,
                })
                .collect();
            #[cfg(feature = "push")]
            let full = on.iter().filter_map(|&on| state.end_full_for_us(on)).min();
            #[cfg(not(feature = "push"))]
            let full = None;
            #[cfg(feature = "group")]
            let full = on
                .iter()
                .filter_map(|on| match on {
                    WaitOn::Socket(id) => Some(state.group_full_for_us(*id)),
                    _ => None,
                })
                .filter(|&left_us| left_us != u64::MAX)
                .chain(full)
                .min();
            state
                .rooms_at
                .iter()
                .filter(|(at, peer, _)| *at <= until && peers.contains(peer))
                .map(|&(at, ..)| at.saturating_sub(state.clock.shown_us()))
                .chain(full.filter(|&left_us| left_us <= us))
                .min()
        });
        self.spend_us(first.unwrap_or(us));
        first.is_some()
    }

    /// The addresses of the host `name` names, written to `found`, and how many: one written as an
    /// address is read and looked up nowhere, as a host's resolver does. The world's work: what it
    /// allocates is not the session's.
    fn resolve(
        &self,
        name: &wz_runtime_coop::locator_text::NamedHost<'_>,
        found: &mut [SocketAddr],
    ) -> usize {
        uncounted(|| {
            let written = name.host().parse().ok();
            let mut state = self.state();
            let said: &[IpAddr] = match state.named.get_mut(name.host()) {
                Some((0, hosts)) => hosts,
                Some((unanswered, _)) => {
                    *unanswered -= 1;
                    &[]
                }
                None => written.as_slice(),
            };
            found
                .iter_mut()
                .zip(said)
                .map(|(place, host)| *place = SocketAddr::new(*host, name.port()))
                .count()
        })
    }

    /// The datagrams sent to `at` since the network was made, whether or not an end was bound there
    /// to take them.
    fn addressed_to(&self, at: SocketAddr) -> usize {
        self.state().addressed.get(&at).copied().unwrap_or(0)
    }

    /// What waits on `host` for its readers: the datagrams at the ends bound there, its stream
    /// ends with bytes or an end not yet read, and the connections its listeners have not taken.
    fn waiting_on(&self, host: IpAddr) -> usize {
        let state = self.state();
        let datagrams: usize = state
            .queues
            .iter()
            .filter(|(at, _)| at.ip() == host)
            .map(|(_, queue)| queue.len())
            .sum();
        let streams = state
            .streams
            .iter()
            .filter(|(id, end)| {
                end.local.ip() == host && end.unread() && !state.in_flight.contains(id)
            })
            .count();
        let connections: usize = state
            .listeners
            .values()
            .filter(|listening| listening.at.ip() == host)
            .map(|listening| listening.backlog.len())
            .sum();
        datagrams + streams + connections
    }
}

/// One end of a link on the simulated network: its session's outbound sink and its drive loop's
/// inbound pump in one object. It names no wait for its room and has room at once, as the UDP
/// link it stands in for (`StreamFlow` over a datagram socket) does: a socket takes a datagram
/// whole, so what fills is a
/// stream's (`SimStream`).
pub(super) struct SimEnd {
    net: Net,
    local: SocketAddr,
    id: usize,
    binding: PeerBinding<SocketAddr>,
    owner_waits: bool,
    tx: TxRegion,
    /// The datagram the session was last handed, which lies here until the next receive.
    rx: RefCell<Vec<u8>>,
    /// Whether the session holds that datagram.
    out: Cell<bool>,
    /// Whether that datagram is kept, for the next receive to hand again.
    kept: Cell<bool>,
}

impl SimEnd {
    /// The next datagram from the end's peer: one from anyone else is let go of, as a host's
    /// datagram link lets it go.
    fn next_admitted(&self) -> Option<Vec<u8>> {
        loop {
            let datagram = {
                let mut state = self.net.state();
                let datagram = state.queues.get_mut(&self.local)?.pop_front()?;
                datagram.carried.take();
                state.moves += 1;
                datagram
            };
            if self
                .binding
                .admit(datagram.from, &datagram.bytes)
                .is_taken()
            {
                return Some(datagram.bytes);
            }
        }
    }
}

impl Drop for SimEnd {
    fn drop(&mut self) {
        self.net.state().release(self.id, self.local);
    }
}

impl BoxedLinkDriver for SimEnd {
    fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        let Some(peer) = self.binding.peer() else {
            // An acceptor that has taken no `InitSyn` has nobody to answer.
            return LinkSendOutcome::Dropped(LinkDropCause::WriterGone);
        };
        if self.net.state().writes_lost.contains(&peer) {
            return LinkSendOutcome::Dropped(LinkDropCause::WriterGone);
        }
        self.net.deliver(self.local, peer, bytes);
        LinkSendOutcome::Sent
    }

    // Room at once, as the link it stands in for answers, but where the test withheld it
    // (`Sim::withhold_datagram_room`): then a wait spends its whole bound and finds none.
    fn wait_for_room(&self, _priority: Priority, wait: RoomWait) -> RoomAnswer {
        let withheld = self
            .binding
            .peer()
            .is_some_and(|peer| self.net.state().withheld_datagrams.contains(&peer));
        if !withheld {
            return RoomAnswer::at_once(LinkRoom::Free);
        }
        let (RoomWait::Drop { wait_us } | RoomWait::Block { wait_us }) = wait;
        self.net.spend_us(wait_us);
        RoomAnswer {
            room: LinkRoom::Congested,
            waited_us: wait_us,
        }
    }

    fn tx_lend(&self, want: usize, _priority: Priority) -> Option<TxLent> {
        // A datagram carries no framing of the link's own, so the frame starts at the record's
        // front.
        self.tx.lend(want, 0)
    }

    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        _priority: Priority,
    ) -> LinkSendOutcome {
        self.tx
            .send_now(slot, start, len, |frame| {
                self.send_blocking(frame, reliability)
            })
            .unwrap_or(LinkSendOutcome::Dropped(LinkDropCause::Oversize))
    }

    fn tx_slot_abort(&self, slot: TxSlot) {
        self.tx.abort(slot);
    }

    fn open_blocking(&self) {}

    fn close(&self, _: wz_session_core::link::CloseWait) {}

    fn link_ends(&self) -> Option<LinkEnds<'_>> {
        let peer = self.binding.peer()?;
        Some(LinkEnds::ip(LinkProto::Udp.kind(), self.local, peer))
    }

    // The end reports itself as the UDP link it stands in for reports itself (`StreamFlow`), so a
    // face's row reads its kind from the link the world gives as it reads it on a host.
    fn link_subject(&self) -> Option<&LinkSubject> {
        Some(LinkProto::Udp.subject())
    }
}

impl SessionDatagramLink for SimEnd {
    fn service(&self) {}

    fn next_unit(&self) -> Option<HeldUnit> {
        // A receive while the session holds a unit reads nothing.
        if self.out.get() {
            return None;
        }
        if !self.kept.replace(false) {
            *self.rx.borrow_mut() = self.next_admitted()?;
            uncounted(|| run_beside_the_last_receive(&self.net, self.local));
        }
        self.out.set(true);
        WORLD.with(|world| {
            world.lending.set(true);
            world.lends.set(world.lends.get() + 1);
        });
        // SAFETY: the end's buffer is written by a receive alone, and none runs until the unit is
        // over.
        Some(unsafe { HeldUnit::at(&self.rx.borrow(), 0) })
    }

    fn unit_over(&self, _unit: HeldUnit, after: AfterUnit) -> bool {
        assert!(self.out.replace(false), "a unit is over once");
        WORLD.with(|world| world.lending.set(false));
        self.kept.set(after == AfterUnit::Keep);
        self.kept.get()
    }

    // A datagram is a receive of its own: what a session answers is counted alone.
    fn unit_after(&self, unit: HeldUnit, _by: WalkedBy) -> Result<HeldUnit, bool> {
        WORLD.with(|world| world.read_ons.set(world.read_ons.get() + 1));
        Err(self.unit_over(unit, AfterUnit::Passed))
    }

    // A kept datagram is input the end took from the network already: no wait finds it, and the
    // next receive lends it again.
    fn holds_input(&self) -> bool {
        self.kept.get()
    }

    #[cfg(wz_runtime_link_steps)]
    fn keeps_timer(&self) -> bool {
        WORLD.with(|world| world.timed.get())
    }

    wz_runtime_coop::with_heap_link_seams! {
        fn input_wait(&self) -> Option<WaitOn> {
            self.owner_waits.then_some(WaitOn::Socket(self.id))
        }
    }
}

/// The links of the session under test, on the simulated network, whose sessions draw from a
/// source of `E`: the seed's, or one a test makes of its own.
pub(super) struct SimLinks<E = SeededEntropy> {
    net: Net,
    host: IpAddr,
    drawing: core::marker::PhantomData<fn() -> E>,
}

// Not derived: a derive would ask `E: Clone` of a source no link holds.
impl<E> Clone for SimLinks<E> {
    fn clone(&self) -> Self {
        Self {
            net: self.net.clone(),
            host: self.host,
            drawing: core::marker::PhantomData,
        }
    }
}

impl<E: wz_session_core::entropy::EntropyHolding + Send + 'static> crate::LinksEntropy
    for SimLinks<E>
{
    type Source = E;
}

impl<E> SessionLinks<crate::LinkCount> for SimLinks<E> {
    type Body = SimBody;

    type Pump = SimPump;

    type Dial = Dialled<Self::Body, crate::LinkCount>;

    type Group = wz_runtime_coop::group_transport::NoGroup;

    type Listener = wz_runtime_coop::session_drive::NoListener<Self::Body, crate::LinkCount>;

    wz_runtime_coop::with_heap_link_seams! {
        type Waits = SimWaits;

    fn groups_apart(&self) -> wz_runtime_coop::group_transport::GroupsApart {
        wz_runtime_coop::group_transport::GroupsApart::ByNothing
    }

        fn waits(&self) -> SimWaits {
            SimWaits {
                net: self.net.clone(),
            }
        }
    }

    fn open_acceptor_in(
        &self,
        port: u16,
        place: &mut dyn BodyPlace<SimBody>,
    ) -> Result<(), LinkOpenError> {
        let opened = self
            .net
            .bind_open(Claim::At(SocketAddr::new(self.host, port)), None, true)?;
        HeapBody::write_opened(place, opened)
    }

    fn open_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<SimBody>,
    ) -> Result<(), LinkOpenError> {
        // The network carries datagrams, as the UDP link it stands in for does.
        let Some(ip) = to.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        if ip.proto != LinkProto::Udp {
            return Err(LinkOpenError::Unsupported);
        }
        let opened = self
            .net
            .bind_open(Claim::Ephemeral(self.host), Some(ip.at), true)?;
        HeapBody::write_opened(place, opened)
    }
}

/// The waits of the session's links: a wait turns the world when the seed's schedule says, at
/// least one wait in [`MOST_DEFERRED_WAITS`] + 1, and finds ready the links whose ends hold a
/// datagram, at once and whatever its bound.
#[derive(Clone)]
pub(super) struct SimWaits {
    net: Net,
}

// The waits a stack of the world's sockets makes for itself (`DatagramSocket::Waits`): those of
// the simulation on the thread that asks, as a host stack's waits are the host's.
impl Default for SimWaits {
    fn default() -> Self {
        Self {
            net: WORLD.with(World::net),
        }
    }
}

/// A read's sleep of `us` with nothing to wait on, on this thread's world: a wait on no entry,
/// which turns the world as any wait does, and spends its bound of the world's clock where a wait at
/// rest does (`Sim::spend_idle_waits`). `false`, nothing done, on a thread of no world, whose sleep
/// is its host's: a session of a world never sleeps the host's time, which moves no clock of the
/// world's and is what the test alone would take.
pub(crate) fn sleeps_in_the_world(us: u64) -> bool {
    if !WORLD.with(|world| world.live.get()) {
        return false;
    }
    // Where the waits for room end at once the session's sleep is what passes the time, as a
    // host's sleep passes its own.
    let net = WORLD.with(World::net);
    if net.state().room_waits_at_once {
        net.spend_us(us);
    } else {
        SimWaits::default().wait(&[], us);
    }
    true
}

/// What the host of this thread's world tells of its time (`Sim::host_tells`); `None` on a thread of
/// no world, whose host is the test's own.
pub(crate) fn host_of_the_world() -> Option<Option<u64>> {
    WORLD.with(|world| world.live.get().then(|| world.host_us.get()))
}

/// A send's sleep of `us` on what no wait of the stack names (`LinkRooms::sleep`), on this
/// thread's world: a wait on no entry, which turns the world as any wait does, and spends its bound
/// of the clock, as no other thread of the world is there to ring it. `false`, nothing done, on a
/// thread of no world, whose sleep is the lock's own.
#[cfg(wz_behind_waiters)]
pub(crate) fn passes_in_the_world(us: u64) -> bool {
    let slept = sleeps_in_the_world(us);
    if slept && !WORLD.with(|world| world.spends_idle.get()) {
        let net = WORLD.with(World::net);
        if !net.state().room_waits_at_once {
            net.spend_us(us);
        }
    }
    slept
}

/// A wait of `us` for what `ready` asks of the program's transport, on this thread's world: what was
/// set beside a wait for room runs in it (`Sim::beside_withheld_room`), and it spends the rest of its
/// bound of the clock where that brought nothing. Whether what it waits for came; `None`, nothing done,
/// on a thread of no world, whose wait is the transport's own.
#[cfg(all(feature = "app-transport", feature = "group"))]
pub(crate) fn waits_for_the_program(us: u64, ready: &dyn Fn() -> bool) -> Option<bool> {
    if !WORLD.with(|world| world.live.get()) {
        return None;
    }
    if us == 0 || ready() {
        return Some(ready());
    }
    WORLD.with(|world| world.asked(us, 1));
    let net = WORLD.with(World::net);
    let shown_us = || net.state().clock.shown_us();
    let from_us = shown_us();
    run_beside_withheld_room();
    give_way_in_a_wait();
    if !ready() {
        sleeps_in_the_world(0);
        net.spend_us(us.saturating_sub(shown_us().saturating_sub(from_us)));
    }
    Some(ready())
}

/// Step `engine` once, waiting at most `most_ms`, or read it as its own reader does where the test asked
/// for that (`Sim::reads_for_itself`).
fn step<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    most_ms: u32,
) -> Result<(), StepRefused> {
    if WORLD.with(|world| world.own_reads.get()) {
        engine.read_as_its_own(most_ms)
    } else {
        SessionDrive::step_once(engine, most_ms)
    }
}

/// Step `engine` once, bounded at nothing, inside a wait of another session's
/// (`Sim::beside_withheld_room`), as a thread of its own would: with none of the marks of the locks the
/// waiting call holds (`step_turned`), of which none is `engine`'s. A session in a step already is left
/// to it.
#[cfg(all(wz_reads_on, feature = "listen", feature = "push", feature = "query"))]
pub(super) fn step_beside(engine: &IpEngine) {
    let step = || {
        let _ = step(engine, 0);
    };
    #[cfg(debug_assertions)]
    wz_runtime_coop::sync::RankHeld::on_another_thread(step);
    #[cfg(not(debug_assertions))]
    step();
}

/// Turn this thread's world once, as `Sim::turn` does, where no borrow of the simulation reaches:
/// inside what a test set beside a wait (`Sim::beside_withheld_room`), which outlives the test's.
pub(super) fn turn_beside() {
    turn_world();
    WORLD.with(World::moved);
}

/// Whether this thread's world is being turned: a wait made now is one of the world's own, inside
/// which it is not turned again.
#[cfg(all(
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable"
))]
pub(super) fn is_turning() -> bool {
    WORLD.with(|world| world.turning.get())
}

/// Turn the world until it answered what the session under test just wrote, inside that write
/// (`Sim::beside_stream_writes`): the answer lies at the session's end before the write returns, as
/// on a host whose one processor runs the peer first. Nothing beside a write of the world's own turn.
#[cfg(all(feature = "push", feature = "listen"))]
pub(super) fn answer_inside_the_write() {
    if WORLD.with(|world| world.turning.get()) {
        return;
    }
    while turn_world() {}
    WORLD.with(World::moved);
}

/// The datagrams sent to `at` on this thread's world, as `Sim::addressed_to` counts them, where no
/// borrow of the simulation reaches: inside a callback of the session.
#[cfg(any(
    all(
        feature = "queryable",
        feature = "query-replies-with-final",
        any(feature = "threads", feature = "listen", feature = "group")
    ),
    all(
        feature = "push",
        any(feature = "paced-window", feature = "lease-beside-read"),
        feature = "model"
    )
))]
pub(super) fn addressed_beside(at: SocketAddr) -> usize {
    WORLD.with(World::net).addressed_to(at)
}

/// The causes the session tells of the departures of its faces, as a watcher of its rows reads
/// them.
#[cfg(all(
    feature = "push",
    feature = "connectivity",
    any(all(wz_told_at_once, not(wz_in_place)), feature = "listen")
))]
pub(super) fn departure_causes(
    engine: &IpEngine,
) -> Arc<Mutex<Vec<wz_session_core::link::LinkCause>>> {
    use wz_session_core::face::{FaceEventKind, FaceRowSink, NumberedRow};
    let causes: Arc<Mutex<Vec<wz_session_core::link::LinkCause>>> = Arc::default();
    let into = causes.clone();
    let sink = FaceRowSink::of_arc(Arc::new(move |kind: FaceEventKind, row: &NumberedRow| {
        if kind == FaceEventKind::Down {
            into.lock().unwrap().push(row.row.cause);
        }
    }));
    assert!(
        wz_capi_port::SessionApi::watch_face_rows(engine, sink).is_ok(),
        "an open session watches its faces' rows"
    );
    causes
}

/// What the streams of the tapped address of this thread's world carried so far, as `Sim::tapped`
/// answers it, where no borrow of the simulation reaches: inside what a test set at a point of the
/// close.
#[cfg(all(
    feature = "push",
    feature = "connectivity",
    wz_joins_apart,
    wz_face_places,
    debug_assertions
))]
pub(super) fn tapped_beside() -> StreamTap {
    WORLD
        .with(World::net)
        .state()
        .tapped
        .clone()
        .unwrap_or_default()
}

/// Give the streams to `peer`, whose room is withheld (`Sim::withhold_room`), room for one write
/// on this thread's world, where no borrow of the simulation reaches: inside what a test set beside
/// a wait (`Sim::beside_withheld_room`). The write takes all its bytes and the room is withheld
/// again after it, as a peer that reads one message and stops: the room one waiting sender's
/// message is owed, which a test asks who takes.
pub(super) fn room_for_one_write(peer: SocketAddr) {
    WORLD.with(World::net).state().one_write.insert(peer);
}

/// Withhold the room of the streams to `peer` on this thread's world, as [`Sim::withhold_room`]
/// does, where no borrow of the simulation reaches: inside what a test set beside a look of the
/// session's (`Takes::after_bring_up`), as a link that is full as soon as it is up.
#[cfg(all(feature = "push", wz_tokens_first))]
pub(super) fn room_gone(peer: SocketAddr) {
    WORLD.with(World::net).state().withheld.insert(peer);
}

/// Give back the room [`Sim::withhold_room`] withheld from the streams to `peer` on this thread's
/// world, where no borrow of the simulation reaches: inside what a test set beside a wait
/// (`Sim::beside_withheld_room`), as a peer that starts reading again while a sender waits.
#[cfg(feature = "push")]
pub(super) fn room_again(peer: SocketAddr) {
    WORLD.with(World::net).state().withheld.remove(&peer);
}

/// How many of what the waits for room of this thread's world named were closed inside the wait that
/// named them.
#[cfg(any(
    all(
        wz_reads_on,
        wz_group_beside,
        wz_keeps_between,
        wz_leaders,
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "query-replies-with-final",
        feature = "multicast-beside-unicast"
    ),
    all(
        feature = "group",
        wz_behind_waiters,
        any(feature = "liveliness", not(wz_lock_held_in_room_wait))
    )
))]
pub(super) fn names_closed() -> usize {
    WORLD.with(World::net).state().names_closed
}

/// How many bytes `peer` sent that nothing read yet, at the ends of its streams and at the datagram
/// ends, on this thread's world, where no borrow of the simulation reaches: inside what a test set
/// beside a wait (`Sim::beside_withheld_room`), whether the sender that waits there reads its links.
#[cfg(all(wz_reads_on, feature = "listen", feature = "push"))]
pub(super) fn unread_from(peer: SocketAddr) -> usize {
    let net = WORLD.with(World::net);
    let net = net.state();
    let ends = net.streams.values().filter(|end| end.peer == peer);
    let streams: usize = ends.map(|end| end.inbox.len()).sum();
    let datagrams = net.queues.values().flatten();
    let datagrams = datagrams.filter(|datagram| datagram.from == peer);
    streams
        + datagrams
            .map(|datagram| datagram.bytes.len())
            .sum::<usize>()
}

/// How many datagrams wait at the ends of `host` for a read, on this thread's world, where no borrow of
/// the simulation reaches: inside what a test set beside a wait (`Sim::beside_withheld_room`).
#[cfg(all(
    wz_reads_on,
    wz_group_beside,
    wz_keeps_between,
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "query-replies-with-final",
    feature = "multicast-beside-unicast"
))]
pub(super) fn datagrams_waiting_at(host: IpAddr) -> usize {
    let net = WORLD.with(World::net);
    let net = net.state();
    let ends = net.queues.iter().filter(|(at, _)| at.ip() == host);
    ends.map(|(_, queue)| queue.len()).sum()
}

/// How many datagram sockets `host` holds open on this thread's world, where no borrow of the
/// simulation reaches: inside what a test set beside a wait (`Sim::beside_withheld_room`).
#[cfg(all(
    wz_reads_on,
    wz_group_beside,
    wz_keeps_between,
    wz_leaders,
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "query-replies-with-final",
    feature = "multicast-beside-unicast"
))]
pub(super) fn datagram_sockets_at(host: IpAddr) -> usize {
    let net = WORLD.with(World::net);
    let net = net.state();
    net.queues.keys().filter(|at| at.ip() == host).count()
}

/// What each stream of the host [`Sim::record_writes_from`] names carried away from it, as
/// [`Sim::recorded_writes`] reads it, where no borrow of the simulation reaches: inside what a
/// test set beside a wait (`Sim::beside_withheld_room`) or a write
/// (`Sim::beside_stream_writes`).
#[cfg(any(
    all(
        wz_send_lock,
        wz_in_place,
        feature = "listen",
        feature = "push",
        feature = "queryable",
        not(wz_runtime_link_owes)
    ),
    all(
        any(
            feature = "gossip",
            all(
                wz_place_waits,
                wz_tokens_first,
                debug_assertions,
                feature = "interest-answer",
                feature = "listen",
                feature = "query",
                feature = "queryable"
            )
        ),
        feature = "push",
        feature = "threads",
        feature = "model",
        not(wz_told_at_once)
    ),
    all(feature = "router", feature = "liveliness", feature = "model")
))]
pub(super) fn recorded_beside() -> Vec<Vec<u8>> {
    WORLD.with(World::net).state().recorded_streams()
}

/// Lift the bound [`Sim::bound_streams`] put on this thread's world's streams, where no borrow of
/// the simulation reaches: inside what a test set beside a wait (`Sim::beside_withheld_room`), as
/// peers that read all they are sent from there on.
#[cfg(all(
    wz_send_lock,
    wz_in_place,
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    not(wz_runtime_link_owes)
))]
pub(super) fn unbound_streams() {
    WORLD.with(World::net).state().window = None;
}

/// End the stream whose end is bound at `at` both ways on this thread's world, as
/// [`Sim::end_stream_at`] ends it, where no borrow of the simulation reaches: inside what a test set
/// beside a wait (`Sim::beside_withheld_room`), as a network that drops one connection while a
/// sender waits for room on another, or on that one.
#[cfg(all(
    feature = "threads",
    any(
        all(feature = "push", feature = "model"),
        all(
            feature = "publish-targets",
            feature = "listen",
            feature = "query",
            feature = "queryable"
        )
    )
))]
pub(super) fn end_stream_beside(at: SocketAddr) {
    let net = WORLD.with(World::net);
    let mut net = net.state();
    let bound = net
        .streams
        .iter()
        .find(|(_, end)| end.local == at)
        .map(|(&id, _)| id);
    if let Some(id) = bound {
        net.end_stream(id);
    }
}

/// How the peer of a stream leaves it ([`leave_stream_beside`]).
#[cfg(all(
    feature = "push",
    any(
        not(wz_in_place),
        not(feature = "threads"),
        all(feature = "listen", feature = "query")
    )
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Leaves {
    /// It sends its Close and reads nothing more, both halves of the stream left open.
    Close,
    /// It sends its Close and ends the stream.
    CloseThenEnd,
    /// It ends the stream, no Close sent.
    End,
    /// It resets the stream: what waited at the other end is gone, and a read of it fails.
    Reset,
    /// It resets the stream, and what reached the other end before is read there still, as a
    /// host's stack keeps what it had queued: the read past it fails, and so does each write.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "connectivity"
    ))]
    ResetBehind,
}

/// Have the peer whose stream end is bound at `at` leave its stream as `leaves` says, where no
/// borrow of the simulation reaches: inside what a test set beside a wait
/// (`Sim::beside_withheld_room`).
#[cfg(all(
    feature = "push",
    any(
        not(wz_in_place),
        not(feature = "threads"),
        all(feature = "listen", feature = "query")
    )
))]
pub(super) fn leave_stream_beside(at: SocketAddr, leaves: Leaves) {
    use wz_session_core::close_reason::CloseReason;
    let net = WORLD.with(World::net);
    let mut net = net.state();
    let (id, other) = net
        .streams
        .iter()
        .find(|(_, end)| end.local == at)
        .map(|(&id, end)| (id, end.other))
        .expect("a stream end is bound at the peer's address");
    match leaves {
        Leaves::Close | Leaves::CloseThenEnd => {
            // A stream's unit is led by its length, two bytes little-endian.
            let close = [
                2,
                0,
                wz_codecs::wire_const::T_MID_CLOSE,
                CloseReason::Expired as u8,
            ];
            assert_eq!(uncounted(|| net.write(id, &close)).ok(), Some(close.len()));
            if leaves == Leaves::CloseThenEnd {
                net.end_stream(id);
            }
        }
        Leaves::End => net.end_stream(id),
        Leaves::Reset => {
            net.reset.insert(other);
            if let Some(end) = net.streams.get_mut(&other) {
                end.inbox.clear();
            }
            net.end_stream(id);
        }
        #[cfg(all(
            feature = "push",
            feature = "listen",
            feature = "query",
            feature = "queryable",
            feature = "connectivity"
        ))]
        Leaves::ResetBehind => {
            net.reset.insert(other);
            net.end_stream(id);
        }
    }
}

/// The streams the session's host holds open on this thread's world, each by the value a wait names
/// it by, where no borrow of the simulation reaches: inside what a test set beside a wait
/// (`Sim::beside_withheld_room`).
#[cfg(all(wz_behind_waiters, wz_runtime_link_owes))]
pub(super) fn session_streams() -> Vec<usize> {
    let net = WORLD.with(World::net);
    let net = net.state();
    let ends = net.streams.iter();
    ends.filter(|(_, end)| end.local.ip() == SESSION_HOST)
        .map(|(&id, _)| id)
        .collect()
}

/// [`Sim::beside_withheld_room`] where no borrow of the simulation reaches: inside what was set
/// beside an earlier wait, which is taken before it runs, so that what a test sets beside one wait
/// of a long send can set itself beside the next and act at a point of the session's clock it
/// chooses within that send.
pub(super) fn beside_the_next_withheld_room(beside: impl FnOnce() + 'static) {
    WORLD.with(|world| *world.beside.borrow_mut() = Some(Box::new(beside)));
}

/// Run what the test set beside the world's stream writes (`Sim::beside_stream_writes`), on the
/// writer's thread, with nothing of the world borrowed while it runs.
fn run_beside_stream_write() {
    let Some(mut beside) = WORLD.with(|world| world.beside_writes.borrow_mut().take()) else {
        return;
    };
    beside();
    WORLD.with(|world| {
        let mut slot = world.beside_writes.borrow_mut();
        if slot.is_none() {
            *slot = Some(beside);
        }
    });
}

/// Run what the test set beside the wakes of the owners' sets (`Sim::beside_set_wakes`), on the waking
/// thread, with nothing of the world borrowed while it runs. A wake made meanwhile runs nothing.
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "std"
))]
fn run_beside_set_wake() {
    let Some(mut beside) = WORLD.with(|world| world.beside_set_wakes.borrow_mut().take()) else {
        return;
    };
    beside();
    WORLD.with(|world| *world.beside_set_wakes.borrow_mut() = Some(beside));
}

/// Run what the test set beside the waits of a stream for its peer's input
/// (`Sim::beside_stream_waits`), on the waiter's thread, with nothing of the world borrowed while it
/// runs.
#[cfg(feature = "push")]
fn run_beside_stream_wait() {
    let Some(mut beside) = WORLD.with(|world| world.beside_waits.borrow_mut().take()) else {
        return;
    };
    beside();
    WORLD.with(|world| *world.beside_waits.borrow_mut() = Some(beside));
}

/// Have the peer whose stream end is bound at `at` send a KeepAlive, where no borrow of the
/// simulation reaches: inside what a test set beside a wait (`Sim::beside_stream_waits`). Nothing
/// where that end is gone.
#[cfg(feature = "push")]
pub(super) fn speak_beside(at: SocketAddr) {
    let _ = write_beside(at, &SPOKEN_KEEP_ALIVE);
}

/// A KeepAlive as a stream carries it, its length ahead of it in two bytes little-endian.
#[cfg(feature = "push")]
pub(super) const SPOKEN_KEEP_ALIVE: [u8; 3] = [1, 0, wz_codecs::wire_const::T_MID_KEEP_ALIVE];

/// Have the peer whose stream end is bound at `at` write `bytes` as [`speak_beside`] has it write a
/// KeepAlive: how many of them the stream took, none where the other end holds as many unread as it
/// may (`Sim::bound_streams`) or that end is gone.
#[cfg(feature = "push")]
pub(super) fn write_beside(at: SocketAddr, bytes: &[u8]) -> usize {
    let net = WORLD.with(World::net);
    let mut net = net.state();
    let id = net
        .streams
        .iter()
        .find(|(_, end)| end.local == at)
        .map(|(&id, _)| id);
    id.and_then(|id| uncounted(|| net.write(id, bytes)).ok())
        .unwrap_or(0)
}

/// Run what was set beside the receive of the last datagram waiting (`Sim::beside_the_last_receive`),
/// once, where the end at `at` has just taken the last of its own.
fn run_beside_the_last_receive(net: &Net, at: SocketAddr) {
    let last = net.state().queues.get(&at).is_none_or(VecDeque::is_empty);
    let beside = WORLD.with(|world| {
        if last {
            world.beside_receive.borrow_mut().take()
        } else {
            None
        }
    });
    if let Some(beside) = beside {
        beside();
    }
}

/// Run what was set beside the session's next look at its links' input (`Sim::beside_the_next_look`),
/// once, on the thread that looks, before it finds what is there.
fn run_beside_the_next_look(net: &Net) {
    let beside = net.state().beside_look.take();
    if let Some(beside) = beside {
        beside();
    }
}

/// Run what was set beside the drop of the session's stream (`Sim::beside_the_link_drop`), once,
/// on the thread that lets it go, before the world lets go of it.
fn run_beside_the_link_drop() {
    let beside = WORLD.with(|world| world.beside_drop.borrow_mut().take());
    if let Some(beside) = beside {
        beside();
    }
}

/// Run what was set beside the pause of a put's admission retry (`Sim::beside_a_retry_pause`),
/// once, on the publishing thread between two of the put's passes. Nothing on a thread no
/// simulation runs on.
#[cfg(all(feature = "admission-retry", feature = "listen"))]
pub(crate) fn beside_a_retry_pause() {
    let beside = WORLD.with(|world| world.beside_retry_pause.borrow_mut().take());
    if let Some(beside) = beside {
        beside();
    }
}

/// Hold in flight what each end of every stream made so far is sent, as [`Sim::break_every_stream`]
/// does, where no borrow of the simulation reaches: inside what a test set beside a wait.
// Called by the tests of owned faces alone (`tests::owned_faces`), built where they are.
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "std"
))]
pub(super) fn break_streams_beside() {
    let net = WORLD.with(World::net);
    let mut state = net.state();
    let made: Vec<usize> = state.streams.keys().copied().collect();
    state.in_flight.extend(made);
}

/// How many wakes of the world's sessions are rung and not yet waited on, for a call made where the
/// test's `Sim` is not reached.
// Asked by the tests of owned faces (`tests::owned_faces`) and of what a group's read leaves
// (`tests::world_group`), built where they are.
#[cfg(any(
    all(
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "std"
    ),
    all(
        wz_read_leaves,
        feature = "interest-answer",
        feature = "app-transport",
        feature = "multicast-beside-unicast",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "std"
    )
))]
pub(super) fn wakes_rung() -> usize {
    WORLD.with(|world| {
        world.net.borrow().as_ref().map_or(0, |net| {
            net.state().wakes.values().filter(|rung| **rung).count()
        })
    })
}

/// Let the other threads of a search run while the calling one waits, as a host does with a thread
/// blocked in its wait. Without it a wait spends its bound step after step with every other thread
/// ready, and each of those steps is one more place for the search to change threads.
fn give_way_in_a_wait() {
    #[cfg(all(feature = "threads", feature = "model"))]
    wz_host_sync::yield_now();
}

/// Run what was set beside a wait for room withheld (`Sim::beside_withheld_room`), once.
fn run_beside_withheld_room() {
    let beside = WORLD.with(|world| world.beside.borrow_mut().take());
    if let Some(beside) = beside {
        beside();
    }
}

/// This world's network, handed to a thread a test starts beside a wait
/// (`WorldOnThread::enter`) or to one that reads beside the test's own
/// (`WorldOnThread::reading`).
#[cfg(any(
    all(
        wz_send_lock,
        feature = "push",
        feature = "listen",
        feature = "query",
        not(wz_runtime_link_owes)
    ),
    all(
        feature = "push",
        feature = "listen",
        feature = "lease-beside-read",
        feature = "read-team",
        feature = "model"
    )
))]
#[derive(Clone)]
pub(super) struct WorldNet(Net);

/// The world of a thread a test starts beside a wait, made of the network it was handed: the
/// world's helpers reach that network there. As it drops, on return and on unwind, it lets go of
/// what was set beside a wait of that thread and never ran, while its world stands, as
/// `Sim::drop` does on the test's own.
#[cfg(any(
    all(
        wz_send_lock,
        feature = "push",
        feature = "listen",
        feature = "query",
        not(wz_runtime_link_owes)
    ),
    all(
        feature = "push",
        feature = "listen",
        feature = "lease-beside-read",
        feature = "read-team",
        feature = "model"
    )
))]
pub(super) struct WorldOnThread;

#[cfg(all(
    wz_send_lock,
    feature = "push",
    feature = "listen",
    feature = "query",
    not(wz_runtime_link_owes)
))]
impl WorldOnThread {
    pub(super) fn enter(net: WorldNet) -> Self {
        WORLD.with(|world| *world.net.borrow_mut() = Some(net.0));
        Self
    }
}

#[cfg(all(
    feature = "push",
    feature = "listen",
    feature = "lease-beside-read",
    feature = "read-team",
    feature = "model"
))]
impl WorldOnThread {
    /// The world of a thread that reads a session beside the test's own: each wait it makes sleeps
    /// its bound on the search's clock ([`SimWaits::ready_apart`]), and the world's stand-ins and
    /// engines, which are the test thread's, turn there alone.
    pub(super) fn reading(net: WorldNet) -> Self {
        WORLD.with(|world| {
            *world.net.borrow_mut() = Some(net.0);
            world.apart.set(true);
        });
        Self
    }
}

#[cfg(any(
    all(
        wz_send_lock,
        feature = "push",
        feature = "listen",
        feature = "query",
        not(wz_runtime_link_owes)
    ),
    all(
        feature = "push",
        feature = "listen",
        feature = "lease-beside-read",
        feature = "read-team",
        feature = "model"
    )
))]
impl Drop for WorldOnThread {
    fn drop(&mut self) {
        let left = WORLD.with(|world| {
            #[cfg(all(
                feature = "push",
                feature = "listen",
                feature = "lease-beside-read",
                feature = "read-team",
                feature = "model"
            ))]
            world.apart.set(false);
            (
                world.beside.borrow_mut().take(),
                world.beside_receive.borrow_mut().take(),
                world.net.borrow_mut().take(),
            )
        });
        drop(left);
    }
}

impl LinkWaits for SimWaits {
    type Wake = StackWake;

    // A wait's work is the world's, the copy of the entries it sorts among it: what it allocates
    // is not the session's.
    fn wait(&self, on: &[LinkWait], timeout_us: u64) {
        run_beside_the_next_look(&self.net);
        uncounted(|| {
            let mut on = on.to_vec();
            self.ready_after_turn(&mut on, timeout_us);
        });
    }

    // A wait's work is the world's: what it allocates is not the session's.
    fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        run_beside_the_next_look(&self.net);
        uncounted(|| self.ready_after_turn(on, timeout_us))
    }

    #[cfg(all(
        feature = "listen",
        feature = "liveliness",
        feature = "push",
        feature = "query",
        feature = "queryable",
        wz_window_waits,
        not(wz_told_at_once)
    ))]
    fn close_began(&self) {
        WORLD.with(|world| world.close_told.set(Some(world.waits.borrow().len())));
    }

    fn waits_for_room(&self, on: WaitOn) -> bool {
        let _ = on;
        !self.net.state().room_waits_at_once
    }

    // Room the end has not is a wait that spends its whole bound and finds none; a wait with a
    // bound runs what was set beside a wait for room withheld first (`Sim::beside_withheld_room`).
    // A wait on an end whose writes fail ends at once, as a host's stack wakes a wait for a
    // socket's room at its shutdown and at its peer's reset, whether that came before the wait or
    // inside it: the write after it fails.
    fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
        {
            let mut state = self.net.state();
            if state.room_waits_at_once {
                state.room_asked_at_once += 1;
                // Asked again and again with the clock standing, the caller spins: a test that
                // asks this ends there rather than running for good.
                assert!(
                    state.room_asked_at_once < SPINS,
                    "a wait for room that ends at once was asked {} times with the clock standing",
                    state.room_asked_at_once
                );
                return true;
            }
        }
        #[cfg(all(
            feature = "app-transport",
            feature = "group",
            feature = "multicast-beside-unicast",
            feature = "listen",
            feature = "push",
            feature = "query",
            feature = "queryable",
            feature = "threads",
            wz_face_places,
            wz_peer_progress
        ))]
        if let WaitOn::Socket(id) = on {
            let mut state = self.net.state();
            if timeout_us == 0 && state.senders.contains_key(&id) {
                state.group_room_looks += 1;
            }
        }
        let room = {
            let state = self.net.state();
            state.has_room(on) || state.fails_writes(on)
        };
        if !room {
            if timeout_us > 0 {
                run_beside_withheld_room();
                let slept = self.sleeps_in_a_wait(timeout_us);
                let state = self.net.state();
                if state.has_room(on) || state.fails_writes(on) {
                    return true;
                }
                if slept {
                    return false;
                }
            }
            return self.net.spend_waiting(&[on], timeout_us);
        }
        room
    }

    // The host's wait on one wake alone, which turns no world: the thread sleeps until another wakes
    // the session, or the host's time passed `within_us`, or, where the test says none does, the time
    // ran out at once, the world's clock left where it stands. A wake two threads sleep on ends the
    // sleep of one, as a host's does whose first thread up reads the wake before the other looks.
    #[cfg(wz_close_waits_place)]
    fn wait_wake(&self, wake: WaitOn, within_us: u64) -> bool {
        let WaitOn::Wake(id) = wake else {
            return true;
        };
        let bell = uncounted(|| {
            let mut state = self.net.state();
            if state.wakes.get_mut(&id).is_none_or(core::mem::take) {
                return Some(None);
            }
            if let Some(ran_out_us) = state.ran_out_us.as_mut() {
                *ran_out_us = ran_out_us.saturating_add(within_us);
                // The caller goes round its wait with the clock standing: a test ends there
                // rather than running for good.
                assert!(
                    *ran_out_us < NEVER_WAITED_US,
                    "the waits for a wake that never comes were asked for {ran_out_us} us in all"
                );
                return None;
            }
            let bell = Arc::new(Bell::default());
            state.bells.push((id, Arc::clone(&bell)));
            Some(Some(bell))
        });
        let Some(bell) = bell else {
            return false;
        };
        let Some(bell) = bell else {
            return true;
        };
        let rung = bell.sleep(within_us);
        uncounted(move || {
            let mut state = self.net.state();
            state.bells.retain(|(_, other)| !Arc::ptr_eq(other, &bell));
            if rung {
                state.wakes.insert(id, false);
            }
        });
        rung
    }

    // A handle of the network's, found ready by a wait once woken; the world's allocation, as a
    // wait's is.
    fn wake(&self) -> Result<Option<StackWake>, wz_runtime_coop::session_drive::WakeRefused> {
        let id = uncounted(|| {
            let mut state = self.net.state();
            let id = state.handle();
            state.wakes.insert(id, false);
            id
        });
        // The session gives its block back, so the session's count takes it too.
        let waker = super::redial_heap::unrefused(|| {
            Waker::from(Arc::new(SimWake {
                net: self.net.clone(),
                id,
            }))
        });
        Ok(Some(StackWake {
            on: WaitOn::Wake(id),
            waker,
        }))
    }

    // A handle of its own, as a wait that finds one ready makes it quiet.
    fn bell(&self) -> Result<Option<StackWake>, wz_runtime_coop::session_drive::WakeRefused> {
        let bell = self.wake()?;
        if let Some(WaitOn::Wake(id)) = bell.as_ref().map(|bell| bell.on) {
            uncounted(|| self.net.state().sends_wakes.insert(id));
        }
        Ok(bell)
    }

    // A set of the network's, made where the world reads a session as a team; the world's
    // allocation, as a wake's is.
    #[cfg(all(wz_owners, feature = "driven-reader"))]
    fn ready_set(&self) -> Result<Option<AnySet>, wz_session_core::link::HeapRefused> {
        uncounted(|| {
            let mut state = self.net.state();
            if !state.makes_sets {
                return Ok(None);
            }
            let id = state.handle();
            state.sets.insert(id, SetHeld::default());
            drop(state);
            AnySet::try_new(SimSet {
                net: self.net.clone(),
                id,
            })
            .map(Some)
        })
    }

    #[cfg(all(wz_owners, feature = "driven-reader"))]
    fn makes_ready_sets(&self) -> bool {
        self.net.state().makes_sets
    }
}

/// What a readiness set of the world's stack holds ([`SimSet`]): each link with its key and
/// whether it is waited on for room as well, and whether its wake was made since a wait took it.
#[cfg(all(wz_owners, feature = "driven-reader"))]
#[derive(Default)]
struct SetHeld {
    held: Vec<(WaitOn, usize, bool)>,
    woken: bool,
}

/// What a wait on a link a readiness set holds is for: its input, and its room where `room`.
#[cfg(all(wz_owners, feature = "driven-reader"))]
fn held_wait(on: WaitOn, room: bool) -> LinkWait {
    if room {
        LinkWait::input_or_room(on)
    } else {
        LinkWait::input(on)
    }
}

/// A readiness set of the world's stack (`LinkWaits::ready_set`), held in the network's record
/// by its handle, which the owner's turn names to its driver: the world reads there whether the
/// owner's wait would end ([`NetState::set_ready`]) and turns the owner only then
/// (`Sim::hand_team`). A wait looks and returns, as a wait bounded at nothing does.
#[cfg(all(wz_owners, feature = "driven-reader"))]
struct SimSet {
    net: Net,
    id: usize,
}

#[cfg(all(wz_owners, feature = "driven-reader"))]
impl ReadySet for SimSet {
    fn hold(&self, on: WaitOn, key: usize, room: bool) -> bool {
        uncounted(|| {
            let mut state = self.net.state();
            let Some(set) = state.sets.get_mut(&self.id) else {
                return false;
            };
            match set.held.iter_mut().find(|(held, _, _)| *held == on) {
                Some(held) => held.2 = room,
                None => set.held.push((on, key, room)),
            }
            true
        })
    }

    fn let_go(&self, on: WaitOn) {
        if let Some(set) = self.net.state().sets.get_mut(&self.id) {
            set.held.retain(|(held, _, _)| *held != on);
        }
    }

    fn wake(&self) {
        if let Some(set) = self.net.state().sets.get_mut(&self.id) {
            set.woken = true;
        }
        #[cfg(all(
            wz_owners,
            feature = "driven-reader",
            feature = "listen",
            feature = "push",
            feature = "query",
            feature = "queryable",
            feature = "threads",
            feature = "std"
        ))]
        run_beside_set_wake();
    }

    fn wait(&self, keys: &mut [usize], _timeout_ms: u32) -> usize {
        let mut state = self.net.state();
        let mut found = 0;
        if let Some(set) = state.sets.get(&self.id) {
            for &(on, key, room) in &set.held {
                if state.finds_ready(&held_wait(on, room)) {
                    if let Some(slot) = keys.get_mut(found) {
                        *slot = key;
                        found += 1;
                    }
                }
            }
        }
        if let Some(set) = state.sets.get_mut(&self.id) {
            set.woken = false;
        }
        drop(state);
        // A task of a search waits on the set in a thread of its own. It is blocked there, or looks
        // again at a face whose slot another thread holds: that thread goes on.
        give_way_in_a_wait();
        found
    }

    fn handle(&self) -> Option<usize> {
        Some(self.id)
    }
}

#[cfg(all(wz_owners, feature = "driven-reader"))]
impl Drop for SimSet {
    fn drop(&mut self) {
        self.net.state().sets.remove(&self.id);
    }
}

/// A wake of the world's stack ([`SimWaits`]): woken from any thread, the next wait that names
/// it finds it ready, once.
struct SimWake {
    net: Net,
    id: usize,
}

impl Wake for SimWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        #[cfg(wz_close_waits_place)]
        let bell = {
            let mut state = self.net.state();
            if let Some(woken) = state.wakes.get_mut(&self.id) {
                *woken = true;
            }
            let mut asleep = state.bells.iter().rev();
            asleep
                .find(|(id, _)| *id == self.id)
                .map(|(_, bell)| Arc::clone(bell))
        };
        #[cfg(wz_close_waits_place)]
        if let Some(bell) = bell {
            bell.ring();
        }
        #[cfg(not(wz_close_waits_place))]
        if let Some(woken) = self.net.state().wakes.get_mut(&self.id) {
            *woken = true;
        }
    }
}

/// What a thread asleep on a wake alone (`LinkWaits::wait_wake`) is woken by, made for its wait: a
/// wake nobody sleeps on so rings none.
#[cfg(wz_close_waits_place)]
struct Bell {
    rung: wz_host_sync::Mutex<bool>,
    changed: wz_host_sync::Condvar,
}

#[cfg(wz_close_waits_place)]
impl Default for Bell {
    fn default() -> Self {
        Self {
            rung: wz_host_sync::Mutex::new(false),
            changed: wz_host_sync::Condvar::new(),
        }
    }
}

#[cfg(wz_close_waits_place)]
impl Bell {
    fn ring(&self) {
        *self.rung.lock() = true;
        self.changed.notify_all();
    }

    /// Sleep until rung, for `within_us` of the host's time at most, which is read for none of it:
    /// whether it was rung.
    fn sleep(&self, within_us: u64) -> bool {
        let mut rung = self.rung.lock();
        let mut ran_out = false;
        while !*rung && !ran_out {
            (rung, ran_out) = self
                .changed
                .wait_timeout_ms(rung, within_us.div_ceil(1_000));
        }
        *rung
    }
}

impl SimWaits {
    /// Turn the world if the schedule says so, then sort the ready waits of `on` to its front:
    /// how many are ready.
    ///
    /// One of a world whose peers go on beside a wait for room (`Sim::turns_beside_waits`) turns it each
    /// millisecond of the wait, and not once for the whole of it.
    fn ready_after_turn(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        WORLD.with(|world| world.asked(timeout_us, on.len()));
        let mut left_us = timeout_us;
        while left_us > LOOK_US
            && left_us != u64::MAX
            && self.for_room(on)
            && WORLD.with(|world| world.turns_beside.get() && !world.turning.get())
        {
            let ready = self.ready_after_one_turn(on, LOOK_US);
            if ready != 0 {
                return ready;
            }
            left_us -= LOOK_US;
        }
        self.ready_after_one_turn(on, left_us)
    }

    /// [`Self::ready_after_turn`] of a wait the world turns once in at most.
    fn ready_after_one_turn(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        #[cfg(all(
            feature = "push",
            feature = "listen",
            feature = "lease-beside-read",
            feature = "read-team",
            feature = "model"
        ))]
        if WORLD.with(|world| world.apart.get()) {
            return self.ready_apart(on, timeout_us);
        }
        if !self.for_room(on)
            && WORLD.with(|world| world.live.get() && world.blocks.get() && !world.turning.get())
        {
            return self.ready_when_blocked(on, timeout_us);
        }
        let turned = WORLD.with(|world| !world.turning.get() && world.turns_now());
        // A wait spends only on a turn made while the world rested that leaves it resting, the
        // rest `Sim::turns_to_rest` reaches; the facts are read only where a wait spends.
        let rested = turned && WORLD.with(|world| world.spends_idle.get()) && world_rests();
        let moved = turned && turn_world();
        let mut ready = self.found_ready(on);
        let mut spent = false;
        if ready == 0 && self.for_room(on) {
            // Nothing but the test gives room it withheld: the wait is a wait for room, which
            // spends its bound as one finding none does (`LinkWaits::wait_room`).
            // What runs beside the wait runs in its time, so the bound ends no later for it.
            let shown_us = || self.net.state().clock.shown_us();
            let from_us = shown_us();
            if timeout_us > 0 {
                if on.iter().any(|wait| wait.room) {
                    let before = self.net.state().closed_of(on);
                    run_beside_withheld_room();
                    let mut state = self.net.state();
                    state.names_closed += state.closed_of(on) - before;
                }
                self.sleeps_in_a_wait(timeout_us);
                ready = self.found_ready(on);
            }
            if ready == 0 && timeout_us != u64::MAX {
                let left_us = timeout_us.saturating_sub(shown_us().saturating_sub(from_us));
                let waited: Vec<WaitOn> = uncounted(|| on.iter().map(|wait| wait.on).collect());
                if self.net.spend_waiting(&waited, left_us) {
                    ready = self.found_ready(on);
                }
                spent = true;
            }
        } else if rested && ready == 0 && world_rests() {
            (ready, spent) = self.at_rest(on, timeout_us);
        }
        WORLD.with(|world| world.waited(moved || spent || ready > 0));
        ready
    }

    /// A wait of a thread that reads beside the test's own (`WorldOnThread::reading`): what it finds
    /// once it has slept its bound on the search's clock, that much of the session's gone with it.
    /// How many it found ready.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        feature = "lease-beside-read",
        feature = "read-team",
        feature = "model"
    ))]
    fn ready_apart(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        let ready = self.found_ready(on);
        if ready > 0 || timeout_us == 0 {
            return ready;
        }
        self.sleep_spending(timeout_us);
        self.found_ready(on)
    }

    /// Sleep `us` on the search's clock, the session's at that much later at least when it returns:
    /// of threads that sleep at once, none spends the time another spent.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        feature = "lease-beside-read",
        feature = "model"
    ))]
    fn sleep_spending(&self, us: u64) {
        let clock = self.net.state().clock.clone();
        let by = clock.now_us().saturating_add(us);
        wz_host_sync::sleep_us(us);
        clock.reach_us(by);
        // The room a test gives by the clock is given.
        self.net.spend_us(0);
    }

    /// [`give_way_in_a_wait`] of a wait bounded at `us`: asleep for that long, the session's clock
    /// moved with it, where the test has such waits sleep (`Sim::waits_sleep`). Whether it slept.
    fn sleeps_in_a_wait(&self, us: u64) -> bool {
        #[cfg(all(
            feature = "push",
            feature = "listen",
            feature = "lease-beside-read",
            feature = "model"
        ))]
        if us != u64::MAX && WORLD.with(|world| world.sleeps.get()) {
            self.sleep_spending(us);
            return true;
        }
        let _ = us;
        give_way_in_a_wait();
        false
    }

    /// A wait of a world whose waits block (`Sim::waits_block`): the world turned until one of
    /// `on` is ready, or until it rests, when the test's hook for a wait at rest runs and the wait
    /// goes on to what it brought about, or with no hook gives way to the other threads of a search
    /// and, where none of them brought it input, spends its bound of the clock and finds nothing, as
    /// a host's wait ends only at its input or its bound. How many it found ready.
    fn ready_when_blocked(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        // A wait bounded at nothing is a look: it finds what is there, as a host's poll of no
        // timeout does, and turns nothing.
        if timeout_us == 0 {
            let ready = self.found_ready(on);
            WORLD.with(|world| world.waited(ready > 0));
            return ready;
        }
        for _ in 0..STEPS {
            let moved = turn_world();
            let ready = self.found_ready(on);
            if ready > 0 {
                WORLD.with(|world| world.waited(true));
                return ready;
            }
            if moved || !world_rests() {
                continue;
            }
            if let Some(run) = idle_hook_due() {
                run();
                continue;
            }
            let slept = self.sleeps_in_a_wait(timeout_us);
            let ready = self.found_ready(on);
            if ready > 0 {
                WORLD.with(|world| world.waited(true));
                return ready;
            }
            let spends = timeout_us != u64::MAX;
            if spends && !slept {
                self.net.spend_us(timeout_us);
            }
            WORLD.with(|world| world.waited(spends));
            return 0;
        }
        panic!("a blocked wait's world neither rested nor brought it input within {STEPS} turns")
    }

    /// Whether `on` is what a sender or a closing link's drain waits on: a link's room, beside it the
    /// input of the links the sender reads on meanwhile (`LinkSupervisor::owing_waits`) and the bell
    /// the sends share (`LinkWaits::bell`), which no read names, and no entry a face's, which a read
    /// waits on.
    fn for_room(&self, on: &[LinkWait]) -> bool {
        let is_bell = |wait: &LinkWait| match wait.on {
            WaitOn::Wake(id) => self.net.state().sends_wakes.contains(&id),
            _ => false,
        };
        on.iter()
            .any(|wait| wait.room || !wait.input || is_bell(wait))
            && on.iter().all(|wait| {
                (wait.face == 0 && matches!(wait.on, WaitOn::Socket(_))) || is_bell(wait)
            })
    }

    /// Sort the ready waits of `on` to its front: how many are ready.
    fn found_ready(&self, on: &mut [LinkWait]) -> usize {
        let mut state = self.net.state();
        on.sort_by_key(|wait| !state.finds_ready(wait));
        let ready = on.iter().take_while(|wait| state.finds_ready(wait)).count();
        // A wake found ready is quiet again, as a host's wait drains it.
        for wait in on.iter().take(ready) {
            if let WaitOn::Wake(id) = wait.on {
                if let Some(woken) = state.wakes.get_mut(&id) {
                    *woken = false;
                }
            }
        }
        ready
    }

    /// A wait of `on` for `timeout_ms` that found none of its inputs ready, its session's wake
    /// among them, on a turn made while the world rested that left it resting ([`world_rests`]),
    /// where the test has such waits spent (`Sim::spend_idle_waits`): the test's hook for such a
    /// wait runs first once its moment holds, and the wait finds ready what it brought about;
    /// where it brought nothing about, or no hook ran, the wait spends its bound of the clock and
    /// finds nothing, as a host's wait that nothing ends does, or ends as an end it waits on for
    /// room has some. A wait with no bound spends nothing. How many it found ready, and whether it
    /// moved anything.
    fn at_rest(&self, on: &mut [LinkWait], timeout_us: u64) -> (usize, bool) {
        if let Some(run) = idle_hook_due() {
            run();
            let ready = self.found_ready(on);
            if ready > 0 {
                return (ready, true);
            }
        }
        if timeout_us == u64::MAX {
            return (0, false);
        }
        let for_room: Vec<WaitOn> = uncounted(|| {
            let rooms = on.iter().filter(|wait| wait.room);
            rooms.map(|wait| wait.on).collect()
        });
        if for_room.is_empty() {
            self.net.spend_us(timeout_us);
        } else if self.net.spend_waiting(&for_room, timeout_us) {
            return (self.found_ready(on), true);
        }
        (0, true)
    }
}

/// What a dial of [`DialLinks`] meets, from the dial on: the plan the test set last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DialPlan {
    /// The link is made as the dial begins, as the plain network makes it.
    Made,
    /// The call that begins the dial holds its caller for this many milliseconds of the
    /// session's clock and is then refused: a host whose connect retries a refusal before it
    /// answers. The call moves the clock itself, as the host's clock would move under it.
    HeldThenRefused(u64),
    /// Begun at once, and refused at the first ask once this many milliseconds of the session's
    /// clock have passed since it began.
    RefusedAfter(u64),
    /// Begun at once, and made at the first ask once this many milliseconds of the session's
    /// clock have passed since it began.
    MadeAfter(u64),
    /// Begun at once and never answered: a connect to a host that does not answer. Made the
    /// waiting way it would hold its caller for good, which fails the test.
    Unanswered,
    /// Begun at once, and made at the first ask once the test told it ([`answer_told_dials`]),
    /// however far the clock moved or did not: a program's transport whose report brings the
    /// link up. The dial names its answer to a wait (`PendingDial::answer_wait`), whose room the
    /// telling brings. Made the waiting way it answers as the call returns.
    MadeWhenTold,
}

/// The plan the dials of [`DialLinks`] meet and how many met it, shared by the test and the
/// links of its session.
#[derive(Clone)]
pub(super) struct Dials(Arc<Mutex<DialBook>>);

/// What [`Dials`] shares.
struct DialBook {
    plan: DialPlan,
    /// The one end whose dials meet the plan, every other made as the plain network makes it;
    /// without one every dial meets it.
    only: Option<Locator>,
    met: usize,
}

impl Dials {
    /// Dials made as the plain network makes them, none counted yet.
    pub(super) fn new() -> Self {
        Self(Arc::new(Mutex::new(DialBook {
            plan: DialPlan::Made,
            only: None,
            met: 0,
        })))
    }

    /// Meet every dial from now on with `plan`, counting from none.
    pub(super) fn plan(&self, plan: DialPlan) {
        self.book(plan, None);
    }

    /// Meet every dial of `to` from now on with `plan`, counting those alone from none.
    #[cfg(feature = "listen")]
    pub(super) fn plan_to(&self, to: Locator, plan: DialPlan) {
        self.book(plan, Some(to));
    }

    fn book(&self, plan: DialPlan, only: Option<Locator>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = DialBook { plan, only, met: 0 };
    }

    /// The dials begun or made since the plan was last set.
    pub(super) fn count(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).met
    }

    /// The plan a dial of `to` made now meets, the dial counted where the plan is its.
    fn met(&self, to: Locator) -> DialPlan {
        let mut book = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if book.only.is_some_and(|only| only != to) {
            return DialPlan::Made;
        }
        book.met += 1;
        book.plan
    }
}

/// What a link of the simulated network is, as its holder keeps it: the owner of the cell the
/// network made it in.
type SimBody = HeapBody<crate::LinkCount>;

/// What the links of the simulated network pump.
type SimPump = wz_runtime_coop::ip_link::OwnedLink<
    dyn wz_runtime_coop::session_drive::SessionDatagramLink,
    crate::LinkCount,
>;

/// The links of the session under test on the simulated network, whose dials meet the plan of
/// a [`Dials`] on the session's clock.
pub(super) struct DialLinks {
    links: SimLinks,
    clock: SetClock,
    dials: Dials,
}

/// A dial of [`DialLinks`] left under way: one answered at the first ask once the session's
/// clock reaches a reading, or one that answers nothing (never answered, or answered already).
/// One the plain network made as it began is written where it began
/// (`SessionLinks::begin_initiator_in`).
pub(super) enum PlannedDial {
    /// Answered at the first ask once the session's clock reads `at_us`: made to `to` over
    /// `links`, or refused.
    Later {
        at_us: u64,
        made: bool,
        to: Locator,
        links: SimLinks,
        clock: SetClock,
    },
    /// Made to `to` over `links` at the first ask once the test told the handle `id`.
    Told {
        id: usize,
        to: Locator,
        links: SimLinks,
    },
    /// Never answered, or answered already.
    Silent,
}

impl PendingDial<SimBody, crate::LinkCount> for PlannedDial {
    fn poll_in(&mut self, place: &mut dyn BodyPlace<SimBody>) -> Option<Result<(), LinkOpenError>> {
        let answer = match self {
            Self::Silent => return None,
            Self::Later {
                at_us,
                made,
                to,
                links,
                clock,
            } => {
                if clock.now_us() < *at_us {
                    return None;
                }
                if *made {
                    links.open_initiator_in(*to, place)
                } else {
                    Err(LinkOpenError::Refused)
                }
            }
            // The network of its own links, not the thread's: a read of any thread asks the dial.
            Self::Told { id, to, links } => {
                let mut state = links.net.state();
                if !state.told.get(id).is_some_and(|&told| told) {
                    return None;
                }
                state.told.remove(id);
                drop(state);
                links.open_initiator_in(*to, place)
            }
        };
        *self = Self::Silent;
        Some(answer)
    }

    fn answer_wait(&self) -> Option<LinkWait> {
        match self {
            Self::Told { id, .. } => u64::try_from(*id)
                .ok()
                .map(|id| LinkWait::room(WaitOn::AppLink(id))),
            Self::Later { .. } | Self::Silent => None,
        }
    }

    const NAMES_ANSWER: bool = true;
}

impl DialLinks {
    /// The dial to `to` answered `ms` of the session's clock from now, made or refused.
    fn later(&self, to: Locator, ms: u64, made: bool) -> PlannedDial {
        PlannedDial::Later {
            at_us: self.clock.now_us().saturating_add(ms.saturating_mul(1000)),
            made,
            to,
            links: self.links.clone(),
            clock: self.clock.clone(),
        }
    }

    /// The dial to `to` made once the test tells it, under a handle of the world's.
    fn told(&self, to: Locator) -> PlannedDial {
        let mut state = self.links.net.state();
        let id = state.handle();
        state.told.insert(id, false);
        PlannedDial::Told {
            id,
            to,
            links: self.links.clone(),
        }
    }
}

/// Tell every dial of this thread's world planned [`DialPlan::MadeWhenTold`] its answer, where no
/// borrow of the simulation reaches: inside what a test set beside a wait
/// (`Sim::beside_idle_wait`), as a program reports its link up while the session waits.
pub(super) fn answer_told_dials() {
    for told in WORLD.with(World::net).state().told.values_mut() {
        *told = true;
    }
}

impl crate::LinksEntropy for DialLinks {
    type Source = SeededEntropy;
}

impl SessionLinks<crate::LinkCount> for DialLinks {
    const RESOLVES: bool = true;

    // The network of its own links, not the thread's: a read of any thread dials again.
    fn resolve(
        &self,
        name: &wz_runtime_coop::locator_text::NamedHost<'_>,
        found: &mut [SocketAddr],
    ) -> usize {
        self.links.net.resolve(name, found)
    }

    type Body = SimBody;

    type Pump = SimPump;

    type Dial = PlannedDial;

    type Group = wz_runtime_coop::group_transport::NoGroup;

    type Listener = wz_runtime_coop::session_drive::NoListener<Self::Body, crate::LinkCount>;

    wz_runtime_coop::with_heap_link_seams! {
        type Waits = SimWaits;

    fn groups_apart(&self) -> wz_runtime_coop::group_transport::GroupsApart {
        wz_runtime_coop::group_transport::GroupsApart::ByNothing
    }

        fn waits(&self) -> SimWaits {
            self.links.waits()
        }
    }

    fn open_acceptor_in(
        &self,
        port: u16,
        place: &mut dyn BodyPlace<SimBody>,
    ) -> Result<(), LinkOpenError> {
        self.links.open_acceptor_in(port, place)
    }

    // The waiting way: the call returns with the answer, the clock moved by the while it waited.
    fn open_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<SimBody>,
    ) -> Result<(), LinkOpenError> {
        match self.dials.met(to) {
            DialPlan::Made | DialPlan::MadeWhenTold => self.links.open_initiator_in(to, place),
            DialPlan::HeldThenRefused(ms) | DialPlan::RefusedAfter(ms) => {
                self.clock.advance_ms(ms);
                Err(LinkOpenError::Refused)
            }
            DialPlan::MadeAfter(ms) => {
                self.clock.advance_ms(ms);
                self.links.open_initiator_in(to, place)
            }
            DialPlan::Unanswered => {
                panic!("a dial made the waiting way to a peer that never answers holds its caller for good")
            }
        }
    }

    fn begin_initiator_in(
        &self,
        to: Locator,
        keep: impl KeepDial<PlannedDial>,
        place: &mut dyn BodyPlace<SimBody>,
    ) -> Result<(), LinkOpenError> {
        let under_way = match self.dials.met(to) {
            DialPlan::Made => {
                return self.links.open_initiator_in(to, place);
            }
            DialPlan::HeldThenRefused(ms) => {
                self.clock.advance_ms(ms);
                return Err(LinkOpenError::Refused);
            }
            DialPlan::RefusedAfter(ms) => self.later(to, ms, false),
            DialPlan::MadeAfter(ms) => self.later(to, ms, true),
            DialPlan::Unanswered => PlannedDial::Silent,
            DialPlan::MadeWhenTold => self.told(to),
        };
        keep.keep(under_way);
        Ok(())
    }
}

/// A datagram socket of the world's network: the platform's socket the engine's own IP links
/// (`IpLinks`) are made over, as the host's links are made over the host's. A bind reaches the
/// network of the simulation on its thread, as a bind on a host reaches the host's stack, and a
/// wait on it is the world's (`SimWaits`), which takes no time and turns the world.
///
/// A socket of a platform with a resolver (`RESOLVES`) answers the hosts the test named in the
/// world (`Sim::name_host`), as a host's stack answers its own.
pub(super) struct WorldSocket<const RESOLVES: bool> {
    net: Net,
    local: SocketAddr,
    id: usize,
}

/// A socket of a platform without a resolver, whose dials and ports name addresses alone.
pub(super) type SimUdpSocket = WorldSocket<false>;

/// Why a socket of the world's network was not bound: another end holds its address, or the
/// dynamic range of its host is full.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AddressHeld;

/// Why a call of a socket of the world's network was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SocketRefused {
    /// The address it was to bind is not to be had.
    Address(AddressHeld),
    /// It sent nothing of the datagram and sends no more: its writes to an address are lost
    /// (`Sim::lose_writes_to`), or it has ended (`Sim::refuse_next_datagram_of`).
    WriterGone,
    /// It sent nothing of the datagram and sends the next.
    #[cfg(any(feature = "group", feature = "push"))]
    Datagram(DatagramLoss),
    /// Its host refused the datagram for the number it names, which says whether the socket sends
    /// the next (`HOST_ROWS`).
    #[cfg(any(
        all(
            feature = "push",
            feature = "query",
            feature = "queryable",
            any(feature = "threads", feature = "link-facts", feature = "connectivity"),
            feature = "udp-listen"
        ),
        all(
            feature = "query",
            feature = "declaration-refusal-excludes",
            not(wz_told_at_once)
        )
    ))]
    Host(i32),
}

/// The world's hosts' numbers for the rows of the table of refused sends, Linux's: `EMSGSIZE`,
/// `EAGAIN` and `ENOBUFS`, then `EBADF`, `ENODEV`, `EPIPE` and `ENOTSOCK`.
#[cfg(any(
    all(
        feature = "push",
        feature = "query",
        feature = "queryable",
        any(feature = "threads", feature = "link-facts", feature = "connectivity"),
        feature = "udp-listen"
    ),
    all(
        feature = "query",
        feature = "declaration-refusal-excludes",
        not(wz_told_at_once)
    )
))]
const HOST_ROWS: wz_runtime_coop::datagram_loss::LossRows<i32, 3, 4> =
    wz_runtime_coop::datagram_loss::socket_rows(90, 11, 105, [9, 19, 32, 88]);

impl<const RESOLVES: bool> WorldSocket<RESOLVES> {
    /// A socket of the world's network bound to `at`. Port 0 is given a port of the dynamic range
    /// nobody holds, as a host's stack gives one.
    pub(super) fn bind(at: SocketAddr) -> Result<Self, AddressHeld> {
        let net = WORLD.with(World::net);
        let claim = if at.port() == 0 {
            Claim::Ephemeral(at.ip())
        } else {
            Claim::At(at)
        };
        // The network's book of the address is the world's, as a host's stack's is its own.
        let (id, local) = uncounted(|| net.state().claim(claim)).ok_or(AddressHeld)?;
        Ok(Self { net, local, id })
    }

    /// Receive the datagrams sent to `group` from here on, until the socket is let go of.
    #[cfg(feature = "group")]
    pub(super) fn receive_group(&self, group: SocketAddr) {
        uncounted(|| {
            let mut state = self.net.state();
            state.members.entry(group).or_default().insert(self.local);
            #[cfg(all(
                any(
                    all(feature = "app-transport", feature = "std"),
                    all(feature = "session-counts", feature = "udp-listen")
                ),
                feature = "push",
                feature = "listen",
                feature = "query",
                feature = "queryable",
                feature = "threads"
            ))]
            {
                *state.joins_of_groups.entry(group).or_default() += 1;
            }
        });
    }

    /// The socket sends to `group` from here on ([`GroupSends`]).
    #[cfg(feature = "group")]
    pub(super) fn send_to_group_of(&self, group: SocketAddr) {
        uncounted(|| {
            let mut state = self.net.state();
            let sends = GroupSends {
                group,
                fits: 0,
                #[cfg(all(
                    feature = "group",
                    feature = "push",
                    feature = "listen",
                    feature = "multicast-beside-unicast",
                    wz_face_places,
                    wz_peer_progress
                ))]
                from: self.local.ip(),
            };
            state.senders.insert(self.id, sends);
        });
    }

    /// Whether the socket takes a datagram of `bytes` for its group now.
    #[cfg(feature = "group")]
    fn takes_for_group(&self, bytes: usize) -> bool {
        let Some(sender) = self.net.state().senders.get(&self.id).copied() else {
            return true;
        };
        if bytes > sender.fits && self.net.state().group_is_full(sender.group) {
            uncounted(|| {
                let mut state = self.net.state();
                *state.refused_of_groups.entry(sender.group).or_default() += 1;
            });
            return false;
        }
        uncounted(|| {
            let mut state = self.net.state();
            *state.sent_to_groups.entry(sender.group).or_default() += 1;
            #[cfg(all(
                feature = "group",
                feature = "push",
                feature = "query",
                any(
                    wz_request_waits,
                    all(
                        feature = "queryable",
                        any(feature = "threads", feature = "link-facts", feature = "connectivity"),
                        feature = "udp-listen"
                    )
                )
            ))]
            if let Some((group, takes, us)) = state.fills_behind.filter(|at| at.0 == sender.group) {
                let left = takes - 1;
                state.fills_behind = (left > 0).then_some((group, left, us));
                if left == 0 {
                    let until = state.clock.now_us().saturating_add(us);
                    state.full_groups.insert(group, until);
                }
            }
        });
        true
    }
}

impl<const RESOLVES: bool> DatagramSocket for WorldSocket<RESOLVES> {
    type Error = SocketRefused;
    type Carried = wz_runtime_coop::erased_socket::Present;

    // The world a socket is made in is the thread's, so a stack holds no value of it.
    type Net = ();

    fn bind(_net: &(), at: SocketAddr) -> Result<Self, SocketRefused> {
        Self::bind(at).map_err(SocketRefused::Address)
    }

    fn local(&self) -> SocketAddr {
        self.local
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), SocketRefused> {
        #[cfg(feature = "group")]
        if !self.takes_for_group(bytes.len()) {
            return Err(SocketRefused::Datagram(DatagramLoss::NoRoom));
        }
        #[cfg(any(
            all(
                feature = "push",
                feature = "query",
                feature = "queryable",
                any(feature = "threads", feature = "link-facts", feature = "connectivity"),
                feature = "udp-listen"
            ),
            all(
                feature = "query",
                feature = "declaration-refusal-excludes",
                not(wz_told_at_once)
            )
        ))]
        {
            let mut state = self.net.state();
            let host = self.local.ip();
            let refused = state.refused.get_mut(&host);
            if let Some(refused) = refused.filter(|refused| bytes.len() > refused.past) {
                if refused.after > 0 {
                    refused.after -= 1;
                } else {
                    let errno = refused.errno;
                    refused.times -= 1;
                    if refused.times == 0 {
                        state.refused.remove(&host);
                    }
                    return Err(SocketRefused::Host(errno));
                }
            }
        }
        #[cfg(feature = "push")]
        if self.net.state().host_full_for_us(self.local.ip()) > 0 {
            return Err(SocketRefused::Datagram(DatagramLoss::NoRoom));
        }
        if self.net.state().writes_lost.contains(&to) {
            return Err(SocketRefused::WriterGone);
        }
        self.net.deliver(self.local, to, bytes);
        Ok(())
    }

    // A wait of the world is its owner's, which turns the world; the socket's own takes no time.
    fn wait_readable(&self, _timeout_ms: c_int) {}

    fn times_out(&self) -> bool {
        false
    }

    fn lost_cause_of(_: &SocketRefused) -> Option<wz_session_core::link::LostCause> {
        None
    }

    fn lost_datagram(error: &SocketRefused) -> Option<DatagramLoss> {
        match error {
            SocketRefused::Address(AddressHeld) | SocketRefused::WriterGone => None,
            #[cfg(any(feature = "group", feature = "push"))]
            SocketRefused::Datagram(loss) => Some(*loss),
            #[cfg(any(
                all(
                    feature = "push",
                    feature = "query",
                    feature = "queryable",
                    any(feature = "threads", feature = "link-facts", feature = "connectivity"),
                    feature = "udp-listen"
                ),
                all(
                    feature = "query",
                    feature = "declaration-refusal-excludes",
                    not(wz_told_at_once)
                )
            ))]
            SocketRefused::Host(errno) => HOST_ROWS.lost(*errno),
        }
    }

    fn error_code(error: &SocketRefused) -> Option<i32> {
        match error {
            #[cfg(any(
                all(
                    feature = "push",
                    feature = "query",
                    feature = "queryable",
                    any(feature = "threads", feature = "link-facts", feature = "connectivity"),
                    feature = "udp-listen"
                ),
                all(
                    feature = "query",
                    feature = "declaration-refusal-excludes",
                    not(wz_told_at_once)
                )
            ))]
            SocketRefused::Host(errno) => Some(*errno),
            _ => None,
        }
    }

    fn local_toward(&self, _: SocketAddr) -> SocketAddr {
        self.local
    }

    fn interfaces_of(&self, _: IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        false
    }

    // Room its group or its host has not is a wait that spends its bound and finds none, after what
    // the test set beside it, or ends as the time its group or its host is full for does; asked with
    // no bound, a look.
    #[cfg(any(feature = "group", feature = "push"))]
    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        let on = WaitOn::Socket(self.id);
        let room = || self.net.state().has_room(on);
        if room() {
            return (true, 0);
        }
        if timeout_us > 0 {
            run_beside_withheld_room();
            if room() {
                return (true, 0);
            }
        }
        #[cfg(feature = "group")]
        let timeout_us = timeout_us.min(self.net.state().group_full_for_us(self.id));
        #[cfg(feature = "push")]
        let timeout_us = match self.net.state().end_full_for_us(on) {
            Some(left_us) => timeout_us.min(left_us),
            None => timeout_us,
        };
        self.net.spend_us(timeout_us);
        (room(), timeout_us)
    }

    fn recv_waiting_by(
        &self,
        right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, SocketRefused> {
        self.try_recv_by(right, buf)
    }

    fn try_recv_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, SocketRefused> {
        let got = self.net.take(self.local, buf);
        #[cfg(all(
            wz_owners,
            feature = "driven-reader",
            feature = "listen",
            feature = "push",
            feature = "query",
            feature = "queryable",
            feature = "std",
            feature = "threads",
            feature = "udp-listen"
        ))]
        if got.is_none() {
            uncounted(|| {
                let mut state = self.net.state();
                *state.empty_receives.entry(self.local.ip()).or_default() += 1;
            });
        }
        Ok(got)
    }

    fn address_in_use(error: &SocketRefused) -> bool {
        *error == SocketRefused::Address(AddressHeld)
    }

    const RESOLVES: bool = RESOLVES;

    fn resolve(
        name: &wz_runtime_coop::locator_text::NamedHost<'_>,
        found: &mut [SocketAddr],
    ) -> usize {
        WORLD.with(World::net).resolve(name, found)
    }

    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = true;

    // A host's hold sleeps its thread; the world's spends its clock by the whole hold, as a
    // sleep of the whole bound does.
    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        self.net.spend_us(timeout_us);
        (true, timeout_us)
    }

    wz_runtime_coop::with_heap_link_seams! {
        type Waits = SimWaits;

        fn input_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(self.id))
        }

        // A group's socket names a wait for its room only where its link keeps what it refused, as a
        // host's does.
        fn send_wait(&self) -> Option<WaitOn> {
            #[cfg(all(feature = "group", not(feature = "multicast-send-hold")))]
            if self.net.state().senders.contains_key(&self.id) {
                return None;
            }
            Some(WaitOn::Socket(self.id))
        }
    }
}

impl<const RESOLVES: bool> Drop for WorldSocket<RESOLVES> {
    fn drop(&mut self) {
        self.net.state().release(self.id, self.local);
    }
}

/// The world's TCP stack on one host: the dial and the listen the engine's own IP links make their
/// `tcp/` links with (`IpLinks`), as the host's are made with the host's. A connection is made at
/// once to an address something listens at and refused at one nothing does; either reaches the
/// network of the simulation on its thread.
#[derive(Clone, Copy, Debug)]
pub(super) struct SimTcpDial {
    host: IpAddr,
}

impl SimTcpDial {
    /// The stack of `host`, whose dials are made from a port of its dynamic range.
    pub(super) const fn on(host: IpAddr) -> Self {
        Self { host }
    }
}

impl StreamDial for SimTcpDial {
    type Stream = SimStream;
    type Listener = SimTcpListener;

    // The connections and their bytes are the world's: what they allocate is not the session's.
    fn dial(&self, to: SocketAddr) -> Result<SimStream, LinkOpenError> {
        super::redial_heap::link_memory()?;
        let net = WORLD.with(World::net);
        let (id, local) = uncounted(|| net.state().connect(self.host, to))?;
        Ok(SimStream {
            net,
            id,
            local,
            peer: to,
        })
    }

    wz_runtime_coop::with_heap_link_seams! {
        // Port 0 is given a port of the dynamic range nobody holds, as a host's stack gives one.
        fn listen(&self, at: SocketAddr) -> Result<SimTcpListener, LinkOpenError> {
            crate::tests::redial_heap::link_memory()?;
            let net = WORLD.with(World::net);
            let claim = if at.port() == 0 {
                Claim::Ephemeral(at.ip())
            } else {
                Claim::At(at)
            };
            let (id, local) = uncounted(|| net.state().listen(claim))
                .ok_or(LinkOpenError::AddressInUse)?;
            Ok(SimTcpListener { net, id, local })
        }
    }
}

/// A port of the world's network listened on: the connections made to it, handed to the stack as
/// the same [`SimStream`] a dial yields.
pub(super) struct SimTcpListener {
    net: Net,
    id: usize,
    local: SocketAddr,
}

impl StreamListen for SimTcpListener {
    type Stream = SimStream;

    fn local(&self) -> SocketAddr {
        self.local
    }

    fn accept(&self, into: &mut Option<SimStream>) -> Taken {
        let mut net = self.net.state();
        // A host's stack answers a bad descriptor so, which no later call mends.
        if net.broken_ports.contains(&self.id) {
            return Taken::Gone;
        }
        let Some((id, local, peer)) = net.accept(self.id) else {
            return Taken::Nothing;
        };
        *into = Some(SimStream {
            net: self.net.clone(),
            id,
            local,
            peer,
        });
        Taken::Link
    }

    wz_runtime_coop::with_heap_link_seams! {
        // A listener is ready while a connection waits on it.
        fn input_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(self.id))
        }
    }
}

impl Drop for SimTcpListener {
    fn drop(&mut self) {
        self.net.state().release_listener(self.id);
    }
}

/// One end of a connection of the world's network. A write takes every byte at once unless the
/// room of its peer is withheld (`Sim::withhold_room`), when it takes none, and a wait for room
/// then spends its whole bound of the clock, as a wait on a link to a peer that reads nothing does:
/// the owner's (`LinkWaits::wait_room` on `StreamSocket::room_wait`) and the link's own, which a
/// sender makes holding the link's send part (`StreamSocket::wait_writable`). What the test set
/// beside a wait runs inside the first of either made with a bound (`Sim::beside_withheld_room`).
pub(super) struct SimStream {
    net: Net,
    id: usize,
    local: SocketAddr,
    peer: SocketAddr,
}

impl StreamSocket for SimStream {
    type Error = StreamReset;
    type Carried = wz_runtime_coop::erased_socket::Present;

    fn lost_cause_of(StreamReset: &StreamReset) -> LostCause {
        LostCause::OsError(ECONNRESET)
    }

    const WRITES_NOW: bool = true;

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: self.local,
            peer: self.peer,
        }
    }

    fn connected(&mut self) -> Result<bool, StreamReset> {
        Ok(!self.net.state().opening.contains(&self.id))
    }

    #[cfg(feature = "session-close-ingress")]
    fn peer_credential_zid(&self) -> Option<[u8; 16]> {
        self.net.state().proven.get(&self.peer.ip()).copied()
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, StreamReset> {
        let taken = uncounted(|| self.net.state().write(self.id, bytes))?;
        if taken > 0 {
            uncounted(run_beside_stream_write);
        }
        Ok(taken)
    }

    // Counted in every build, as a host's stack does, so a close of any reads its peer's silence.
    // What came is what waits unread: a read that stands still leaves it to grow alone.
    fn peer_counts(&self) -> Option<wz_runtime_coop::session_drive::PeerCounts> {
        #[cfg(all(
            feature = "push",
            feature = "listen",
            wz_owes_answers,
            wz_peer_progress
        ))]
        {
            self.net.state().peer_asks += 1;
        }
        let state = self.net.state();
        #[cfg(all(
            feature = "push",
            wz_peer_progress,
            any(feature = "listen", all(wz_drop_marks, feature = "link-facts"))
        ))]
        if state.counts_nothing {
            return None;
        }
        let end = state.streams.get(&self.id);
        let (acked, held) = end.map_or((0, 0), |end| (end.acked, end.held));
        #[cfg(wz_owes_answers)]
        let (acked, held) = state
            .full_stack
            .as_ref()
            .filter(|stack| stack.at == self.peer)
            .map_or((acked, held), |stack| {
                // What the peer read and its host has not told of is not acknowledged.
                #[cfg(all(feature = "push", feature = "listen", wz_peer_progress))]
                let untold = stack.untold.unwrap_or(0);
                #[cfg(not(all(feature = "push", feature = "listen", wz_peer_progress)))]
                let untold = 0;
                (stack.read, stack.held.len() as u32 + untold)
            });
        Some(wz_runtime_coop::session_drive::PeerCounts {
            acked,
            came: end.map_or(0, |end| end.inbox.len() as u32),
            held,
        })
    }

    // A wait of the world is its owner's, which turns the world; the stream's own takes no time,
    // and is counted.
    fn wait_readable(&self, _timeout_ms: c_int) {
        self.net.state().stream_waits += 1;
        #[cfg(feature = "push")]
        uncounted(run_beside_stream_wait);
    }

    // The peer's stack has every byte as it is written, where the test asks what a reset takes; and
    // nothing tells elsewhere.
    #[cfg(feature = "push")]
    fn holds_sent(&self) -> bool {
        let state = self.net.state();
        !state.reset_takes_unread || state.streams.get(&self.id).is_some_and(|end| end.held != 0)
    }

    // A wait on an end that takes no more writes, its own side having shut it or its stream ended,
    // ends at once, as a host's stack wakes it for the write that fails, whether the end came before
    // the wait or inside it.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        let ends = || {
            let state = self.net.state();
            state.has_room(WaitOn::Socket(self.id)) || state.takes_no_more(self.id)
        };
        if ends() {
            return (true, 0);
        }
        if timeout_us > 0 {
            run_beside_withheld_room();
            if ends() {
                return (true, 0);
            }
        }
        let clock = self.net.state().clock.clone();
        let from = clock.now_us();
        let room = self
            .net
            .spend_waiting(&[WaitOn::Socket(self.id)], timeout_us);
        (room, clock.now_us().saturating_sub(from))
    }

    // As a host's stack tells a send: an end its own side shut, or one reset, has room for the write
    // that fails; one its peer ended has none, and is told as that.
    fn wait_to_write(&self, timeout_us: u64, input: bool) -> (WriteWake, u64) {
        let clock = self.net.state().clock.clone();
        let from = clock.now_us();
        let told = || self.net.state().told_to_write(self.id, input);
        let mut woke = told();
        if woke == WriteWake::Spent && timeout_us > 0 {
            run_beside_withheld_room();
            woke = told();
        }
        if woke == WriteWake::Spent {
            let spent_us = clock.now_us().saturating_sub(from);
            let room = self.net.spend_waiting(
                &[WaitOn::Socket(self.id)],
                timeout_us.saturating_sub(spent_us),
            );
            woke = WriteWake::of_room(room);
        }
        (woke, clock.now_us().saturating_sub(from))
    }

    fn try_read_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, StreamReset> {
        let mut net = self.net.state();
        net.stream_reads += 1;
        let queued = net
            .streams
            .get(&self.id)
            .is_some_and(|end| !end.inbox.is_empty());
        if net.reset.contains(&self.id) && !queued {
            return Err(StreamReset);
        }
        Ok(net.read(self.id, buf))
    }

    fn shutdown(&self) {
        self.net.state().shut_stream(self.id);
    }

    wz_runtime_coop::with_heap_link_seams! {
        fn input_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(self.id))
        }

        fn room_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(self.id))
        }

        // The end of a connect is told as room, as a host's stack tells it.
        fn opening_wait(&self) -> Option<LinkWait> {
            self.room_wait().map(LinkWait::room)
        }

        const NAMES_OPENING: bool = true;
    }
}

impl SimStream {
    /// What waits at this end, read by a test that holds the stream shared: the world hands over
    /// bytes it holds within the call, so no read is left with a system for another to meet.
    #[cfg(all(
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(super) fn read_now(&self, buf: &mut [u8]) -> Result<Option<usize>, StreamReset> {
        // SAFETY: the read ends within this call, in which no other read of the stream runs: the
        // world's streams are reached under its one state.
        let right = unsafe { wz_runtime_coop::read_right::ReadRight::of_one_socket() };
        self.try_read_by(right, buf)
    }
}

impl Drop for SimStream {
    fn drop(&mut self) {
        if self.local.ip() == SESSION_HOST {
            run_beside_the_link_drop();
        }
        uncounted(|| self.net.state().release_stream(self.id));
    }
}

/// A stream sealed over one of the world's, as a `tls/` link's is: each read takes all the
/// connection holds, keeps it as the bytes its channel opened, and gives the link one record of them
/// at most, so what is left lies where no wait on the connection finds it. Nothing is ciphered.
#[cfg(all(
    feature = "push",
    feature = "listen",
    any(
        feature = "app-transport",
        feature = "tls-mbedtls",
        feature = "tls-rustls"
    )
))]
pub(super) struct RecordStream {
    below: SimStream,
    record: usize,
    opened: wz_host_sync::Mutex<VecDeque<u8>>,
}

#[cfg(all(
    feature = "push",
    feature = "listen",
    any(
        feature = "app-transport",
        feature = "tls-mbedtls",
        feature = "tls-rustls"
    )
))]
impl StreamSocket for RecordStream {
    type Error = StreamReset;
    type Carried = wz_runtime_coop::erased_socket::Present;

    fn lost_cause_of(StreamReset: &StreamReset) -> LostCause {
        LostCause::OsError(ECONNRESET)
    }

    fn ends(&self) -> StreamEnds<'_> {
        self.below.ends()
    }

    fn connected(&mut self) -> Result<bool, StreamReset> {
        self.below.connected()
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, StreamReset> {
        self.below.write(bytes)
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        if !self.holds_unread() {
            self.below.wait_readable(timeout_ms);
        }
    }

    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        self.below.wait_writable(timeout_us)
    }

    fn wait_to_write(&self, timeout_us: u64, input: bool) -> (WriteWake, u64) {
        self.below.wait_to_write(timeout_us, input)
    }

    fn try_read_by(
        &self,
        mut right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, StreamReset> {
        let mut opened = self.opened.lock();
        let mut ended = false;
        let mut taken = [0u8; 512];
        while let Some(read) = self.below.try_read_by(right.lend(), &mut taken)? {
            if read == 0 {
                ended = true;
                break;
            }
            uncounted(|| opened.extend(&taken[..read]));
        }
        let given = self.record.min(buf.len()).min(opened.len());
        if given == 0 {
            return Ok(ended.then_some(0));
        }
        for (into, byte) in buf.iter_mut().zip(opened.drain(..given)) {
            *into = byte;
        }
        Ok(Some(given))
    }

    fn shutdown(&self) {
        self.below.shutdown();
    }

    wz_runtime_coop::with_heap_link_seams! {
        fn input_wait(&self) -> Option<WaitOn> {
            self.below.input_wait()
        }

        fn holds_unread(&self) -> bool {
            !self.opened.lock().is_empty()
        }

        fn opening_wait(&self) -> Option<LinkWait> {
            self.below.opening_wait()
        }

        const NAMES_OPENING: bool = true;
    }
}

/// Dials [`RecordStream`]s of records of `record` bytes over the world's connections.
#[cfg(all(
    feature = "push",
    feature = "listen",
    any(
        feature = "app-transport",
        feature = "tls-mbedtls",
        feature = "tls-rustls"
    )
))]
pub(super) struct RecordDial {
    below: SimTcpDial,
    record: usize,
}

#[cfg(all(
    feature = "push",
    feature = "listen",
    any(
        feature = "app-transport",
        feature = "tls-mbedtls",
        feature = "tls-rustls"
    )
))]
impl StreamDial for RecordDial {
    type Stream = RecordStream;
    type Listener = wz_runtime_coop::stream_link::NoListen<RecordStream>;

    fn dial(&self, to: SocketAddr) -> Result<RecordStream, LinkOpenError> {
        Ok(RecordStream {
            below: self.below.dial(to)?,
            record: self.record,
            opened: wz_host_sync::Mutex::new(VecDeque::new()),
        })
    }
}

/// [`SimIpLinks`] whose `tcp/` links are sealed ([`RecordStream`]).
#[cfg(all(
    feature = "push",
    feature = "listen",
    any(
        feature = "app-transport",
        feature = "tls-mbedtls",
        feature = "tls-rustls"
    )
))]
pub(super) type SealedLinks = <<IpLinks<
    SimUdpSocket,
    RecordDial,
    NoDial,
    NoGroups,
    crate::LinkCount,
> as crate::ComposedLinks>::Closed as crate::ComposedLinks>::Drawing<SeededEntropy>;

/// The engine's own IP links over the world's datagram sockets and streams, each held by its
/// session's sink as the engine's form holds a link, read as the one type the engine composes of
/// them (`ComposedLinks::Closed`) and waited on by their owner as the host's links the engine
/// opens are (`Sim::open_ip`).
pub(super) type SimIpLinks<E = SeededEntropy> = <<IpLinks<
    SimUdpSocket,
    SimTcpDial,
    NoDial,
    NoGroups,
    crate::LinkCount,
> as crate::ComposedLinks>::Closed as crate::ComposedLinks>::Drawing<E>;

/// [`SimIpLinks`] of a platform with a resolver, which answers the hosts of `Sim::name_host`.
#[cfg(feature = "listen-host-names")]
pub(super) type SimNamedLinks = <<IpLinks<
    WorldSocket<true>,
    SimTcpDial,
    NoDial,
    NoGroups,
    crate::LinkCount,
> as crate::ComposedLinks>::Closed as crate::ComposedLinks>::Drawing<SeededEntropy>;

/// The engine a test opens over `SimIpLinks`.
pub(super) type IpEngine = Session<SimIpLinks, SetClock>;

/// What the simulation of this thread holds: its stand-ins, the bounds of the waits the session
/// asked, and how many waits in a row found the world still. A thread no simulation runs on (a
/// read task the engine started) turns nothing and records nothing.
#[derive(Default)]
struct World {
    live: Cell<bool>,
    /// Whether the datagram links placed from here on keep a timer of their stack's
    /// (`Sim::links_keep_a_timer`).
    #[cfg(wz_runtime_link_steps)]
    timed: Cell<bool>,
    /// Whether each step of a session is a read of its own (`Sim::reads_for_itself`).
    own_reads: Cell<bool>,
    /// The network of the simulation on this thread, which a socket bound here reaches.
    net: RefCell<Option<Net>>,
    stand_ins: RefCell<Vec<Weak<StandInInner>>>,
    /// The zids of the sessions the simulation opened ([`opened_on`]) and of the stand-ins it
    /// made, each read against the others' where a new one is made ([`zids_apart`]).
    session_zids: RefCell<Vec<wz_session_core::session_zid::SessionZid>>,
    stand_in_zids: RefCell<Vec<u8>>,
    /// The nodes that answer the Scouts of the scouting group (`Sim::hello_responder`).
    #[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
    responders: RefCell<Vec<Weak<ResponderInner>>>,
    waits: RefCell<Vec<AskedWait>>,
    /// Whether the peers go on beside a session's wait for room (`Sim::turns_beside_waits`).
    turns_beside: Cell<bool>,
    /// The time the world's host tells, in microseconds, where a test moves it (`Sim::host_tells`).
    host_us: Cell<Option<u64>>,
    /// How many of them were asked as the session's close told its waits it began.
    #[cfg(all(
        feature = "listen",
        feature = "liveliness",
        feature = "push",
        feature = "query",
        feature = "queryable",
        wz_window_waits,
        not(wz_told_at_once)
    ))]
    close_told: Cell<Option<usize>>,
    quiet: Cell<u32>,
    /// The draws of the schedule the seed gives the world's turns.
    draws: Cell<u64>,
    /// The waits left to pass before one turns the world.
    turn_in: Cell<u64>,
    /// What the test runs inside the next wait a stream's sender makes for room withheld.
    beside: RefCell<Option<Box<dyn FnOnce()>>>,
    /// What the test runs inside the receive that leaves a datagram end none waiting
    /// (`Sim::beside_the_last_receive`).
    beside_receive: RefCell<Option<Box<dyn FnOnce()>>>,
    /// What the test runs inside the next drop of a stream of the session's host
    /// (`Sim::beside_the_link_drop`).
    beside_drop: RefCell<Option<Box<dyn FnOnce()>>>,
    /// What the test runs inside the next pause of a put's admission retry
    /// (`Sim::beside_a_retry_pause`).
    #[cfg(all(feature = "admission-retry", feature = "listen"))]
    beside_retry_pause: RefCell<Option<Box<dyn FnOnce()>>>,
    /// What the test runs after each write a stream of the world takes bytes of
    /// (`Sim::beside_stream_writes`).
    beside_writes: RefCell<Option<Box<dyn FnMut()>>>,
    /// What the test runs inside each wait of a stream for its peer's input
    /// (`Sim::beside_stream_waits`).
    #[cfg(feature = "push")]
    beside_waits: RefCell<Option<Box<dyn FnMut()>>>,
    /// What the test runs inside each wake of an owner's set (`Sim::beside_set_wakes`).
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "std"
    ))]
    beside_set_wakes: RefCell<Option<Box<dyn FnMut()>>>,
    /// Whether the seat of a team the world drives is in a turn (`Sim::hand_team`).
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        any(
            all(
                wz_face_joins,
                feature = "connectivity",
                not(feature = "close-scope-link"),
                any(all(feature = "query", feature = "queryable"), feature = "push")
            ),
            all(
                feature = "query",
                feature = "queryable",
                feature = "push",
                feature = "std"
            )
        )
    ))]
    seat_turns: Cell<bool>,
    /// The engines handed to the world (`Sim::beside`).
    engines: RefCell<Vec<Handed>>,
    /// The steps made inside a wait of another session's call (`Sim::note_steps_inside`).
    #[cfg(all(feature = "router", debug_assertions))]
    steps_inside: RefCell<Option<Vec<LocksAround>>>,
    /// The host each engine the simulation opened is on, by where the engine lies
    /// ([`engine_key`]): where what waits for it is read.
    hosts: RefCell<BTreeMap<usize, IpAddr>>,
    /// The number the next engine handed to the world is held by.
    #[cfg(any(
        feature = "push",
        feature = "listen",
        wz_initial_final,
        all(feature = "driven-reader", wz_owners)
    ))]
    next_engine: Cell<usize>,
    /// Whether a turn is under way: a wait an engine the turn steps makes is the turn's, which
    /// goes on to the next once the step returns, so it turns nothing and is not counted.
    turning: Cell<bool>,
    /// Whether a wait at rest (`SimWaits::at_rest`) spends its bound of the clock
    /// (`Sim::spend_idle_waits`).
    spends_idle: Cell<bool>,
    /// How far the reads of the clock moved it, where the test has them move it
    /// (`Sim::move_clock_as_read`).
    #[cfg(all(feature = "push", feature = "listen"))]
    clock_moved: Cell<Option<u64>>,
    /// The time a read of the clock yet to come finds gone (`Sim::stall_at_read`).
    #[cfg(all(
        wz_group_beside,
        wz_keeps_between,
        feature = "keep-alive-after-send",
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "query-replies-with-final",
        feature = "multicast-beside-unicast"
    ))]
    stall: RefCell<Option<Stall>>,
    /// Whether a wait the test's thread makes blocks as a host's does (`Sim::waits_block`).
    blocks: Cell<bool>,
    /// Whether such a wait sleeps its bound on the search's clock too (`Sim::waits_sleep`).
    #[cfg(all(
        feature = "push",
        feature = "listen",
        feature = "lease-beside-read",
        feature = "model"
    ))]
    sleeps: Cell<bool>,
    /// The dictionary of key ids each stand-in made from here on announces ([`Sim::stand_ins_hold`]).
    #[cfg(feature = "shared-key-ids")]
    dictionary: RefCell<Option<wz_session_core::shared_key_ids::KeyIds>>,
    /// Whether the thread reads beside a test's own (`WorldOnThread::reading`).
    #[cfg(all(
        feature = "push",
        feature = "listen",
        feature = "lease-beside-read",
        feature = "read-team",
        feature = "model"
    ))]
    apart: Cell<bool>,
    /// How many datagrams the world's links lent (`Sim::lends`).
    lends: Cell<usize>,
    /// Whether a session holds a datagram of a link of the world now (`link_lends`).
    lending: Cell<bool>,
    /// How many datagrams the world's links were asked to read on from (`Sim::read_ons`).
    read_ons: Cell<usize>,
    /// What the test runs inside the first such wait once its moment holds
    /// (`Sim::beside_idle_wait`).
    beside_idle: RefCell<Option<IdleHook>>,
    /// The owners a pool the world drives made and handed to it (`Sim::hand_team`), each with
    /// the pool that made it, not yet taken by the turn of the session whose faces they own.
    #[cfg(all(wz_owners, feature = "driven-reader"))]
    owners_made: RefCell<Vec<(PoolKey, Box<dyn DrivenOwner>)>>,
    /// The pool the sessions of a search's run give their faces to ([`owned_in_the_search`]).
    #[cfg(all(wz_owners, feature = "threads", feature = "model"))]
    searched_pool: Cell<Option<&'static crate::engine::owners::OwnerPool>>,
}

/// The pool a team of the world's owners was made by (`Sim::team_pool`), by where it lies: each
/// team's pool is its own and lasts as long as the program.
#[cfg(all(wz_owners, feature = "driven-reader"))]
type PoolKey = usize;

/// Hand an owner the pool `pool` made to this thread's world, which turns it from the next turn
/// of the session whose read it serves (`Sim::hand_team`): the driver of the pools of the
/// world's teams.
#[cfg(all(wz_owners, feature = "driven-reader"))]
fn owner_made(pool: PoolKey, owner: Box<dyn DrivenOwner>) {
    WORLD.with(|world| world.owners_made.borrow_mut().push((pool, owner)));
}

/// The owners the pool `pool` made that no turn took yet, taken out of the world's list: a
/// team takes its own pool's alone, so a close of its session waits for none another team holds.
#[cfg(all(wz_owners, feature = "driven-reader"))]
pub(super) fn owners_made_by(pool: PoolKey) -> Vec<Box<dyn DrivenOwner>> {
    WORLD.with(|world| {
        let mut made = world.owners_made.borrow_mut();
        let (ours, others): (Vec<_>, Vec<_>) = core::mem::take(&mut *made)
            .into_iter()
            .partition(|&(by, _)| by == pool);
        *made = others;
        ours.into_iter().map(|(_, owner)| owner).collect()
    })
}

/// Whether a datagram of a link of this thread's world is held by its session now: what a callback
/// asks to know that the bytes it is handed lie in the link still.
#[cfg(all(feature = "queryable", any(feature = "push", feature = "query")))]
pub(super) fn link_lends() -> bool {
    WORLD.with(|world| world.lending.get())
}

/// [`Sim::lends`] with no hold of the simulation, for a callback.
#[cfg(all(feature = "push", feature = "queryable"))]
pub(super) fn links_lent() -> usize {
    WORLD.with(|world| world.lends.get())
}

/// [`Sim::beside_idle_wait`] with no hold of the simulation, for the world of this thread: what a
/// hook running inside a wait at rest sets for a later one, the hook it ran as taken already.
pub(super) fn beside_a_later_idle_wait(
    when: impl Fn() -> bool + 'static,
    run: impl FnOnce() + 'static,
) {
    WORLD.with(|world| {
        *world.beside_idle.borrow_mut() = Some(IdleHook {
            when: Box::new(when),
            run: Box::new(run),
        });
    });
}

/// The hook the test set for a wait at rest (`Sim::beside_idle_wait`), taken where its moment
/// holds: what the wait runs.
fn idle_hook_due() -> Option<Box<dyn FnOnce()>> {
    WORLD.with(|world| {
        let mut held = world.beside_idle.borrow_mut();
        if held.as_ref().is_some_and(|hook| (hook.when)()) {
            held.take().map(|hook| hook.run)
        } else {
            None
        }
    })
}

/// What a test runs inside a wait at rest (`SimWaits::at_rest`, `Sim::beside_idle_wait`):
/// `run`, once `when` holds.
struct IdleHook {
    when: Box<dyn Fn() -> bool>,
    run: Box<dyn FnOnce()>,
}

impl World {
    /// The network of the simulation on this thread: a socket of the world is bound, and its
    /// stack waits, on the thread a simulation runs on.
    fn net(&self) -> Net {
        self.net
            .borrow()
            .clone()
            .expect("a socket of the world is bound on the thread of a simulation")
    }

    fn asked(&self, timeout_us: u64, inputs: usize) {
        if self.live.get() && !self.turning.get() {
            self.waits.borrow_mut().push(AskedWait {
                bound_us: timeout_us,
                inputs,
            });
        }
    }

    fn waited(&self, progress: bool) {
        if self.turning.get() {
            return;
        }
        if !self.live.get() || progress {
            self.quiet.set(0);
            return;
        }
        let quiet = self.quiet.get().saturating_add(1);
        self.quiet.set(quiet);
        assert!(
            quiet < QUIET_WAITS,
            "the session waited {QUIET_WAITS} times on a world that never moved"
        );
    }

    fn moved(&self) {
        self.quiet.set(0);
    }

    /// A draw of the schedule below `below`, which is at least one.
    fn draw(&self, below: u64) -> u64 {
        let mut draws = self.draws.get();
        let drawn = splitmix(&mut draws) % below.max(1);
        self.draws.set(draws);
        drawn
    }

    /// Whether a wait made now turns the world: one does once the waits the schedule let pass
    /// since the last have passed, and the schedule then draws how many pass before the next. A
    /// thread no simulation runs on has nothing to turn.
    fn turns_now(&self) -> bool {
        if !self.live.get() {
            return true;
        }
        let left = self.turn_in.get();
        if left > 0 {
            self.turn_in.set(left - 1);
            return false;
        }
        self.turn_in.set(self.draw(MOST_DEFERRED_WAITS + 1));
        true
    }
}

std::thread_local! {
    static WORLD: World = World::default();
}

/// An engine handed to the world (`Sim::beside`): the number its hold goes by, its step, and
/// whether it rests ([`engine_rests`]).
struct Handed {
    #[cfg(any(
        feature = "push",
        feature = "listen",
        wz_initial_final,
        all(feature = "driven-reader", wz_owners),
        all(feature = "handshake-offer", feature = "negotiated-axes")
    ))]
    id: usize,
    step: Rc<dyn Fn()>,
    /// Which locks are the engine's own, by address (`Session::owns_lock`).
    #[cfg(debug_assertions)]
    owns: OwnsLock,
    rests: Rc<dyn Fn() -> bool>,
}

/// Whether the lock at an address is one of an engine's own.
#[cfg(debug_assertions)]
pub(super) type OwnsLock = Rc<dyn Fn(usize) -> bool>;

/// Record that `engine` was opened on `host` ([`host_of`]); the record is the world's.
pub(super) fn opened_on<L: CoopLinks + 'static, Abi: wz_capi_port::EngineCallbacks>(
    engine: &Session<L, SetClock, Abi>,
    host: IpAddr,
) {
    #[cfg(all(wz_owners, feature = "threads", feature = "model"))]
    owned_in_the_search(engine);
    let zid = engine.session_zid();
    uncounted(|| {
        WORLD.with(|world| {
            for stand_in in world.stand_in_zids.borrow().iter() {
                zids_apart(&zid, *stand_in);
            }
            world.session_zids.borrow_mut().push(zid);
            world.hosts.borrow_mut().insert(engine_key(engine), host);
        });
    });
}

/// [`zids_apart`] of the session `config` opens and each stand-in of the simulation, read
/// before the open dials: a stand-in that is the session's own node would refuse the session's
/// Init, and the open would fail for a reason it does not name.
fn opening(config: &super::Stated) {
    let Some(zid) = config.asks.zid.as_deref() else {
        return;
    };
    WORLD.with(|world| {
        for stand_in in world.stand_in_zids.borrow().iter() {
            zids_apart(zid, *stand_in);
        }
    });
}

/// Panics where a test makes a stand-in the node `session` is (four bytes of `stand_in`): a
/// node refuses an Init that carries its own zid (`DriverLoopOutcome::InitOfOwnZid`), so the two
/// never hold a face and the test reads only what never arrives.
fn zids_apart(session: &[u8], stand_in: u8) {
    assert!(
        session != [stand_in; 4],
        "stand-in zid equals the session's: the session refuses Init of its own zid \
         ({session:02x?})"
    );
}

/// The key the world knows an engine by: where it lies, which its holds share.
fn engine_key<L: CoopLinks + 'static, Abi: wz_capi_port::EngineCallbacks>(
    engine: &Session<L, SetClock, Abi>,
) -> usize {
    core::ptr::from_ref(engine).cast::<()>() as usize
}

/// The host `engine` was opened on by this thread's simulation.
fn host_of<L: CoopLinks + 'static>(engine: &Session<L, SetClock>) -> IpAddr {
    WORLD
        .with(|world| world.hosts.borrow().get(&engine_key(engine)).copied())
        .expect("an engine the world reads was opened by its simulation")
}

/// Whether `engine`, on `host` of `net`, rests: it holds no input its next step takes at once
/// (`Session::holds_input`), its links owe their stacks no write (`Session::owes_write`),
/// and nothing waits for it at its host (`Net::waiting_on`).
fn engine_rests<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    net: &Net,
    host: IpAddr,
) -> bool {
    unseen(engine, || !engine.holds_input() && !engine.owes_write()) && net.waiting_on(host) == 0
}

/// `look`, a look of the world's at `engine`, left out of the session's counts of its own
/// work: the takes of the session's lock it made (a group's input is read under it,
/// `Session::groups_hold_input`) are no work of the session's, and a host's session is never
/// looked at so. The world turns on one thread, so nothing of the session runs beside the look.
fn unseen<L: CoopLinks + 'static, T>(engine: &Session<L, SetClock>, look: impl FnOnce() -> T) -> T {
    let takes = &engine.takes;
    let core = takes.core.load(Ordering::Relaxed);
    #[cfg(feature = "std")]
    let sites = takes.track_sites.swap(false, Ordering::Relaxed);
    let seen = look();
    takes.core.store(core, Ordering::Relaxed);
    #[cfg(feature = "std")]
    takes.track_sites.store(sites, Ordering::Relaxed);
    seen
}

/// A wait a session asked of its links, as the world records it (`Sim::take_asked_waits`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AskedWait {
    /// The bound it was asked with, in microseconds of the session's clock.
    pub(super) bound_us: u64,
    /// How many inputs the one wait names: each link's, each port's, each group's.
    pub(super) inputs: usize,
}

/// What a turn of the world turns: a stand-in, or an engine handed to the world.
enum Turned {
    StandIn(Rc<StandInInner>),
    #[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
    Responder(Rc<ResponderInner>),
    Engine {
        step: Rc<dyn Fn()>,
        #[cfg(debug_assertions)]
        owns: OwnsLock,
    },
}

/// The locks the thread held around a step of the world: whether each mark names its lock, and
/// where each named lock lies.
#[cfg(all(feature = "router", debug_assertions))]
pub(super) type LocksAround = (bool, Vec<usize>);

/// Step a session the world turns. Inside a wait of another session's call the step stands for one
/// another thread of the program makes, so it runs with the marks of the locks that call holds set
/// aside (`RankHeld::on_another_thread`): the marks are the thread's, and a step made on the
/// thread of the wait would be failed for the order of two sessions' locks, which have none. Where
/// one of the locks is the stepped session's, or a mark names none, the marks stay and the step is
/// checked under them.
fn step_turned(step: &dyn Fn(), #[cfg(debug_assertions)] owns: &OwnsLock) {
    #[cfg(debug_assertions)]
    {
        use wz_runtime_coop::sync::RankHeld;
        let mut held = Vec::new();
        let named = RankHeld::each_lock_held(|at| held.push(at));
        #[cfg(feature = "router")]
        WORLD.with(|world| {
            if let Some(noted) = world.steps_inside.borrow_mut().as_mut() {
                noted.push((named, held.clone()));
            }
        });
        if named && !held.is_empty() && !held.iter().any(|&at| owns(at)) {
            return RankHeld::on_another_thread(step);
        }
    }
    step();
}

/// Turn every stand-in of this thread's world and step every engine handed to it once, bounded at
/// nothing: whether any of them moved. An engine moved when the network did while it stepped.
fn turn_world() -> bool {
    let (mut turned, net) = WORLD.with(|world| {
        let mut turned: Vec<Turned> = world
            .stand_ins
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .map(Turned::StandIn)
            .collect();
        #[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
        turned.extend(
            world
                .responders
                .borrow()
                .iter()
                .filter_map(Weak::upgrade)
                .map(Turned::Responder),
        );
        turned.extend(world.engines.borrow().iter().map(|handed| Turned::Engine {
            step: Rc::clone(&handed.step),
            #[cfg(debug_assertions)]
            owns: Rc::clone(&handed.owns),
        }));
        (turned, world.net.borrow().clone())
    });
    // The schedule draws which of them turns first.
    let first = WORLD.with(|world| world.draw(turned.len() as u64));
    turned.rotate_left(usize::try_from(first).unwrap_or(0));
    let was_turning = WORLD.with(|world| world.turning.replace(true));
    let mut moved = net.as_ref().is_some_and(|net| net.state().answer_opening());
    #[cfg(wz_owes_answers)]
    if let Some(net) = &net {
        uncounted(|| net.state().read_full_stack());
    }
    for one in &turned {
        moved |= match one {
            Turned::StandIn(stand_in) => stand_in.turn(),
            #[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
            Turned::Responder(responder) => responder.turn(),
            Turned::Engine {
                step,
                #[cfg(debug_assertions)]
                owns,
            } => {
                let before = net.as_ref().map(Net::moves);
                step_turned(
                    &**step,
                    #[cfg(debug_assertions)]
                    owns,
                );
                net.as_ref().map(Net::moves) != before
            }
        };
    }
    WORLD.with(|world| world.turning.set(was_turning));
    moved
}

/// What of this thread's world does not rest: the engines handed to it, and its stand-ins
/// ([`StandInInner::rests`]).
#[derive(Debug, Default, PartialEq, Eq)]
struct Restless {
    engines: usize,
    stand_ins: usize,
    #[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
    responders: usize,
}

/// What of this thread's world does not rest ([`Restless`]); its work is the world's.
fn restless() -> Restless {
    uncounted(|| {
        let (engines, stand_ins) = WORLD.with(|world| {
            let engines: Vec<Rc<dyn Fn() -> bool>> = world
                .engines
                .borrow()
                .iter()
                .map(|handed| Rc::clone(&handed.rests))
                .collect();
            let stand_ins: Vec<Rc<StandInInner>> = world
                .stand_ins
                .borrow()
                .iter()
                .filter_map(Weak::upgrade)
                .collect();
            (engines, stand_ins)
        });
        #[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
        let responders: Vec<Rc<ResponderInner>> = WORLD.with(|world| {
            world
                .responders
                .borrow()
                .iter()
                .filter_map(Weak::upgrade)
                .collect()
        });
        Restless {
            engines: engines.iter().filter(|rests| !rests()).count(),
            stand_ins: stand_ins
                .iter()
                .filter(|stand_in| !stand_in.rests())
                .count(),
            #[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
            responders: responders
                .iter()
                .filter(|responder| !responder.rests())
                .count(),
        }
    })
}

/// Whether this thread's world rests: every engine handed to it, every stand-in and every node
/// that answers Scouts.
fn world_rests() -> bool {
    restless() == Restless::default()
}

/// One simulation: its network, its clock and its seed. Made at the start of a test, on the
/// test's thread, which its world is.
pub(super) struct Sim {
    net: Net,
    clock: SetClock,
    seed: u64,
    /// What the sessions it opens reserve their arenas from.
    memory: crate::arena::AnyMemory,
}

impl Sim {
    /// A simulation of `seed`, its clock at zero and nothing bound.
    pub(super) fn new(seed: u64) -> Self {
        let handed = WORLD.with(|world| {
            world.live.set(true);
            world.own_reads.set(false);
            world.stand_ins.borrow_mut().clear();
            world.session_zids.borrow_mut().clear();
            world.stand_in_zids.borrow_mut().clear();
            #[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
            world.responders.borrow_mut().clear();
            world.waits.borrow_mut().clear();
            world.turns_beside.set(false);
            world.host_us.set(None);
            #[cfg(all(
                feature = "listen",
                feature = "liveliness",
                feature = "push",
                feature = "query",
                feature = "queryable",
                wz_window_waits,
                not(wz_told_at_once)
            ))]
            world.close_told.set(None);
            world.quiet.set(0);
            world.draws.set(seed ^ SCHEDULE_STREAM);
            world.turn_in.set(0);
            world.beside.borrow_mut().take();
            world.beside_receive.borrow_mut().take();
            world.beside_drop.borrow_mut().take();
            world.turning.set(false);
            world.hosts.borrow_mut().clear();
            world.spends_idle.set(false);
            #[cfg(all(feature = "push", feature = "listen"))]
            world.clock_moved.set(None);
            world.blocks.set(false);
            #[cfg(all(
                feature = "push",
                feature = "listen",
                feature = "lease-beside-read",
                feature = "model"
            ))]
            world.sleeps.set(false);
            #[cfg(feature = "shared-key-ids")]
            world.dictionary.borrow_mut().take();
            world.lends.set(0);
            world.lending.set(false);
            world.read_ons.set(0);
            #[cfg(all(feature = "router", debug_assertions))]
            drop(world.steps_inside.take());
            (world.engines.take(), world.beside_idle.borrow_mut().take())
        });
        // Let go of outside the world: an engine a test before left handed to it closes its links.
        drop(handed);
        #[cfg(all(wz_owners, feature = "driven-reader"))]
        drop(WORLD.with(|world| world.owners_made.take()));
        // What a refused send before this world was noted by, which no door took: a build of one thread
        // keeps it across the tests, each on a thread of its own.
        #[cfg(feature = "call-cause")]
        {
            wz_session_core::write_failure::forget();
            let _ = wz_session_core::write_failure::refusal();
        }
        let net = Net::default();
        WORLD.with(|world| *world.net.borrow_mut() = Some(net.clone()));
        let clock = net.state().clock.clone();
        Self {
            net,
            clock,
            seed,
            memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
        }
    }

    /// [`Self::new`] of a run of a search, whose sessions' arenas are the system's fresh pages, as a
    /// host ABI's are (`crate::arena::HostPages`): an open writes the rows it uses alone, where
    /// over the allocator's bytes it writes those of every link the build admits, in each of a
    /// search's hundreds of runs.
    #[cfg(all(feature = "threads", feature = "model"))]
    fn searched(seed: u64) -> Self {
        let mut sim = Self::new(seed);
        sim.memory = crate::arena::AnyMemory::of(&crate::arena::HostPages);
        sim
    }

    /// What a session of the world is laid out over.
    fn storage(&self) -> crate::arena::OpenStorage<crate::arena::NoRegions> {
        crate::arena::OpenStorage {
            memory: self.memory,
            plan: crate::arena::PlanFrom::config(),
        }
    }

    /// Have each stand-in made from here on hold `ids`, as its handshake announces: a node of the
    /// deployment that names keys by them, and not a stock one.
    #[cfg(all(
        feature = "shared-key-ids",
        any(
            wz_push_runs,
            all(
                feature = "listen",
                feature = "query",
                feature = "queryable",
                feature = "threads"
            ),
            all(
                feature = "push",
                feature = "listen",
                feature = "declare",
                any(
                    not(wz_told_at_once),
                    all(feature = "query", feature = "queryable", feature = "liveliness-get")
                )
            )
        )
    ))]
    pub(super) fn stand_ins_hold(&self, ids: wz_session_core::shared_key_ids::KeyIds) {
        WORLD.with(|world| *world.dictionary.borrow_mut() = Some(ids));
    }

    /// A client's config that dials the stand-in's address and redials none.
    pub(super) fn config(&self) -> crate::tests::Stated {
        client_config().dial(vec![format!("udp/{STAND_IN_AT}")])
    }

    /// [`Self::config`] over a stream, dialling [`Self::stream_stand_in`]: a link that brings each
    /// message once, over which a peer that declared nothing and said so holds writes back.
    #[cfg(any(feature = "push", wz_initial_final))]
    pub(super) fn stream_config(&self) -> crate::tests::Stated {
        client_config().dial(vec![format!("tcp/{STAND_IN_AT}")])
    }

    /// The router stand-in [`Self::stream_config`] dials, which holds no subscriber.
    #[cfg(feature = "push")]
    pub(super) fn stream_stand_in(&self) -> StandIn {
        self.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None)
    }

    /// The session `config` opens on the simulated network, on the simulation's clock, its
    /// entropy the seed's. The open's waits turn the world, so a stand-in answers its handshake.
    pub(super) fn open(&self, config: crate::tests::Stated) -> EngineHold<SimEngine> {
        let policy = crate::engine::resolve_policy(&config);
        self.open_under(config, policy)
    }

    /// [`Self::open`] under `policy`, the snapshot of the session's policies a test selected.
    pub(super) fn open_under(
        &self,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> EngineHold<SimEngine> {
        opening(&config);
        let engine =
            Session::open_stated_under(self.links(), self.clock(), self.entropy(), config, policy)
                .expect("the session opens");
        opened_on(&engine, SESSION_HOST);
        engine
    }

    /// [`Self::open_under`], the session's block the host's fresh pages, as a host ABI reserves it:
    /// the open writes the pages it uses and no other, where over the allocator it writes the whole
    /// block zero first. For a test that opens a world for each of many cases.
    #[cfg(feature = "replay-cache")]
    pub(super) fn open_on_fresh_pages(
        &self,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> EngineHold<SimEngine> {
        opening(&config);
        let engine = Session::open_made_in(
            self.links(),
            self.clock(),
            self.entropy(),
            config,
            policy,
            crate::OpenKeyIds::none(),
            crate::arena::OpenStorage {
                memory: crate::arena::AnyMemory::of(&crate::arena::HostPages),
                plan: crate::arena::PlanFrom::config(),
            },
        )
        .expect("the session opens");
        opened_on(&engine, SESSION_HOST);
        engine
    }

    /// [`Self::open`] of `config` whose links read the statements `statements`.
    #[cfg(feature = "link-tasks")]
    pub(super) fn open_stating(
        &self,
        config: crate::tests::Stated,
        statements: wz_session_core::link_settings::LinkStatements,
    ) -> EngineHold<SimEngine> {
        let policy = crate::engine::resolve_policy(&config);
        self.open_stating_under(config, statements, policy)
    }

    /// [`Self::open_stating`] under `policy`.
    #[cfg(feature = "link-tasks")]
    pub(super) fn open_stating_under(
        &self,
        config: crate::tests::Stated,
        statements: wz_session_core::link_settings::LinkStatements,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> EngineHold<SimEngine> {
        opening(&config);
        let engine = Session::open_made_in(
            self.links(),
            self.clock(),
            self.entropy(),
            config.stating(statements),
            policy,
            crate::OpenKeyIds::none(),
            self.storage(),
        )
        .expect("the session opens");
        opened_on(&engine, SESSION_HOST);
        engine
    }

    /// [`Self::open_under`] holding the key ids `key_ids` names (`Session::open_made_in`):
    /// a session whose link to the stand-in may take a key-wire form apart from the session's.
    #[cfg(feature = "keyexpr-declare-on-use")]
    pub(super) fn open_keyed_under(
        &self,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
        key_ids: crate::OpenKeyIds,
    ) -> EngineHold<SimEngine> {
        opening(&config);
        let engine = Session::open_made_in(
            self.links(),
            self.clock(),
            self.entropy(),
            config,
            policy,
            key_ids,
            self.storage(),
        )
        .expect("the session opens");
        opened_on(&engine, SESSION_HOST);
        engine
    }

    /// [`Self::open`] taken only as far as its first dial (`OpenUntil::DialBegun`): nothing is
    /// waited for and the world is not turned, so the handshake is left to the steps the test makes.
    pub(super) fn open_begun(&self, config: crate::tests::Stated) -> EngineHold<SimEngine> {
        let policy = crate::engine::resolve_policy(&config);
        self.open_begun_under(config, policy)
    }

    /// [`Self::open_begun`] under `policy`.
    pub(super) fn open_begun_under(
        &self,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> EngineHold<SimEngine> {
        self.begun_over(SESSION_HOST, self.links(), config, policy)
    }

    /// [`Self::open_begun`] on links bound to the session's host, under
    /// `tests::delivering_locally`: a session its program drives whose own get reaches its own
    /// queryables.
    #[cfg(feature = "local-queryable")]
    pub(super) fn open_delivering_begun(
        &self,
        config: crate::tests::Stated,
    ) -> EngineHold<IpEngine> {
        let policy = super::delivering_locally(&config);
        self.begun_over(SESSION_HOST, self.ip_links(SESSION_HOST), config, policy)
    }

    /// [`Self::open_ip_begun`] on `host`, under `policy`: one node of a world of several, whose
    /// open waits for none of the others.
    #[cfg(any(
        all(
            feature = "listen",
            feature = "query",
            feature = "queryable",
            feature = "threads"
        ),
        all(feature = "std", feature = "push", feature = "declare")
    ))]
    pub(super) fn open_ip_begun_on(
        &self,
        host: IpAddr,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> EngineHold<IpEngine> {
        self.begun_over(host, self.ip_links(host), config, policy)
    }

    /// The session [`Self::open_begun`] opens, on `host`, over `links` and under `policy`.
    fn begun_over<L>(
        &self,
        host: IpAddr,
        links: L,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> EngineHold<Session<L, SetClock>>
    where
        L: CoopLinks + crate::LinksEntropy<Source = SeededEntropy> + 'static,
    {
        opening(&config);
        use crate::open_source::OpenSource;
        let storage = self.storage();
        let engine = config
            .open_with(|input| {
                Session::assemble(
                    links,
                    self.clock(),
                    self.entropy_on(host),
                    input,
                    policy,
                    crate::OpenKeyIds::none(),
                    storage,
                )
            })
            .and_then(|engine| Session::open_assembled_until(engine, crate::OpenUntil::DialBegun))
            .expect("the session opens");
        opened_on(&engine, host);
        engine
    }

    /// The session `config` makes on the simulated network with none of its links opened, as the
    /// ABI makes one it holds back to the program's start (`Prepared::hold_links_to_start`).
    pub(super) fn assembled(&self, config: crate::tests::Stated) -> EngineHold<SimEngine> {
        let policy = crate::engine::resolve_policy(&config);
        self.assembled_under(config, policy)
    }

    /// [`Self::assembled`] under `policy`, the snapshot of the session's policies a test selected.
    pub(super) fn assembled_under(
        &self,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> EngineHold<SimEngine> {
        self.assembled_over(self.links(), config, policy)
    }

    /// [`Self::assembled`] over the IP links the engine's own stack makes on the world's sockets,
    /// which lie where the session's memory gives them a place.
    #[cfg(any(
        all(feature = "push", feature = "listen"),
        all(
            feature = "query",
            feature = "declaration-refusal-excludes",
            not(wz_told_at_once)
        )
    ))]
    pub(super) fn assembled_ip(&self, config: crate::tests::Stated) -> EngineHold<IpEngine> {
        let policy = crate::engine::resolve_policy(&config);
        self.assembled_ip_under(config, policy)
    }

    /// [`Self::assembled_ip`] under `policy`.
    #[cfg(any(
        all(feature = "push", feature = "listen"),
        all(
            feature = "query",
            feature = "declaration-refusal-excludes",
            not(wz_told_at_once)
        )
    ))]
    pub(super) fn assembled_ip_under(
        &self,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> EngineHold<IpEngine> {
        self.assembled_over(self.ip_links(SESSION_HOST), config, policy)
    }

    /// [`Self::assembled_ip`] whose links are sealed in records of `record` bytes
    /// ([`RecordStream`]).
    #[cfg(all(
        feature = "push",
        feature = "listen",
        any(
            feature = "app-transport",
            feature = "tls-mbedtls",
            feature = "tls-rustls"
        )
    ))]
    pub(super) fn assembled_sealed(
        &self,
        config: crate::tests::Stated,
        record: usize,
    ) -> EngineHold<Session<SealedLinks, SetClock>> {
        let policy = crate::engine::resolve_policy(&config);
        let dial = RecordDial {
            below: SimTcpDial::on(SESSION_HOST),
            record,
        };
        let links: SealedLinks = IpLinks::new(SESSION_HOST, dial)
            .counted_by::<crate::LinkCount>()
            .waited_by_owner()
            .closed()
            .drawing();
        self.assembled_over(links, config, policy)
    }

    /// The session `config` makes over `links` under `policy`, none of its links opened.
    fn assembled_over<L>(
        &self,
        links: L,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> EngineHold<Session<L, SetClock>>
    where
        L: CoopLinks + crate::LinksEntropy<Source = SeededEntropy> + 'static,
    {
        opening(&config);
        use crate::open_source::OpenSource;
        let storage = self.storage();
        let engine = config
            .open_with(|input| {
                Session::assemble(
                    links,
                    self.clock(),
                    self.entropy(),
                    input,
                    policy,
                    crate::OpenKeyIds::none(),
                    storage,
                )
            })
            .expect("the session is made");
        opened_on(&engine, SESSION_HOST);
        engine
    }

    /// [`Self::open`] over links whose dials meet what `dials` plans, on the simulation's clock:
    /// the open's own dial meets the plan as it stands when the open is made.
    pub(super) fn open_dialling(
        &self,
        config: crate::tests::Stated,
        dials: &Dials,
    ) -> EngineHold<DialEngine> {
        opening(&config);
        let engine =
            Session::open_stated(self.dial_links(dials), self.clock(), self.entropy(), config)
                .expect("the session opens");
        opened_on(&engine, SESSION_HOST);
        engine
    }

    /// [`Self::open_dialling`] of a session several threads read at once (`concurrent-reads`).
    #[cfg(all(wz_leaders, feature = "model"))]
    pub(super) fn open_dialling_read_by_several(
        &self,
        config: crate::tests::Stated,
        dials: &Dials,
    ) -> EngineHold<DialEngine> {
        opening(&config);
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_concurrent_reads(wz_session_core::policy::ConcurrentReads::On)
            .expect("a build carrying concurrent-reads admits it on");
        let engine = Session::open_stated_under(
            self.dial_links(dials),
            self.clock(),
            self.entropy(),
            config,
            policy,
        )
        .expect("the session opens");
        opened_on(&engine, SESSION_HOST);
        engine
    }

    /// [`Self::open_dialling`] of `config` whose links read the statements `statements`.
    #[cfg(feature = "link-times")]
    pub(super) fn open_dialling_stating(
        &self,
        config: crate::tests::Stated,
        statements: wz_session_core::link_settings::LinkStatements,
        dials: &Dials,
    ) -> Result<EngineHold<DialEngine>, crate::OpenError> {
        let policy = crate::engine::resolve_policy(&config);
        self.open_dialling_under(config, statements, policy, dials)
    }

    /// [`Self::open_dialling_stating`] under `policy`, the snapshot of the session's policies a test
    /// selected.
    #[cfg(feature = "link-times")]
    pub(super) fn open_dialling_under(
        &self,
        config: crate::tests::Stated,
        statements: wz_session_core::link_settings::LinkStatements,
        policy: wz_session_core::policy::SessionPolicy,
        dials: &Dials,
    ) -> Result<EngineHold<DialEngine>, crate::OpenError> {
        opening(&config);
        let engine = Session::open_made_in(
            self.dial_links(dials),
            self.clock(),
            self.entropy(),
            config.stating(statements),
            policy,
            crate::OpenKeyIds::none(),
            self.storage(),
        )?;
        opened_on(&engine, SESSION_HOST);
        Ok(engine)
    }

    /// The session `config` opens over the engine's own IP links on the world's sockets, bound on
    /// the session's host, on the simulation's clock, its entropy the seed's: the session whose
    /// links lend the buffers and slots its arena gives them, as a session on a host does.
    pub(super) fn open_ip(&self, config: crate::tests::Stated) -> EngineHold<IpEngine> {
        self.open_ip_on(SESSION_HOST, config)
    }

    /// [`Self::open_ip`] on `host`: a further session of the world, on links bound there, its
    /// entropy the seed's for that host (`Self::entropy_on`). Its open's waits turn the world, so
    /// a session it dials answers its handshake once the test hands that one to the world
    /// (`Self::beside`).
    pub(super) fn open_ip_on(
        &self,
        host: IpAddr,
        config: crate::tests::Stated,
    ) -> EngineHold<IpEngine> {
        let policy = crate::engine::resolve_policy(&config);
        self.open_ip_keyed(host, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens")
    }

    /// [`Self::open_ip`] of `config` whose links read the statements `statements`.
    #[cfg(all(
        feature = "link-settings",
        any(
            feature = "push",
            all(
                feature = "listen",
                feature = "query",
                feature = "queryable",
                feature = "threads",
                feature = "link-times"
            )
        )
    ))]
    pub(super) fn open_ip_stating(
        &self,
        config: crate::tests::Stated,
        statements: wz_session_core::link_settings::LinkStatements,
    ) -> EngineHold<IpEngine> {
        opening(&config);
        let policy = crate::engine::resolve_policy(&config);
        let engine = Session::open_made_in(
            self.ip_links(SESSION_HOST),
            self.clock(),
            self.entropy_on(SESSION_HOST),
            config.stating(statements),
            policy,
            crate::OpenKeyIds::none(),
            self.storage(),
        )
        .expect("the session opens");
        opened_on(&engine, SESSION_HOST);
        engine
    }

    /// [`Self::open_ip`] under `policy`, the snapshot of the session's policies a test selected.
    #[cfg(any(
        feature = "push",
        feature = "link-sets",
        wz_owes_answers,
        all(
            feature = "listen",
            feature = "query",
            feature = "queryable",
            feature = "local-queryable"
        )
    ))]
    pub(super) fn open_ip_under(
        &self,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> EngineHold<IpEngine> {
        self.open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens")
    }

    /// [`Self::open_ip`] under `tests::delivering_locally`: a session whose own put and get reach
    /// its own subscribers and queryables.
    #[cfg(any(feature = "local-subscriber", feature = "local-queryable"))]
    pub(super) fn open_delivering(&self) -> EngineHold<IpEngine> {
        self.open_delivering_on(SESSION_HOST, self.config())
    }

    /// [`Self::open_delivering`] on `host`, of `config`.
    #[cfg(any(feature = "local-subscriber", feature = "local-queryable"))]
    pub(super) fn open_delivering_on(
        &self,
        host: IpAddr,
        config: crate::tests::Stated,
    ) -> EngineHold<IpEngine> {
        let policy = super::delivering_locally(&config);
        self.open_ip_keyed(host, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens")
    }

    /// [`Self::open_ip_on`] under `policy`, holding the key ids `key_ids` names
    /// (`Session::open_made_in`): its answer handed back, so a test holds an open to its
    /// refusal as well as to the session it opens.
    pub(super) fn open_ip_keyed(
        &self,
        host: IpAddr,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
        key_ids: crate::OpenKeyIds,
    ) -> Result<EngineHold<IpEngine>, crate::OpenError> {
        self.open_over(self.ip_links(host), host, config, policy, key_ids)
    }

    /// [`Self::open_ip_keyed`] over `links`, made of the world's sockets on `host`.
    pub(super) fn open_over<L>(
        &self,
        links: L,
        host: IpAddr,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
        key_ids: crate::OpenKeyIds,
    ) -> Result<EngineHold<Session<L, SetClock>>, crate::OpenError>
    where
        L: CoopLinks + crate::LinksEntropy<Source = SeededEntropy> + 'static,
    {
        self.open_over_as(links, host, config, policy, key_ids)
    }

    /// [`Self::open_ip`] over the callbacks `Abi`, under the policy its config resolves to.
    #[cfg(all(feature = "threads", feature = "model", feature = "push"))]
    pub(super) fn open_ip_as<Abi: wz_capi_port::EngineCallbacks>(
        &self,
    ) -> EngineHold<Session<SimIpLinks, SetClock, Abi>> {
        let config = self.config();
        let policy = crate::engine::resolve_policy(&config);
        let links = self.ip_links(SESSION_HOST);
        self.open_over_as(
            links,
            SESSION_HOST,
            config,
            policy,
            crate::OpenKeyIds::none(),
        )
        .expect("the session opens")
    }

    /// [`Self::open_over`] over the callbacks `Abi`.
    fn open_over_as<L, Abi: wz_capi_port::EngineCallbacks>(
        &self,
        links: L,
        host: IpAddr,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
        key_ids: crate::OpenKeyIds,
    ) -> Result<EngineHold<Session<L, SetClock, Abi>>, crate::OpenError>
    where
        L: CoopLinks + crate::LinksEntropy<Source = SeededEntropy> + 'static,
    {
        opening(&config);
        Session::open_made_in(
            links,
            self.clock(),
            self.entropy_on(host),
            config,
            policy,
            key_ids,
            self.storage(),
        )
        .inspect(|engine| opened_on(engine, host))
    }

    /// [`Self::open_ip`] taken only as far as its first dial (`OpenUntil::DialBegun`): a session
    /// its program drives over the world's streams, whose handshake the test's steps bring up and
    /// whose links are given room by those steps alone.
    #[cfg(any(
        all(feature = "link-times", feature = "listen"),
        all(
            feature = "push",
            any(
                feature = "app-transport",
                all(feature = "listen", feature = "threads", feature = "model")
            )
        )
    ))]
    pub(super) fn open_ip_begun(&self, config: crate::tests::Stated) -> EngineHold<IpEngine> {
        let policy = crate::engine::resolve_policy(&config);
        self.begun_over(SESSION_HOST, self.ip_links(SESSION_HOST), config, policy)
    }

    /// [`Self::open_ip_begun`] over `links`: a session its program drives whose streams the test
    /// carries to the world's.
    #[cfg(all(
        feature = "app-transport",
        feature = "declare",
        feature = "interest-answer",
        feature = "liveliness",
        feature = "query",
        feature = "queryable",
        feature = "listen",
        feature = "push",
        feature = "threads",
        feature = "model"
    ))]
    pub(super) fn open_begun_over<L>(
        &self,
        links: L,
        config: crate::tests::Stated,
    ) -> EngineHold<Session<L, SetClock>>
    where
        L: CoopLinks + crate::LinksEntropy<Source = SeededEntropy> + 'static,
    {
        let policy = crate::engine::resolve_policy(&config);
        self.begun_over(SESSION_HOST, links, config, policy)
    }

    /// The engine's own IP links over the world's sockets, bound on `host`, waited on by their
    /// owner, as [`Self::open_ip`] opens a session over.
    pub(super) fn ip_links<E: wz_session_core::entropy::EntropyHolding + Send + 'static>(
        &self,
        host: IpAddr,
    ) -> SimIpLinks<E> {
        IpLinks::new(host, SimTcpDial::on(host))
            .counted_by::<crate::LinkCount>()
            .waited_by_owner()
            .closed()
            .drawing()
    }

    /// [`Self::ip_links`] over a platform with a resolver.
    #[cfg(feature = "listen-host-names")]
    pub(super) fn named_links(&self, host: IpAddr) -> SimNamedLinks {
        IpLinks::new(host, SimTcpDial::on(host))
            .counted_by::<crate::LinkCount>()
            .waited_by_owner()
            .closed()
            .drawing()
    }

    /// Have the world's resolver answer `name` with `hosts`, in that order.
    #[cfg(any(
        feature = "listen-host-names",
        all(feature = "link-times", feature = "listen")
    ))]
    pub(super) fn name_host(&self, name: &str, hosts: &[IpAddr]) {
        self.name_host_after(0, name, hosts);
    }

    /// [`Self::name_host`] by a resolver that answers the first `unanswered` askings with no
    /// address, as a host's does until its network is up.
    #[cfg(any(
        feature = "listen-host-names",
        all(feature = "link-times", feature = "listen")
    ))]
    pub(super) fn name_host_after(&self, unanswered: usize, name: &str, hosts: &[IpAddr]) {
        self.net
            .state()
            .named
            .insert(name.to_owned(), (unanswered, hosts.to_vec()));
    }

    /// What the open of `config` over the engine's own IP links on the session's host was
    /// refused with, under the policy the config resolves to; `None` when it opened, the session
    /// then let go of. The refusals a config earns before anything is bound read here as on a host.
    #[cfg(any(
        feature = "push",
        feature = "transport-compression",
        feature = "routing-namespace"
    ))]
    pub(super) fn refusal_of(&self, config: crate::tests::Stated) -> Option<crate::OpenError> {
        let policy = crate::engine::resolve_policy(&config);
        self.open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
            .err()
    }

    /// The links of a session on the simulated network.
    pub(super) fn links<E>(&self) -> SimLinks<E> {
        SimLinks {
            net: self.net.clone(),
            host: SESSION_HOST,
            drawing: core::marker::PhantomData,
        }
    }

    /// [`Self::links`], whose dials meet what `dials` plans on the simulation's clock.
    fn dial_links(&self, dials: &Dials) -> DialLinks {
        DialLinks {
            links: self.links(),
            clock: self.clock(),
            dials: dials.clone(),
        }
    }

    /// The open of `Session::open_made_in` on the simulated network and the simulation's
    /// clock, its config read from `source`, its entropy `entropy` and its policy `policy`, in
    /// the memory and by the plan `storage` names: its answer handed back, so a test holds an open
    /// to its refusal as well as to what it reserves.
    pub(super) fn try_open_made_in<S: crate::arena::RegionSet + ?Sized, E>(
        &self,
        entropy: E,
        source: impl crate::open_source::OpenSource,
        policy: wz_session_core::policy::SessionPolicy,
        storage: crate::arena::OpenStorage<S>,
    ) -> Result<EngineHold<Session<SimLinks<E>, SetClock>>, crate::OpenError>
    where
        E: wz_session_core::entropy::EntropyHolding + Send + 'static,
    {
        Session::open_made_in(
            self.links(),
            self.clock(),
            entropy,
            source,
            policy,
            crate::OpenKeyIds::none(),
            storage,
        )
        .inspect(|engine| opened_on(engine, SESSION_HOST))
    }

    /// The entropy the seed gives a session of the simulation, as [`Self::open`] draws it.
    pub(super) fn entropy(&self) -> SeededEntropy {
        self.entropy_on(SESSION_HOST)
    }

    /// The entropy the seed gives a session on `host`: the seed itself on the session's host, a
    /// stream of its own on every other, so two sessions of one world draw apart.
    pub(super) fn entropy_on(&self, host: IpAddr) -> SeededEntropy {
        SeededEntropy(self.seed ^ host_stream(host) ^ host_stream(SESSION_HOST))
    }

    /// Hand `engine` to the world: until the hold is let go of, each turn of the world steps it
    /// once, bounded at nothing, as it turns a stand-in, so a session the test does not step
    /// answers one the test does. The test does not step an engine it handed over: a turn inside
    /// that step would step it again from inside itself.
    #[cfg(any(feature = "push", feature = "listen", wz_initial_final))]
    pub(super) fn beside<L: CoopLinks + 'static>(
        &self,
        engine: &EngineHold<Session<L, SetClock>>,
    ) -> Beside {
        let held = engine.clone();
        let step: Rc<dyn Fn()> = Rc::new(move || {
            if let Err(refused) = step(&held, 0) {
                assert_eq!(
                    refused,
                    StepRefused::Closed,
                    "an engine the world steps runs no read task"
                );
            }
        });
        self.beside_stepping(engine, step)
    }

    /// Hand `engine` to the world as [`Self::beside`] does, each turn of the world calling `step`
    /// for it in place of a step of the session.
    #[cfg(any(
        feature = "push",
        feature = "listen",
        wz_initial_final,
        all(feature = "driven-reader", wz_owners)
    ))]
    pub(super) fn beside_stepping<L: CoopLinks + 'static>(
        &self,
        engine: &EngineHold<Session<L, SetClock>>,
        step: Rc<dyn Fn()>,
    ) -> Beside {
        let (read, net, host) = (engine.clone(), self.net.clone(), host_of(engine));
        let rests: Rc<dyn Fn() -> bool> = Rc::new(move || engine_rests(&read, &net, host));
        #[cfg(debug_assertions)]
        let owns: OwnsLock = {
            let engine = engine.clone();
            Rc::new(move |at| engine.owns_lock(at))
        };
        WORLD.with(|world| {
            let id = world.next_engine.get();
            world.next_engine.set(id.wrapping_add(1));
            world.engines.borrow_mut().push(Handed {
                #[cfg(any(
                    feature = "push",
                    feature = "listen",
                    wz_initial_final,
                    all(feature = "driven-reader", wz_owners),
                    all(feature = "handshake-offer", feature = "negotiated-axes")
                ))]
                id,
                step,
                #[cfg(debug_assertions)]
                owns,
                rests,
            });
            Beside { id }
        })
    }

    /// Hand `engine`, which runs no read task, to the world for as long as the session lasts as a
    /// session read by a driven team (`Session::arm_driven_team`) whose faces go to the owners of
    /// a pool `width` owners wide the world drives ([`TeamSession`]): the world's stack makes
    /// readiness sets from here on, each turn of the world turns the session's driven read, the
    /// seat, and then each owner in the order the pool made them, each only where its wait would
    /// end now (a handle it waits on ready, or its bound past on the clock), as a driver that waits
    /// on the seat's handles and each owner's set turns them. The owners' turns are the test's
    /// thread's, in an order no thread changes.
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        any(
            all(
                wz_face_joins,
                feature = "connectivity",
                not(feature = "close-scope-link"),
                any(all(feature = "query", feature = "queryable"), feature = "push")
            ),
            all(
                feature = "query",
                feature = "queryable",
                feature = "push",
                feature = "std"
            )
        )
    ))]
    pub(super) fn hand_team(&self, engine: EngineHold<IpEngine>, width: usize) -> TeamSession {
        let pool = self.team_pool(&engine, width);
        self.hand_team_in(engine, pool, Rc::default())
    }

    /// [`Self::hand_team`] with `engine`'s faces given to the pool of `team`, as every session of a
    /// process gives its own to the process's.
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "std",
        feature = "threads"
    ))]
    pub(super) fn hand_team_beside(
        &self,
        engine: EngineHold<IpEngine>,
        team: &TeamSession,
    ) -> TeamSession {
        engine.use_pool(team.engine.pool());
        self.hand_team_in(engine, team.pool, Rc::clone(&team.owners))
    }

    /// [`Self::hand_team`] of a session given to the pool `pool`, whose owners the world turns as
    /// `owners`.
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        any(
            all(
                wz_face_joins,
                feature = "connectivity",
                not(feature = "close-scope-link"),
                any(all(feature = "query", feature = "queryable"), feature = "push")
            ),
            all(
                feature = "query",
                feature = "queryable",
                feature = "push",
                feature = "std"
            )
        )
    ))]
    fn hand_team_in(
        &self,
        engine: EngineHold<IpEngine>,
        pool: PoolKey,
        owners: Rc<RefCell<Vec<TurnedOwner>>>,
    ) -> TeamSession {
        let run = engine
            .arm_driven_team()
            .expect("a session with no read task arms a driven read");
        let (held, turned, clock, net) = (
            engine.clone(),
            Rc::clone(&owners),
            self.clock(),
            self.net.clone(),
        );
        // The seat's waits and the clock's reading its wait is bounded at, of its last turn: it is
        // turned as the owners are, only where its wait would end, so what a session leaves to its
        // seat's wait (an owned face's due it leaves out) is as late here as on a host.
        let seat: RefCell<(Vec<DriveHandle>, u64)> = RefCell::default();
        let step: Rc<dyn Fn()> = Rc::new(move || {
            {
                let mut seat = seat.borrow_mut();
                let (waits, due_us) = &mut *seat;
                let ends = clock.now_us() >= *due_us || {
                    let state = net.state();
                    waits.iter().any(|&wait| state.drive_ready(wait))
                };
                if ends {
                    WORLD.with(|world| world.seat_turns.set(true));
                    *due_us = match held.driven_turn(run, u32::MAX, waits) {
                        DrivenTurn::Wait { ms } => clock
                            .now_us()
                            .saturating_add(u64::from(ms).saturating_mul(1_000)),
                        DrivenTurn::Stopped => 0,
                    };
                    WORLD.with(|world| world.seat_turns.set(false));
                }
            }
            turn_owners(&turned, pool, &clock, &net);
        });
        TeamSession {
            turned: Some(self.beside_stepping(&engine, step)),
            engine,
            run,
            pool,
            owners,
        }
    }

    /// [`Self::hand_team`] with the seat left to the test: each turn of the world turns the
    /// owners the pool made, each only where its wait would end, and the test reads the session as
    /// its read task reads it (`Self::read_task_at_each_rest`), whose seat gives the faces to the
    /// owners as the library's read task gives them. What a message costs such a team is the read
    /// task's, where a driven read's seat makes a pass of its own at each turn it is given.
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "push",
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(super) fn hand_owners(&self, engine: EngineHold<IpEngine>, width: usize) -> TeamSession {
        let pool = self.team_pool(&engine, width);
        // Armed as a driven team, so the seat gives its faces to the owners in the run the test
        // reads it in (`ReadTask::gives_faces`), as the library's read task gives them: a seat
        // read with no task armed reads its faces alone.
        let run = engine
            .arm_driven_team()
            .expect("a session with no read task arms a driven read");
        let owners: Rc<RefCell<Vec<TurnedOwner>>> = Rc::default();
        let (turned, clock, net) = (Rc::clone(&owners), self.clock(), self.net.clone());
        let step: Rc<dyn Fn()> = Rc::new(move || turn_owners(&turned, pool, &clock, &net));
        TeamSession {
            turned: Some(self.beside_stepping(&engine, step)),
            engine,
            run,
            pool,
            owners,
        }
    }

    /// A pool `width` owners wide for `engine`, whose owners the world drives (`owner_made`),
    /// the world's stack making readiness sets from here on: the key its owners are made under.
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        any(
            all(
                wz_face_joins,
                feature = "connectivity",
                not(feature = "close-scope-link"),
                any(all(feature = "query", feature = "queryable"), feature = "push")
            ),
            all(
                feature = "query",
                feature = "queryable",
                feature = "push",
                feature = "std"
            )
        )
    ))]
    pub(super) fn team_pool<L: CoopLinks + 'static>(
        &self,
        engine: &EngineHold<Session<L, SetClock>>,
        width: usize,
    ) -> PoolKey {
        self.net.state().makes_sets = true;
        let pool: &'static crate::engine::owners::OwnerPool =
            Box::leak(Box::new(crate::engine::owners::OwnerPool::new()));
        pool.name(core::num::NonZeroUsize::new(width))
            .expect("the build holds that many owners");
        let key: PoolKey = core::ptr::from_ref(pool) as usize;
        assert!(
            pool.drive_owners(Box::new(move |owner: Box<dyn DrivenOwner>| {
                owner_made(key, owner);
            })),
            "a pool made here has no driver yet"
        );
        engine.use_pool(pool);
        key
    }

    /// Have the stack make readiness sets (`LinkWaits::ready_set`) for a session whose faces go to
    /// the tasks of its own paths, with no pool named for it.
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "link-tasks",
        feature = "listen",
        feature = "model",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "std"
    ))]
    pub(super) fn makes_ready_sets(&self) {
        self.net.state().makes_sets = true;
    }

    /// Hand `engine` to the world for as long as the session lasts ([`HandedSession`]).
    #[cfg(any(feature = "push", feature = "listen", wz_initial_final))]
    pub(super) fn hand(&self, engine: EngineHold<IpEngine>) -> HandedSession {
        HandedSession {
            turned: Some(self.beside(&engine)),
            engine: core::mem::ManuallyDrop::new(engine),
        }
    }

    /// The session `config` opens on `host` ([`Self::open_ip_on`]), handed to the world once
    /// open ([`Self::hand`]): its open's waits turn the sessions handed over before it.
    #[cfg(any(feature = "push", feature = "listen", wz_initial_final))]
    pub(super) fn open_handed(&self, host: IpAddr, config: crate::tests::Stated) -> HandedSession {
        self.hand(self.open_ip_on(host, config))
    }

    /// [`Self::open_handed`] under `policy`, the snapshot of the session's policies a test
    /// selected.
    #[cfg(all(
        any(feature = "push", all(feature = "listen", feature = "interest-answer")),
        feature = "listen"
    ))]
    pub(super) fn open_handed_under(
        &self,
        host: IpAddr,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> HandedSession {
        self.hand(
            self.open_ip_keyed(host, config, policy, crate::OpenKeyIds::none())
                .expect("the session opens"),
        )
    }

    /// A node that answers each Scout read at the scouting group's address `group`, to where it
    /// came from, with a Hello of a router that is the node `zid` (four bytes of it) reached at
    /// `udp/{at}`, or, `None`, answers none; it counts the Scouts it read. Held by the world, which
    /// turns it until it is let go of.
    #[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
    pub(super) fn hello_responder(
        &self,
        group: SocketAddr,
        answer: Option<(u8, SocketAddr)>,
    ) -> HelloResponder {
        self.hello_responder_naming(
            group,
            answer.map(|(zid, at)| (zid, vec![format!("udp/{at}")])),
        )
    }

    /// [`Self::hello_responder`], whose Hello names each of the locators given with the zid.
    #[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
    pub(super) fn hello_responder_naming(
        &self,
        group: SocketAddr,
        answer: Option<(u8, Vec<String>)>,
    ) -> HelloResponder {
        let socket = SimUdpSocket::bind(group).expect("nothing else holds the group's address");
        let inner = Rc::new(ResponderInner {
            socket,
            hello: answer.map(|(zid, locators)| hello_of(zid, locators)),
            scouts: Cell::new(0),
            last_scout: RefCell::new(Vec::new()),
            net: self.net.clone(),
        });
        WORLD.with(|world| {
            let mut responders = world.responders.borrow_mut();
            responders.retain(|held| held.strong_count() > 0);
            responders.push(Rc::downgrade(&inner));
        });
        HelloResponder { inner }
    }

    /// A router stand-in accepting at [`STAND_IN_AT`], with the router's catch-all subscriber or
    /// without it.
    pub(super) fn stand_in(&self, catch_all: CatchAll) -> StandIn {
        self.stand_in_as(STAND_IN_AT, ROUTER_ZID, catch_all)
    }

    /// A router stand-in that is the node `zid` (four bytes of it), accepting at `at`: a node
    /// beside [`Self::stand_in`]'s, which a session dials as a face of its own.
    pub(super) fn stand_in_as(&self, at: SocketAddr, zid: u8, catch_all: CatchAll) -> StandIn {
        self.stand_in_announcing(at, zid, WhatAmI::Router, catch_all)
    }

    /// [`Self::stand_in_as`], announcing itself as `whatami`: a peer is told what a router is not
    /// (the key form of the shared key ids, whose rule sends a router the declared form).
    pub(super) fn stand_in_announcing(
        &self,
        at: SocketAddr,
        zid: u8,
        whatami: WhatAmI,
        catch_all: CatchAll,
    ) -> StandIn {
        self.stand_in_of(at, stand_in_node(zid, whatami, catch_all))
    }

    /// [`Self::stand_in`] whose session advertises `lease_ms`, which the session that dials it
    /// holds it for.
    pub(super) fn stand_in_leasing(&self, lease_ms: u64, catch_all: CatchAll) -> StandIn {
        self.stand_in_leasing_as(STAND_IN_AT, ROUTER_ZID, lease_ms, catch_all)
    }

    /// [`Self::stand_in_as`] whose session advertises `lease_ms`, as [`Self::stand_in_leasing`]'s
    /// does.
    pub(super) fn stand_in_leasing_as(
        &self,
        at: SocketAddr,
        zid: u8,
        lease_ms: u64,
        catch_all: CatchAll,
    ) -> StandIn {
        self.stand_in_of(
            at,
            StandInNode {
                lease_ms,
                ..stand_in_node(zid, WhatAmI::Router, catch_all)
            },
        )
    }

    /// [`Self::stand_in`] whose INIT states the size of a request id by `code`, as a peer of a small
    /// device keeps its own to eight bits or sixteen.
    #[cfg(feature = "query")]
    pub(super) fn stand_in_with_ids(&self, code: u8) -> StandIn {
        self.stand_in_of(
            STAND_IN_AT,
            StandInNode {
                req_id_res: code,
                ..stand_in_node(ROUTER_ZID, WhatAmI::Router, CatchAll::None)
            },
        )
    }

    /// The stand-in `node`, accepting at `at`.
    fn stand_in_of(&self, at: SocketAddr, node: StandInNode) -> StandIn {
        let zid = node.zid;
        let opened = self
            .net
            .bind_open::<OneTask>(Claim::At(at), None, false)
            .expect("the stand-in's address is free");
        // Read by the stand-in's record while the session, which owns the link, runs.
        // SAFETY: the copy is read while the link's sink, kept beside it here, lives.
        let link = unsafe { opened.pump().reference() };
        let session = StandInSession::start(
            opened,
            node,
            Arc::new(Mutex::new(Seen::default())),
            SeededEntropy(self.seed ^ STAND_IN_STREAM),
            self.clock(),
        );
        // The stand-in's record outlives its session, which a close ends.
        let seen = session.seen.clone();
        Self::hold_stand_in(
            &self.net,
            at,
            zid,
            StandInLink::Running(RunningStandIn::over(session, link)),
            seen,
        )
    }

    /// A router stand-in that is the node `zid`, listening on TCP at `at`, as a router listens on a
    /// `tcp/` port: a session dials it with `tcp/{at}`, and the stand-in starts its session over
    /// the first stream a dial makes there when the world next turns it. Its links are the
    /// engine's own over the world's sockets, lending its session [`ROUTER_TX_SLOTS`] slots of its
    /// batch as the host's stand-in's links do (`router_links`).
    #[cfg(any(
        feature = "queryable",
        all(feature = "declaration-refusal-excludes", feature = "query"),
        feature = "push",
        feature = "listen"
    ))]
    pub(super) fn tcp_stand_in(&self, at: SocketAddr, zid: u8, catch_all: CatchAll) -> StandIn {
        self.tcp_stand_in_announcing(at, zid, WhatAmI::Router, catch_all)
    }

    /// [`Self::tcp_stand_in`], announcing itself as `whatami`: a peer listening where the session
    /// dials it, as a router does not.
    #[cfg(any(
        feature = "queryable",
        all(feature = "declaration-refusal-excludes", feature = "query"),
        feature = "push",
        feature = "listen",
        wz_initial_final
    ))]
    pub(super) fn tcp_stand_in_announcing(
        &self,
        at: SocketAddr,
        zid: u8,
        whatami: WhatAmI,
        catch_all: CatchAll,
    ) -> StandIn {
        self.tcp_stand_in_of(at, stand_in_node(zid, whatami, catch_all))
    }

    /// [`Self::tcp_stand_in`] whose session advertises `lease_ms`.
    #[cfg(all(feature = "push", feature = "listen"))]
    pub(super) fn tcp_stand_in_leasing(
        &self,
        at: SocketAddr,
        zid: u8,
        lease_ms: u64,
        catch_all: CatchAll,
    ) -> StandIn {
        self.tcp_stand_in_of(
            at,
            StandInNode {
                lease_ms,
                ..stand_in_node(zid, WhatAmI::Router, catch_all)
            },
        )
    }

    /// The stand-in that is `node`, listening on TCP at `at`.
    #[cfg(any(
        feature = "queryable",
        all(feature = "declaration-refusal-excludes", feature = "query"),
        feature = "push",
        feature = "listen",
        wz_initial_final
    ))]
    fn tcp_stand_in_of(&self, at: SocketAddr, node: StandInNode) -> StandIn {
        let zid = node.zid;
        let batch = usize::from(super::params(node.whatami, zid).batch_size);
        let listener = IpLinks::<SimUdpSocket, SimTcpDial>::new(at.ip(), SimTcpDial::on(at.ip()))
            .with_tx_buffers(ROUTER_TX_SLOTS, batch)
            .open_listener(Locator::tcp(at))
            .expect("the stand-in's port is free");
        let listening = StandInListening {
            listener,
            node,
            entropy: SeededEntropy(self.seed ^ STAND_IN_STREAM),
            clock: self.clock(),
        };
        Self::hold_stand_in(
            &self.net,
            at,
            zid,
            StandInLink::Listening(listening),
            Arc::new(Mutex::new(Seen::default())),
        )
    }

    /// A node listening on TCP at `at` while it is held, which says nothing over the streams dialled
    /// there.
    #[cfg(all(feature = "link-times", feature = "listen"))]
    pub(super) fn tcp_silent_node(&self, at: SocketAddr) -> impl Sized {
        IpLinks::<SimUdpSocket, SimTcpDial>::new(at.ip(), SimTcpDial::on(at.ip()))
            .open_listener(Locator::tcp(at))
            .expect("the node's port is free")
    }

    /// A stand-in that is the node `zid`, announcing itself as `whatami`, which dials the session
    /// listening on TCP at `to` from the host `host`, as a client dials the node it is given: its
    /// session starts over the stream at once, as the initiator, and sends its first message when
    /// the world next turns it. It holds no catch-all subscriber. Its links are the ones
    /// [`Self::tcp_stand_in`] listens with.
    #[cfg(feature = "listen")]
    pub(super) fn tcp_stand_in_dialling(
        &self,
        host: IpAddr,
        to: SocketAddr,
        zid: u8,
        whatami: WhatAmI,
    ) -> StandIn {
        self.tcp_stand_in_dialling_with(host, to, zid, whatami, CatchAll::None)
    }

    /// [`Self::tcp_stand_in_dialling`] holding a catch-all subscriber or none (`catch_all`), which
    /// records each message that reaches the node whole, one that crossed as a chain of fragments
    /// among them.
    #[cfg(feature = "listen")]
    pub(super) fn tcp_stand_in_dialling_with(
        &self,
        host: IpAddr,
        to: SocketAddr,
        zid: u8,
        whatami: WhatAmI,
        catch_all: CatchAll,
    ) -> StandIn {
        self.dialler().tcp(host, to, zid, whatami, catch_all)
    }

    /// The world's dialling stand-ins as a hook holds them ([`Dialler`]): what a hook running
    /// inside a wait of a read begins a dial with.
    #[cfg(feature = "listen")]
    pub(super) fn dialler(&self) -> Dialler {
        Dialler {
            net: self.net.clone(),
            clock: self.clock(),
            seed: self.seed,
            lease_ms: ROUTER_LEASE_MS,
        }
    }

    /// [`Self::tcp_stand_in_dialling`] over UDP: a stand-in that dials the session listening on a
    /// `udp/` port at `to` from a datagram address of `host`'s dynamic range, its session the
    /// initiator over the datagrams it sends there.
    #[cfg(feature = "udp-listen")]
    pub(super) fn udp_stand_in_dialling(
        &self,
        host: IpAddr,
        to: SocketAddr,
        zid: u8,
        whatami: WhatAmI,
    ) -> StandIn {
        self.dialler().udp(host, to, zid, whatami)
    }

    /// A stand-in accepting at `at`, the node `zid` (four bytes of it), whose session is where
    /// `link` says, recording in `seen`, held by the world, which turns it until it is let go of.
    /// None is made of a session's zid ([`zids_apart`]). On `net`, the simulation's network.
    fn hold_stand_in(
        net: &Net,
        at: SocketAddr,
        zid: u8,
        link: StandInLink,
        seen: Arc<Mutex<Seen>>,
    ) -> StandIn {
        WORLD.with(|world| {
            for session in world.session_zids.borrow().iter() {
                zids_apart(session, zid);
            }
            world.stand_in_zids.borrow_mut().push(zid);
        });
        let inner = Rc::new(StandInInner {
            link: RefCell::new(link),
            seen,
            frozen: Cell::new(false),
            #[cfg(feature = "link-times")]
            freezes_answered: Cell::new(false),
            net: net.clone(),
            at,
        });
        WORLD.with(|world| {
            let mut stand_ins = world.stand_ins.borrow_mut();
            stand_ins.retain(|held| held.strong_count() > 0);
            stand_ins.push(Rc::downgrade(&inner));
        });
        StandIn { inner }
    }

    /// Turn the world: each stand-in does what it can with what it holds.
    pub(super) fn turn(&self) {
        turn_beside();
    }

    /// From now on the network disorders as the seed draws: a datagram may be lost, and one may
    /// arrive ahead of up to [`MOST_OVERTAKEN`] queued at its end before it, as UDP may deliver
    /// them. Asked once the test's sessions are open, so that what the test holds is held over such
    /// a network.
    pub(super) fn disorder(&self) {
        self.net.state().disorder = Some(self.seed ^ DISORDER_STREAM);
    }

    /// From now on keep every datagram the network is given ([`Self::kept_datagrams`]).
    #[cfg(any(
        all(feature = "link-dtls", feature = "push"),
        all(
            feature = "push",
            feature = "udp-listen",
            feature = "query",
            feature = "queryable",
            feature = "connectivity"
        )
    ))]
    pub(super) fn keep_datagrams(&self) {
        self.net.state().kept_datagrams = Some(Vec::new());
    }

    /// The datagrams the network was given since [`Self::keep_datagrams`], in the order they were
    /// sent, those it lost among them.
    #[cfg(any(
        all(feature = "link-dtls", feature = "push"),
        all(
            feature = "push",
            feature = "udp-listen",
            feature = "query",
            feature = "queryable",
            feature = "connectivity"
        )
    ))]
    pub(super) fn kept_datagrams(&self) -> Vec<KeptDatagram> {
        self.net.state().kept_datagrams.clone().unwrap_or_default()
    }

    /// A copy of `datagram` arrives now, as one the network kept or another host sent again does.
    #[cfg(any(
        all(feature = "link-dtls", feature = "push"),
        all(
            feature = "push",
            feature = "udp-listen",
            feature = "query",
            feature = "queryable",
            feature = "connectivity"
        )
    ))]
    pub(super) fn arrive_again(&self, datagram: &KeptDatagram) {
        let mut net = self.net.state();
        net.moves += 1;
        net.arrive(datagram.from, datagram.to, &datagram.bytes, 0);
    }

    /// From now on every datagram arrives once, in the order it was sent.
    #[cfg(all(feature = "link-dtls", feature = "push"))]
    pub(super) fn settle_datagrams(&self) {
        let mut net = self.net.state();
        net.disorder = None;
        net.doubles = false;
    }

    /// From now on hold in flight the datagrams sent to the end bound at `at`, as a network whose path
    /// there is slower than the others: what [`Self::hold_input_at`] does to a stream. They arrive
    /// in the order they were sent once carried ([`Self::carry_datagrams`]).
    #[cfg(wz_two_ways)]
    pub(super) fn hold_datagrams_at(&self, at: SocketAddr) {
        self.net.state().late = Some((at, Vec::new()));
    }

    /// Carry the datagrams held in flight, and those sent after as they are sent.
    #[cfg(wz_two_ways)]
    pub(super) fn carry_datagrams(&self) {
        let mut net = self.net.state();
        if let Some((at, held)) = net.late.take() {
            net.moves += 1;
            for datagram in held {
                net.arrive(datagram.from, at, &datagram.bytes, 0);
            }
        }
    }

    /// Lose the datagram sent after `before` others from now on, as a network loses one: taken whole
    /// by its sender's socket, and neither end told.
    #[cfg(any(
        wz_two_ways,
        all(
            feature = "push",
            feature = "udp-listen",
            feature = "query",
            feature = "queryable",
            feature = "connectivity"
        ),
        all(
            feature = "shared-key-ids",
            feature = "push",
            feature = "udp-listen",
            feature = "declare",
            feature = "query",
            feature = "queryable",
            feature = "liveliness-get"
        ),
        all(
            feature = "group",
            feature = "multicast-beside-unicast",
            feature = "udp-listen",
            feature = "liveliness",
            feature = "filter-listeners"
        )
    ))]
    pub(super) fn lose_datagram(&self, before: usize) {
        self.net.state().loses = Some(before);
    }

    /// From now on the network does with each datagram what `carrier` answers to the end that sent
    /// it and its bytes.
    #[cfg(all(feature = "push", feature = "udp-listen", feature = "connectivity"))]
    pub(super) fn carry_by(
        &self,
        carrier: impl FnMut(SocketAddr, &[u8]) -> Carried + Send + 'static,
    ) {
        self.net.state().carrier = Some(Box::new(carrier));
    }

    /// From now on what `host` sends comes from `seen`, whichever of its ports it left, and what is
    /// sent to `seen` goes to the port that sent last, as through a relay with one socket on its far
    /// side.
    #[cfg(all(feature = "push", feature = "udp-listen", feature = "connectivity"))]
    pub(super) fn relay(&self, host: IpAddr, seen: SocketAddr) {
        self.net.state().relay = Some(Relay {
            host,
            seen,
            behind: None,
        });
    }

    /// How many datagrams the ends of the world sent since the simulation began, lost ones among
    /// them, and the bytes of them all.
    #[cfg(all(
        feature = "push",
        feature = "udp-listen",
        feature = "query",
        feature = "queryable",
        feature = "connectivity",
        feature = "liveliness",
        feature = "interest-answer",
        feature = "lost-declarations-asked"
    ))]
    pub(super) fn datagrams_sent(&self) -> (usize, usize) {
        self.net.state().datagrams
    }

    /// Whether the datagram [`Self::lose_datagram`] named is lost already.
    #[cfg(any(
        all(
            feature = "push",
            feature = "udp-listen",
            feature = "query",
            feature = "queryable",
            feature = "connectivity",
            feature = "liveliness",
            feature = "interest-answer",
            feature = "lost-declarations-asked"
        ),
        all(
            feature = "group",
            feature = "multicast-beside-unicast",
            feature = "push",
            feature = "udp-listen",
            feature = "liveliness",
            feature = "filter-listeners"
        )
    ))]
    pub(super) fn lost_it(&self) -> bool {
        self.net.state().loses.is_none()
    }

    /// From now on every datagram arrives twice, the second right after the first, as a network that
    /// carries it on two paths delivers it.
    #[cfg(any(
        all(feature = "link-dtls", feature = "push"),
        all(
            feature = "push",
            feature = "udp-listen",
            feature = "query",
            feature = "queryable",
            feature = "connectivity"
        )
    ))]
    pub(super) fn double_datagrams(&self) {
        self.net.state().doubles = true;
    }

    /// The next end bound with no port of its own is given `port`, as a program that states its port
    /// binds it, where nothing holds it.
    #[cfg(all(
        feature = "push",
        feature = "udp-listen",
        feature = "query",
        feature = "queryable",
        feature = "connectivity"
    ))]
    pub(super) fn bind_next_at(&self, port: u16) {
        self.net.state().next_port = port;
    }

    /// Quiet every wake of the world's stack, as the waits that find them do: what a test that
    /// asserts a wake made after this reads (`Self::woken_wakes`).
    #[cfg(all(
        feature = "push",
        feature = "listen",
        any(
            all(
                feature = "connectivity",
                any(
                    wz_joins_apart,
                    all(
                        wz_leaders,
                        wz_close_waits_place,
                        feature = "model",
                        feature = "query",
                        feature = "queryable"
                    )
                ),
                wz_face_places,
                debug_assertions
            ),
            all(feature = "query", feature = "queryable", feature = "std", wz_one_lock)
        )
    ))]
    pub(super) fn quiet_wakes(&self) {
        for woken in self.net.state().wakes.values_mut() {
            *woken = false;
        }
    }

    /// How many wakes of the world's stack were woken and no wait found yet.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        any(
            all(
                feature = "connectivity",
                any(
                    wz_joins_apart,
                    all(
                        wz_leaders,
                        wz_close_waits_place,
                        feature = "model",
                        feature = "query",
                        feature = "queryable"
                    )
                ),
                wz_face_places,
                debug_assertions
            ),
            all(feature = "query", feature = "queryable", feature = "std", wz_one_lock)
        )
    ))]
    pub(super) fn woken_wakes(&self) -> usize {
        self.net
            .state()
            .wakes
            .values()
            .filter(|woken| **woken)
            .count()
    }

    /// Every stream opened from now on to or from `host` is one its host proved the key of `zid`
    /// on, as a secure channel's is; a host none is stated for proves nobody.
    #[cfg(all(
        feature = "session-close-ingress",
        feature = "listen",
        feature = "query"
    ))]
    pub(super) fn prove(&self, host: IpAddr, zid: [u8; 16]) {
        self.net.state().proven.insert(host, zid);
    }

    /// Fill the stack between the streams to `peer` and its reads with KeepAlives it was sent before
    /// ([`FullStack`]), which it reads from now on at a byte in `us_a_byte`, or not at all: the
    /// stream has no room until a part of it is read, and what is written then reaches the peer
    /// behind the rest.
    #[cfg(wz_owes_answers)]
    pub(super) fn fill_stack_of(&self, peer: SocketAddr, us_a_byte: Option<u64>) {
        let mut state = self.net.state();
        state.full_stack = Some(FullStack {
            at: peer,
            held: FullStack::KEEP_ALIVE
                .repeat((FullStack::HOLDS - FullStack::PAST_ROOM) / FullStack::KEEP_ALIVE.len())
                .into(),
            us_a_byte,
            read_to_us: state.clock.shown_us(),
            full: true,
            took: 0,
            read: 0,
            #[cfg(all(
                feature = "push",
                feature = "listen",
                wz_plans,
                wz_owes_answers,
                wz_runtime_link_owes
            ))]
            signals: None,
            #[cfg(all(
                feature = "push",
                feature = "listen",
                wz_owes_answers,
                wz_peer_progress
            ))]
            untold: None,
        });
    }

    /// [`Self::fill_stack_of`], the peer's host telling of what its program read a lump at a time, as
    /// one does whose program reads slower than it is sent to: until a lump is read the stack takes
    /// nothing, and none of it is acknowledged.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        wz_owes_answers,
        wz_peer_progress
    ))]
    pub(super) fn fill_stack_in_lumps_of(&self, peer: SocketAddr, us_a_byte: Option<u64>) {
        self.fill_stack_of(peer, us_a_byte);
        let mut state = self.net.state();
        let stack = state.full_stack.as_mut().expect("the stack filled above");
        stack.untold = Some(0);
    }

    /// The peer of the stack [`Self::fill_stack_of`] filled says that it lives at each turn of the
    /// world from now on, whether or not it reads: a node whose program holds the thread that reads
    /// while another thread sends its KeepAlives.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        wz_plans,
        wz_owes_answers,
        wz_runtime_link_owes
    ))]
    pub(super) fn signal_beside_the_stack(&self) {
        let mut state = self.net.state();
        let stack = state.full_stack.as_mut().expect("a stack filled before");
        stack.signals = Some(0);
    }

    /// The KeepAlives [`Self::signal_beside_the_stack`] sent.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        wz_plans,
        wz_owes_answers,
        wz_runtime_link_owes
    ))]
    pub(super) fn signals_beside_the_stack(&self) -> usize {
        let state = self.net.state();
        let stack = state.full_stack.as_ref();
        stack.and_then(|stack| stack.signals).unwrap_or(0)
    }

    /// The stack [`Self::fill_stack_of`] filled holds `bytes` more than it may, as a host's whose
    /// bounds shrank: it takes nothing until its peer has read them.
    #[cfg(all(feature = "queryable", wz_owes_answers, wz_runtime_link_owes))]
    pub(super) fn overfill_stack(&self, bytes: usize) {
        let mut state = self.net.state();
        let stack = state.full_stack.as_mut().expect("a stack filled before");
        let held = stack.held.len() + FullStack::PAST_ROOM + bytes;
        stack.held.resize(held, 0);
    }

    /// The peer of the stack [`Self::fill_stack_of`] filled reads it at a byte in `us_a_byte` from
    /// now on, or no more.
    #[cfg(all(feature = "queryable", wz_owes_answers, wz_runtime_link_owes))]
    pub(super) fn read_full_stack_at(&self, us_a_byte: Option<u64>) {
        let mut state = self.net.state();
        let now_us = state.clock.shown_us();
        let stack = state.full_stack.as_mut().expect("a stack filled before");
        (stack.us_a_byte, stack.read_to_us) = (us_a_byte, now_us);
    }

    /// The peer of the stack [`Self::fill_stack_of`] filled reads none of it for `us` from now, and
    /// goes on after.
    #[cfg(all(
        feature = "listen",
        feature = "push",
        feature = "link-facts",
        wz_drop_marks,
        wz_owes_answers
    ))]
    pub(super) fn rest_full_stack_for(&self, us: u64) {
        let mut state = self.net.state();
        let now_us = state.clock.shown_us();
        let stack = state.full_stack.as_mut().expect("a stack filled before");
        stack.read_to_us = now_us + us;
    }

    /// The bytes the stack [`Self::fill_stack_of`] filled took since.
    #[cfg(wz_owes_answers)]
    pub(super) fn full_stack_took(&self) -> usize {
        let state = self.net.state();
        state.full_stack.as_ref().map_or(0, |stack| stack.took)
    }

    /// From now on every stream to `peer` takes no more bytes: a wait for its room spends its
    /// whole bound of the clock and finds none, as a stream to a peer that reads nothing fills. What
    /// the peer sends is still carried. A datagram end has room whatever is withheld, as a UDP
    /// socket takes each datagram whole.
    pub(super) fn withhold_room(&self, peer: SocketAddr) {
        self.net.state().withheld.insert(peer);
    }

    /// Where the newest stream `host` dialled to `to` is bound on `host`: the peer the streams
    /// of the session it dialled to are read at, which [`Self::withhold_room`] names.
    #[cfg(all(feature = "push", feature = "listen"))]
    pub(super) fn dialled_from(&self, host: IpAddr, to: SocketAddr) -> Option<SocketAddr> {
        self.net.state().dialled_from(host, to)
    }

    /// End the stream whose end is bound at `at` both ways, as a network that drops the
    /// connection: each end reads what was written to it, then the end. What a test that loses
    /// one link of several to a peer cuts, whose faces join the links (`wz_face_joins`), what a
    /// test of a send on an ended stream ends, at the stand-in's end of it, and what a test of a
    /// stream that ends inside a batch ends.
    #[cfg(any(
        all(wz_face_joins, feature = "connectivity"),
        all(feature = "query", feature = "declaration-refusal-excludes"),
        all(feature = "push", feature = "listen")
    ))]
    pub(super) fn end_stream_at(&self, at: SocketAddr) {
        let mut net = self.net.state();
        let dialling = net
            .streams
            .iter()
            .find(|(_, end)| end.local == at)
            .map(|(&id, _)| id);
        if let Some(id) = dialling {
            net.end_stream(id);
        }
    }

    /// Break the descriptor of the listener bound at `at` for good, as a host's stack does when
    /// the descriptor is closed under it: a wait finds the port ready and its accept fails with
    /// [`LinkOpenError::Unsupported`], which no later call mends. A port listened on again there
    /// later is a listener of its own, whole.
    #[cfg(all(feature = "listen", feature = "push"))]
    pub(super) fn break_port_at(&self, at: SocketAddr) {
        let mut net = self.net.state();
        let listener = net
            .listeners
            .iter()
            .find_map(|(&id, listening)| (listening.at == at).then_some(id));
        if let Some(id) = listener {
            net.broken_ports.insert(id);
            net.moves += 1;
        }
    }

    /// From now on fail every write of the stream end bound at `at` while its reads go on, as a
    /// socket whose sending half the stack shut: the peer's bytes keep reaching it, and nothing it
    /// writes leaves.
    #[cfg(all(feature = "listen", feature = "push"))]
    pub(super) fn fail_writes_of(&self, at: SocketAddr) {
        self.net.state().failed_writes.insert(at);
    }

    /// Hand the stream end bound at `at` `bytes` behind what its peer wrote, as if the peer
    /// had written them: what a test that sends a peer bytes no session writes uses.
    #[cfg(all(feature = "listen", feature = "push"))]
    pub(super) fn write_into(&self, at: SocketAddr, bytes: &[u8]) {
        let mut net = self.net.state();
        if let Some(end) = net.streams.values_mut().find(|end| end.local == at) {
            end.inbox.extend(bytes);
            end.carried.give();
            net.moves += 1;
        }
    }

    /// End what the peer of the stream end bound at `at` sends it, as a host whose process shut its
    /// socket's sending half and reads on: the end reads what was sent before, then the stream's
    /// end, and what it writes still reaches the peer.
    #[cfg(all(feature = "listen", feature = "push"))]
    pub(super) fn end_sends_to(&self, at: SocketAddr) {
        let mut net = self.net.state();
        if let Some(end) = net.streams.values_mut().find(|end| end.local == at) {
            end.peer_shut = true;
            net.moves += 1;
        }
    }

    /// From now on a shutdown of a stream's end ends what that end sends and leaves it to read its
    /// peer to the peer's own end, and an end let go of with bytes unread resets the stream, its
    /// peer losing what it had not read, as a host's TCP does (RFC 9293 3.6, RFC 1122 4.2.2.13).
    #[cfg(all(feature = "listen", feature = "push", not(feature = "threads")))]
    pub(super) fn close_as_tcp(&self) {
        self.net.state().closes_as_tcp = true;
    }

    /// From now on a stream of the world is one between hosts whose stack throws away, at a reset,
    /// what it holds for its program, as Windows's does: a shutdown ends what its end sends alone,
    /// each byte written is acknowledged at once, and what a peer sends to an end let go of resets
    /// the peer's, whose unread bytes are gone.
    #[cfg(feature = "push")]
    pub(super) fn reset_takes_unread(&self) {
        self.net.state().reset_takes_unread = true;
    }

    /// A stream its peer ended takes one write more from now on, as a host's stack does, which learns of
    /// a peer that went by the reset that answers that write: nothing of it is heard or acknowledged, and
    /// the next one fails.
    #[cfg(all(
        feature = "app-transport",
        feature = "declare",
        feature = "interest-answer",
        feature = "lease-beside-read",
        feature = "link-facts",
        feature = "listen",
        feature = "liveliness",
        feature = "model",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        wz_close_hands_on
    ))]
    pub(super) fn takes_a_write_past_an_end(&self) {
        self.net.state().takes_past_an_end = true;
    }

    /// From now on what a stream writes reaches its peer, and the peer's stack is heard to acknowledge
    /// none of it, as over a path that carries one way alone.
    #[cfg(all(
        feature = "link-facts",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable"
    ))]
    pub(super) fn lose_acknowledgements(&self) {
        self.net.state().acknowledgements_lost = true;
    }

    /// The node whose stream end is bound at `at` keeps that socket once the session over it ended,
    /// reading and writing it no more, as zenoh-pico does the socket of a peer it dialled
    /// (`vendor/zenoh-pico/src/transport/peer.c` @ `_owns_socket`): its stack takes what comes, and
    /// the other end never reads the end of the stream.
    #[cfg(all(feature = "listen", feature = "push", feature = "query"))]
    pub(super) fn keeps_its_socket(&self, at: SocketAddr) {
        let mut net = self.net.state();
        let end = net.streams.iter().find(|(_, end)| end.local == at);
        let id = end.map(|(&id, _)| id).expect("a stream end is bound there");
        net.outlives.insert(id);
    }

    /// Run `beside` once inside the session's next look at its links' input, on the thread that looks,
    /// before it finds what is there: what another thread does between a read's questions of the session
    /// and what it reads.
    #[cfg(all(
        feature = "close-tells-peers",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "threads",
        feature = "model"
    ))]
    pub(super) fn beside_the_next_look(&self, beside: impl FnOnce() + Send + 'static) {
        self.net.state().beside_look = Some(Box::new(beside));
    }

    /// Run `beside` inside each wait a stream makes for its peer's input, which takes no time of its
    /// own: what the rest of the world does meanwhile. What it holds is let go of with the world.
    #[cfg(feature = "push")]
    pub(super) fn beside_stream_waits(&self, beside: impl FnMut() + 'static) {
        WORLD.with(|world| *world.beside_waits.borrow_mut() = Some(Box::new(beside)));
    }

    /// How many ends of streams the world's hosts hold.
    #[cfg(all(feature = "listen", feature = "push", not(feature = "threads")))]
    pub(super) fn stream_ends(&self) -> usize {
        self.net.state().streams.len()
    }

    /// From now on keep what each stream end of `host` writes, stream by stream
    /// ([`Self::recorded_writes`]).
    #[cfg(all(feature = "listen", feature = "push"))]
    pub(super) fn record_writes_from(&self, host: IpAddr) {
        self.net.state().recorded_from = Some(host);
    }

    /// What each stream of the host [`Self::record_writes_from`] names carried away from it since,
    /// in the order the streams were made.
    #[cfg(all(feature = "listen", feature = "push"))]
    pub(super) fn recorded_writes(&self) -> Vec<Vec<u8>> {
        self.net.state().recorded_streams()
    }

    /// Judge that the stream at place `stream` of [`Self::recorded_writes`] told its peer something
    /// often enough from `from_us` to now, in a session of the lease `lease_ms`: a KeepAlive one
    /// interval after the KeepAlive before it, and after anything else as late as the session's pace
    /// lets it (`KeepAlivePace`: two intervals under `tick`), either late by no more than a look of the
    /// wait and the unit the next look's time is held in, and by `call_us`, the time the longest
    /// callback takes that the thread that sends it is in as it falls due. The longest silence is what the peer counts against the lease,
    /// so each is judged and no count or mean of them. The CONTROL is that nothing but KeepAlives was
    /// written on it meanwhile.
    #[cfg(all(feature = "listen", feature = "push", wz_peer_progress))]
    pub(super) fn keeps_alive(&self, stream: usize, from_us: u64, lease_ms: u64, call_us: u64) {
        use wz_session_core::policy::KeepAlivePace;
        use wz_session_core::session_init_params::KeepAliveConf;
        const KEEP_ALIVE: [u8; 3] = [1, 0, wz_codecs::wire_const::T_MID_KEEP_ALIVE];
        const LATE_US: u64 = 3_000;
        let interval_us = KeepAliveConf::PICO.interval_ms(lease_ms) * 1_000;
        let spoke_us = lease_ms * 1_000
            - KeepAliveConf::PICO.lease_left_us(lease_ms, KeepAlivePace::default());
        assert!(
            spoke_us < lease_ms * 1_000,
            "CONTROL: a pace inside the lease"
        );
        let state = self.net.state();
        let streams: BTreeSet<usize> = state.recorded.iter().map(|(id, ..)| *id).collect();
        let id = streams.iter().nth(stream).expect("a stream recorded");
        let (mut last_us, mut most_us) = (from_us, spoke_us);
        let judge = |last_us: u64, most_us: u64, at_us: u64| {
            assert!(
                at_us - last_us <= most_us + LATE_US + call_us,
                "seed {:#x}: silent from {last_us} us to {at_us} us, {most_us} us at most",
                self.seed
            );
        };
        for (_, at_us, bytes) in state.recorded.iter().filter(|(of, ..)| of == id) {
            let keeps = bytes[..] == KEEP_ALIVE;
            if *at_us > from_us {
                assert!(keeps, "CONTROL: a KeepAlive alone");
                judge(last_us, most_us, *at_us);
            }
            last_us = *at_us;
            most_us = if keeps { interval_us } else { spoke_us };
        }
        judge(last_us, most_us, state.clock.shown_us());
    }

    /// Each write the streams of the host [`Self::record_writes_from`] names carried away since, in
    /// the order they were made across all of them: the stream's place in [`Self::recorded_writes`],
    /// and the bytes. What tells which of two peers was sent something first.
    #[cfg(all(
        feature = "gossip",
        feature = "listen",
        feature = "push",
        feature = "threads",
        feature = "model",
        not(wz_told_at_once)
    ))]
    pub(super) fn recorded_in_order(&self) -> Vec<(usize, Vec<u8>)> {
        let state = self.net.state();
        let streams: BTreeSet<usize> = state.recorded.iter().map(|(id, ..)| *id).collect();
        state
            .recorded
            .iter()
            .map(|(id, _, bytes)| (streams.range(..*id).count(), bytes.clone()))
            .collect()
    }

    /// From now on hold in flight what the peer sends to the stream end bound at `at`, as a
    /// network whose path to that end is slower than the others: its reader finds neither bytes
    /// nor the end of the stream until the network carries them ([`Self::carry_input_at`]), so
    /// what the peer sends over its other links reaches the session first. Writes from the end
    /// are carried as before.
    #[cfg(any(
        all(
            wz_face_joins,
            feature = "connectivity",
            not(feature = "close-scope-link")
        ),
        all(
            feature = "link-admission",
            feature = "query",
            feature = "queryable",
            feature = "threads",
            feature = "push"
        ),
        wz_two_ways
    ))]
    pub(super) fn hold_input_at(&self, at: SocketAddr) {
        let mut net = self.net.state();
        let held = net
            .streams
            .iter()
            .find(|(_, end)| end.local == at)
            .map(|(&id, _)| id);
        if let Some(id) = held {
            net.in_flight.insert(id);
        }
    }

    /// Carry again what the peer sends to the stream end bound at `at`
    /// ([`Self::hold_input_at`]), first what was held in flight, in the order it was sent.
    #[cfg(any(
        all(
            feature = "link-admission",
            feature = "query",
            feature = "queryable",
            feature = "threads",
            feature = "push"
        ),
        wz_two_ways
    ))]
    pub(super) fn carry_input_at(&self, at: SocketAddr) {
        let mut net = self.net.state();
        let held = net
            .streams
            .iter()
            .find(|(_, end)| end.local == at)
            .map(|(&id, _)| id);
        if held.is_some_and(|id| net.in_flight.remove(&id)) {
            net.moves += 1;
        }
    }

    /// From now on record what the streams of the stream address `at` carry, both ways, as a
    /// capture on a host's port reads it: what a test that asserts the framing of a stream reads
    /// ([`Self::tapped`]). One address at a time; tapping another starts over.
    #[cfg(all(
        any(
            feature = "transport-lowlatency",
            all(feature = "transport-compression", not(feature = "tx-lend-only")),
            feature = "transport-multilink"
        ),
        feature = "listen",
        feature = "connectivity"
    ))]
    pub(super) fn tap_streams_at(&self, at: SocketAddr) {
        self.net.state().tapped = Some(StreamTap {
            at: Some(at),
            ..StreamTap::default()
        });
    }

    /// What the streams of the tapped address carried so far ([`Self::tap_streams_at`]).
    #[cfg(all(
        any(
            feature = "transport-lowlatency",
            all(feature = "transport-compression", not(feature = "tx-lend-only")),
            feature = "transport-multilink"
        ),
        feature = "listen",
        feature = "connectivity"
    ))]
    pub(super) fn tapped(&self) -> StreamTap {
        self.net.state().tapped.clone().unwrap_or_default()
    }

    /// From now on a stream end holds at most `bytes` its reader has not read: the stream to it
    /// takes no more past them and more again as its reader reads, as a host's socket buffers do.
    /// Two sessions that each stop reading the other fill each other's window and are left with no
    /// room either way.
    #[cfg(all(
        feature = "queryable",
        feature = "query",
        any(
            all(feature = "listen", any(wz_owes_answers, feature = "push")),
            all(feature = "replay-cache", wz_owes_answers)
        )
    ))]
    pub(super) fn bound_streams(&self, bytes: usize) {
        self.net.state().window = Some(bytes);
    }

    /// Give the streams to `peer`, whose room is withheld, room for one write once the world's
    /// clock reaches `at_us`, as [`room_for_one_write`] gives it, as a peer that reads one
    /// message then: a wait for room on a stream to it ends there, as a host's wait ends on the room
    /// it waits for, and a wait on anything else spends past it with the room given.
    #[cfg(all(
        any(
            feature = "push",
            all(wz_send_lock, feature = "listen", feature = "query")
        ),
        feature = "listen"
    ))]
    pub(super) fn room_for_one_write_at(&self, peer: SocketAddr, at_us: u64) {
        self.net.state().rooms_at.push((at_us, peer, false));
    }

    /// Give the streams to `peer`, whose room is withheld, their room back once the world's clock
    /// reaches `at_us`, as [`room_again`] gives it, as a peer that reads again then: a wait for
    /// room on a stream to it ends there. What a test gives a send whose wait it reads off the
    /// clock: room given beside the wait ([`Self::beside_withheld_room`]) is there before the wait
    /// spends anything, so a session that waits its whole bound at once spends none.
    #[cfg(feature = "push")]
    pub(super) fn room_again_at(&self, peer: SocketAddr, at_us: u64) {
        self.net.state().rooms_at.push((at_us, peer, true));
    }

    /// How many rooms given on the clock ([`Self::room_again_at`],
    /// [`Self::room_for_one_write_at`]) the clock has not reached yet.
    #[cfg(any(
        feature = "push",
        all(wz_send_lock, feature = "listen", feature = "query")
    ))]
    pub(super) fn rooms_on_the_clock(&self) -> usize {
        self.net.state().rooms_at.len()
    }

    /// From now on (`at_once`) a wait of the world's for a stream's room ends at once and finds
    /// it, as the waits of a stack that makes none do (`NoWaits`), and a sleep of the session
    /// spends its bound of the clock, as a host's sleep passes its own; else as before. Counts
    /// the waits for room asked meanwhile afresh ([`Self::room_asked_at_once`]).
    #[cfg(feature = "push")]
    pub(super) fn end_room_waits_at_once(&self, at_once: bool) {
        let mut state = self.net.state();
        state.room_waits_at_once = at_once;
        if at_once {
            state.room_asked_at_once = 0;
        }
    }

    /// How many waits for room were asked while they ended at once
    /// ([`Self::end_room_waits_at_once`]).
    #[cfg(feature = "push")]
    pub(super) fn room_asked_at_once(&self) -> usize {
        self.net.state().room_asked_at_once
    }

    /// From now on a datagram end has no room to send to `peer`, as a host's link whose transmit
    /// slots are all taken: a wait for its room spends its whole bound of the clock and finds none.
    /// What the peer sends is still carried.
    #[cfg(wz_owes_answers)]
    pub(super) fn withhold_datagram_room(&self, peer: SocketAddr) {
        self.net.state().withheld_datagrams.insert(peer);
    }

    /// Give back the room [`Self::withhold_datagram_room`] withheld.
    #[cfg(wz_owes_answers)]
    pub(super) fn give_datagram_room(&self, peer: SocketAddr) {
        self.net.state().withheld_datagrams.remove(&peer);
    }

    /// The next datagram longer than `past` bytes a socket of `host` sends is refused for `errno`,
    /// numbered as Linux numbers it and read as a host's socket reads it (`HOST_ROWS`): that
    /// datagram is lost alone, or the socket has ended.
    #[cfg(any(
        all(
            feature = "push",
            feature = "query",
            feature = "queryable",
            any(feature = "threads", feature = "link-facts", feature = "connectivity"),
            feature = "udp-listen"
        ),
        all(
            feature = "query",
            feature = "declaration-refusal-excludes",
            not(wz_told_at_once)
        )
    ))]
    pub(super) fn refuse_next_datagram_of(&self, host: IpAddr, past: usize, errno: i32) {
        self.refuse_datagrams_of(host, past, (0, 1), errno);
    }

    /// Of the datagrams longer than `past` bytes the sockets of `host` send, the first `after` go and
    /// the next `times`, one at least, are refused for `errno`, as [`Self::refuse_next_datagram_of`]
    /// refuses one: a socket whose send buffer has room for so many and fills there.
    #[cfg(any(
        all(
            feature = "push",
            feature = "query",
            feature = "queryable",
            any(feature = "threads", feature = "link-facts", feature = "connectivity"),
            feature = "udp-listen"
        ),
        all(
            feature = "query",
            feature = "declaration-refusal-excludes",
            not(wz_told_at_once)
        )
    ))]
    pub(super) fn refuse_datagrams_of(
        &self,
        host: IpAddr,
        past: usize,
        (after, times): (usize, usize),
        errno: i32,
    ) {
        assert!(times > 0, "a refusal is one datagram's at least");
        let refusals = Refusals {
            past,
            after,
            times,
            errno,
        };
        self.net.state().refused.insert(host, refusals);
    }

    /// Whether a refusal [`Self::refuse_next_datagram_of`] set for `host` still waits for its
    /// datagram.
    #[cfg(any(
        all(
            feature = "push",
            feature = "query",
            feature = "queryable",
            any(feature = "threads", feature = "link-facts", feature = "connectivity"),
            feature = "udp-listen"
        ),
        all(
            feature = "query",
            feature = "declaration-refusal-excludes",
            not(wz_told_at_once)
        )
    ))]
    pub(super) fn owes_a_refusal(&self, host: IpAddr) -> bool {
        self.net.state().refused.contains_key(&host)
    }

    /// The end bound at `at` holds at most `datagrams` unread, and what comes past them is lost, as
    /// a host's socket whose receive buffer is full loses it, its sender told nothing.
    #[cfg(all(
        feature = "connectivity",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "udp-listen"
    ))]
    pub(super) fn hold_at_most(&self, at: SocketAddr, datagrams: usize) {
        self.net.state().rooms.insert(at, datagrams);
    }

    /// How many datagrams the end bound at `at` holds unread.
    #[cfg(all(
        feature = "connectivity",
        feature = "group",
        feature = "listen",
        feature = "multicast-beside-unicast",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "udp-listen"
    ))]
    pub(super) fn unread_datagrams_at(&self, at: SocketAddr) -> usize {
        self.net.state().queues.get(&at).map_or(0, VecDeque::len)
    }

    /// For `us` of the world's clock from now no datagram socket of `host` has room for a datagram, as
    /// one whose send buffer is full until its network card drains it.
    #[cfg(feature = "push")]
    pub(super) fn fill_datagrams_for(&self, host: IpAddr, us: u64) {
        let mut state = self.net.state();
        let until = state.clock.shown_us().saturating_add(us);
        state.full_hosts.insert(host, until);
    }

    /// [`Self::fill_datagrams_for`], until [`Self::drain_datagrams_of`].
    #[cfg(feature = "push")]
    pub(super) fn fill_datagrams_of(&self, host: IpAddr) {
        self.fill_datagrams_for(host, u64::MAX);
    }

    /// Give the datagram sockets of `host` the room back [`Self::fill_datagrams_of`] took.
    #[cfg(feature = "push")]
    pub(super) fn drain_datagrams_of(&self, host: IpAddr) {
        self.net.state().full_hosts.remove(&host);
    }

    /// For `us` of the world's clock from now no socket that sends to `group` has room for a
    /// datagram, as a host's whose send buffer is full until its network card drains it.
    #[cfg(feature = "group")]
    pub(super) fn fill_group_for(&self, group: SocketAddr, us: u64) {
        let mut state = self.net.state();
        let until = state.clock.shown_us().saturating_add(us);
        state.full_groups.insert(group, until);
    }

    /// [`Self::fill_group_for`], of the session's host alone, each datagram longer than `fits`
    /// refused and every other taken.
    #[cfg(all(
        feature = "group",
        feature = "push",
        feature = "listen",
        feature = "multicast-beside-unicast",
        wz_face_places,
        wz_peer_progress
    ))]
    pub(super) fn fill_group_refusing(&self, group: SocketAddr, fits: usize, us: u64) {
        self.fill_group_for(group, us);
        let mut state = self.net.state();
        let senders = state.senders.values_mut();
        senders
            .filter(|sender| sender.group == group)
            .for_each(|sender| {
                let ours = sender.from == SESSION_HOST;
                sender.fits = if ours { fits } else { usize::MAX };
            });
    }

    /// The sockets that send to `group` take `datagrams` more and have then no room for `us` of the
    /// world's clock ([`Self::fill_group_for`]), as a host's whose send buffer holds so many.
    #[cfg(all(
        feature = "group",
        feature = "push",
        feature = "query",
        any(
            wz_request_waits,
            all(
                feature = "queryable",
                any(feature = "threads", feature = "link-facts", feature = "connectivity"),
                feature = "udp-listen"
            )
        )
    ))]
    pub(super) fn fill_group_behind(&self, group: SocketAddr, datagrams: usize, us: u64) {
        if datagrams == 0 {
            self.fill_group_for(group, us);
        } else {
            self.net.state().fills_behind = Some((group, datagrams, us));
        }
    }

    /// [`Self::fill_group_for`], until the group is given its room back.
    #[cfg(feature = "group")]
    pub(super) fn fill_group(&self, group: SocketAddr) {
        self.fill_group_for(group, u64::MAX);
    }

    /// Give the sockets that send to `group` the room back [`Self::fill_group`] took.
    #[cfg(feature = "group")]
    pub(super) fn drain_group(&self, group: SocketAddr) {
        self.net.state().full_groups.remove(&group);
    }

    /// How often the sockets that send to a group were asked for room by a wait that waits for none,
    /// since the simulation began.
    #[cfg(all(
        feature = "app-transport",
        feature = "group",
        feature = "multicast-beside-unicast",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        wz_face_places,
        wz_peer_progress
    ))]
    pub(super) fn group_room_looks(&self) -> usize {
        self.net.state().group_room_looks
    }

    /// The datagrams the sockets that send to `group` took since the simulation began.
    #[cfg(feature = "group")]
    pub(super) fn sent_to_group(&self, group: SocketAddr) -> usize {
        let state = self.net.state();
        state.sent_to_groups.get(&group).copied().unwrap_or(0)
    }

    /// The datagrams the sockets that send to `group` refused, full, since the simulation began.
    #[cfg(all(
        feature = "group",
        feature = "link-facts",
        feature = "listen",
        feature = "multicast-beside-unicast",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "udp-listen",
        wz_face_places,
        wz_peer_progress,
        not(feature = "multicast-send-hold")
    ))]
    pub(super) fn refused_of_group(&self, group: SocketAddr) -> usize {
        let state = self.net.state();
        state.refused_of_groups.get(&group).copied().unwrap_or(0)
    }

    /// The times a member began to receive `group`, its first join and each join again.
    #[cfg(all(
        feature = "group",
        any(
            all(feature = "app-transport", feature = "std"),
            all(feature = "session-counts", feature = "udp-listen")
        ),
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(super) fn joins_of_group(&self, group: SocketAddr) -> usize {
        let state = self.net.state();
        state.joins_of_groups.get(&group).copied().unwrap_or(0)
    }

    /// The receives the datagram sockets of `host` made that found nothing.
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "std",
        feature = "threads",
        feature = "udp-listen"
    ))]
    pub(super) fn empty_receives(&self, host: IpAddr) -> usize {
        let state = self.net.state();
        state.empty_receives.get(&host).copied().unwrap_or(0)
    }

    /// The sockets that receive what is sent to `group`.
    #[cfg(all(
        feature = "group",
        any(
            feature = "multicast-send-hold",
            all(
                wz_behind_waiters,
                any(feature = "liveliness", not(wz_lock_held_in_room_wait))
            )
        )
    ))]
    pub(super) fn receivers_of_group(&self, group: SocketAddr) -> usize {
        self.net
            .state()
            .members
            .get(&group)
            .map_or(0, BTreeSet::len)
    }

    /// Run `beside` once, on this thread, inside the next drop of a stream of the session's host,
    /// before the world lets go of it: the session takes the link apart there, so what another
    /// thread calls meanwhile meets it half gone.
    #[cfg(all(feature = "push", feature = "threads", feature = "model"))]
    pub(super) fn beside_the_link_drop(&self, beside: impl FnOnce() + 'static) {
        WORLD.with(|world| *world.beside_drop.borrow_mut() = Some(Box::new(beside)));
    }

    /// Run `beside` once, on this thread, inside the next receive of a datagram end that leaves it
    /// no other datagram waiting, before the datagram is lent: what another thread does between a
    /// read's questions and the record it was waiting for, the one interleaving a second thread
    /// would reach only by its schedule. Only in a form whose reads hold no lock of the session's.
    #[cfg(all(wz_owes_answers, not(wz_one_lock)))]
    pub(super) fn beside_the_last_receive(&self, beside: impl FnOnce() + 'static) {
        WORLD.with(|world| *world.beside_receive.borrow_mut() = Some(Box::new(beside)));
    }

    /// The next write of a stream to `peer` takes at most `bytes` of what it is offered, and the
    /// streams to `peer` take nothing after it until their room is given back
    /// ([`Self::give_room`], [`room_again`]), as a host's send on a non-blocking socket writes
    /// what its buffer has room for and then answers that it would block. A write offered no more
    /// than `bytes` takes them all, and the room is withheld after it all the same.
    #[cfg(feature = "push")]
    pub(super) fn cut_the_next_write(&self, peer: SocketAddr, bytes: usize) {
        self.net.state().cuts.insert(peer, bytes);
    }

    /// Each write a cut ended ([`Self::cut_the_next_write`]), in order: the bytes it was offered
    /// and the bytes it took.
    #[cfg(feature = "push")]
    pub(super) fn cut_writes(&self) -> Vec<(usize, usize)> {
        self.net.state().cut_writes.clone()
    }

    /// The next write of the stream end bound at `at` reaches the other end only in its first
    /// `kept` bytes, though its writer is told the stream took it whole, and the writes after it
    /// reach the other end behind that part: what the peer of zenoh-pico's peer reads where a send
    /// of a batch wrote part of it and the rest was dropped (`tests::short_writes`).
    #[cfg(all(feature = "push", feature = "listen", feature = "connectivity"))]
    pub(super) fn tear_the_next_write_of(&self, at: SocketAddr, kept: usize) {
        self.net.state().tears.insert(at, kept);
    }

    /// Each write a tear took part of ([`Self::tear_the_next_write_of`]), in order: the bytes it
    /// was answered and the bytes that reached the other end.
    #[cfg(all(feature = "push", feature = "listen", feature = "connectivity"))]
    pub(super) fn torn_writes(&self) -> Vec<(usize, usize)> {
        self.net.state().torn_writes.clone()
    }

    /// From now on no stack of the world tells what its peer acknowledged, as one that has no such
    /// count does.
    #[cfg(all(
        feature = "push",
        wz_peer_progress,
        any(feature = "listen", all(wz_drop_marks, feature = "link-facts"))
    ))]
    pub(super) fn count_nothing_of_peers(&self) {
        self.net.state().counts_nothing = true;
    }

    /// How often a stream of the world was asked what its peer took since the last take.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        wz_owes_answers,
        wz_peer_progress
    ))]
    pub(super) fn take_peer_asks(&self) -> usize {
        core::mem::take(&mut self.net.state().peer_asks)
    }

    /// Give back the room [`Self::withhold_room`] withheld from the streams to `peer`.
    pub(super) fn give_room(&self, peer: SocketAddr) {
        self.net.state().withheld.remove(&peer);
    }

    /// The next datagram that carries the bytes `of` carries `into`, as many, in the place of the
    /// first of them: how a test has a peer send what no build of it writes.
    #[cfg(feature = "query")]
    pub(super) fn rewrite_next(&self, of: &[u8], into: &[u8]) {
        assert_eq!(of.len(), into.len(), "a message's length is kept");
        self.net.state().rewrites.push((of.to_vec(), into.to_vec()));
    }

    /// The next message on the literal key `key` names it as what follows the key of an id no peer
    /// declared: what is left of a key whose declaration found no row.
    #[cfg(feature = "query")]
    pub(super) fn unname_next(&self, key: &str) {
        const UNDECLARED: u8 = 77;
        let named = |id| {
            let len = u8::try_from(key.len()).expect("a key of a few bytes");
            [&[id, len], key.as_bytes()].concat()
        };
        self.rewrite_next(&named(0), &named(UNDECLARED));
    }

    /// Have `fault` befall one `Fragment` the datagram end at `from` sends: the one it sends after
    /// `before` others from now on.
    #[cfg(all(feature = "push", feature = "listen"))]
    pub(super) fn fault_fragment(&self, from: SocketAddr, before: usize, fault: FragmentFault) {
        self.net.state().fragment_fault = Some(FaultedFragment {
            from,
            before,
            fault,
            held: None,
        });
    }

    /// Whether the fault of [`Self::fault_fragment`] befell its fragment.
    #[cfg(all(feature = "push", feature = "listen"))]
    pub(super) fn fragment_faulted(&self) -> bool {
        self.net.state().fragment_fault.is_none()
    }

    /// Have the datagram the end at `from` sent last, not read yet, arrive ahead of the `ahead`
    /// queued before it, as UDP may deliver it.
    #[cfg(all(
        feature = "std",
        feature = "interest-answer",
        any(feature = "listen", wz_dial_alone),
        feature = "query",
        feature = "queryable",
        feature = "push",
        debug_assertions,
        wz_place_waits
    ))]
    pub(super) fn overtake(&self, from: SocketAddr, ahead: usize) {
        let mut net = self.net.state();
        let queue = net
            .queues
            .values_mut()
            .find(|queue| queue.back().is_some_and(|last| last.from == from))
            .expect("the end's last datagram waits to be read");
        let last = queue.pop_back().expect("the queue just found holds it");
        let at = queue
            .len()
            .checked_sub(ahead)
            .expect("as many datagrams wait before it");
        queue.insert(at, last);
    }

    /// From now on every write of a datagram end or socket to `peer` is dropped as one whose writer
    /// is gone (`LinkDropCause::WriterGone`) and reaches nothing, as a host's socket whose sends
    /// fail for good: a session learns of it only from the drop of its first write after, which
    /// closes its link's gate to the sends that follow, and over a socket ends the link at the
    /// session's next read.
    pub(super) fn lose_writes_to(&self, peer: SocketAddr) {
        self.net.state().writes_lost.insert(peer);
    }

    /// Writes to `peer` reach it again from now on ([`Self::lose_writes_to`]): a link made after
    /// takes what it is sent, the one that lost a write staying closed to its sends.
    #[cfg(all(feature = "query", feature = "declaration-refusal-excludes"))]
    pub(super) fn take_writes_to(&self, peer: SocketAddr) {
        self.net.state().writes_lost.remove(&peer);
    }

    /// Run `beside` once, on this thread, inside the next wait with a bound for room withheld,
    /// before the wait spends it: a stream's sender's, made holding the link's send part
    /// (`StreamSocket::wait_writable`), or the owner's (`LinkWaits::wait_room`), which a blocking
    /// publish makes with nothing of the session held where the session's lock is the send place of
    /// every link (`wz_one_send_place`). What a test runs beside a blocking publish while it waits
    /// for its link's room, the one interleaving a second thread would reach only by its schedule.
    /// An ask with no bound runs nothing: it waits for nothing.
    pub(super) fn beside_withheld_room(&self, beside: impl FnOnce() + 'static) {
        beside_the_next_withheld_room(beside);
    }

    /// Say that no thread wakes a session of this world from here on: a wait for a wake alone
    /// (`LinkWaits::wait_wake`) that finds none made runs out at once, the clock standing, where it
    /// otherwise sleeps until one comes, with no end of its own.
    #[cfg(all(
        wz_face_places,
        wz_close_waits_place,
        feature = "query",
        feature = "queryable",
        feature = "model",
        debug_assertions
    ))]
    pub(super) fn no_wake_comes(&self) {
        self.net.state().ran_out_us = Some(0);
    }

    /// The time those waits ran out, added up ([`Self::no_wake_comes`]).
    #[cfg(all(
        wz_face_places,
        wz_close_waits_place,
        feature = "query",
        feature = "queryable",
        feature = "model",
        debug_assertions
    ))]
    pub(super) fn ran_out(&self) -> std::time::Duration {
        std::time::Duration::from_micros(self.net.state().ran_out_us.unwrap_or(0))
    }

    /// Run `f` with this thread's world held still: a wait `f` makes turns no session and no
    /// stand-in, and one for withheld room still spends its bound. For a search whose other
    /// sessions step on threads of their own.
    #[cfg(all(feature = "router", feature = "threads", feature = "model"))]
    pub(super) fn held_still<R>(&self, f: impl FnOnce() -> R) -> R {
        let was_turning = WORLD.with(|world| world.turning.replace(true));
        let made = f();
        WORLD.with(|world| world.turning.set(was_turning));
        made
    }

    /// This world's network, for a thread a test starts beside a wait to reach it
    /// (`WorldOnThread`).
    #[cfg(any(
        all(
            wz_send_lock,
            feature = "push",
            feature = "listen",
            feature = "query",
            not(wz_runtime_link_owes)
        ),
        all(
            feature = "push",
            feature = "listen",
            feature = "lease-beside-read",
            feature = "read-team",
            feature = "model"
        )
    ))]
    pub(super) fn world_net(&self) -> WorldNet {
        WorldNet(self.net.clone())
    }

    /// Run `beside` once, on this thread, inside the next pause a put that states an admission
    /// retry makes between two of its passes (`Session::retry_pause`): what a test runs while the
    /// retry waits to offer the put again, as a peer that starts reading meanwhile.
    #[cfg(all(
        feature = "admission-retry",
        feature = "listen",
        any(
            feature = "link-facts",
            all(
                feature = "threads",
                any(
                    all(feature = "push", feature = "model", not(wz_in_place)),
                    all(
                        debug_assertions,
                        feature = "query",
                        feature = "queryable",
                        wz_face_places
                    )
                )
            ),
            // A put beside a group, in every form that keeps one for the groups
            // (`tests::host_app::puts_beside_a_group`).
            all(
                unix,
                feature = "app-transport",
                feature = "group",
                feature = "multicast-beside-unicast",
                feature = "prepared-group-puts",
                feature = "push",
                feature = "threads",
                wz_prepared_puts
            )
        )
    ))]
    pub(super) fn beside_a_retry_pause(&self, beside: impl FnOnce() + 'static) {
        WORLD.with(|world| *world.beside_retry_pause.borrow_mut() = Some(Box::new(beside)));
    }

    /// Run `beside` on this thread after each write a stream of the world takes bytes of, until
    /// [`Self::stop_beside_stream_writes`]: what a test reads at the moment a frame is on its way
    /// to the peer, before the call that sent it returns.
    #[cfg(any(
        all(
            feature = "transport-shm",
            feature = "listen",
            feature = "connectivity"
        ),
        all(
            wz_owners,
            wz_face_places,
            wz_runtime_link_owes,
            feature = "driven-reader",
            feature = "model",
            feature = "listen",
            feature = "push"
        ),
        all(
            feature = "gossip",
            feature = "push",
            feature = "threads",
            feature = "model",
            not(wz_told_at_once)
        ),
        all(
            wz_place_waits,
            not(wz_dial_alone),
            wz_runtime_link_owes,
            feature = "push"
        ),
        all(feature = "push", feature = "listen")
    ))]
    pub(super) fn beside_stream_writes(&self, beside: impl FnMut() + 'static) {
        WORLD.with(|world| *world.beside_writes.borrow_mut() = Some(Box::new(beside)));
    }

    /// Run `beside` inside each wake of an owner's set from now on, on the thread that wakes it: what
    /// the owner does before its waker goes on, on a host whose one processor runs the owner first.
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "std"
    ))]
    pub(super) fn beside_set_wakes(&self, beside: impl FnMut() + 'static) {
        let before = WORLD.with(|world| world.beside_set_wakes.replace(Some(Box::new(beside))));
        // What ran before may hold an owner, whose drop wakes a set.
        drop(before);
    }

    /// Run nothing more beside the world's stream writes ([`Self::beside_stream_writes`]).
    #[cfg(any(
        all(
            feature = "transport-shm",
            feature = "listen",
            feature = "connectivity"
        ),
        all(
            wz_owners,
            wz_face_places,
            wz_runtime_link_owes,
            feature = "driven-reader",
            feature = "model",
            feature = "listen",
            feature = "push"
        ),
        all(
            wz_place_waits,
            not(wz_dial_alone),
            wz_runtime_link_owes,
            feature = "push"
        ),
        all(feature = "push", feature = "listen")
    ))]
    pub(super) fn stop_beside_stream_writes(&self) {
        WORLD.with(|world| world.beside_writes.borrow_mut().take());
    }

    /// From now on the reads the session under test makes of the clock move it at the schedule's
    /// draw, the rest of the world going on meanwhile (`SetClock::move_as_read`).
    #[cfg(all(feature = "push", feature = "listen"))]
    pub(super) fn move_clock_as_read(&self) {
        WORLD.with(|world| world.clock_moved.set(Some(0)));
    }

    /// How far the reads of the clock have moved it (`Self::move_clock_as_read`), which move it no
    /// more from here on.
    #[cfg(all(feature = "push", feature = "listen"))]
    pub(super) fn clock_moved_us(&self) -> u64 {
        WORLD.with(|world| world.clock_moved.take()).unwrap_or(0)
    }

    /// Have one read the session under test makes of the clock, the one behind `reads_before` more,
    /// find `ms` gone, the rest of the world having gone on meanwhile, and run `after` then: a thread
    /// kept from running there, wherever it was, with whatever it holds.
    #[cfg(all(
        wz_group_beside,
        wz_keeps_between,
        feature = "keep-alive-after-send",
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "query-replies-with-final",
        feature = "multicast-beside-unicast"
    ))]
    pub(super) fn stall_at_read(
        &self,
        reads_before: usize,
        ms: u64,
        after: impl FnOnce() + 'static,
    ) {
        WORLD.with(|world| {
            *world.stall.borrow_mut() = Some(Stall {
                reads_before,
                ms,
                after: Box::new(after),
            });
        });
    }

    /// Whether that read came; none finds the time gone from here on.
    #[cfg(all(
        wz_group_beside,
        wz_keeps_between,
        feature = "keep-alive-after-send",
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "query-replies-with-final",
        feature = "multicast-beside-unicast"
    ))]
    pub(super) fn stalled(&self) -> bool {
        WORLD
            .with(|world| world.stall.borrow_mut().take())
            .is_none()
    }

    /// From now on a dial of the world's streams returns with its connection still being made, which
    /// the world's next turn makes: the dial's answer is found by the wait of a read, as a connect
    /// on a host whose stack has not answered it yet.
    #[cfg(all(feature = "push", feature = "listen"))]
    pub(super) fn answer_dials_late(&self) {
        self.net.state().answers_late = true;
    }

    /// From now on a wait at rest, one that found none of its inputs ready on a turn made while
    /// the world rested that left it resting ([`world_rests`]), spends its bound of the clock
    /// and finds nothing, as a host's wait that nothing ends does, where before it found
    /// nothing at once with the clock standing: how a test whose subject is a read that reads
    /// until a deadline its waits spend (the read task's quiet read) reaches that deadline, the
    /// time between the world's events being the waits' and not the test's. A wait asked with no
    /// bound still spends nothing.
    pub(super) fn spend_idle_waits(&self) {
        WORLD.with(|world| world.spends_idle.set(true));
    }

    /// Whether the stream a wait names by the number asked is open yet, for a readiness set of a
    /// test's own, which holds no closed one, as a host's kernel does.
    #[cfg(all(
        wz_owners,
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(super) fn open_streams(&self) -> impl Fn(WaitOn) -> bool + Send + Sync + 'static {
        let net = self.net.clone();
        move |on| {
            uncounted(|| match on {
                WaitOn::Socket(id) => net.state().streams.contains_key(&id),
                _ => true,
            })
        }
    }

    /// From now on a wait the test's thread makes blocks as a host's does: it turns the world
    /// until it finds input, or until the world rests, when it runs the test's hook for a wait at
    /// rest (`Self::beside_idle_wait`) or spends its bound and finds nothing
    /// (`SimWaits::ready_when_blocked`). No wait ends early on a turn the schedule deferred, so
    /// each wait of a read on the test's thread is one a read task on a host makes.
    pub(super) fn waits_block(&self) {
        WORLD.with(|world| world.blocks.set(true));
    }

    /// [`Self::waits_block`], each such wait asleep for its bound on the search's clock before the
    /// session's passes: that clock moves only once every other thread of the run sleeps, so a
    /// thread the schedule took in the middle of a write ends it, as it does on a host whose read
    /// sleeps. With a bare turn given up, a bound of the session's clock passes for each point
    /// another thread goes on by, and a lease runs out while that thread holds a link's place.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        feature = "lease-beside-read",
        feature = "model"
    ))]
    pub(super) fn waits_sleep(&self) {
        self.waits_block();
        WORLD.with(|world| world.sleeps.set(true));
    }

    /// Read `session` as its read task reads it (`Session::read_as_task`), on the test's thread,
    /// its waits blocking (`Self::waits_block`), with the rest of the world handed to it: each
    /// time the read waits with the world at rest, `at_rest` runs inside that wait with how many
    /// rests came before, and the wait goes on to what it brought about, as a read task's wait goes
    /// on to what the program's thread sends meanwhile. The first `at_rest` that returns false
    /// ends the read task's run (`Session::end_reader_run`), which the read returns at.
    #[cfg(all(
        feature = "push",
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(super) fn read_task_at_each_rest<L: CoopLinks + 'static>(
        &self,
        session: &EngineHold<Session<L, SetClock>>,
        at_rest: impl FnMut(usize) -> bool + 'static,
    ) {
        /// The hook of rest `rest`, which sets the next one's.
        fn at_rest_from<L: CoopLinks + 'static>(
            at_rest: Rc<RefCell<dyn FnMut(usize) -> bool>>,
            session: EngineHold<Session<L, SetClock>>,
            ended: Rc<Cell<bool>>,
            rest: usize,
        ) {
            beside_a_later_idle_wait(
                || true,
                move || {
                    let more = (at_rest.borrow_mut())(rest);
                    if more {
                        at_rest_from(at_rest, session, ended, rest + 1);
                    } else {
                        ended.set(true);
                        session.end_reader_run();
                    }
                },
            );
        }
        self.waits_block();
        let ended = Rc::new(Cell::new(false));
        at_rest_from(
            Rc::new(RefCell::new(at_rest)),
            session.clone(),
            ended.clone(),
            0,
        );
        // A read that waited out its bound with nothing found returns, as a read task's read does,
        // and the task reads again.
        for _ in 0..STEPS {
            session.read_as_task().expect("the session is open");
            if ended.get() {
                return;
            }
        }
        panic!(
            "the read task's run did not end within {STEPS} reads (seed {:#x})",
            self.seed
        );
    }

    /// How many datagrams the world's links lent, one kept and lent again counted again.
    #[cfg(all(feature = "push", feature = "queryable"))]
    pub(super) fn lends(&self) -> usize {
        links_lent()
    }

    /// How many datagrams the world's links were asked to read on from
    /// (`SessionDatagramLink::unit_after`).
    #[cfg(feature = "push")]
    pub(super) fn read_ons(&self) -> usize {
        WORLD.with(|world| world.read_ons.get())
    }

    /// Run `run` once, on this thread, inside the first wait at rest once `when` holds, before that wait would spend its bound
    /// ([`Self::spend_idle_waits`], without which no wait runs it): what a test does beside a read
    /// that waits with nothing of its session held, the one interleaving a second thread would
    /// reach only by its schedule. The wait then finds ready what `run` brought about, or, where
    /// it brought nothing about, spends its bound as a host's wait nothing ends does.
    pub(super) fn beside_idle_wait(
        &self,
        when: impl Fn() -> bool + 'static,
        run: impl FnOnce() + 'static,
    ) {
        beside_a_later_idle_wait(when, run);
    }

    /// Call `turn` at each turn of the world, beside its stand-ins and the sessions handed to it,
    /// for as long as the hold lasts: what a test does at the turn a wait of a read makes, after the
    /// read's step and before the wait looks at what it waits on (`SimWaits::ready_after_turn`),
    /// the window in which a wake made from another thread must be kept for the look. It holds the
    /// world from no rest.
    #[cfg(all(
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable"
    ))]
    pub(super) fn beside_each_turn(&self, turn: impl Fn() + 'static) -> Beside {
        WORLD.with(|world| {
            let id = world.next_engine.get();
            world.next_engine.set(id.wrapping_add(1));
            world.engines.borrow_mut().push(Handed {
                id,
                step: Rc::new(turn),
                // What the test runs may reach any session, so no mark is set aside for it.
                #[cfg(debug_assertions)]
                owns: Rc::new(|_| true),
                rests: Rc::new(|| true),
            });
            Beside { id }
        })
    }

    /// Note from here on each step of a session the world makes (`step_turned`), as a call whose
    /// wait turns the world does, until [`Self::steps_inside`] takes the notes.
    #[cfg(all(feature = "router", debug_assertions))]
    pub(super) fn note_steps_inside(&self) {
        WORLD.with(|world| *world.steps_inside.borrow_mut() = Some(Vec::new()));
    }

    /// The steps noted since [`Self::note_steps_inside`]: the locks the call around each held.
    #[cfg(all(feature = "router", debug_assertions))]
    pub(super) fn steps_inside(&self) -> Vec<LocksAround> {
        WORLD.with(|world| world.steps_inside.take().unwrap_or_default())
    }

    /// The simulation's clock: the one every session and stand-in of the world runs on, handed out
    /// here alone, and what a test reads where something it runs cannot reach the simulation
    /// (`Self::beside_withheld_room`).
    pub(super) fn clock(&self) -> SetClock {
        self.clock.clone()
    }

    /// A time base whose program tells the world's time ([`Self::clock`]), and says it moved on only
    /// where the test has it say so (`TimeBaseHold::advanced`).
    #[cfg(all(
        feature = "threads",
        feature = "model",
        feature = "time-base",
        any(
            feature = "link-tasks",
            feature = "paced-window",
            feature = "lease-beside-read",
            all(
                feature = "listen",
                feature = "push",
                feature = "query",
                feature = "queryable",
                wz_face_places,
                wz_close_waits_place,
                debug_assertions
            )
        )
    ))]
    pub(super) fn program_time(&self) -> wz_node_time::time_base::TimeBaseHold {
        use wz_node_time::time_base::{ProgramTime, TimeBaseHold, TimeBaseStorage};

        struct Tells(SetClock);

        impl ProgramTime for Tells {
            fn now_ns(&self) -> u64 {
                self.0.now_us() * 1000
            }
        }

        TimeBaseHold::new(
            Box::leak(Box::new(TimeBaseStorage::new())),
            Box::new(Tells(self.clock())),
        )
        .expect("a storage of its own")
    }

    /// Move the program's `time` ([`Self::program_time`]) eight ticks of `tick_ms` on, on a thread of
    /// a run of [`every_schedule`], each in two words one after the other, so the second may be said
    /// while the thread that sends the keep-alives answers the first: the stand-in hears the session
    /// for each tick, though the host's time moved a millisecond in it. The first tick may have
    /// spoken in the bring-up, and owes nothing.
    #[cfg(all(
        feature = "threads",
        feature = "model",
        feature = "time-base",
        any(
            feature = "link-tasks",
            feature = "paced-window",
            feature = "lease-beside-read"
        )
    ))]
    pub(super) fn heard_in_program_time(
        &self,
        time: &wz_node_time::time_base::TimeBaseHold,
        tick_ms: u64,
    ) {
        for tick in 0..8 {
            let left = self.addressed_to(STAND_IN_AT);
            for part_ms in [tick_ms / 2, tick_ms - tick_ms / 2] {
                self.advance_ms(part_ms);
                time.advanced();
            }
            // The model's clock moves only once every other thread of the run sleeps.
            wz_host_sync::sleep_ms(1);
            assert!(
                tick == 0 || self.addressed_to(STAND_IN_AT) > left,
                "tick {tick} of the program's time ended silent"
            );
        }
    }

    /// Turn the world until `done`, the clock standing still: how a test whose sessions are all
    /// handed to the world waits, as a test of sessions stepped by their read tasks only looks.
    #[cfg(any(
        feature = "push",
        feature = "listen",
        wz_initial_final,
        feature = "keyexpr-declare-on-use"
    ))]
    pub(super) fn turns_until(&self, what: &str, done: impl FnMut() -> bool) {
        self.turns(0, what, done);
    }

    /// [`Self::turns_until`], the clock moved on by `step_ms` after each turn.
    #[cfg(any(
        all(feature = "listen", feature = "query", feature = "queryable"),
        feature = "push"
    ))]
    pub(super) fn turns_with_time(&self, step_ms: u64, what: &str, done: impl FnMut() -> bool) {
        self.turns(step_ms, what, done);
    }

    /// Turn the world until a turn made while the world rested ([`world_rests`]) leaves it
    /// resting, the clock standing still: the turn made at rest steps each handed session through
    /// what falls due at this reading of the clock without input. What a test of handed sessions
    /// asserts an absence after, which was then never coming.
    pub(super) fn turns_to_rest(&self) {
        for _ in 0..STEPS {
            let at_rest = world_rests();
            self.turn();
            if at_rest && world_rests() {
                return;
            }
        }
        panic!(
            "the world did not rest within {STEPS} turns (seed {:#x}): {:?}",
            self.seed,
            restless()
        );
    }

    #[cfg(any(
        feature = "push",
        feature = "listen",
        wz_initial_final,
        feature = "keyexpr-declare-on-use"
    ))]
    fn turns(&self, advance_ms: u64, what: &str, mut done: impl FnMut() -> bool) {
        for _ in 0..STEPS {
            if done() {
                return;
            }
            self.turn();
            self.advance_ms(advance_ms);
        }
        assert!(
            done(),
            "{what} did not come within {STEPS} turns (seed {:#x})",
            self.seed
        );
    }

    /// Move the clock on by `ms`.
    pub(super) fn advance_ms(&self, ms: u64) {
        self.clock.advance_ms(ms);
        WORLD.with(World::moved);
    }

    /// Let [`OPENING_MS`] pass, a `step` of the sessions each ten milliseconds.
    #[cfg(feature = "group")]
    pub(super) fn opening_passes(&self, mut step: impl FnMut()) {
        for _ in 0..OPENING_MS / 10 {
            self.advance_ms(10);
            step();
        }
    }

    /// Move the clock on by `us`: for a bound finer than a millisecond.
    #[cfg(any(
        feature = "paced-window",
        feature = "query",
        feature = "ticker",
        all(
            feature = "app-transport",
            feature = "group",
            feature = "liveliness",
            feature = "multicast-beside-unicast"
        ),
        all(
            feature = "listen",
            feature = "push",
            feature = "link-facts",
            wz_drop_marks,
            wz_owes_answers
        )
    ))]
    pub(super) fn advance_us(&self, us: u64) {
        self.clock.advance_us(us);
        WORLD.with(World::moved);
    }

    /// From now on note the time and the first byte of each datagram sent ([`Self::timed_to`]).
    #[cfg(all(feature = "fragment-pacing", not(feature = "tx-lend-only")))]
    pub(super) fn time_datagrams(&self) {
        self.net.state().timed = Some(Vec::new());
    }

    /// The clock and the first byte of each datagram sent to `at` since
    /// [`Self::time_datagrams`], in the order they were sent.
    #[cfg(all(feature = "fragment-pacing", not(feature = "tx-lend-only")))]
    pub(super) fn timed_to(&self, at: SocketAddr) -> Vec<(u64, u8)> {
        self.net
            .state()
            .timed
            .iter()
            .flatten()
            .filter(|(_, to, _)| *to == at)
            .map(|&(sent_us, _, header)| (sent_us, header))
            .collect()
    }

    /// The datagrams sent to `at` since the simulation began, whether or not anything was bound
    /// there: what a test that asserts nothing was dialled reads, an open that dials sending its
    /// first datagram to the address it dials.
    pub(super) fn addressed_to(&self, at: SocketAddr) -> usize {
        self.net.addressed_to(at)
    }

    /// From now on take each dial `host` makes of `to` and end it at once with nothing sent,
    /// whether or not a listener is there, until [`Self::answer_dials`]: as a recording relay in
    /// front of a node that does not listen yet, which takes the dial and closes it once its own
    /// connect to the node is refused, so the dialler reads its connect made and the stream ended.
    #[cfg(all(
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(super) fn end_dials_unanswered(&self, host: IpAddr, to: SocketAddr) {
        self.net.state().unanswered.insert((host, to));
    }

    /// From now on have each dial `host` makes of `to` that its listener takes ended by the
    /// listener's end once its first write left, with nothing more sent: as a node that answers
    /// the dial's InitSyn and closes the link without a Close, its way of refusing a second link
    /// to a node it holds a session with.
    #[cfg(all(
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(super) fn end_dials_after_answer(&self, host: IpAddr, to: SocketAddr) {
        self.net.state().ended_after_answer.insert((host, to));
    }

    /// Have the dials `host` makes of `to` reach its listener again, ended unanswered no more
    /// ([`Self::end_dials_unanswered`]).
    #[cfg(all(
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(super) fn answer_dials(&self, host: IpAddr, to: SocketAddr) {
        self.net.state().unanswered.remove(&(host, to));
    }

    /// Put `fault` on the newest stream `host` dialled to `to`: where the dialler's end of it is
    /// bound. Panics where `host` dialled none.
    #[cfg(all(
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(super) fn fault_stream_from(
        &self,
        host: IpAddr,
        to: SocketAddr,
        fault: StreamFault,
    ) -> SocketAddr {
        let mut net = self.net.state();
        let at = net
            .dialled_from(host, to)
            .expect("the host dialled the address");
        let (id, other) = net
            .streams
            .iter()
            .find(|(_, end)| end.local == at)
            .map(|(&id, end)| (id, end.other))
            .expect("the dialled stream");
        match fault {
            StreamFault::BothEnds => net.end_stream(id),
            StreamFault::DiallerEnd | StreamFault::DiallerReset => {
                net.silenced.insert(other);
                if fault == StreamFault::DiallerReset {
                    net.reset.insert(id);
                    if let Some(end) = net.streams.get_mut(&id) {
                        end.inbox.clear();
                    }
                }
                net.end_stream(id);
            }
            StreamFault::DiallerSendsLost => {
                net.sends_lost.insert(id);
                net.moves += 1;
            }
        }
        at
    }

    /// The stream ends of the connections `host` dialled to `to` that have not ended: the
    /// dialler's and the listener's. A silenced end the dialler's went from counts until it ends.
    #[cfg(all(
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(super) fn open_stream_ends(&self, host: IpAddr, to: SocketAddr) -> (usize, usize) {
        let net = self.net.state();
        let open = |of: &dyn Fn(&StreamEnd) -> bool| {
            net.streams
                .values()
                .filter(|end| !end.ended && of(end))
                .count()
        };
        (
            open(&|end| end.local.ip() == host && end.peer == to),
            open(&|end| end.local == to && end.peer.ip() == host),
        )
    }

    /// The stream dials `host` made to `to` since the simulation began.
    #[cfg(all(
        feature = "listen",
        any(
            feature = "push",
            all(feature = "query", feature = "queryable", feature = "threads")
        )
    ))]
    pub(super) fn dialled(&self, host: IpAddr, to: SocketAddr) -> DialCount {
        self.net
            .state()
            .dialled
            .get(&(host, to))
            .copied()
            .unwrap_or_default()
    }

    /// From now on hold in flight what each end of every stream made so far is sent: neither end
    /// reads its peer again, nor its peer's end of the stream, as two hosts whose path broke. The
    /// streams made after carry both ways.
    #[cfg(all(feature = "listen", feature = "query", feature = "queryable"))]
    pub(super) fn break_every_stream(&self) {
        let mut net = self.net.state();
        let made: Vec<usize> = net.streams.keys().copied().collect();
        net.in_flight.extend(made);
    }

    /// Carry what [`Self::break_every_stream`] held in flight, as two hosts whose path is whole
    /// again.
    // Called by the tests of owned faces alone (`tests::owned_faces`), built where they are.
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "std"
    ))]
    pub(super) fn mend_every_stream(&self) {
        self.net.state().in_flight.clear();
        WORLD.with(World::moved);
    }

    /// How often a link of the world waited for its own peer's input: each such wait leaves every
    /// other link its thread reads unread.
    #[cfg(any(
        all(feature = "listen", feature = "query", feature = "queryable"),
        all(feature = "listen", feature = "push", not(feature = "threads"))
    ))]
    pub(super) fn waits_on_one_stream(&self) -> usize {
        self.net.state().stream_waits
    }

    /// How often a stream of the world was read, as a host's stack counts its receive calls.
    #[cfg(all(
        feature = "app-transport",
        feature = "listen",
        feature = "push",
        feature = "link-settings"
    ))]
    pub(super) fn stream_reads(&self) -> usize {
        self.net.state().stream_reads
    }

    /// Whether a driver told to wait on `waits` would turn again now: one of them is ready
    /// (`NetState::drive_ready`).
    #[cfg(all(
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        feature = "open-plan",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "scout-autoconnect",
        feature = "std"
    ))]
    pub(super) fn ends_a_drivers_wait(&self, waits: &[DriveHandle]) -> bool {
        let state = self.net.state();
        waits.iter().any(|&wait| state.drive_ready(wait))
    }

    /// What waits at the session's host, read by none of its steps yet (`Net::waiting_on`).
    #[cfg(any(wz_owes_answers, feature = "push"))]
    pub(super) fn waiting_for_the_session(&self) -> usize {
        self.net.waiting_on(SESSION_HOST)
    }

    /// The bounds of the waits the session asked of its links since the last take, in order, in
    /// microseconds.
    pub(super) fn take_waits(&self) -> Vec<u64> {
        self.take_asked_waits()
            .into_iter()
            .map(|wait| wait.bound_us)
            .collect()
    }

    /// Have the world's peers go on beside each wait of the session's for room from here on, a turn in
    /// each millisecond of it, as those of a host do: a wait turns the world once else, however long.
    #[cfg(all(
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable"
    ))]
    pub(super) fn turns_beside_waits(&self) {
        WORLD.with(|world| world.turns_beside.set(true));
    }

    /// Have the world's host tell its time, `us` past where it stood: the world moves it in no wait, as
    /// it does the session's clock, so the two go apart as they do where the program keeps its own.
    #[cfg(all(
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable"
    ))]
    pub(super) fn host_tells(us: u64) -> u64 {
        WORLD.with(|world| {
            let told = world.host_us.get().unwrap_or(0) + us;
            world.host_us.set(Some(told));
            told
        })
    }

    /// The waits the session asked of its links since the last take, in order, each with the
    /// inputs it named: what a test of what one wait covers reads.
    pub(super) fn take_asked_waits(&self) -> Vec<AskedWait> {
        WORLD.with(|world| core::mem::take(&mut *world.waits.borrow_mut()))
    }

    /// How many waits the session asked since the last take as its close told them it began
    /// (`LinkWaits::close_began`); `None` where none did.
    #[cfg(all(
        feature = "listen",
        feature = "liveliness",
        feature = "push",
        feature = "query",
        feature = "queryable",
        wz_window_waits,
        not(wz_told_at_once)
    ))]
    pub(super) fn close_told_after(&self) -> Option<usize> {
        WORLD.with(|world| world.close_told.get())
    }

    /// Whether from here on each step the test or the world makes of a session is a read of the session's own
    /// (`Session::read_as_its_own`), as its read task makes it, or, in a build of one thread, a spin: a
    /// callback's reply waits for room there, and in no step of the program's
    /// (`Session::steps_for_program`).
    #[cfg(all(wz_replies_wait, any(feature = "push", feature = "replay-cache")))]
    pub(super) fn reads_for_itself(&self, itself: bool) {
        WORLD.with(|world| world.own_reads.set(itself));
    }

    /// Whether the stack under each datagram link placed from here on keeps a timer of its own, as
    /// the link says once where it is placed.
    #[cfg(all(wz_runtime_link_steps, feature = "listen", feature = "push"))]
    pub(super) fn links_keep_a_timer(&self, timed: bool) {
        WORLD.with(|world| world.timed.set(timed));
    }

    /// Step `engine` with the bound `most_ms` and turn the world after each step, until
    /// `done`, the clock standing still.
    pub(super) fn steps_until<L: CoopLinks + 'static>(
        &self,
        engine: &Session<L, SetClock>,
        most_ms: u32,
        what: &str,
        done: impl FnMut() -> bool,
    ) {
        self.steps(engine, most_ms, 0, what, done);
    }

    /// [`Self::steps_until`], the clock moved on by `step_ms` after each step: a step's bound
    /// of time passes for each.
    pub(super) fn steps_with_time<L: CoopLinks + 'static>(
        &self,
        engine: &Session<L, SetClock>,
        step_ms: u32,
        what: &str,
        done: impl FnMut() -> bool,
    ) {
        self.steps(engine, step_ms, u64::from(step_ms), what, done);
    }

    /// Whether the world rests with `engine`, a session the test steps: the session holds no
    /// input, owes no write and has nothing waiting for it at its host ([`engine_rests`]), and
    /// the world rests ([`world_rests`]).
    pub(super) fn rests<L: CoopLinks + 'static>(&self, engine: &Session<L, SetClock>) -> bool {
        engine_rests(engine, &self.net, host_of(engine)) && world_rests()
    }

    /// Step `engine` bounded at nothing and turn the world after each step until a step made
    /// while the world rested with the session ([`Self::rests`]) leaves it resting, the clock
    /// standing still: the step made at rest does what falls due at this reading of the clock
    /// without input. What a test counts after it is the test's own doing, and what it finds
    /// absent then was never coming.
    pub(super) fn rest<L: CoopLinks + 'static>(&self, engine: &Session<L, SetClock>) {
        for _ in 0..STEPS {
            let at_rest = self.rests(engine);
            step(engine, 0).expect("a session without its read task steps");
            self.turn();
            if at_rest && self.rests(engine) {
                return;
            }
        }
        panic!(
            "the session did not rest within {STEPS} steps (seed {:#x}): input held {}, a write \
             owed {}, {} waiting at its host, {:?}",
            self.seed,
            engine.holds_input(),
            engine.owes_write(),
            self.net.waiting_on(host_of(engine)),
            restless()
        );
    }

    /// Step `engine` bounded at nothing and turn the world until its session has ended, the clock
    /// standing still. The step in which the session ends may be refused as closed: that refusal
    /// is the end the test waits for, and any other fails it.
    #[cfg(any(wz_owes_answers, feature = "push"))]
    pub(super) fn steps_until_closed<L: CoopLinks + 'static>(
        &self,
        engine: &Session<L, SetClock>,
        what: &str,
    ) {
        for _ in 0..STEPS {
            if SessionDrive::is_closed(engine) {
                return;
            }
            match step(engine, 0) {
                Ok(()) | Err(StepRefused::Closed) => {}
                Err(refused) => panic!("a session without its read task steps: {refused:?}"),
            }
            if WORLD.with(World::turns_now) {
                self.turn();
            }
        }
        assert!(
            SessionDrive::is_closed(engine),
            "{what} did not come within {STEPS} steps (seed {:#x})",
            self.seed
        );
    }

    /// Read `engine` (`SessionDrive::read`, with no bound of its own) until `done`, the clock
    /// standing still: the waits of the reads turn the world. What a read answers is not looked
    /// at, as a program that reads in a loop does not look at it. How many reads it took, which
    /// a test of what one read hands out counts.
    pub(super) fn reads_until<L: CoopLinks + 'static, Abi: wz_capi_port::EngineCallbacks>(
        &self,
        engine: &Session<L, SetClock, Abi>,
        what: &str,
        mut done: impl FnMut() -> bool,
    ) -> usize {
        for reads in 0..STEPS {
            if done() {
                return reads;
            }
            let _ = SessionDrive::read(engine, false);
        }
        assert!(
            done(),
            "{what} did not come within {STEPS} reads (seed {:#x})",
            self.seed
        );
        STEPS
    }

    fn steps<L: CoopLinks + 'static>(
        &self,
        engine: &Session<L, SetClock>,
        most_ms: u32,
        advance_ms: u64,
        what: &str,
        mut done: impl FnMut() -> bool,
    ) {
        for _ in 0..STEPS {
            if done() {
                return;
            }
            match step(engine, most_ms) {
                Ok(()) => {}
                // What the test waits for came with the session's end, in this step.
                Err(StepRefused::Closed) if done() => return,
                Err(refused) => {
                    panic!("{what}: a session without its read task steps: {refused:?}")
                }
            }
            if WORLD.with(World::turns_now) {
                self.turn();
            }
            self.advance_ms(advance_ms);
        }
        assert!(
            done(),
            "{what} did not come within {STEPS} steps (seed {:#x})",
            self.seed
        );
    }
}

/// The world's dialling stand-ins ([`Sim::tcp_stand_in_dialling`], [`Sim::udp_stand_in_dialling`])
/// as a hook holds them ([`Sim::dialler`]): the simulation's network, clock and seed, and not its
/// end. A hook a test runs inside a wait of a read begins a dial with it, which connects at once
/// and is turned by the world's turns, so the wait finds the port it waits on ready with no open
/// waiting on the test's thread.
#[cfg(feature = "listen")]
#[derive(Clone)]
pub(super) struct Dialler {
    net: Net,
    clock: SetClock,
    seed: u64,
    lease_ms: u64,
}

#[cfg(feature = "listen")]
impl Dialler {
    /// The stand-ins it begins from here on advertise `lease_ms`.
    #[cfg(feature = "push")]
    pub(super) fn leasing(self, lease_ms: u64) -> Dialler {
        Dialler { lease_ms, ..self }
    }

    /// [`Sim::tcp_stand_in_dialling_with`].
    pub(super) fn tcp(
        &self,
        host: IpAddr,
        to: SocketAddr,
        zid: u8,
        whatami: WhatAmI,
        catch_all: CatchAll,
    ) -> StandIn {
        let batch = usize::from(super::params(whatami, zid).batch_size);
        let links = IpLinks::<SimUdpSocket, SimTcpDial>::new(host, SimTcpDial::on(host))
            .with_tx_buffers(ROUTER_TX_SLOTS, batch);
        let opened =
            <StandInLinks as SessionLinks<OneTask>>::open_initiator(&links, Locator::tcp(to))
                .expect("a session listens where the stand-in dials");
        let at = self
            .net
            .state()
            .dialled_from(host, to)
            .expect("the dial made a stream");
        // Read by the stand-in's record while the session, which owns the link, runs.
        // SAFETY: the copy is read while the link's sink, kept beside it here, lives.
        let link = unsafe { opened.pump().reference() };
        let session = StandInSession::start(
            wz_runtime_coop::ip_link::opened_behind_tables(opened),
            StandInNode {
                zid,
                whatami,
                role: SessionRole::Initiator,
                catch_all,
                lease_ms: self.lease_ms,
                req_id_res: STAND_IN_IDS,
                #[cfg(feature = "shared-key-ids")]
                dictionary: stand_in_dictionary(),
            },
            Arc::new(Mutex::new(Seen::default())),
            SeededEntropy(self.seed ^ STAND_IN_STREAM),
            self.clock.clone(),
        );
        let seen = session.seen.clone();
        Sim::hold_stand_in(
            &self.net,
            at,
            zid,
            StandInLink::Running(RunningStandIn::over(session, link)),
            seen,
        )
    }

    /// [`Sim::udp_stand_in_dialling`].
    #[cfg(feature = "udp-listen")]
    pub(super) fn udp(&self, host: IpAddr, to: SocketAddr, zid: u8, whatami: WhatAmI) -> StandIn {
        let batch = usize::from(super::params(whatami, zid).batch_size);
        let links = IpLinks::<SimUdpSocket, SimTcpDial>::new(host, SimTcpDial::on(host))
            .with_tx_buffers(ROUTER_TX_SLOTS, batch);
        let opened =
            <StandInLinks as SessionLinks<OneTask>>::open_initiator(&links, Locator::udp(to))
                .expect("the stand-in binds a datagram address to dial from");
        let at = self
            .net
            .state()
            .bound_last_on(host)
            .expect("the dial bound a datagram address");
        // Read by the stand-in's record while the session, which owns the link, runs.
        // SAFETY: the copy is read while the link's sink, kept beside it here, lives.
        let link = unsafe { opened.pump().reference() };
        let session = StandInSession::start(
            wz_runtime_coop::ip_link::opened_behind_tables(opened),
            StandInNode {
                zid,
                whatami,
                role: SessionRole::Initiator,
                catch_all: CatchAll::None,
                lease_ms: self.lease_ms,
                req_id_res: STAND_IN_IDS,
                #[cfg(feature = "shared-key-ids")]
                dictionary: stand_in_dictionary(),
            },
            Arc::new(Mutex::new(Seen::default())),
            SeededEntropy(self.seed ^ STAND_IN_STREAM),
            self.clock.clone(),
        );
        let seen = session.seen.clone();
        Sim::hold_stand_in(
            &self.net,
            at,
            zid,
            StandInLink::Running(RunningStandIn::over(session, link)),
            seen,
        )
    }
}

impl Drop for Sim {
    fn drop(&mut self) {
        // An owner let go of gives its faces back to its session, which reaches the network.
        #[cfg(all(wz_owners, feature = "driven-reader"))]
        drop(WORLD.with(|world| world.owners_made.take()));
        // What was set beside a wait and never ran goes too, while the world stands: it may hold
        // a session, whose close writes to it, which the thread's end could no longer reach.
        let handed = WORLD.with(|world| {
            world.live.set(false);
            #[cfg(wz_runtime_link_steps)]
            world.timed.set(false);
            world.net.borrow_mut().take();
            (
                world.engines.take(),
                world.beside_idle.borrow_mut().take(),
                world.beside.borrow_mut().take(),
                world.beside_receive.borrow_mut().take(),
                world.beside_drop.borrow_mut().take(),
                #[cfg(feature = "push")]
                world.beside_waits.borrow_mut().take(),
                #[cfg(all(
                    wz_owners,
                    feature = "driven-reader",
                    feature = "listen",
                    feature = "push",
                    feature = "query",
                    feature = "queryable",
                    feature = "threads",
                    feature = "std"
                ))]
                world.beside_set_wakes.borrow_mut().take(),
            )
        });
        drop(handed);
    }
}

/// The host `10.0.0.{last}` of the world, beside the session's.
#[cfg(all(feature = "listen", feature = "query", feature = "queryable"))]
pub(super) fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// A session of the world that listens on a `tcp/` port the world's stack picks on the host `at` and
/// dials nothing, with the endpoint it is bound to, held by the test, under the policies `policy`
/// makes of its config. `tune` states what a test changes.
#[cfg(all(feature = "listen", feature = "query", feature = "queryable"))]
pub(super) fn world_listener_under(
    sim: &Sim,
    at: IpAddr,
    tune: impl FnOnce(&mut crate::tests::Stated),
    policy: impl FnOnce(&crate::CoopConfig) -> wz_session_core::policy::SessionPolicy,
) -> (EngineHold<IpEngine>, String) {
    let mut config = super::client_config()
        .with(|config| crate::CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: super::config_zid(0xa1),
            ..asks
        })
        .listen(vec![format!("tcp/{at}:0")]);
    tune(&mut config);
    let policy = policy(&config);
    let engine = sim
        .open_ip_keyed(at, config, policy, crate::OpenKeyIds::none())
        .expect("the session opens");
    let endpoint = crate::tests::listened(&engine)
        .pop()
        .expect("one port is bound");
    (engine, endpoint)
}

/// A session over the engine's own links handed to the world for as long as it lasts
/// ([`Sim::hand`]): each turn steps it, as a read task steps a host's session, and it is closed
/// when let go of, as a program closes its session. The test calls it (puts, gets, declarations,
/// dials) and never steps it, so a test whose sessions are all handed over waits with the turns
/// ([`Sim::turns_until`]).
#[cfg(any(
    all(feature = "handshake-offer", feature = "negotiated-axes"),
    feature = "push",
    feature = "listen",
    wz_initial_final
))]
pub(super) struct HandedSession {
    /// Dropped by the session's drop, and left where the thread unwinds (`Drop` below).
    engine: core::mem::ManuallyDrop<EngineHold<IpEngine>>,
    /// The world's hold, let go of before the close, `None` from then on.
    turned: Option<Beside>,
}

#[cfg(any(
    all(feature = "handshake-offer", feature = "negotiated-axes"),
    feature = "push",
    feature = "listen",
    wz_initial_final
))]
impl HandedSession {
    /// The holder of the engine handed over, which what reaches the session without holding it
    /// is taken from: the queryables of the world's sessions answer through it, and the routing
    /// session's callbacks reach it through it.
    #[cfg(any(
        feature = "router",
        all(feature = "listen", feature = "liveliness-get"),
        all(
            feature = "push",
            feature = "interest-answer",
            feature = "liveliness",
            feature = "remote-declaration-watch"
        ),
        all(
            feature = "listen",
            feature = "query",
            feature = "queryable",
            feature = "threads"
        ),
        all(
            wz_owes_answers,
            feature = "push",
            feature = "listen",
            feature = "query",
            feature = "link-facts"
        ),
        all(feature = "push", feature = "listen", feature = "session-counts"),
        all(
            feature = "gossip",
            feature = "push",
            wz_send_waits,
            not(wz_told_at_once)
        )
    ))]
    pub(super) fn holder(&self) -> &EngineHold<IpEngine> {
        &self.engine
    }

    /// Turn the session no more for the rest of the test, its links and its ports held: a node
    /// that reads nothing more, as a host whose program stopped reading, so a dial of its port is
    /// taken by its backlog and the dialler's InitSyn is never answered. Closed when let go of.
    #[cfg(any(
        all(feature = "push", feature = "gossip"),
        all(
            feature = "listen",
            feature = "query",
            feature = "queryable",
            feature = "threads"
        )
    ))]
    pub(super) fn stand_still(&mut self) {
        drop(self.turned.take());
    }
}

#[cfg(any(
    all(feature = "handshake-offer", feature = "negotiated-axes"),
    feature = "push",
    feature = "listen",
    wz_initial_final
))]
impl core::ops::Deref for HandedSession {
    type Target = IpEngine;

    fn deref(&self) -> &IpEngine {
        &self.engine
    }
}

// The world lets go of the session before it closes, as a program stops its read task before
// its close: a close that waits turns the world, which would step the session from inside the close
// that holds it.
#[cfg(any(
    all(feature = "handshake-offer", feature = "negotiated-axes"),
    feature = "push",
    feature = "listen",
    wz_initial_final
))]
impl Drop for HandedSession {
    fn drop(&mut self) {
        drop(self.turned.take());
        // A panic may have been raised under the session's lock, or between a row's call begun
        // and its end, which the close of the engine's last hold waits for: a session let go of
        // as its thread unwinds is left, hold and all, so the test ends with what it said.
        if std::thread::panicking() {
            return;
        }
        SessionDrive::close(&**self.engine);
        // SAFETY: dropped once, here, and the session is not reached after its drop.
        unsafe { core::mem::ManuallyDrop::drop(&mut self.engine) };
    }
}

/// Whether the call this is asked in is made in a turn of the seat of a team the world drives
/// (`Sim::hand_team`), and not in one of an owner's.
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "std"
))]
pub(super) fn seat_turns() -> bool {
    WORLD.with(|world| world.seat_turns.get())
}

/// A session handed to the world with its read driven as a team (`Sim::hand_team`): each turn
/// turns its driven read and the owners its pool made. Let go of, the world stops turning it,
/// each owner gives its faces back to the session's seat as an owner whose executor went does, the
/// run ends, and the session closes.
// Built where a test hands the world a team (`Sim::hand_team`, `Sim::hand_owners`).
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    any(
        all(
            wz_face_joins,
            feature = "connectivity",
            not(feature = "close-scope-link"),
            any(all(feature = "query", feature = "queryable"), feature = "push")
        ),
        all(
            feature = "query",
            feature = "queryable",
            feature = "push",
            feature = "std"
        )
    )
))]
pub(super) struct TeamSession {
    engine: EngineHold<IpEngine>,
    /// The run the team is armed in: the driven read's, or the one the test reads the seat in as
    /// its read task reads it (`Sim::hand_owners`).
    run: DrivenRun,
    /// The pool whose owners are the team's (`Sim::team_pool`).
    pool: PoolKey,
    owners: Rc<RefCell<Vec<TurnedOwner>>>,
    /// The world's hold, let go of before the close, `None` from then on.
    turned: Option<Beside>,
}

/// Turn each owner of a team the world drives (`Sim::hand_team`, `Sim::hand_owners`) whose wait
/// would end now: the owners its pool `pool` made since taken in first, in the order it made
/// them.
#[cfg(all(wz_owners, feature = "driven-reader"))]
fn turn_owners(turned: &RefCell<Vec<TurnedOwner>>, pool: PoolKey, clock: &SetClock, net: &Net) {
    let mut waits = Vec::new();
    let mut owners = turned.borrow_mut();
    take_owners_made(&mut owners, pool);
    let now_us = clock.now_us();
    for at in owners.iter_mut().filter(|at| !at.ended) {
        let ends = at.set.is_none_or(|set| net.state().set_ready(set));
        if ends || now_us >= at.due_us {
            at.turn(now_us, &mut waits);
        }
    }
}

/// Take the owners the pool `pool` made since into `owners`, in the order it made them.
#[cfg(all(wz_owners, feature = "driven-reader"))]
fn take_owners_made(owners: &mut Vec<TurnedOwner>, pool: PoolKey) {
    owners.extend(owners_made_by(pool).into_iter().map(|owner| TurnedOwner {
        owner,
        set: None,
        due_us: 0,
        ended: false,
    }));
}

/// What `run` does as another thread of the program's would, beside the call the test's thread is
/// in: with none of the marks of the locks that call holds.
#[cfg(all(
    feature = "push",
    feature = "threads",
    feature = "std",
    any(
        all(
            wz_owners,
            feature = "driven-reader",
            feature = "listen",
            feature = "query",
            feature = "queryable"
        ),
        all(
            wz_group_tokens_first,
            feature = "app-transport",
            feature = "liveliness",
            feature = "multicast-beside-unicast",
            any(
                all(
                    wz_lays_on_groups,
                    wz_owes_answers,
                    feature = "query",
                    feature = "queryable"
                ),
                all(
                    feature = "connectivity",
                    feature = "interest-answer",
                    feature = "udp-listen"
                )
            )
        )
    )
))]
pub(super) fn as_another_thread<R>(run: impl FnOnce() -> R) -> R {
    #[cfg(debug_assertions)]
    return wz_runtime_coop::sync::RankHeld::on_another_thread(run);
    #[cfg(not(debug_assertions))]
    run()
}

/// An owner of a team the world turns (`Sim::hand_team`): the set its last turn named and the
/// clock's reading its wait is bounded at, and whether it ended.
#[cfg(all(wz_owners, feature = "driven-reader"))]
pub(super) struct TurnedOwner {
    owner: Box<dyn DrivenOwner>,
    /// `None` before its first turn, which is made at once.
    set: Option<usize>,
    due_us: u64,
    ended: bool,
}

#[cfg(all(wz_owners, feature = "driven-reader"))]
impl TurnedOwner {
    /// Turn the owner once, the clock reading `now_us`, and note what its next wait is on; the
    /// handles are written into `waits`.
    pub(super) fn turn(&mut self, now_us: u64, waits: &mut Vec<DriveHandle>) {
        match self.owner.turn(waits) {
            DrivenTurn::Wait { ms } => {
                self.set = waits.iter().find_map(|wait| match *wait {
                    DriveHandle::Set { handle } => Some(handle),
                    _ => None,
                });
                self.due_us = now_us.saturating_add(u64::from(ms).saturating_mul(1_000));
            }
            DrivenTurn::Stopped => self.ended = true,
        }
    }

    /// A turn of an owner the test took (`TeamSession::take_owners`), made where the test calls it
    /// as the owner's thread would.
    #[cfg(all(
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "std"
    ))]
    pub(super) fn turn_as_its_thread(&mut self, sim: &Sim) {
        let now_us = sim.clock.now_us();
        as_another_thread(|| self.turn(now_us, &mut Vec::new()));
    }

    /// Whether a wait on the set its last turn named would end now.
    #[cfg(all(
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "std"
    ))]
    pub(super) fn wait_ends(&self, sim: &Sim) -> bool {
        self.set.is_some_and(|set| sim.net.state().set_ready(set))
    }
}

#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    any(
        all(
            wz_face_joins,
            feature = "connectivity",
            not(feature = "close-scope-link"),
            any(all(feature = "query", feature = "queryable"), feature = "push")
        ),
        all(
            feature = "query",
            feature = "queryable",
            feature = "push",
            feature = "std"
        )
    )
))]
impl TeamSession {
    /// A turn of the driven read the team is armed in, made where the test calls it: what the
    /// driver of another worker does beside the call the test's thread is in.
    // Made by the tests of owned faces alone (`tests::owned_faces`), built where they are.
    #[cfg(all(
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "std"
    ))]
    pub(super) fn driver_beside(&self) -> impl Fn() -> DrivenTurn + 'static {
        let (engine, run) = (self.engine.clone(), self.run);
        move || engine.driven_turn(run, u32::MAX, &mut Vec::new())
    }

    /// A turn of the team's one owner, made where the test calls it as the owner's thread would, with
    /// none of the marks of the locks the calling thread holds: whether the owner then looks again
    /// with no wait. `None` before the owner is made and inside a turn of it.
    // Made by the tests of owned faces alone (`tests::owned_faces`), built where they are.
    #[cfg(all(
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "std"
    ))]
    pub(super) fn owner_beside(&self, sim: &Sim) -> impl FnMut() -> Option<bool> + 'static {
        let (owners, pool, clock) = (Rc::clone(&self.owners), self.pool, sim.clock());
        move || {
            let mut owners = owners.try_borrow_mut().ok()?;
            take_owners_made(&mut owners, pool);
            let owner = owners.first_mut()?;
            let now_us = clock.now_us();
            as_another_thread(|| owner.turn(now_us, &mut Vec::new()));
            Some(owner.due_us <= now_us)
        }
    }

    /// The owners of the team, in the order the pool made them, taken from the world for the test to
    /// turn one by one ([`TurnedOwner::turn_as_its_thread`]): the world turns the seat alone from
    /// here on.
    // Taken by the tests of owned faces alone, as `Self::driver_beside` is.
    #[cfg(all(
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "std"
    ))]
    pub(super) fn take_owners(&self) -> Vec<TurnedOwner> {
        self.owners.take()
    }

    /// A hold of the session, for a call that closes it from inside.
    // Taken by the tests of owned faces alone, as `Self::driver_beside` is.
    #[cfg(all(
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "std"
    ))]
    pub(super) fn engine_hold(&self) -> EngineHold<IpEngine> {
        self.engine.clone()
    }

    /// The owner of the team made first, taken from the world for the test, or a thread of a search,
    /// to turn ([`TurnedOwner::turn`]): the world does not turn it until it is given back
    /// ([`Self::give_owner_back`]).
    #[cfg(any(
        all(
            feature = "model",
            feature = "push",
            wz_face_places,
            wz_runtime_link_owes
        ),
        all(
            feature = "ticker",
            feature = "push",
            feature = "query",
            feature = "queryable",
            feature = "threads",
            feature = "std"
        )
    ))]
    pub(super) fn take_owner(&self) -> TurnedOwner {
        let mut owners = self.owners.borrow_mut();
        assert!(!owners.is_empty(), "the pool made the team's owners");
        owners.remove(0)
    }

    /// Give the world back the owner [`Self::take_owner`] took, which it turns from here only
    /// where the wait of its last turn would end.
    #[cfg(any(
        all(
            feature = "model",
            feature = "push",
            wz_face_places,
            wz_runtime_link_owes
        ),
        all(
            feature = "ticker",
            feature = "push",
            feature = "query",
            feature = "queryable",
            feature = "threads",
            feature = "std"
        )
    ))]
    pub(super) fn give_owner_back(&self, owner: TurnedOwner) {
        self.owners.borrow_mut().push(owner);
    }

    /// End the driven read the team is armed in, as a driver its executor drops does: the world
    /// turns the seat no more, and the owners hold their faces still.
    #[cfg(any(
        all(
            feature = "model",
            feature = "push",
            feature = "local-subscriber",
            wz_face_places,
            wz_runtime_link_owes
        ),
        all(
            feature = "ticker",
            feature = "push",
            feature = "query",
            feature = "queryable",
            feature = "threads",
            feature = "std"
        )
    ))]
    pub(super) fn end_driver(&self) {
        self.engine.end_driven_reader(self.run);
    }

    /// How many owners its pool made.
    // Read by the tests of a joined link's owner alone (`tests::multilink_join`).
    #[cfg(all(
        wz_face_joins,
        feature = "connectivity",
        not(feature = "close-scope-link")
    ))]
    pub(super) fn owners_made(&self) -> usize {
        self.owners.borrow().len()
    }

    /// How long past `now_us` the latest bound of a wait an owner of the team that has not ended
    /// is in: what a driver that waits on its set would wait at most, its set left quiet. `None`
    /// where no owner waits.
    // Read by the keep-alive test of an owned face alone (`tests::listen`).
    #[cfg(all(
        wz_face_joins,
        feature = "connectivity",
        not(feature = "close-scope-link"),
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(super) fn owners_wait_us(&self, now_us: u64) -> Option<u64> {
        self.owners
            .borrow()
            .iter()
            .filter(|at| !at.ended && at.set.is_some())
            .map(|at| at.due_us.saturating_sub(now_us))
            .max()
    }
}

#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    any(
        all(
            wz_face_joins,
            feature = "connectivity",
            not(feature = "close-scope-link"),
            any(all(feature = "query", feature = "queryable"), feature = "push")
        ),
        all(
            feature = "query",
            feature = "queryable",
            feature = "push",
            feature = "std"
        )
    )
))]
impl core::ops::Deref for TeamSession {
    type Target = IpEngine;

    fn deref(&self) -> &IpEngine {
        &self.engine
    }
}

#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    any(
        all(
            wz_face_joins,
            feature = "connectivity",
            not(feature = "close-scope-link"),
            any(all(feature = "query", feature = "queryable"), feature = "push")
        ),
        all(
            feature = "query",
            feature = "queryable",
            feature = "push",
            feature = "std"
        )
    )
))]
impl Drop for TeamSession {
    fn drop(&mut self) {
        drop(self.turned.take());
        // No driver turns an owner from here, so none is left holding a face the close would
        // wait to take back.
        drop(core::mem::take(&mut *self.owners.borrow_mut()));
        drop(owners_made_by(self.pool));
        self.engine.end_driven_reader(self.run);
        SessionDrive::close(&*self.engine);
    }
}

/// An engine handed to the world (`Sim::beside`): while this lasts, each turn of the world steps
/// it; let go of, the engine is the test's again.
#[cfg(any(
    feature = "push",
    feature = "listen",
    wz_initial_final,
    all(feature = "driven-reader", wz_owners),
    all(feature = "handshake-offer", feature = "negotiated-axes")
))]
pub(super) struct Beside {
    id: usize,
}

#[cfg(any(
    feature = "push",
    feature = "listen",
    wz_initial_final,
    all(feature = "driven-reader", wz_owners),
    all(feature = "handshake-offer", feature = "negotiated-axes")
))]
impl Drop for Beside {
    fn drop(&mut self) {
        let handed = WORLD.with(|world| {
            let mut engines = world.engines.borrow_mut();
            let at = engines.iter().position(|handed| handed.id == self.id)?;
            Some(engines.remove(at))
        });
        drop(handed);
    }
}

/// A stream of a seed's draws for the sessions on `host`, read off its address.
fn host_stream(host: IpAddr) -> u64 {
    let mut hasher = DefaultHasher::new();
    host.hash(&mut hasher);
    hasher.finish()
}

/// A router stand-in on the test's thread: a plain acceptor session, run when the world turns.
pub(super) struct StandIn {
    inner: Rc<StandInInner>,
}

impl StandIn {
    /// Read what reached the stand-in.
    pub(super) fn seen<T>(&self, read: impl FnOnce(&Seen) -> T) -> T {
        read(&self.inner.seen.lock().unwrap())
    }

    /// Have the stand-in do what `command` says, as the host's stand-in does; what it sends
    /// leaves when the world next turns. A close ends its session and lets its end go, as the
    /// host's stand-in lets its socket go, so a datagram sent to it after is lost and a stream to
    /// it reads its end; what reached it stays to be read.
    pub(super) fn send(&self, command: Command) {
        let mut link = self.inner.link.borrow_mut();
        let StandInLink::Running(running) = &*link else {
            panic!("a stand-in takes a command while its session runs, not before it or after it");
        };
        if !running.session.apply(command) {
            *link = StandInLink::Closed;
        }
    }

    /// Turn the stand-in alone, no session and no other stand-in turned: what it was told to send
    /// is at its peer's end before any session reads again, whatever the schedule of the world's
    /// next turn draws.
    #[cfg(all(
        feature = "push",
        any(
            wz_one_lock,
            all(feature = "connectivity", feature = "listen"),
            all(
                feature = "udp-listen",
                feature = "query",
                feature = "queryable",
                feature = "threads",
                not(wz_owners)
            ),
            all(wz_reads_on, feature = "listen")
        )
    ))]
    pub(super) fn turn_alone(&self) {
        self.inner.turn();
        WORLD.with(World::moved);
    }

    /// Push `value` on `key` to the session; it leaves when the world next turns.
    #[cfg(feature = "push")]
    pub(super) fn push(&self, key: &'static str, value: &'static [u8]) {
        self.send(Command::Push(key, value));
    }

    /// Whether the stand-in's session read the Close of the session under test, rather than the end
    /// of its stream alone: what it recorded of its end ([`Seen::read_a_close`]), as its actions
    /// go with its task.
    #[cfg(feature = "push")]
    pub(super) fn read_a_close(&self) -> bool {
        self.seen(|seen| seen.read_a_close)
    }

    /// Have the stand-in answer what reached it, and nothing the world turns it for (it is frozen
    /// but here): whether its session is established by it, its answer to the last message of the
    /// handshake sent and not read yet.
    #[cfg(all(feature = "query", feature = "declaration-refusal-excludes"))]
    pub(super) fn establishes_unread(&self) -> bool {
        self.inner.frozen.set(false);
        self.inner.turn();
        self.freeze();
        WORLD.with(World::moved);
        match &*self.inner.link.borrow() {
            StandInLink::Running(running) => running.session.actions.is_established(),
            StandInLink::Listening(_) | StandInLink::Closed => false,
        }
    }

    /// Whether the stand-in's session has ended: over a datagram link, by the session's Close alone,
    /// as the stand-in's own lease is counted on the clock the test moves.
    pub(super) fn ended(&self) -> bool {
        match &*self.inner.link.borrow() {
            StandInLink::Running(running) => running.session.ended(),
            #[cfg(any(
                feature = "queryable",
                all(feature = "declaration-refusal-excludes", feature = "query"),
                feature = "push",
                feature = "listen",
                wz_initial_final
            ))]
            StandInLink::Listening(_) => false,
            StandInLink::Closed => true,
        }
    }

    /// Whether the stand-in's session is open: the handshake it runs with the session under test is
    /// done at its end, so what it is told to send is sent.
    #[cfg(any(
        all(
            feature = "push",
            any(feature = "listen", all(feature = "std", feature = "declare"))
        ),
        all(feature = "listen", feature = "query", feature = "queryable")
    ))]
    pub(super) fn established(&self) -> bool {
        match &*self.inner.link.borrow() {
            StandInLink::Running(running) => running.session.actions.is_established(),
            StandInLink::Listening(_) | StandInLink::Closed => false,
        }
    }

    /// Read nothing and send nothing from now on, the end held until the stand-in is let go of,
    /// as a node that hangs: only the session's lease can end the link.
    pub(super) fn freeze(&self) {
        self.inner.frozen.set(true);
    }

    /// Answer what next reaches the end, in one turn of the world, and nothing after it, as a node
    /// that hangs inside a handshake: [`Self::freeze`] from then on.
    #[cfg(feature = "link-times")]
    pub(super) fn freeze_after_an_answer(&self) {
        self.inner.freezes_answered.set(true);
    }

    /// Read and send again after a [`Self::freeze`], as a node that hung and came back: what
    /// reached the end meanwhile is read when the world next turns the stand-in.
    #[cfg(any(
        all(feature = "push", feature = "listen"),
        all(feature = "query", feature = "declaration-refusal-excludes"),
        all(
            feature = "listen",
            feature = "query",
            feature = "queryable",
            feature = "local-queryable"
        )
    ))]
    pub(super) fn thaw(&self) {
        self.inner.frozen.set(false);
    }
}

/// Who a stand-in of the world is: the node `zid`, announcing itself as `whatami` at the accepting
/// end of its link, with the router's catch-all subscriber or without it.
fn stand_in_node(zid: u8, whatami: WhatAmI, catch_all: CatchAll) -> StandInNode {
    StandInNode {
        zid,
        whatami,
        role: SessionRole::Acceptor,
        catch_all,
        lease_ms: ROUTER_LEASE_MS,
        req_id_res: STAND_IN_IDS,
        #[cfg(feature = "shared-key-ids")]
        dictionary: stand_in_dictionary(),
    }
}

/// The dictionary a stand-in made now announces ([`Sim::stand_ins_hold`]).
#[cfg(feature = "shared-key-ids")]
fn stand_in_dictionary() -> Option<wz_session_core::shared_key_ids::KeyIds> {
    WORLD.with(|world| world.dictionary.borrow().clone())
}

/// The links a stand-in of the world listens on TCP with ([`Sim::tcp_stand_in`]): the engine's
/// own IP links over the world's sockets, counted for the stand-in's one task and each held by the
/// stand-in's session, its one owner.
#[cfg(any(
    feature = "queryable",
    all(feature = "declaration-refusal-excludes", feature = "query"),
    feature = "push",
    feature = "listen",
    wz_initial_final
))]
type StandInLinks = IpLinks<SimUdpSocket, SimTcpDial>;

/// The link a stand-in's listener takes off its port.
#[cfg(any(
    feature = "queryable",
    all(feature = "declaration-refusal-excludes", feature = "query"),
    feature = "push",
    feature = "listen",
    wz_initial_final
))]
type StandInPump = <StandInLinks as SessionLinks<OneTask>>::Pump;

/// The port a stand-in listens on: one of its links' own ports.
#[cfg(any(
    feature = "queryable",
    all(feature = "declaration-refusal-excludes", feature = "query"),
    feature = "push",
    feature = "listen",
    wz_initial_final
))]
type StandInListener = <StandInLinks as SessionLinks<OneTask>>::Listener;

/// A stand-in listening for the stream it starts its session over: its listener, who it is, and
/// the draws and the clock its session takes.
#[cfg(any(
    feature = "queryable",
    all(feature = "declaration-refusal-excludes", feature = "query"),
    feature = "push",
    feature = "listen",
    wz_initial_final
))]
struct StandInListening {
    listener: StandInListener,
    node: StandInNode,
    entropy: SeededEntropy,
    clock: SetClock,
}

#[cfg(any(
    feature = "queryable",
    all(feature = "declaration-refusal-excludes", feature = "query"),
    feature = "push",
    feature = "listen",
    wz_initial_final
))]
impl StandInListening {
    /// The stand-in's session over `opened`, recording in `seen`.
    fn start(
        self,
        opened: OpenedLink<StandInPump, OneTask>,
        seen: Arc<Mutex<Seen>>,
    ) -> RunningStandIn {
        // Read by the stand-in's record while the session, which owns the link, runs.
        // SAFETY: the copy is read while the link's sink, kept beside it here, lives.
        let link = unsafe { opened.pump().reference() };
        RunningStandIn::over(
            StandInSession::start(
                wz_runtime_coop::ip_link::opened_behind_tables(opened),
                self.node,
                seen,
                self.entropy,
                self.clock,
            ),
            link,
        )
    }
}

/// Where a stand-in's session is: listening for the stream it is to run over, running, or ended
/// by a close.
enum StandInLink {
    #[cfg(any(
        feature = "queryable",
        all(feature = "declaration-refusal-excludes", feature = "query"),
        feature = "push",
        feature = "listen",
        wz_initial_final
    ))]
    Listening(StandInListening),
    Running(RunningStandIn),
    Closed,
}

/// A stand-in's session as it runs, and whether the link it reads holds input it took from the
/// network: a datagram it keeps, or a batch behind the one it read. The handle that answers it
/// goes with the session, so a close lets the link go.
struct RunningStandIn {
    session: StandInSession<SetClock>,
    link_holds_input: Box<dyn Fn() -> bool>,
}

impl RunningStandIn {
    /// `session`, which reads `link`.
    fn over<P: SessionDatagramLink + 'static>(session: StandInSession<SetClock>, link: P) -> Self {
        Self {
            session,
            link_holds_input: Box::new(move || link.holds_input()),
        }
    }

    /// Whether the session's next pass has nothing to take but what the network brings: its link
    /// holds no input, and nothing was asked of it from outside its loop.
    fn idle(&self) -> bool {
        !(self.link_holds_input)() && !self.session.actions.out_of_band_owed()
    }
}

/// A node of the world that answers the Scouts of its scouting group (`Sim::hello_responder`).
#[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
pub(super) struct HelloResponder {
    inner: Rc<ResponderInner>,
}

#[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
impl HelloResponder {
    /// How many Scouts it has read.
    pub(super) fn scouts(&self) -> usize {
        self.inner.scouts.get()
    }

    /// The last Scout it read, empty before one.
    pub(super) fn last_scout(&self) -> Vec<u8> {
        self.inner.last_scout.borrow().clone()
    }
}

/// What a node that answers Scouts holds: its socket at the group, the Hello it answers with, if
/// any, and the Scouts it read.
#[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
struct ResponderInner {
    socket: SimUdpSocket,
    hello: Option<Vec<u8>>,
    scouts: Cell<usize>,
    last_scout: RefCell<Vec<u8>>,
    net: Net,
}

#[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
impl ResponderInner {
    /// Whether it rests: nothing waits for it at the group.
    fn rests(&self) -> bool {
        !self.net.state().waiting_at(self.socket.local())
    }

    /// Read every datagram waiting at the group and answer each Scout: whether it read one.
    fn turn(&self) -> bool {
        let mut buffer = [0u8; 512];
        let mut moved = false;
        while let Some(Received { len, from, .. }) = self.net.take(self.socket.local, &mut buffer) {
            moved = true;
            let header = buffer.get(..len).and_then(<[u8]>::first).copied();
            if header.map(|byte| byte & 0x1f) != Some(wz_codecs::wire_const::S_MID_SCOUT) {
                continue;
            }
            self.scouts.set(self.scouts.get() + 1);
            uncounted(|| {
                let mut last = self.last_scout.borrow_mut();
                last.clear();
                last.extend_from_slice(&buffer[..len]);
            });
            if let Some(hello) = &self.hello {
                let _ = self.socket.send_to(from, hello);
            }
        }
        moved
    }
}

/// The Hello of a router that is the node `zid` (four bytes of it) naming `locators`, as a node's
/// scouting answers a Scout with it.
#[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
fn hello_of(zid: u8, locators: Vec<String>) -> Vec<u8> {
    use wz_session_core::scout_responder::{hello_datagram, ResponderIdentity};
    let identity = ResponderIdentity::try_new(WhatAmI::Router, vec![zid; 4], locators)
        .expect("a zid of four bytes is a node's");
    hello_datagram(&identity).expect("a zid of four bytes fits the Hello")
}

/// What a stand-in holds: its session, what reached it, which outlives the session, and where it
/// accepts.
struct StandInInner {
    link: RefCell<StandInLink>,
    seen: Arc<Mutex<Seen>>,
    frozen: Cell<bool>,
    /// Whether the stand-in freezes once a turn moved it (`StandIn::freeze_after_an_answer`).
    #[cfg(feature = "link-times")]
    freezes_answered: Cell<bool>,
    net: Net,
    at: SocketAddr,
}

impl StandInInner {
    /// Whether the stand-in rests: frozen, ended, or with nothing to do: nothing waits for it at
    /// its address (`NetState::waiting_at`), and a running session is idle
    /// ([`RunningStandIn::idle`]).
    fn rests(&self) -> bool {
        if self.frozen.get() {
            return true;
        }
        match &*self.link.borrow() {
            StandInLink::Running(running) if running.session.ended() => true,
            StandInLink::Running(running) => {
                running.idle() && !self.net.state().waiting_at(self.at)
            }
            #[cfg(any(
                feature = "queryable",
                all(feature = "declaration-refusal-excludes", feature = "query"),
                feature = "push",
                feature = "listen",
                wz_initial_final
            ))]
            StandInLink::Listening(_) => !self.net.state().waiting_at(self.at),
            StandInLink::Closed => true,
        }
    }

    /// Take the stream a listening stand-in's port holds, if one waits, and pass the stand-in's
    /// local set until a pass made while it rested leaves it resting ([`Self::rests`]): whether
    /// it moved. One that is asked inside its own turn, as by a wait that turn makes beside which the
    /// test turns the world (`Sim::beside_stream_waits`), goes on with the turn it is in.
    fn turn(&self) -> bool {
        if self.frozen.get() || self.link.try_borrow_mut().is_err() {
            return false;
        }
        let before = self.fingerprint();
        let accepted = self.accept();
        let link = self.link.borrow();
        let StandInLink::Running(running) = &*link else {
            return accepted;
        };
        let passes = TURN_PASSES + self.net.waiting_on(self.at.ip());
        for _ in 0..passes {
            let at_rest = self.rests();
            running.session.run_until_idle();
            if at_rest && self.rests() {
                let moved = accepted || self.fingerprint() != before;
                #[cfg(feature = "link-times")]
                if moved && self.freezes_answered.get() {
                    self.frozen.set(true);
                }
                return moved;
            }
        }
        panic!("the stand-in did not rest within {passes} passes");
    }

    /// Start a listening stand-in's session over the stream its port holds, if one waits:
    /// whether it did.
    #[cfg(any(
        feature = "queryable",
        all(feature = "declaration-refusal-excludes", feature = "query"),
        feature = "push",
        feature = "listen",
        wz_initial_final
    ))]
    fn accept(&self) -> bool {
        let mut link = self.link.borrow_mut();
        let opened = match &*link {
            StandInLink::Listening(listening) => listening
                .listener
                .accepted()
                .expect("a listener of the world takes what waits"),
            StandInLink::Running(_) | StandInLink::Closed => return false,
        };
        let Some(opened) = opened else {
            return false;
        };
        if let StandInLink::Listening(listening) =
            core::mem::replace(&mut *link, StandInLink::Closed)
        {
            *link = StandInLink::Running(listening.start(opened, self.seen.clone()));
        }
        true
    }

    /// No stand-in of this build listens: none is ever handed a stream to start over.
    #[cfg(not(any(
        feature = "queryable",
        all(feature = "declaration-refusal-excludes", feature = "query"),
        feature = "push",
        feature = "listen",
        wz_initial_final
    )))]
    fn accept(&self) -> bool {
        false
    }

    /// What a turn of the stand-in can move: the network, which only the stand-in moves while it
    /// turns (what it reads and what it sends, over a datagram end or a stream), and what reached
    /// its tables.
    fn fingerprint(&self) -> (u64, usize, usize) {
        let moves = self.net.moves();
        let seen = self.seen.lock().unwrap();
        (moves, seen.declares, seen.samples.len())
    }
}

/// An end lends what it received from where it lies until its next receive, and lends a datagram
/// it was told to keep again from the same place, holding it as input meanwhile, as the host's
/// datagram link does, where the session reads a record's parts. A
/// datagram from anyone but the end's peer is let go of. The CONTROL is the receive after, which
/// lends the next datagram's bytes. Turned red by an end that hands out a copy it lets go of (what
/// it lends said not to stay, a kept datagram not lent again), and by a kept datagram not held as
/// input, which a read's wait would pass over.
#[test]
fn an_end_lends_what_it_received_where_it_lies_until_its_next_receive() {
    let net = Net::default();
    let peer = SocketAddr::new(SESSION_HOST, FIRST_EPHEMERAL_PORT);
    let stranger = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)), FIRST_EPHEMERAL_PORT);
    let opened = net
        .bind::<OneTask>(Claim::At(STAND_IN_AT), Some(peer), false)
        .expect("the address is free");
    // SAFETY: the pump, and its reference's copy, are read while `_owner`, kept to the test's
    // end, lives.
    let (_owner, pump) = unsafe { opened.into_parts() };
    // SAFETY: as above.
    let reference = unsafe { pump.reference() };
    let end: &SimEnd = &reference;
    net.deliver(peer, STAND_IN_AT, b"first");
    net.deliver(stranger, STAND_IN_AT, b"stray");
    net.deliver(peer, STAND_IN_AT, b"second");
    net.deliver(peer, STAND_IN_AT, b"third");

    let unit = end.next_unit().expect("a datagram waits");
    assert!(
        end.next_unit().is_none(),
        "one unit is out, and none other is handed"
    );
    // SAFETY: the end stands, and the unit is over below.
    let datagram = unsafe { unit.bytes() };
    let lent = Some((datagram.as_ptr(), datagram.to_vec()));
    assert!(end.unit_over(unit, AfterUnit::Keep));
    assert_eq!(
        lent.as_ref().map(|(_, bytes)| bytes.as_slice()),
        Some(&b"first"[..])
    );
    assert!(end.holds_input(), "a kept datagram is input the end holds");
    let mut again = None;
    assert!(end.recv_with(&mut |datagram: &[u8]| {
        again = Some((datagram.as_ptr(), datagram.to_vec()));
    }));
    assert_eq!(
        again, lent,
        "a kept datagram is lent again from where it lies"
    );
    assert!(
        !end.holds_input(),
        "a datagram lent and not kept is not held"
    );

    let mut next = Vec::new();
    assert!(end.recv_with(&mut |datagram: &[u8]| next = datagram.to_vec()));
    assert_eq!(next, b"second", "the stranger's datagram is let go of");
    next.clear();
    assert!(end.recv_with(&mut |datagram: &[u8]| next = datagram.to_vec()));
    assert_eq!(
        next, b"third",
        "CONTROL: the next receive lends the next datagram"
    );
    assert!(
        !end.recv_with(&mut |_: &[u8]| {}),
        "nothing is lent once no datagram waits"
    );
}

/// The world spends a wait's bound where the session's reads of the clock move it: exactly the bound, as
/// the world's own readings draw nothing. Turned red, by a run that never ends, by one that moves the
/// clock with the network's state held, which the turn of the world it draws takes again.
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn a_bound_is_spent_where_the_reads_move_the_clock() {
    let sim = Sim::new(0x5eed_c10c);
    sim.move_clock_as_read();
    for _ in 0..64 {
        let before = sim.clock.shown_us();
        sim.net.spend_us(100);
        assert_eq!(sim.clock.shown_us() - before, 100);
    }
    assert_eq!(sim.clock_moved_us(), 0, "the world's readings draw nothing");
    sim.move_clock_as_read();
    for _ in 0..64 {
        let _ = sim.clock.now_us();
    }
    assert!(sim.clock_moved_us() > 0, "CONTROL: the session's do");
}

/// A dial meets the plan the test set, on the session's clock: made as it begins by default; begun
/// and made, or refused, at the first ask once the plan's while has passed and not before; held,
/// the call moves the clock by the while itself and is refused; begun and never answered, it
/// answers nothing however far the clock moves. A dial answers once, and the count runs from the
/// plan's setting. Turned red by a planned dial answered before its time or answered twice, and by
/// a held dial that leaves the clock where it was.
#[test]
fn a_dial_meets_its_plan_on_the_session_clock() {
    let sim = Sim::new(0x5eed_d1a1);
    let dials = Dials::new();
    let links = sim.dial_links(&dials);
    let to = Locator::udp(STAND_IN_AT);

    let mut dial = links
        .begin_initiator(to)
        .expect("the plain network makes the link");
    assert!(matches!(dial.poll(), Some(Ok(_))), "made as it began");
    assert!(dial.poll().is_none(), "a dial answers once");
    assert_eq!(dials.count(), 1);

    dials.plan(DialPlan::MadeAfter(30));
    let mut dial = links.begin_initiator(to).expect("the dial begins");
    sim.advance_ms(29);
    assert!(dial.poll().is_none(), "not made before its time");
    sim.advance_ms(1);
    assert!(matches!(dial.poll(), Some(Ok(_))), "made at its time");
    assert!(dial.poll().is_none(), "a dial answers once");

    dials.plan(DialPlan::RefusedAfter(30));
    let mut dial = links.begin_initiator(to).expect("the dial begins");
    sim.advance_ms(29);
    assert!(dial.poll().is_none(), "not refused before its time");
    sim.advance_ms(1);
    assert!(
        matches!(dial.poll(), Some(Err(LinkOpenError::Refused))),
        "refused at its time"
    );

    dials.plan(DialPlan::HeldThenRefused(2_000));
    let before = sim.clock.now_us();
    assert!(matches!(
        links.begin_initiator(to),
        Err(LinkOpenError::Refused)
    ));
    assert_eq!(
        sim.clock.now_us() - before,
        2_000_000,
        "the call held its caller for the plan's while"
    );

    dials.plan(DialPlan::Unanswered);
    let mut dial = links.begin_initiator(to).expect("the dial begins");
    sim.advance_ms(3_600_000);
    assert!(
        dial.poll().is_none(),
        "a dial never answered answers nothing"
    );
    assert_eq!(dials.count(), 1, "counted from the plan's setting");
}

/// A dial planned to be told is begun at once and answers nothing, however far the clock moves,
/// until the test tells it; it names its answer to a wait as the room of a handle of its own,
/// which the telling brings, and answers once, after which it names nothing. The CONTROL is the
/// room before the telling. Turned red by a told dial answered before it is told, and by one whose
/// answer brings no room, which a wait on it would not find.
#[test]
fn a_told_dial_answers_once_told_and_names_its_answer_to_a_wait() {
    let sim = Sim::new(0x5eed_d1a4);
    let dials = Dials::new();
    let links = sim.dial_links(&dials);
    dials.plan(DialPlan::MadeWhenTold);
    let mut dial = links
        .begin_initiator(Locator::udp(STAND_IN_AT))
        .expect("the dial begins");
    let names = |dial: &HeldDial<PlannedDial, SimBody, crate::LinkCount>| {
        dial.pending().and_then(PendingDial::answer_wait)
    };
    let answer = names(&dial).expect("a told dial names its answer");
    sim.advance_ms(3_600_000);
    assert!(dial.poll().is_none(), "not answered before it is told");
    assert!(
        !sim.net.state().finds_ready(&answer),
        "CONTROL: no room before the telling"
    );
    answer_told_dials();
    assert!(
        sim.net.state().finds_ready(&answer),
        "the telling brings the answer's room"
    );
    assert!(matches!(dial.poll(), Some(Ok(_))), "made once told");
    assert!(dial.poll().is_none(), "a dial answers once");
    assert!(names(&dial).is_none(), "an answered dial names nothing");
    assert!(
        sim.net.state().finds_ready(&answer),
        "a handle no dial holds any more is ready at once"
    );
}

/// A datagram end names no wait for its room and has room at once, as the UDP link it stands in
/// for does (`StreamFlow` over a datagram socket): a socket takes a datagram whole, so the room
/// the test withholds from a
/// peer is a stream's and leaves the end that dialled the peer as it was. The CONTROL is a stream
/// to the same peer, which the same withholding leaves with none. Turned red by an end that names
/// a wait for room, which a session holds a room's place for where the host's datagram link makes
/// none, or one whose room the withholding takes.
#[test]
fn a_datagram_end_names_no_wait_for_room_and_has_room_whatever_is_withheld() {
    let sim = Sim::new(0x5eed_4004);
    let opened = sim
        .net
        .bind::<OneTask>(Claim::Ephemeral(SESSION_HOST), Some(STAND_IN_AT), true)
        .expect("the dynamic range is free");
    // SAFETY: the pump, and its reference's copy, are read while `_owner`, kept to the test's
    // end, lives.
    let (_owner, pump) = unsafe { opened.into_parts() };
    // SAFETY: as above.
    let reference = unsafe { pump.reference() };
    let end: &SimEnd = &reference;
    let tcp = SimTcpDial::on(SESSION_HOST);
    let _listener = tcp.listen(STAND_IN_AT).expect("the port is free");
    let stream = tcp.dial(STAND_IN_AT).expect("something listens there");
    assert!(
        end.room_wait().is_none(),
        "a datagram end names no wait for its room"
    );
    sim.withhold_room(STAND_IN_AT);
    assert_eq!(
        stream.write(b"a"),
        Ok(0),
        "CONTROL: the stream to the peer has no room"
    );
    let still = sim.clock.now_us();
    assert_eq!(
        end.wait_for_room(Priority::DEFAULT, RoomWait::Block { wait_us: 2_000_000 }),
        RoomAnswer::at_once(LinkRoom::Free)
    );
    assert!(
        end.try_reserve_room(Priority::DEFAULT)
            .is_some_and(|room| !room.is_held()),
        "the trivial room of a link with no queue is promised"
    );
    assert_eq!(sim.clock.now_us(), still, "and found at once");
}

/// A session over links whose dials it plans is stepped as any other: its link lost to a lease
/// that ran out, it dials again, and a dial answered 200 ms of the session's clock after it began
/// brings the session back only then. The CONTROL is the 150 ms of steps after the dial began,
/// in which the new stand-in hears nothing. Turned red by a planned dial made as it begins, and
/// by steps of the world that leave out an engine of planned links.
#[test]
fn a_session_dials_again_over_a_dial_answered_later() {
    use wz_capi_port::PeerLists;

    let sim = Sim::new(0x5eed_d1a2);
    let dials = Dials::new();
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open_dialling(
        sim.config().with(|config| CoopConfig {
            lease_ms: 600,
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }),
        &dials,
    );
    let _received = counting_subscriber(&engine);
    sim.steps_until(&engine, 10, "the stand-in to see the subscriber", || {
        router.seen(|s| s.declares >= 1)
    });

    dials.plan(DialPlan::MadeAfter(200));
    router.freeze();
    sim.steps_with_time(&engine, 10, "the lease to run out", || {
        engine.peer_identities().is_empty()
    });
    drop(router);
    let router = sim.stand_in(CatchAll::None);
    sim.steps_with_time(&engine, 10, "the dial again", || dials.count() >= 1);
    for _ in 0..15 {
        SessionDrive::step_once(&*engine, 10).expect("a session without its read task steps");
        sim.turn();
        sim.advance_ms(10);
    }
    assert_eq!(
        router.seen(|s| s.declares),
        0,
        "CONTROL: nothing reached the stand-in before the dial was answered"
    );
    sim.steps_with_time(&engine, 10, "the session to declare again", || {
        router.seen(|s| s.declares >= 1)
    });
    assert_eq!(dials.count(), 1, "the dial under way was not begun again");
}

/// The session of [`Sim::config`] over links whose dials meet `plan`, its endpoint stating
/// `stated`: what its open came to, how long it took on the session's clock in milliseconds, every
/// wait at rest spending its bound, and how many dials it made.
#[cfg(feature = "link-times")]
fn opened_stating(
    sim: &Sim,
    plan: DialPlan,
    stated: wz_session_core::link_settings::LinkSettings,
) -> (Result<EngineHold<DialEngine>, crate::OpenError>, u64, Dials) {
    let dials = Dials::new();
    dials.plan(plan);
    let mut config = sim.config().with(|config| CoopConfig {
        open_timeout_ms: 300,
        ..config
    });
    // Stated for the text the config writes, a key no link reads in it.
    let written = format!("{}#unheard=1", config.dials()[0]);
    config.set_dial([written]);
    let mut statements = wz_session_core::link_settings::LinkStatements::new();
    statements
        .state(&config.dials()[0], stated)
        .expect("a statement of a link's times");
    sim.spend_idle_waits();
    let began = sim.clock.now_us();
    let opened = sim.open_dialling_stating(config, statements, &dials);
    let took_ms = (sim.clock.now_us() - began) / 1_000;
    (opened, took_ms, dials)
}

/// An open waits for its first link as long as the endpoint it dials states, dialling it again
/// meanwhile, and where that is 0 it returns at once with the first dial begun, the session
/// dialling on behind it until the link comes up. The CONTROL is the endpoint with no statement,
/// which is tried once, as the session's persistence says. Turned red by an open that reads the
/// session's retry alone (`Session::settle_first_open`), or by one of 0 that ends with its first
/// refusal.
#[cfg(feature = "link-times")]
#[test]
fn an_open_waits_for_its_first_link_as_long_as_its_endpoint_states() {
    use wz_session_core::link_settings::{LinkRetry, LinkSettings};

    let stated = |first_open_ms| {
        LinkSettings::default()
            .with_first_open_ms(first_open_ms)
            .with_retry(Some(LinkRetry {
                first_ms: 20,
                most_ms: 20,
            }))
    };
    let sim = Sim::new(0x5eed_d1a5);
    let (opened, took_ms, dials) = opened_stating(&sim, DialPlan::HeldThenRefused(0), stated(None));
    assert!(opened.is_err(), "CONTROL: an endpoint tried once");
    assert_eq!((took_ms, dials.count()), (0, 1));

    let sim = Sim::new(0x5eed_d1a5);
    let (opened, took_ms, dials) =
        opened_stating(&sim, DialPlan::HeldThenRefused(0), stated(Some(100)));
    assert!(opened.is_err(), "no link came by the endpoint's wait");
    assert!((100..=102).contains(&took_ms), "{took_ms}");
    assert_eq!(dials.count(), 6, "at the open and every 20 ms to the last");

    let sim = Sim::new(0x5eed_d1a5);
    let router = sim.stand_in(CatchAll::None);
    let (opened, took_ms, dials) =
        opened_stating(&sim, DialPlan::HeldThenRefused(0), stated(Some(0)));
    let engine = opened.expect("an open that waits for no link");
    assert_eq!(took_ms, 0);
    sim.steps_with_time(&engine, 5, "the endpoint to be dialled again", || {
        dials.count() >= 4
    });
    assert_eq!(router.seen(|s| s.declares), 0, "CONTROL: no link yet");
    dials.plan(DialPlan::Made);
    let _received = counting_subscriber(&engine);
    sim.steps_with_time(&engine, 5, "the link behind the open", || {
        router.seen(|s| s.declares >= 1)
    });
}

/// A session that dials behind its open (`OpenRetry::Behind`) opens with its first dial refused, at
/// no time of its own, and dials on until the link comes up. The CONTROL is the same session tried
/// once, whose open fails. Turned red by an open that waits for the first walk of its endpoints
/// (`Session::settle_first_open`).
#[cfg(feature = "link-times")]
#[test]
fn a_session_that_dials_behind_its_open_opens_with_no_link() {
    use wz_session_core::link_settings::LinkStatements;

    let opened = |connect| {
        let sim = Sim::new(0x5eed_d1a8);
        let router = sim.stand_in(CatchAll::None);
        let dials = Dials::new();
        dials.plan(DialPlan::HeldThenRefused(0));
        let config = sim.config().with(|config| CoopConfig {
            persistence: crate::OpenPersistence {
                connect,
                ..config.persistence
            },
            ..config
        });
        sim.spend_idle_waits();
        let began = sim.clock.now_us();
        let opened = sim.open_dialling_stating(config, LinkStatements::new(), &dials);
        let took_ms = (sim.clock.now_us() - began) / 1_000;
        (sim, router, dials, opened, took_ms)
    };
    let (.., once, _) = opened(crate::OpenRetry::Once);
    assert!(once.is_err(), "CONTROL: an endpoint tried once");

    let (sim, router, dials, behind, took_ms) = opened(crate::OpenRetry::Behind);
    let engine = behind.expect("an open that waits for no link");
    assert_eq!(took_ms, 0);
    assert_eq!(router.seen(|s| s.declares), 0, "CONTROL: no link yet");
    dials.plan(DialPlan::Made);
    let _received = counting_subscriber(&engine);
    sim.steps_with_time(&engine, 20, "the link behind the open", || {
        router.seen(|s| s.declares >= 1)
    });
}

/// A dialled link whose peer answers nothing is given up at the bound its endpoint states for the
/// exchange under way: the Init's where the InitSyn is not answered, the Open's, counted from the
/// InitAck, where the OpenSyn is not; or at the one it states for the whole handshake; a read asked
/// with no bound of its own wakes for it. The CONTROL is the same peer with no bound stated, given
/// up at the whole open's timeout. Turned red by an exchange's bound that does not reach the link's
/// timers (`TransportState::place_wire`), or by a whole one that does not reach the life of its
/// face (`UnicastLink::bound_dial`).
#[cfg(feature = "link-times")]
#[test]
fn an_exchange_unanswered_ends_the_dialled_link_at_its_own_bound() {
    use wz_session_core::link_settings::LinkSettings;

    for (whole_ms, init_phase_ms, open_phase_ms, answers_init, ends_ms) in [
        (None, Some(40), Some(90), false, 40),
        (None, Some(40), Some(90), true, 90),
        (Some(120), None, None, false, 120),
        (Some(120), None, None, true, 120),
        (None, None, None, false, 300),
        (None, None, None, true, 300),
    ] {
        let sim = Sim::new(0x5eed_d1a6);
        let router = sim.stand_in(CatchAll::None);
        if answers_init {
            router.freeze_after_an_answer();
        } else {
            router.freeze();
        }
        let stated = LinkSettings::default()
            .with_handshake_ms(whole_ms)
            .with_init_phase_ms(init_phase_ms)
            .with_open_phase_ms(open_phase_ms)
            // The open returns with its dial begun, so the steps after it meet the bound.
            .with_first_open_ms(Some(0));
        let (opened, _, dials) = opened_stating(&sim, DialPlan::Made, stated);
        let engine = opened.expect("an open that waits for no link");
        let began = sim.clock.now_us();
        let mut steps = 0;
        while dials.count() < 2 {
            let stepped = SessionDrive::step_once(&*engine, 1_000);
            assert_eq!(
                stepped,
                Ok(()),
                "{whole_ms:?} {init_phase_ms:?} {answers_init}: step {steps} at {} ms",
                (sim.clock.now_us() - began) / 1_000
            );
            steps += 1;
            assert!(
                steps < 1_000,
                "{whole_ms:?} {init_phase_ms:?} {answers_init}: no end"
            );
        }
        let took_ms = (sim.clock.now_us() - began) / 1_000;
        let retry_ms = u64::from(wz_session_core::link_life::RetryPace::FIRST_MS);
        let ended_ms = took_ms.saturating_sub(retry_ms);
        assert!(
            (ends_ms..=ends_ms + 3).contains(&ended_ms),
            "{whole_ms:?} {init_phase_ms:?} {answers_init}: {ended_ms}"
        );
    }
}

/// An open whose handshake no one answers is told so whichever bound gives it up: the Init's or the
/// Open's, which closes the link with a Close of its own, as the whole handshake's or the open's
/// (the CONTROL), which closes it with none. Turned red by an exchange's bound that names no end of
/// its own (`wz_session_core::drive`'s `end_cause_of`), the open then told of the Close.
#[cfg(feature = "link-times")]
#[test]
fn an_open_is_told_no_one_answered_whichever_bound_gave_it_up() {
    use wz_session_core::link_settings::LinkSettings;
    use wz_session_core::transport_refusal::{EndpointAt, EndpointRefusal, HandshakeLoss, Refusal};

    let bare = LinkSettings::default();
    for (stated, answers_init, bound) in [
        (bare.with_init_phase_ms(Some(40)), false, "the Init's"),
        (bare.with_open_phase_ms(Some(40)), true, "the Open's"),
        (bare.with_handshake_ms(Some(40)), false, "the whole's"),
        (bare, false, "CONTROL: the open's"),
    ] {
        let sim = Sim::new(0x5eed_d1a7);
        let router = sim.stand_in(CatchAll::None);
        if answers_init {
            router.freeze_after_an_answer();
        } else {
            router.freeze();
        }
        let (opened, took_ms, dials) = opened_stating(&sim, DialPlan::Made, stated);
        assert_eq!(
            opened.err(),
            Some(crate::OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Dial(0),
                Refusal::HandshakeEnded(HandshakeLoss::Unanswered),
            ))),
            "{bound}: after {took_ms} ms and {} dial(s)",
            dials.count()
        );
    }
}

/// A session whose link was lost and whose dials are refused tries its endpoint again at the waits
/// the endpoint states, growing to the longest of them and holding there. The CONTROL is the same
/// endpoint with no statement, dialled once in the same time, the session's own wait being far
/// off. Turned red by a wait read off the session's alone (`FaceIo::life_times` not read for the
/// dial), or by one that does not grow.
#[cfg(feature = "link-times")]
#[test]
fn a_lost_link_is_dialled_again_at_its_endpoints_own_waits() {
    use wz_capi_port::PeerLists;
    use wz_session_core::link_settings::{LinkRetry, LinkSettings, LinkStatements};

    for stated in [true, false] {
        let sim = Sim::new(0x5eed_d1a4);
        let dials = Dials::new();
        let router = sim.stand_in(CatchAll::None);
        let config = sim.config().with(|config| CoopConfig {
            lease_ms: 600,
            redial_ms: core::num::NonZeroU64::new(5_000),
            open_timeout_ms: 300,
            ..config
        });
        let mut statements = LinkStatements::new();
        if stated {
            let retry = LinkSettings::default().with_retry(Some(LinkRetry {
                first_ms: 40,
                most_ms: 80,
            }));
            statements
                .state(&config.dials()[0], retry)
                .expect("waits of at least a millisecond");
        }
        let engine = sim
            .open_dialling_stating(config, statements, &dials)
            .expect("the session opens");
        dials.plan(DialPlan::HeldThenRefused(0));
        router.freeze();
        sim.steps_with_time(&engine, 10, "the lease to run out", || {
            engine.peer_identities().is_empty()
        });
        sim.steps_with_time(&engine, 10, "the first dial again", || dials.count() >= 1);
        let first = sim.clock.now_us();
        let mut at = vec![first];
        for _ in 0..24 {
            SessionDrive::step_once(&*engine, 0).expect("a session without its read task steps");
            sim.advance_ms(10);
            SessionDrive::step_once(&*engine, 0).expect("a session without its read task steps");
            while at.len() < dials.count() {
                at.push(sim.clock.now_us());
            }
        }
        let waits: Vec<u64> = at
            .windows(2)
            .map(|pair| (pair[1] - pair[0]) / 1_000)
            .collect();
        if stated {
            assert_eq!(waits.len(), 3, "{waits:?}");
            assert!((30..=40).contains(&waits[0]), "{waits:?}");
            assert_eq!(waits[1..], [80, 80]);
        } else {
            assert!(waits.is_empty(), "CONTROL: {waits:?}");
        }
    }
}

/// A session whose link was lost dials again over a dial the network answers while a read of the
/// session waits: the answer ends that wait, and the reads bring the session back with the clock
/// standing where it was when the dial began, every wait at rest spending its bound. The CONTROL
/// is the one dial. Turned red by a wait that leaves the dial's answer out
/// (`LinkSupervisor::put_session_waits`), whose reads find the answer only at the dial's paced look, a
/// look of the clock later; on a clock the program moves, which need not move meanwhile, never. So
/// does a wait that keeps the last one's entries (`SessionWaits::KEPT`) while the dial is under way:
/// the dial's answer is put anew at each.
#[test]
fn a_session_dials_again_over_a_dial_answered_while_it_reads() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let dials = Dials::new();
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_dialling(
            sim.config().with(|config| CoopConfig {
                redial_ms: Some(core::num::NonZeroU64::MIN),
                ..config
            }),
            &dials,
        );
        sim.spend_idle_waits();
        dials.plan(DialPlan::MadeWhenTold);
        router.send(Command::Close);
        drop(router);
        let _router = sim.stand_in(CatchAll::None);
        sim.reads_until(&engine, "the lost link to be dialled again", || {
            dials.count() >= 1
        });
        let dialled = sim.clock().now_us();
        sim.beside_idle_wait(|| true, answer_told_dials);
        sim.reads_until(&engine, "the session to stand on its link again", || {
            engine.faces_up() == 1
        });
        assert_eq!(dials.count(), 1, "CONTROL: one dial was begun");
        assert_eq!(
            sim.clock().now_us(),
            dialled,
            "a read's wait spent the clock before the dial's answer was read"
        );
    });
}

/// A session whose link was lost dials again over a dial the program answers between two steps, each
/// bounded at nothing, with the clock standing where it was when the dial began. The CONTROL is
/// the steps before the answer, which leave the session down, and the one dial. Turned red by a
/// step that leaves the dial to its paced look: one that makes no wait that finds the answer
/// (`Session::dial_answered`), or, where a step bounded at nothing makes none, one that does not
/// ask the dial (`Session::ask_dial_at_step`).
#[test]
fn steps_bounded_at_nothing_read_a_dial_answered_between_them() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let dials = Dials::new();
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_dialling(
            sim.config().with(|config| CoopConfig {
                redial_ms: Some(core::num::NonZeroU64::MIN),
                ..config
            }),
            &dials,
        );
        dials.plan(DialPlan::MadeWhenTold);
        router.send(Command::Close);
        drop(router);
        let _router = sim.stand_in(CatchAll::None);
        sim.steps_with_time(&engine, 0, "the lost link to be dialled again", || {
            dials.count() >= 1
        });
        let _ = sim.take_waits();
        sim.rest(&engine);
        let waits = sim.take_waits();
        assert!(
            waits.iter().all(|&us| us == 0),
            "a step bounded at nothing waits for no dial's answer: {waits:?}"
        );
        assert_eq!(engine.faces_up(), 0, "CONTROL: the dial is not answered");
        let dialled = sim.clock().now_us();
        answer_told_dials();
        sim.steps_until(&engine, 0, "the session to stand on its link again", || {
            engine.faces_up() == 1
        });
        assert_eq!(dials.count(), 1, "CONTROL: one dial was begun");
        assert_eq!(
            sim.clock().now_us(),
            dialled,
            "the steps read the answer only once the clock moved"
        );
    });
}

/// A face the session dials beside its own after the open (`Session::attach_face`), over a dial
/// the network answers while a read waits, comes up by the reads with the clock standing where it
/// was when the dial began, every wait at rest spending its bound: the answer ends the read's wait
/// and the read looks at the face's life at once (`Session::dial_answered`), where its
/// own look at a dial under way is a look of the clock away. The CONTROL is the one dial. Turned
/// red by a read that leaves the face of an answered dial unlooked at: a face new beside the
/// session's is stepped with no look until its life's time comes, so each read after the answer
/// finds the answer at once and looks at nothing, until the reads run out.
#[cfg(feature = "listen")]
#[test]
fn a_face_dialled_beside_after_the_open_comes_up_on_its_dials_answer() {
    let second_at = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(second_at, 0xc6, CatchAll::None);
        let dials = Dials::new();
        let engine = sim.open_dialling(sim.config(), &dials);
        sim.spend_idle_waits();
        dials.plan(DialPlan::MadeWhenTold);
        engine
            .attach_face(&format!("udp/{second_at}"))
            .expect("the second stand-in is dialled");
        sim.reads_until(&engine, "the face beside to be dialled", || {
            dials.count() >= 1
        });
        let dialled = sim.clock().now_us();
        sim.beside_idle_wait(|| true, answer_told_dials);
        sim.reads_until(&engine, "both faces to be up", || engine.faces_up() == 2);
        assert_eq!(dials.count(), 1, "CONTROL: one dial was begun");
        assert_eq!(
            sim.clock().now_us(),
            dialled,
            "a read's wait spent the clock before the dial's answer was read"
        );
    });
}

/// A subscriber on `demo/**` of `engine` that counts what it is handed.
pub(super) fn counting_subscriber<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
) -> Arc<AtomicUsize> {
    let received = Arc::new(AtomicUsize::new(0));
    let count = received.clone();
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    received
}

/// The world's stand-in carries out the host stand-in's commands: a batch of pushes reaches the
/// session whole, a key declared under an id lets the pushes that name the id through, and a
/// close ends the session's link, and with it the session, which redials none, and lets the
/// stand-in's end go, so a stand-in made after it binds its address. The CONTROL is the count
/// before any step: what a command sends leaves when the world turns and is handed out by a step.
/// Turned red by a command the world's stand-in carries out otherwise than the host's, and by a
/// close that keeps the stand-in's end. Run under each seed of [`SEEDS`].
#[test]
#[cfg(feature = "push")]
fn a_stand_in_carries_out_the_commands_of_the_host_stand_in() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let received = counting_subscriber(&engine);
        sim.steps_until(&engine, 0, "the stand-in to see the subscriber", || {
            router.seen(|s| s.declares >= 1)
        });
        sim.rest(&engine);

        router.send(Command::PushBatch("demo/batch", 3));
        assert_eq!(
            received.load(Ordering::SeqCst),
            0,
            "CONTROL: nothing is handed out before a step"
        );
        sim.steps_until(&engine, 0, "the batch", || {
            received.load(Ordering::SeqCst) == 3
        });

        router.send(Command::DeclarePushKeepAlivePush(
            5,
            "demo/aliased",
            b"one",
            b"two",
        ));
        sim.steps_until(&engine, 0, "both pushes that name the declared id", || {
            received.load(Ordering::SeqCst) == 5
        });

        router.send(Command::Close);
        sim.steps_until_closed(&engine, "the session to end with its link");
        let _after = sim.stand_in(CatchAll::None);
    });
}

/// A command given to a stand-in whose session ended says nothing: the push after the session's
/// Close moves nothing on the network, and a close lets the stand-in's end go all the same, so a
/// stand-in made after it binds its address. The stand-in keeps that it read the Close once its
/// session, which read it, is gone. CONTROL: the push moves the network while the session stands.
/// Turned red by a command carried out through the actions of a session that ended, and by a
/// close that keeps the end.
#[test]
#[cfg(feature = "push")]
fn a_command_given_to_a_stand_in_whose_session_ended_says_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.rest(&engine);
        let moves = sim.net.moves();
        router.push("demo/late", b"heard");
        sim.rest(&engine);
        assert!(sim.net.moves() > moves, "CONTROL: a push moves the network");
        assert!(!router.read_a_close(), "CONTROL: no Close was read");

        SessionDrive::close(&*engine);
        sim.turns_to_rest();
        assert!(router.ended() && router.read_a_close());
        let moves = sim.net.moves();
        router.push("demo/late", b"unheard");
        sim.turns_to_rest();
        assert_eq!(sim.net.moves(), moves, "nothing is sent");
        router.send(Command::Close);
        let _after = sim.stand_in(CatchAll::None);
    });
}

/// A socket of the world binds where it is asked, or at a port of the dynamic range for port 0,
/// and refuses an address another end holds; what it is sent waits at its address and is read with
/// who sent it, cut to the buffer it is read into; a wait finds it ready exactly while a datagram
/// waits there, by the handle it names; let go of, it frees its address. The CONTROL is a read with
/// nothing waiting. Turned red by a socket that binds a held address, reads what reached another
/// end, or names no wait its stack can find it ready by.
#[test]
fn a_socket_of_the_world_binds_sends_and_is_found_ready_by_its_wait() {
    let _sim = Sim::new(0x5eed_50c4);
    let at = SocketAddr::new(SESSION_HOST, 7_000);
    let mut socket = SimUdpSocket::bind(at).expect("the address is free");
    assert_eq!(socket.local(), at);
    assert_eq!(
        SimUdpSocket::bind(at).err(),
        Some(AddressHeld),
        "an address held is refused"
    );
    let dialling =
        SimUdpSocket::bind(SocketAddr::new(SESSION_HOST, 0)).expect("a port of the range");
    assert!(dialling.local().port() >= FIRST_EPHEMERAL_PORT);
    let mut buf = [0u8; 4];
    assert_eq!(
        socket.try_recv(&mut buf),
        Ok(None),
        "CONTROL: nothing waits"
    );
    let waits = SimWaits::default();
    let on = socket
        .input_wait()
        .expect("a socket of the world names its wait");
    let mut asked = [LinkWait::input(on)];
    assert_eq!(
        waits.wait_ready(&mut asked, 0),
        0,
        "nothing waits, so not ready"
    );
    dialling.send_to(at, b"a datagram").expect("sent");
    assert_eq!(waits.wait_ready(&mut asked, 0), 1, "a datagram waits there");
    assert_eq!(
        socket.try_recv(&mut buf),
        Ok(Some(Received::cut_to(4, dialling.local()))),
        "cut to the buffer and told so, with who sent it"
    );
    assert_eq!(&buf, b"a da");
    assert_eq!(
        waits.wait_ready(&mut asked, 0),
        0,
        "read, it is not ready again"
    );
    drop(socket);
    assert!(
        SimUdpSocket::bind(at).is_ok(),
        "a socket let go of frees its address"
    );
}

/// A read's sleep with nothing to wait on is a wait of its world: it is asked of the world with its
/// bound, spends that bound of the clock of a world that spends idle waits, and leaves the clock of
/// one that does not (the CONTROL) where the test set it. Once the world is gone, the thread's sleep
/// is its host's. Turned red by a sleep of a world's session left to the host, which takes the
/// host's time and turns nothing, and by one that leaves the clock of a world that spends its idle
/// waits standing, whose read never sees a deadline come.
#[test]
fn a_reads_sleep_spends_the_clock_of_a_world_that_spends_idle_waits() {
    let sim = Sim::new(0x5eed_1d1e);
    let clock = sim.clock();
    let start = clock.now_us();
    let _none = sim.take_waits();
    assert!(sleeps_in_the_world(10_000), "a world that spends none");
    assert_eq!(sim.take_waits(), [10_000], "the wait asked of the world");
    assert_eq!(clock.now_us(), start, "CONTROL");
    sim.spend_idle_waits();
    // At least one wait in `MOST_DEFERRED_WAITS` + 1 turns the world.
    for _ in 0..=MOST_DEFERRED_WAITS {
        assert!(sleeps_in_the_world(10_000));
    }
    let spent = clock.now_us() - start;
    assert!(
        spent >= 10_000 && spent.is_multiple_of(10_000),
        "the sleeps spent whole bounds: {spent} us"
    );
    drop(sim);
    assert!(!sleeps_in_the_world(10_000), "a thread of no world");
}

/// A wait of a world whose waits block (`Sim::waits_block`) ends only at its input or its bound:
/// the hook for a wait at rest runs inside it and the wait goes on to find the datagram the hook
/// sent, spending nothing, and a wait at rest with no hook spends its whole bound once. CONTROL:
/// the datagram found is the socket's to read. Turned red by a blocked wait that returns at the
/// hook's run without looking again (`SimWaits::ready_when_blocked`), one that spends where a
/// hook brought input, or one that spends part of its bound or none.
#[test]
fn a_blocked_wait_ends_only_at_its_input_or_its_bound() {
    const BOUND_US: u64 = 50_000;
    let sim = Sim::new(0x5eed_b10c);
    let clock = sim.clock();
    let at = SocketAddr::new(SESSION_HOST, 7_001);
    let mut socket = SimUdpSocket::bind(at).expect("the address is free");
    let sender = SimUdpSocket::bind(SocketAddr::new(SESSION_HOST, 0)).expect("a port of the range");
    let waits = SimWaits::default();
    let on = socket
        .input_wait()
        .expect("a socket of the world names its wait");
    let mut asked = [LinkWait::input(on)];
    sim.waits_block();
    let start = clock.now_us();
    sim.beside_idle_wait(
        || true,
        move || {
            sender.send_to(at, b"sent at rest").expect("sent");
        },
    );
    assert_eq!(
        waits.wait_ready(&mut asked, BOUND_US),
        1,
        "the wait found what the hook sent"
    );
    assert_eq!(
        clock.now_us(),
        start,
        "a wait that found input spent nothing"
    );
    let mut buf = [0u8; 32];
    assert!(
        matches!(socket.try_recv(&mut buf), Ok(Some(_))),
        "CONTROL: the datagram read"
    );
    assert_eq!(
        waits.wait_ready(&mut asked, BOUND_US),
        0,
        "nothing came and no hook ran"
    );
    assert_eq!(
        clock.now_us() - start,
        BOUND_US,
        "the wait at rest spent its whole bound once"
    );
}

/// A team of the world (`Sim::hand_team`, `Sim::hand_owners`) turns the owners its own pool made
/// and leaves another pool's to that pool's team, whichever team turns first after they were
/// made: a team let go of drops its own pool's owners, which its session's close waits for
/// (`OwnerPool::reclaim`), and none of them is left with a team still held. CONTROL: the owner
/// turned is turned once. Turned red by a turn that takes every pool's owners into the first team
/// that turns (`turn_owners` taking the world's whole list).
#[cfg(all(wz_owners, feature = "driven-reader"))]
#[test]
fn a_teams_turn_takes_its_own_pools_owners_alone() {
    /// An owner that counts its turns and waits a second after each.
    struct Counted(Arc<AtomicUsize>);

    impl DrivenOwner for Counted {
        fn turn(&mut self, waits: &mut Vec<DriveHandle>) -> DrivenTurn {
            waits.clear();
            self.0.fetch_add(1, Ordering::SeqCst);
            DrivenTurn::Wait { ms: 1_000 }
        }
    }

    const FIRST: PoolKey = 1;
    const SECOND: PoolKey = 2;
    let sim = Sim::new(0x5eed_9001);
    let (first, second) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    owner_made(FIRST, Box::new(Counted(Arc::clone(&first))));
    owner_made(SECOND, Box::new(Counted(Arc::clone(&second))));
    let turned = RefCell::new(Vec::new());
    turn_owners(&turned, SECOND, &sim.clock(), &sim.net);
    assert_eq!(
        (first.load(Ordering::SeqCst), second.load(Ordering::SeqCst)),
        (0, 1),
        "the second pool's team turned its own owner alone"
    );
    assert_eq!(turned.borrow().len(), 1, "CONTROL: one owner taken in");
    assert_eq!(
        owners_made_by(FIRST).len(),
        1,
        "the first pool's owner is left to its own team"
    );
    assert!(
        owners_made_by(SECOND).is_empty(),
        "the second pool's owner was taken once"
    );
}

/// A world that spends idle waits (`Sim::spend_idle_waits`) moves its clock by the bound of each
/// wait that turned it and found nothing, and spends nothing for a wait with no bound; a hook set
/// for such a wait (`Sim::beside_idle_wait`) runs in the first one once its moment holds, and that
/// wait finds ready what the hook brought about, spending nothing. The CONTROL is the world before
/// it spends: its waits find nothing and its clock stands. Turned red by a wait that spends where
/// it found something or before the world spends, a bound spent twice or in part, or a hook run
/// before its moment.
#[test]
fn a_world_that_spends_idle_waits_moves_its_clock_by_their_bound() {
    let sim = Sim::new(0x5eed_1d1e);
    let clock = sim.clock();
    let at = SocketAddr::new(SESSION_HOST, 7_001);
    let socket = SimUdpSocket::bind(at).expect("the address is free");
    let sender = SimUdpSocket::bind(SocketAddr::new(SESSION_HOST, 0)).expect("a port of the range");
    let waits = SimWaits::default();
    let on = socket
        .input_wait()
        .expect("a socket of the world names its wait");
    let mut asked = [LinkWait::input(on)];
    let start = clock.now_us();
    for _ in 0..=MOST_DEFERRED_WAITS {
        assert_eq!(
            waits.wait_ready(&mut asked, 50_000),
            0,
            "CONTROL: nothing waits"
        );
    }
    assert_eq!(
        clock.now_us(),
        start,
        "CONTROL: a world that spends no wait stands"
    );
    sim.spend_idle_waits();
    // At least one wait in `MOST_DEFERRED_WAITS` + 1 turns the world.
    for _ in 0..=MOST_DEFERRED_WAITS {
        assert_eq!(waits.wait_ready(&mut asked, 50_000), 0, "nothing waits");
    }
    let spent = clock.now_us() - start;
    assert!(
        spent >= 50_000 && spent.is_multiple_of(50_000),
        "the waits spent whole bounds: {spent} us"
    );
    let unbounded = clock.now_us();
    for _ in 0..=MOST_DEFERRED_WAITS {
        assert_eq!(waits.wait_ready(&mut asked, u64::MAX), 0);
    }
    assert_eq!(
        clock.now_us(),
        unbounded,
        "a wait with no bound spends nothing"
    );
    let open = Rc::new(Cell::new(false));
    let ran = Rc::new(Cell::new(false));
    let (when, done) = (open.clone(), ran.clone());
    sim.beside_idle_wait(
        move || when.get(),
        move || {
            done.set(true);
            sender.send_to(at, b"a datagram").expect("sent");
        },
    );
    for _ in 0..=MOST_DEFERRED_WAITS {
        assert_eq!(
            waits.wait_ready(&mut asked, 50_000),
            0,
            "the hook's moment is not yet"
        );
    }
    assert!(!ran.get(), "the hook ran before its moment");
    open.set(true);
    let before = clock.now_us();
    let mut found = 0;
    for _ in 0..=MOST_DEFERRED_WAITS {
        found = waits.wait_ready(&mut asked, 50_000);
        if found != 0 {
            break;
        }
    }
    assert!(
        ran.get(),
        "the hook ran in a wait at rest once its moment held"
    );
    assert_eq!(found, 1, "the wait found the datagram the hook sent");
    assert_eq!(clock.now_us(), before, "the hook's wait spent nothing");
}

/// A wake of the world's stack (`LinkWaits::wake`), once its waker wakes it, is found ready by
/// the next wait that names it and by none after; a hook that brings nothing about leaves its wait
/// at rest to spend its bound, and a hook that wakes the wake ends its wait with nothing spent. The
/// CONTROL is the wake no one woke: no wait finds it, and the waits at rest spend whole bounds.
/// The waking itself allocates nothing, as a host's does not: a get wakes it while its allocations
/// are counted. Turned red by a wake no wait finds, one found twice for one waking, a hook's wait
/// that found nothing and spent nothing, or a waking that allocates.
#[test]
fn a_wake_of_the_world_is_found_once_and_a_hook_that_brings_nothing_spends_its_wait() {
    let sim = Sim::new(0x5eed_3a6e);
    let clock = sim.clock();
    let waits = SimWaits::default();
    let wake = waits
        .wake()
        .ok()
        .flatten()
        .expect("the world's stack makes a wake");
    let mut asked = [LinkWait::input(wake.on)];
    sim.spend_idle_waits();
    let before = clock.now_us();
    for _ in 0..=MOST_DEFERRED_WAITS {
        assert_eq!(
            waits.wait_ready(&mut asked, 50_000),
            0,
            "CONTROL: a wake no one woke"
        );
    }
    let spent = clock.now_us() - before;
    assert!(
        [50_000, 100_000, 150_000].contains(&spent),
        "CONTROL: the waits at rest spent whole bounds: {spent} us"
    );
    let allocations = super::redial_heap::counted(|| wake.waker.wake_by_ref());
    assert_eq!(allocations, 0, "the waking allocated");
    let before = clock.now_us();
    assert_eq!(
        waits.wait_ready(&mut asked, 50_000),
        1,
        "the woken wake found"
    );
    assert_eq!(
        clock.now_us(),
        before,
        "a wait that found the wake spent nothing"
    );
    for _ in 0..=MOST_DEFERRED_WAITS {
        assert_eq!(waits.wait_ready(&mut asked, 0), 0, "one waking found twice");
    }
    let ran = Rc::new(Cell::new(0));
    let runs = ran.clone();
    sim.beside_idle_wait(|| true, move || runs.set(runs.get() + 1));
    let before = clock.now_us();
    for _ in 0..=MOST_DEFERRED_WAITS {
        assert_eq!(
            waits.wait_ready(&mut asked, 50_000),
            0,
            "the hook woke nothing"
        );
        if ran.get() > 0 {
            break;
        }
    }
    assert_eq!(ran.get(), 1, "the hook ran in a wait at rest");
    assert_eq!(
        clock.now_us() - before,
        50_000,
        "the hook's wait, finding nothing, spent its bound"
    );
    let waker = wake.waker.clone();
    sim.beside_idle_wait(|| true, move || waker.wake_by_ref());
    let before = clock.now_us();
    let mut found = 0;
    for _ in 0..=MOST_DEFERRED_WAITS {
        found = waits.wait_ready(&mut asked, 50_000);
        if found != 0 {
            break;
        }
    }
    assert_eq!(found, 1, "the wait found the wake its hook woke");
    assert_eq!(clock.now_us(), before, "the hook's wait spent nothing");
}

/// A wait at rest spends only on a turn made while the world rested by its facts that leaves it
/// resting (`world_rests`): while a session handed to the world owes its stream the rest of a put
/// whose room is withheld, the turns step it and move nothing, yet no wait is at rest, and the
/// hook set for one (`Sim::beside_idle_wait`) does not run; once the room is given, the turns
/// write the put out, the stand-in hears it, and a wait at rest runs the hook. The CONTROL is the
/// world with the session at rest: a wait runs the hook. Turned red by a wait at rest read from a
/// turn that moved nothing, which runs the hook while the write is owed.
#[test]
#[cfg(feature = "push")]
fn a_wait_is_at_rest_only_while_the_world_rests_by_its_facts() {
    use wz_session_core::publish_options::PublishOptions;

    const WAITS: usize = 256;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        sim.rest(&engine);
        let waits = SimWaits::default();
        // An input no one wakes: what the waits find is the world's rest alone.
        let wake = waits
            .wake()
            .ok()
            .flatten()
            .expect("the world's stack makes a wake");
        let mut asked = [LinkWait::input(wake.on)];
        sim.spend_idle_waits();
        let ran = Rc::new(Cell::new(0));
        let hook = |ran: &Rc<Cell<u32>>| {
            let runs = ran.clone();
            sim.beside_idle_wait(|| true, move || runs.set(runs.get() + 1));
        };

        let beside = sim.beside(&engine);
        hook(&ran);
        for _ in 0..WAITS {
            if ran.get() == 1 {
                break;
            }
            waits.wait_ready(&mut asked, 50_000);
        }
        assert_eq!(ran.get(), 1, "CONTROL: a wait at rest ran the hook");
        drop(beside);
        // A link that keeps no rest owes none, whatever its stream takes.
        if !cfg!(wz_runtime_link_owes) {
            return;
        }

        sim.withhold_room(STAND_IN_AT);
        // Express, so the put goes to the link at once rather than waiting in a batch.
        engine
            .publish_on_wire_all(
                "demo/owed",
                &WireKey::literal(),
                b"w",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_express(true),
            )
            .expect("a put the link takes to owe");
        SessionDrive::step_once(&*engine, 0).expect("a session without its read task steps");
        assert!(
            engine.owes_write(),
            "CONTROL: the stream took no byte of the put"
        );
        let _beside = sim.beside(&engine);
        hook(&ran);
        for _ in 0..WAITS {
            waits.wait_ready(&mut asked, 50_000);
        }
        assert_eq!(
            ran.get(),
            1,
            "a wait was at rest while the session owed a write"
        );
        assert!(
            engine.owes_write(),
            "the room withheld, the write still owed"
        );

        sim.give_room(STAND_IN_AT);
        for _ in 0..WAITS {
            if ran.get() == 2 {
                break;
            }
            waits.wait_ready(&mut asked, 50_000);
        }
        assert_eq!(ran.get(), 2, "a wait at rest once the put was written out");
        assert!(!engine.owes_write(), "the turns wrote the put out");
        assert!(
            router.seen(|s| s.samples.iter().any(|(key, _)| key == "demo/owed")),
            "and the stand-in heard it"
        );
    });
}

/// A stream of the world connects to the address something listens at and is refused at one
/// nothing does; the listener is found ready by its wait while a connection waits on it and hands
/// it over with the two ends named the other way round. Bytes cross both ways, read in as many
/// pieces as the buffer cuts them into; once one end shuts the stream, the other reads what was
/// written before, then the end, and neither takes another write. A port listened on is held, apart
/// from the datagram port of its number, and freed once its listener is let go of. The CONTROLs are
/// an accept and a read with nothing waiting. Turned red by a connection made where nothing
/// listens, bytes that reach the wrong end or are lost at a shut, or a listener or stream its
/// stack cannot find ready.
#[test]
fn a_stream_of_the_world_connects_carries_bytes_both_ways_and_reads_its_end() {
    let _sim = Sim::new(0x5eed_57e4);
    let tcp = SimTcpDial::on(SESSION_HOST);
    let at = SocketAddr::new(SESSION_HOST, 7447);
    assert_eq!(
        tcp.dial(at).err(),
        Some(LinkOpenError::Refused),
        "nothing listens there yet"
    );
    let listener = tcp.listen(at).expect("the port is free");
    assert_eq!(listener.local(), at);
    assert_eq!(
        tcp.listen(at).err(),
        Some(LinkOpenError::AddressInUse),
        "a port listened on is held"
    );
    assert!(
        SimUdpSocket::bind(at).is_ok(),
        "the datagram port of the same number is not the stream's"
    );
    let waits = SimWaits::default();
    let mut on_listener = [LinkWait::input(
        listener
            .input_wait()
            .expect("a listener of the world names its wait"),
    )];
    assert_eq!(
        waits.wait_ready(&mut on_listener, 0),
        0,
        "CONTROL: no connection waits"
    );
    assert!(
        matches!(listener.accepted(), Ok(None)),
        "CONTROL: nothing to take"
    );
    let mut dialled = tcp.dial(at).expect("something listens there");
    assert_eq!(
        waits.wait_ready(&mut on_listener, 0),
        1,
        "a connection waits on the listener"
    );
    let mut accepted = listener
        .accepted()
        .expect("the listener is whole")
        .expect("the connection waits");
    assert_eq!(
        waits.wait_ready(&mut on_listener, 0),
        0,
        "taken, the listener is not ready again"
    );
    let from = SocketAddr::new(SESSION_HOST, FIRST_EPHEMERAL_PORT);
    assert_eq!(
        dialled.ends(),
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: from,
            peer: at,
        }
    );
    assert_eq!(
        accepted.ends(),
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: at,
            peer: from,
        },
        "the accepted end names the two the other way round"
    );
    let mut on_accepted = [LinkWait::input(
        accepted
            .input_wait()
            .expect("a stream of the world names its wait"),
    )];
    let mut buf = [0u8; 3];
    assert_eq!(
        accepted.try_read(&mut buf),
        Ok(None),
        "CONTROL: nothing written yet"
    );
    assert_eq!(waits.wait_ready(&mut on_accepted, 0), 0);
    assert_eq!(dialled.write(b"hello"), Ok(5));
    assert_eq!(
        waits.wait_ready(&mut on_accepted, 0),
        1,
        "bytes wait at the other end"
    );
    assert_eq!(accepted.try_read(&mut buf), Ok(Some(3)));
    assert_eq!(&buf, b"hel");
    assert_eq!(accepted.try_read(&mut buf), Ok(Some(2)));
    assert_eq!(&buf[..2], b"lo");
    assert_eq!(accepted.try_read(&mut buf), Ok(None), "every byte read");
    assert_eq!(accepted.write(b"ok"), Ok(2));
    assert_eq!(dialled.try_read(&mut buf), Ok(Some(2)));
    assert_eq!(&buf[..2], b"ok");
    assert_eq!(dialled.write(b"bye"), Ok(3));
    dialled.shutdown();
    assert_eq!(waits.wait_ready(&mut on_accepted, 0), 1, "the end is read");
    assert_eq!(
        accepted.try_read(&mut buf),
        Ok(Some(3)),
        "what was written before the shut"
    );
    assert_eq!(&buf, b"bye");
    assert_eq!(accepted.try_read(&mut buf), Ok(Some(0)), "then the end");
    assert_eq!(
        accepted.write(b"x"),
        Err(StreamReset),
        "an ended stream takes no write"
    );
    assert_eq!(dialled.write(b"x"), Err(StreamReset));
    drop(listener);
    assert!(
        tcp.listen(at).is_ok(),
        "a listener let go of frees its port"
    );
}

/// A connection its listener had not taken when the listener was let go of is ended, and the
/// dialled end reads the end; an end let go of ends the stream for the other, which reads the end
/// once it has read what came before. Turned red by a connection left open with nothing on its
/// other side, or bytes lost when their writer goes.
#[test]
fn a_stream_whose_other_side_is_let_go_of_reads_its_end() {
    let _sim = Sim::new(0x5eed_57e5);
    let tcp = SimTcpDial::on(SESSION_HOST);
    let at = SocketAddr::new(SESSION_HOST, 7447);
    let listener = tcp.listen(at).expect("the port is free");
    let mut unheard = tcp.dial(at).expect("something listens there");
    drop(listener);
    let mut buf = [0u8; 4];
    assert_eq!(
        unheard.try_read(&mut buf),
        Ok(Some(0)),
        "the listener's close ended it"
    );
    assert_eq!(unheard.write(b"x"), Err(StreamReset));
    let listener = tcp.listen(at).expect("the port is free again");
    let dialled = tcp.dial(at).expect("something listens there");
    let mut accepted = listener
        .accepted()
        .expect("the listener is whole")
        .expect("the connection waits");
    assert_eq!(dialled.write(b"last"), Ok(4));
    drop(dialled);
    assert_eq!(accepted.try_read(&mut buf), Ok(Some(4)));
    assert_eq!(&buf, b"last");
    assert_eq!(
        accepted.try_read(&mut buf),
        Ok(Some(0)),
        "the end, once read up"
    );
}

/// A stream to a peer whose room is withheld takes no byte until the room is given back: a wait
/// for its room, the owner's or the sender's, spends its whole bound of the world's clock and finds
/// none, and a wait for input or room finds it not ready. What the test set beside a withheld wait
/// runs once, inside the first wait with a bound, the owner's or the sender's, and an ask with no
/// bound runs nothing. The other way of the stream, to the end that dialled, still has room. The
/// CONTROL is the stream before the room is withheld and after it is given back: room at once, the
/// clock still. Turned red by a stream that writes past a peer that reads nothing, a wait for room
/// that takes no time, or a hook run by an ask with no bound, outside a wait with one, or twice.
#[test]
fn a_stream_to_a_peer_whose_room_is_withheld_takes_nothing_and_waits_its_bound() {
    let sim = Sim::new(0x5eed_57e6);
    let tcp = SimTcpDial::on(SESSION_HOST);
    let at = SocketAddr::new(SESSION_HOST, 7447);
    let listener = tcp.listen(at).expect("the port is free");
    let dialled = tcp.dial(at).expect("something listens there");
    let accepted = listener
        .accepted()
        .expect("a listener of the world takes what waits")
        .expect("the dial waits at the listener");
    let waits = SimWaits {
        net: sim.net.clone(),
    };
    let on = dialled
        .room_wait()
        .expect("a stream names the wait for its room");
    let still = sim.clock().now_us();
    assert_eq!(dialled.write(b"a"), Ok(1), "CONTROL: room");
    assert!(waits.wait_room(on, 1_000), "CONTROL: the owner finds room");
    assert_eq!(sim.clock().now_us(), still, "CONTROL: room found at once");

    sim.withhold_room(at);
    let ran = Rc::new(Cell::new(0));
    let runs = ran.clone();
    sim.beside_withheld_room(move || runs.set(runs.get() + 1));
    assert_eq!(dialled.write(b"b"), Ok(0), "no room, nothing taken");
    assert!(!waits.wait_room(on, 0), "the owner's ask finds no room");
    assert_eq!(dialled.wait_writable(0), (false, 0));
    assert_eq!(ran.get(), 0, "an ask with no bound runs nothing beside it");
    assert!(
        !waits.wait_room(on, 1_000),
        "the owner's wait finds no room"
    );
    assert_eq!(
        ran.get(),
        1,
        "what was set beside ran inside the owner's wait"
    );
    assert!(!sim.net.state().finds_ready(&LinkWait::input_or_room(on)));
    assert_eq!(dialled.wait_writable(2_000), (false, 2_000));
    assert_eq!(ran.get(), 1, "what was set beside runs once");
    let runs = ran.clone();
    sim.beside_withheld_room(move || runs.set(runs.get() + 1));
    let _ = dialled.wait_writable(2_000);
    assert_eq!(
        ran.get(),
        2,
        "what was set beside ran inside the sender's wait"
    );
    assert_eq!(
        sim.clock().now_us() - still,
        5_000,
        "each wait spent its bound"
    );
    assert_eq!(
        accepted.write(b"c"),
        Ok(1),
        "the stream to the end that dialled has room"
    );

    sim.give_room(at);
    let given = sim.clock().now_us();
    assert_eq!(dialled.wait_writable(2_000), (true, 0));
    assert!(waits.wait_room(on, 1_000), "CONTROL: room given back");
    assert_eq!(dialled.write(b"b"), Ok(1));
    assert_eq!(sim.clock().now_us(), given, "CONTROL: room found at once");
}

/// A wait for the room of a stream end its own side shut ends at once, the owner's and the
/// sender's, whether the shutdown came before the wait or inside it, as a host's stack wakes a
/// wait for a socket's room at its shutdown; the write after it fails. The CONTROL is the withheld
/// stream before the shutdown: no room, and a wait spends its bound. Turned red by a shutdown
/// that leaves a wait for room to spend its bound.
#[test]
fn a_wait_for_room_ends_at_once_at_its_own_ends_shutdown() {
    let sim = Sim::new(0x5eed_57e8);
    let tcp = SimTcpDial::on(SESSION_HOST);
    let at = SocketAddr::new(SESSION_HOST, 7447);
    let listener = tcp.listen(at).expect("the port is free");
    let dialled = tcp.dial(at).expect("something listens there");
    let _accepted = listener
        .accepted()
        .expect("a listener of the world takes what waits")
        .expect("the dial waits at the listener");
    let waits = SimWaits {
        net: sim.net.clone(),
    };
    let on = dialled
        .room_wait()
        .expect("a stream names the wait for its room");
    let WaitOn::Socket(id) = on else {
        panic!("a stream's room is its socket's");
    };
    sim.withhold_room(at);
    let from = sim.clock().now_us();
    assert!(!waits.wait_room(on, 1_000), "CONTROL: no room");
    assert_eq!(
        sim.clock().now_us() - from,
        1_000,
        "CONTROL: the wait spent its bound"
    );

    let net = sim.net.clone();
    sim.beside_withheld_room(move || net.state().shut_stream(id));
    let inside = sim.clock().now_us();
    assert!(
        waits.wait_room(on, 1_000),
        "a shutdown inside the owner's wait ends it"
    );
    assert_eq!(
        sim.clock().now_us(),
        inside,
        "the owner's wait spent nothing past the shutdown"
    );
    assert!(
        waits.wait_room(on, 1_000),
        "a wait after the shutdown ends at once"
    );
    assert_eq!(dialled.wait_writable(2_000), (true, 0), "the sender's too");
    assert_eq!(sim.clock().now_us(), inside, "and spends nothing");
    assert!(dialled.write(b"a").is_err(), "the write after it fails");
}

/// A stream to a peer whose room is withheld and given for one write takes that one write whole,
/// and nothing after it: a wait for its room finds room until the write, and none after. The
/// CONTROL is the withheld stream before the room is given: no room. Turned red by a room given
/// for good, or one that a write does not use up.
#[test]
fn a_stream_given_room_for_one_write_takes_that_write_and_no_more() {
    let sim = Sim::new(0x5eed_57e7);
    let tcp = SimTcpDial::on(SESSION_HOST);
    let at = SocketAddr::new(SESSION_HOST, 7447);
    let listener = tcp.listen(at).expect("the port is free");
    let dialled = tcp.dial(at).expect("something listens there");
    let _accepted = listener
        .accepted()
        .expect("a listener of the world takes what waits")
        .expect("the dial waits at the listener");
    let waits = SimWaits {
        net: sim.net.clone(),
    };
    let on = dialled
        .room_wait()
        .expect("a stream names the wait for its room");
    sim.withhold_room(at);
    assert_eq!(dialled.write(b"a"), Ok(0), "CONTROL: no room");
    room_for_one_write(at);
    assert!(waits.wait_room(on, 0), "room for the one write");
    assert_eq!(dialled.write(b"bcd"), Ok(3), "the one write is taken whole");
    assert!(!waits.wait_room(on, 0), "no room after it");
    assert_eq!(dialled.write(b"e"), Ok(0), "nothing taken after it");
}

/// An engine handed to the world is stepped by its turns while the hold lasts: the subscriber it
/// declares reaches the stand-in and the stand-in's push reaches the subscriber by turns alone,
/// with no step of the test's. Once the hold is let go of the turns step it no more: a second push
/// waits at its end through a turn after it arrived, until the test steps it. Turned red by a turn
/// that leaves the engines handed to it, or one that steps an engine handed back.
#[test]
#[cfg(feature = "push")]
fn an_engine_handed_to_the_world_is_stepped_by_its_turns_while_held() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let received = counting_subscriber(&engine);
        let held = sim.beside(&engine);
        sim.turns_until("the stand-in to see the subscriber", || {
            router.seen(|s| s.declares >= 1)
        });
        router.push("demo/turned", b"v");
        sim.turns_until("the push", || received.load(Ordering::SeqCst) == 1);
        drop(held);
        router.push("demo/turned", b"w");
        sim.turns_until("the second push to wait at the session's end", || {
            sim.waiting_for_the_session() > 0
        });
        sim.turn();
        assert_eq!(
            received.load(Ordering::SeqCst),
            1,
            "an engine handed back is not stepped by the turns"
        );
        assert!(
            sim.waiting_for_the_session() > 0,
            "the second push waits at the session's end"
        );
        sim.steps_until(&engine, 0, "the second push", || {
            received.load(Ordering::SeqCst) == 2
        });
    });
}

/// A session handed to the world is stepped by its turns alone and closed when it is let go of:
/// over two seconds of the clock, moved 10 ms a turn, it keeps its face to the stand-in, whose
/// pushes it hears, and once let go of it is closed. The CONTROL is the session at rest before
/// the push: it heard nothing. Turned red by a handed session the turns leave, or one let go of
/// without its close.
#[test]
#[cfg(feature = "push")]
fn a_handed_session_is_stepped_by_the_turns_and_closed_when_let_go_of() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let handed = sim.open_handed(SESSION_HOST, sim.config());
        let watched = EngineHold::clone(&handed.engine);
        let received = counting_subscriber(&*handed);
        sim.turns_until("the stand-in to see the subscriber", || {
            router.seen(|s| s.declares >= 1)
        });
        sim.turns_to_rest();
        assert_eq!(received.load(Ordering::SeqCst), 0, "CONTROL: nothing heard");
        let since = sim.clock().now_us();
        sim.turns_with_time(10, "two seconds of the clock", || {
            sim.clock().now_us() - since >= 2_000_000
        });
        assert_eq!(handed.faces_up(), 1, "the face is kept by the turns' steps");
        router.push("demo/handed", b"v");
        sim.turns_until("the push", || received.load(Ordering::SeqCst) == 1);
        drop(handed);
        assert!(
            SessionDrive::is_closed(&*watched),
            "a session let go of is closed"
        );
    });
}

/// A read's wait is recorded as the session asked it: its bound, the config's idle wait where
/// nothing falls due sooner, and the inputs it names, the one link of a session that dials one
/// stand-in and, in a build with `threads`, the session's one wake its open made (`EngineHalf::wake`),
/// which the reader's seat waits on whatever the build asks. The
/// CONTROL is the waits of the open and of the steps that brought the session to rest, taken
/// before the read. Turned red by a record that leaves out a wait a read asks, or one that counts
/// its inputs otherwise than the set the wait is given.
#[test]
fn a_reads_wait_is_recorded_with_its_bound_and_the_inputs_it_names() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            idle_wait_ms: 100,
            lease_ms: 60_000,
            ..config
        }));
        sim.rest(&engine);
        assert!(
            !sim.take_asked_waits().is_empty(),
            "CONTROL: the open and the steps to rest asked waits"
        );
        let _ = SessionDrive::read(&*engine, false);
        let waits = sim.take_asked_waits();
        let lone = AskedWait {
            bound_us: 100_000,
            inputs: 1 + usize::from(cfg!(feature = "threads")),
        };
        assert!(
            !waits.is_empty() && waits.iter().all(|wait| *wait == lone),
            "the read waits on its one link for the idle wait: {waits:?}"
        );
    });
}

/// A session listening on a `tcp/` port of the world takes a session of another host as a face
/// over a stream: the second's open is made while the world steps the listener, and from then on
/// the world steps the second while the test steps the listener, whose subscriber hears the
/// second's put. The CONTROL is the listener before the second comes: it holds no face. Turned red
/// by a stream that does not carry a session's batches whole, a listener or stream the waits of the
/// engine's links never find ready, or an open whose dial the world's turns do not answer.
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn a_session_of_the_world_takes_another_over_a_stream_and_hears_its_put() {
    use wz_session_core::publish_options::PublishOptions;

    const CLIENT_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let endpoint = format!("tcp/{SESSION_HOST}:7447");
        let listener = sim.open_ip(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xa1),
                    ..asks
                })
                .listen(vec![endpoint.clone()]),
        );
        assert_eq!(
            listener.faces_up(),
            0,
            "CONTROL: a listener holds no face until a peer comes"
        );
        let received = counting_subscriber(&listener);
        let client = {
            let _listener_turned = sim.beside(&listener);
            sim.open_ip_on(
                CLIENT_HOST,
                client_config()
                    .asking(|asks| crate::OpenAsks {
                        zid: super::config_zid(0xc1),
                        ..asks
                    })
                    .dial(vec![endpoint]),
            )
        };
        let _client_turned = sim.beside(&client);
        sim.steps_until(
            &listener,
            0,
            "the listener to hold the client's face",
            || listener.faces_up() == 1,
        );
        client
            .publish_on_wire_all(
                "demo/stream",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the stream carries");
        sim.steps_until(&listener, 0, "the client's put", || {
            received.load(Ordering::SeqCst) == 1
        });
    });
}

/// A session over the engine's own IP links on the world's sockets meets the stand-in as a
/// session over the world's ends does: its link comes up, a subscriber it declares reaches the
/// stand-in, and a push of the stand-in's reaches the subscriber. Turned red by a socket whose
/// datagrams do not reach the network the stand-in is on, or a wait of the links' stack that never
/// finds their socket ready. Run under each seed of `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn a_session_over_the_engines_own_links_meets_the_stand_in_through_the_worlds_sockets() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        assert_eq!(engine.faces_up(), 1, "the dial role's link is up");
        let received = counting_subscriber(&engine);
        sim.steps_until(&engine, 0, "the stand-in to see the subscriber", || {
            router.seen(|s| s.declares >= 1)
        });
        router.push("demo/ip", b"v");
        sim.steps_until(&engine, 0, "the push", || {
            received.load(Ordering::SeqCst) == 1
        });
    });
}

/// A session over the one type the engine composes of its own IP links, where the read steps each
/// link in its face's row and each link is held by its sink alone, meets the stand-in, loses its
/// link when the stand-in closes it, and meets the next stand-in on a new one. Every read of a link
/// through a reference that counts nothing is asserted, in a debug build, to fall inside its
/// owner's life (`CellRef`), so a face that let a link go before its pump, its wire's facts or a
/// send that held its place fails here. Turned red by a drop order that lets a link go early. Run
/// under each seed of `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn a_session_over_owned_closed_links_meets_the_stand_in_again_after_a_loss() {
    // A session that dials again once its link is lost: without a redial wait it ends there. Its
    // first round after the loss is dialled with no stand-in to answer, so the link comes up again
    // past that round's deadline and the redial wait, each short here.
    let config = |sim: &Sim| {
        sim.config().with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        })
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(config(&sim));
        meets_loses_and_meets_again(&sim, &engine, router, "owned");
    });
}

/// The walk of [`a_session_over_owned_closed_links_meets_the_stand_in_again_after_a_loss`] on
/// `engine`, up on `router`: a push heard, the link lost when `router` closes it, and the
/// link up again on a new stand-in. `what` names the run in each failure.
#[cfg(feature = "push")]
fn meets_loses_and_meets_again<L: CoopLinks + 'static>(
    sim: &Sim,
    engine: &Session<L, SetClock>,
    router: StandIn,
    what: &str,
) {
    assert_eq!(engine.faces_up(), 1, "{what}: the dial role's link is up");
    let received = counting_subscriber(engine);
    sim.steps_until(
        engine,
        0,
        &format!("{what}: the stand-in to see the subscriber"),
        || router.seen(|s| s.declares >= 1),
    );
    router.push("demo/owned", b"v");
    sim.steps_until(engine, 0, &format!("{what}: the push"), || {
        received.load(Ordering::SeqCst) == 1
    });
    assert!(
        !SessionDrive::is_closed(engine),
        "{what}: up through the push"
    );
    router.send(Command::Close);
    drop(router);
    sim.reads_until(engine, &format!("{what}: the link to be lost"), || {
        engine.faces_up() == 0
    });
    assert!(
        !SessionDrive::is_closed(engine),
        "{what}: the session outlives its link"
    );
    let _router = sim.stand_in(CatchAll::None);
    sim.steps_with_time(
        engine,
        10,
        &format!("{what}: the link to be dialled again"),
        || engine.faces_up() == 1,
    );
}

/// A stand-in listening on TCP takes the session that dials it over a stream of the world: the
/// session's link comes up, a subscriber it declares reaches the stand-in, and a push of the
/// stand-in's reaches the subscriber. The CONTROL is the stand-in before the dial: a turn of the
/// world finds nothing for it to do. Turned red by a listening stand-in that starts no session
/// over the stream its port takes (`StandInInner::accept`), or one that starts it before a
/// dial. Run under each seed of `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn a_stand_in_listening_on_tcp_takes_the_session_that_dials_it_over_a_stream() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        assert!(
            !turn_world(),
            "CONTROL: a stand-in nobody dialled moves nothing"
        );
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        assert_eq!(engine.faces_up(), 1, "the dial role's link is up");
        let received = counting_subscriber(&engine);
        sim.steps_until(&engine, 0, "the stand-in to see the subscriber", || {
            router.seen(|s| s.declares >= 1)
        });
        router.push("demo/tcp", b"v");
        sim.steps_until(&engine, 0, "the push", || {
            received.load(Ordering::SeqCst) == 1
        });
    });
}

/// The world's stand-in asks a query, and the session's queryable answers it: the reply, then the
/// Final, each reaching the stand-in once. Turned red by a query the world's stand-in does not
/// send, or answers it does not record as the host's stand-in records them.
#[cfg(feature = "queryable")]
#[test]
fn a_stand_in_asks_a_query_and_hears_its_reply_and_final() {
    let sim = Sim::new(0x5eed_c0df);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    engine
        .declare_entity_on_wire(
            "demo/q/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Remote,
                false,
                false,
                crate::tests::answering(&engine, move |query, out| {
                    out.send(wz_session_core::query_sink::AnswerParts::keyed(
                        query.keyexpr,
                        b"one",
                    ))
                    .expect("a reply on the query's own key");
                }),
            ),
        )
        .expect("the engine has queryables in this build");
    sim.steps_until(&engine, 0, "the stand-in to see the queryable", || {
        router.seen(|s| s.declares >= 1)
    });
    router.send(Command::Query(7, "demo/q/a"));
    sim.steps_until(&engine, 0, "the reply and the final", || {
        router.seen(|s| s.answers.len() >= 2)
    });
    assert_eq!(router.seen(|s| s.answers.clone()), vec!["reply", "final"]);
}

/// What a seed's schedule decides over 32 waits and 32 datagrams sent to one end of a network
/// that disorders: which waits turned the world, and the datagrams that arrived, in their order.
fn schedule_of(seed: u64) -> (Vec<bool>, Vec<u8>) {
    let sim = Sim::new(seed);
    let turns = (0..32).map(|_| WORLD.with(World::turns_now)).collect();
    sim.disorder();
    let peer = SocketAddr::new(SESSION_HOST, FIRST_EPHEMERAL_PORT);
    let opened = sim
        .net
        .bind::<OneTask>(Claim::At(STAND_IN_AT), Some(peer), false)
        .expect("the address is free");
    // SAFETY: the pump, and its reference's copy, are read while `_owner`, kept to the test's
    // end, lives.
    let (_owner, pump) = unsafe { opened.into_parts() };
    // SAFETY: as above.
    let reference = unsafe { pump.reference() };
    let end: &SimEnd = &reference;
    for index in 0..32u8 {
        sim.net.deliver(peer, STAND_IN_AT, &[index]);
    }
    let mut arrived = Vec::new();
    while end.recv_with(&mut |datagram: &[u8]| arrived.push(datagram[0])) {}
    (turns, arrived)
}

/// The seed decides the schedule, and the same seed the same schedule: which waits turn the world,
/// and on a network that disorders the order of the datagrams queued at one end and the ones lost.
/// Over the seeds of the run (the fixed ones, and those it names) the schedule is no constant: some wait passes without a turn, some datagram
/// overtakes one sent before it, and some is lost, while no wait in more than
/// [`MOST_DEFERRED_WAITS`] + 1 passes without one. Turned red by a schedule drawn from anything but
/// the seed, and by a network that disorders nothing.
#[test]
fn the_seed_decides_the_schedule_and_the_same_seed_the_same_one() {
    let mut deferred = false;
    let mut overtaken = false;
    let mut lost = false;
    for &seed in run_seeds() {
        let (turns, arrived) = schedule_of(seed);
        assert_eq!(
            (turns.clone(), arrived.clone()),
            schedule_of(seed),
            "seed {seed:#x} gave two schedules"
        );
        let most = usize::try_from(MOST_DEFERRED_WAITS).unwrap_or(usize::MAX);
        assert!(
            turns
                .split(|&turned| turned)
                .all(|passed| passed.len() <= most),
            "seed {seed:#x} let more than {most} waits in a row pass without a turn: {turns:?}"
        );
        deferred |= turns.contains(&false);
        overtaken |= arrived.windows(2).any(|pair| pair[0] > pair[1]);
        lost |= arrived.len() < 32;
    }
    assert!(deferred, "no seed let a wait pass without a turn");
    assert!(
        overtaken,
        "no seed had a datagram overtake one sent before it"
    );
    assert!(lost, "no seed lost a datagram");
}

/// What waits on a host for its readers is counted until they read it: a connection its listener
/// has not taken, and once a stream ends, its end at each side, which waits until a read there
/// finds it. The CONTROL is the host before the dial: nothing waits. Turned red by an end not yet
/// read, or a connection not yet taken, counted as nothing waiting, which would let the world
/// rest before a session learns its stream ended or a listener takes what came to it.
#[test]
fn an_unread_end_and_an_untaken_connection_wait_for_their_readers() {
    let sim = Sim::new(0x5eed_4e57);
    let tcp = SimTcpDial::on(SESSION_HOST);
    let at = SocketAddr::new(SESSION_HOST, 7447);
    let listener = tcp.listen(at).expect("the port is free");
    assert_eq!(
        sim.net.waiting_on(SESSION_HOST),
        0,
        "CONTROL: nothing waits"
    );
    let mut dialled = tcp.dial(at).expect("something listens there");
    assert_eq!(
        sim.net.waiting_on(SESSION_HOST),
        1,
        "the connection waits to be taken"
    );
    assert!(sim.net.state().waiting_at(at), "at the listener's address");
    let mut accepted = listener
        .accepted()
        .expect("a listener of the world takes what waits")
        .expect("the dial waits at the listener");
    assert_eq!(sim.net.waiting_on(SESSION_HOST), 0, "taken, nothing waits");
    dialled.shutdown();
    assert_eq!(
        sim.net.waiting_on(SESSION_HOST),
        2,
        "the end waits at each side"
    );
    let mut buf = [0u8; 4];
    assert_eq!(accepted.try_read(&mut buf), Ok(Some(0)), "the end, read");
    assert!(!sim.net.state().waiting_at(at), "read, it waits no more");
    assert_eq!(sim.net.waiting_on(SESSION_HOST), 1);
    assert_eq!(dialled.try_read(&mut buf), Ok(Some(0)));
    assert_eq!(sim.net.waiting_on(SESSION_HOST), 0);
}

/// The world rests with a session only by facts: a push waiting at the session's end is no rest,
/// nor is a session whose link owes its stream the rest of a put the stream took no byte of; the
/// rest comes once the session read the push, and once the stream had room again and the session
/// wrote the put out, which the stand-in then hears. The CONTROL is the session at rest after its
/// open. Turned red by a rest that counts an unread datagram, or a write still owed, as rest.
#[test]
#[cfg(feature = "push")]
fn neither_input_waiting_nor_a_write_owed_is_rest() {
    use wz_session_core::publish_options::PublishOptions;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        let received = counting_subscriber(&engine);
        sim.steps_until(&engine, 0, "the stand-in to see the subscriber", || {
            router.seen(|s| s.declares >= 1)
        });
        sim.rest(&engine);
        assert!(sim.rests(&engine), "CONTROL: the session at rest");

        router.push("demo/rest", b"v");
        sim.turn();
        assert!(
            sim.waiting_for_the_session() > 0 && !sim.rests(&engine),
            "a push at the session's end is no rest"
        );
        sim.rest(&engine);
        assert_eq!(received.load(Ordering::SeqCst), 1, "the rest read the push");
        // A link that keeps no rest owes none, whatever its stream takes.
        if !cfg!(wz_runtime_link_owes) {
            return;
        }

        sim.withhold_room(STAND_IN_AT);
        // Express, so the put goes to the link at once rather than waiting in a batch.
        engine
            .publish_on_wire_all(
                "demo/owed",
                &WireKey::literal(),
                b"w",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_express(true),
            )
            .expect("a put the link takes to owe");
        SessionDrive::step_once(&*engine, 0).expect("a session without its read task steps");
        assert!(engine.owes_write(), "the stream took no byte of the put");
        assert!(!sim.rests(&engine), "a write owed is no rest");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert!(!engine.owes_write(), "the rest wrote the put out");
        assert!(
            router.seen(|s| s.samples.iter().any(|(key, _)| key == "demo/owed")),
            "and the stand-in heard it"
        );
    });
}

/// A stand-in and a session of one zid are refused where the second of them is made, a stand-in
/// made after the session as a session opened after the stand-in, before its open dials: the
/// node refuses an Init of its own zid (`DriverLoopOutcome::InitOfOwnZid`), so the two would
/// never hold a face and the test would read only what never arrives. The CONTROL is a stand-in,
/// and a session, of another zid, made. Turned red by a stand-in held without its zid read against
/// the sessions' (`Sim::hold_stand_in`), or by an open read against the stand-ins' only once it
/// has dialled (`opening`).
#[test]
fn a_stand_in_and_a_session_of_one_zid_are_refused_where_the_second_is_made() {
    fn refused(made: impl FnOnce()) -> Option<String> {
        std::panic::catch_unwind(AssertUnwindSafe(made))
            .err()
            .map(|cause| cause.downcast_ref::<String>().cloned().unwrap_or_default())
    }
    const OWN: &str = "stand-in zid equals the session's: the session refuses Init of its own zid";
    {
        let sim = Sim::new(0x5eed_21d1);
        let _engine = sim.assembled(sim.config().asking(|asks| crate::OpenAsks {
            zid: super::config_zid(0xd7),
            ..asks
        }));
        let apart = SocketAddr::new(STAND_IN_AT.ip(), STAND_IN_AT.port() + 1);
        assert_eq!(
            refused(|| drop(sim.stand_in_as(apart, 0xd8, CatchAll::None))),
            None,
            "CONTROL: a stand-in of another zid is made"
        );
        let own = refused(|| drop(sim.stand_in_as(STAND_IN_AT, 0xd7, CatchAll::None)));
        assert!(
            own.as_deref().is_some_and(|cause| cause.contains(OWN)),
            "a stand-in of the session's zid: {own:?}"
        );
    }
    let sim = Sim::new(0x5eed_21d2);
    let _router = sim.stand_in(CatchAll::None);
    let moves = sim.net.moves();
    let own = refused(|| {
        drop(sim.open(sim.config().asking(|asks| crate::OpenAsks {
            zid: super::config_zid(ROUTER_ZID),
            ..asks
        })))
    });
    assert!(
        own.as_deref().is_some_and(|cause| cause.contains(OWN)),
        "a session of the stand-in's zid: {own:?}"
    );
    assert_eq!(
        sim.net.moves(),
        moves,
        "the open was refused before it dialled"
    );
    let _engine = sim.open(sim.config().asking(|asks| crate::OpenAsks {
        zid: super::config_zid(0xd9),
        ..asks
    }));
}
