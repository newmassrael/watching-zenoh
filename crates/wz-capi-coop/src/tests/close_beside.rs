// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The close of a session of a program of one thread that has another open, which may be the peer of
//! one of its links: it waits for no peer, and each read of the other session reads the closed one's
//! peers on until they ended (`wz_runtime_coop::reading_out`). What a close did is counted in the
//! waits its links made, never on a clock, over the simulated world, whose streams end as a host's
//! TCP does here (`Sim::close_as_tcp`).

use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, IpEngine, Sim, SESSION_HOST, STAND_IN_AT};
use super::{client_config, config_zid, CatchAll, ROUTER_ZID};
use crate::arena::{AllocatorMemory, AnyMemory, ArenaMemory};
use crate::{CoopConfig, EngineHold, EngineWeak};

const KEY: &str = "demo/close/beside";

/// The host the dialling session is on.
const DIALLER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9));

/// The most steps of a session until it read what its peer's close left it.
const STEPS: usize = 32;

/// A put of one byte to the session's peers: what has its close wait for them, as a peer sent nothing of
/// the program's is not waited for.
fn put(engine: &IpEngine) {
    let opts = PublishOptions::put().with_locality(Locality::Remote);
    engine
        .publish_on_wire_all(KEY, &WireKey::literal(), &[7], &opts)
        .expect("the session sends the put");
}

/// A session of the world that listens, on the session's host.
fn listener(sim: &Sim) -> EngineHold<IpEngine> {
    sim.open_ip(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{SESSION_HOST}:0")]),
    )
}

/// The dialling session of `listener`, its block taken of `memory`, both up and at rest, and
/// neither turned by the world from here on.
fn dialled(sim: &Sim, listener: &EngineHold<IpEngine>, memory: AnyMemory) -> EngineHold<IpEngine> {
    dialled_with(sim, listener, memory, client_config())
}

/// [`dialled`], the dialling session of `config`.
fn dialled_with(
    sim: &Sim,
    listener: &EngineHold<IpEngine>,
    memory: AnyMemory,
    config: super::Stated,
) -> EngineHold<IpEngine> {
    let turned = sim.beside(listener);
    let endpoint = super::listened(listener).pop().expect("one port is bound");
    let dialler = open_with(sim, memory, endpoint, config).expect("the dialler opens");
    sim.turns_until("the listener to take the dialler", || {
        listener.faces_up() == 1 && dialler.faces_up() == 1
    });
    sim.turns_to_rest();
    drop(turned);
    dialler
}

/// The open of a session on the dialler's host that dials `endpoint`, its block taken of `memory`.
fn open_of(
    sim: &Sim,
    memory: AnyMemory,
    endpoint: String,
) -> Result<EngineHold<IpEngine>, crate::OpenError> {
    open_with(sim, memory, endpoint, client_config())
}

/// [`open_of`] of `config`.
fn open_with(
    sim: &Sim,
    memory: AnyMemory,
    endpoint: String,
    config: super::Stated,
) -> Result<EngineHold<IpEngine>, crate::OpenError> {
    let config = config.dial(vec![endpoint]);
    let policy = crate::engine::resolve_policy(&config);
    crate::Session::open_made_in(
        sim.ip_links(DIALLER_HOST),
        sim.clock(),
        sim.entropy_on(DIALLER_HOST),
        config,
        policy,
        crate::OpenKeyIds::none(),
        crate::arena::OpenStorage {
            memory,
            plan: crate::arena::PlanFrom::config(),
        },
    )
    .inspect(|engine| super::sim::opened_on(engine, DIALLER_HOST))
}

/// How many samples `session` was handed of [`KEY`].
fn heard_by(session: &IpEngine) -> Arc<AtomicUsize> {
    let heard = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&heard);
    session
        .declare_entity_on_wire(
            KEY,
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
    heard
}

/// Step `session` until `done`, no more than [`STEPS`] times, none of which waits.
fn stepped_until(session: &IpEngine, mut done: impl FnMut() -> bool) -> bool {
    (0..STEPS).any(|_| {
        let _ = SessionDrive::step_once(session, 0);
        done()
    })
}

/// Of two sessions of one thread, the first to close waits for nothing though its peer, the other,
/// had sent it bytes it never read and cannot end its stream until the program steps it: no wait of a
/// link and no step of the other's. Dropped then, it is gone for whoever holds it weakly, and its
/// stream stands until the other's steps read the peer to its end: the other hears the put sent
/// before the close, loses the face to the Close, and no end of the stream is left.
/// Turned red by a close that reads its peer out itself while another session is open
/// (`Session::let_go_links`), which waits here; by an engine that goes with its last holder though
/// a peer is still read (`RetiresFirst::stands_on`), whose stream is reset and the put lost; and by a read
/// that gives the closed sessions no turn (`Session::read_ends`), whose stream stands on.
#[test]
fn the_first_to_close_waits_for_no_peer_and_the_others_steps_read_it_out() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.close_as_tcp();
        let listener = listener(&sim);
        let heard = heard_by(&listener);
        let dialler = dialled(&sim, &listener, AnyMemory::of(&AllocatorMemory));
        assert_eq!(sim.stream_ends(), 2, "CONTROL seed {seed:#x}: one stream");
        put(&dialler);
        put(&listener);
        let waited = sim.waits_on_one_stream();
        SessionDrive::close(&*dialler);
        assert_eq!(
            sim.waits_on_one_stream(),
            waited,
            "seed {seed:#x}: the close waited for its peer's input"
        );
        assert_eq!(
            (heard.load(Ordering::SeqCst), listener.faces_up()),
            (0, 1),
            "CONTROL seed {seed:#x}: the peer ran inside the close"
        );
        let weak: EngineWeak<IpEngine> = EngineHold::weak(&dialler);
        drop(dialler);
        assert!(
            weak.hold().is_none(),
            "seed {seed:#x}: the session is gone with its last holder"
        );
        assert_eq!(
            sim.stream_ends(),
            2,
            "seed {seed:#x}: the closed session holds its stream until its peer ended"
        );
        assert!(
            stepped_until(&listener, || sim.stream_ends() == 0),
            "seed {seed:#x}: the other session's steps let the closed one's stream go"
        );
        assert_eq!(
            (heard.load(Ordering::SeqCst), listener.faces_up()),
            (1, 0),
            "seed {seed:#x}: the put sent before the close, and the Close"
        );
        SessionDrive::close(&*listener);
    });
}

/// A close made while another session is open tells what it left once that session's steps read its
/// peer out, and before that only that a link of it is still to be let go of. CONTROL: the stream stands
/// as the close returns. Turned red by a report that takes the standing link for gone
/// (`Session::close_report`), or by a count of the subscriber, whose row goes before the link, as a
/// message its peer was owed (`Session::count_untold_links`).
#[cfg(feature = "link-facts")]
#[test]
fn a_close_beside_an_open_session_reports_once_that_one_read_its_peer_out() {
    use crate::CloseReport;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.close_as_tcp();
        let listener = listener(&sim);
        let dialler = dialled(&sim, &listener, AnyMemory::of(&AllocatorMemory));
        let _heard = heard_by(&dialler);
        put(&dialler);
        put(&listener);
        assert_eq!(dialler.close_report(), CloseReport::Stands, "{seed:#x}");
        SessionDrive::close(&*dialler);
        assert_eq!(sim.stream_ends(), 2, "CONTROL seed {seed:#x}");
        assert_eq!(dialler.close_report(), CloseReport::Pending, "{seed:#x}");
        assert!(
            stepped_until(&listener, || sim.stream_ends() == 0),
            "seed {seed:#x}: the other session's steps let the closed one's stream go"
        );
        assert_eq!(
            dialler.close_report(),
            CloseReport::Over(Default::default()),
            "seed {seed:#x}: the peer read all of it"
        );
        SessionDrive::close(&*listener);
    });
}

/// A session of the thread that is the peer of the one that closes, and read nothing for a while,
/// hears every put its full link took, in order, once the program steps it again, and the Close
/// behind them; the close waits for no room only the program's steps of the peer can make. So where
/// the peer closes next instead, though it hears no more: its close waits for no peer that cannot
/// end. The CONTROLs are the put the link had no room for, and that the peer heard none before.
/// Turned red, where a link keeps what its stream did not take, by a close that drains a link to a
/// session of its own thread before it returns, which waits out the linger and lets go of the rest
/// (`Session::drain_links`).
// Where the world bounds its streams (`Sim::bound_streams`).
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_close_leaves_what_a_full_link_took_to_the_steps_of_a_peer_on_its_thread() {
    const MOST: usize = 4_096;
    for steps in [true, false] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            sim.close_as_tcp();
            let listener = listener(&sim);
            let heard = heard_by(&listener);
            // A put given up on leaves the link up.
            let queued = client_config().with(|config| CoopConfig {
                tx_queue: wz_session_core::session_init_params::TxQueueConf {
                    wait_before_close_us: 50_000,
                    expiry_keeps_session: true,
                    ..config.tx_queue
                },
                ..config
            });
            let memory = AnyMemory::of(&AllocatorMemory);
            let dialler = dialled_with(&sim, &listener, memory, queued);
            sim.bound_streams(2_000);
            sim.spend_idle_waits();
            let blocking = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(wz_session_core::qos::CongestionControl::Block);
            let took = (0..MOST)
                .take_while(|_| {
                    dialler
                        .publish_on_wire_all(KEY, &WireKey::literal(), &[7; 700], &blocking)
                        .is_ok()
                })
                .count();
            assert!(
                (1..MOST).contains(&took),
                "CONTROL seed {seed:#x}: {took} taken by a link that is full"
            );
            assert_eq!(
                heard.load(Ordering::SeqCst),
                0,
                "CONTROL seed {seed:#x}: the peer reads nothing"
            );
            assert_eq!(
                dialler.owes_write(),
                cfg!(wz_runtime_link_owes),
                "CONTROL seed {seed:#x}: whether the link keeps what its stream did not take"
            );
            let clock = sim.clock();
            let from_us = wz_runtime_coop::ClockSource::now_us(&clock);
            SessionDrive::close(&*dialler);
            let waited_us = wz_runtime_coop::ClockSource::now_us(&clock) - from_us;
            assert!(
                waited_us < 100_000,
                "seed {seed:#x}: the close waited {waited_us} us for a peer it keeps from reading"
            );
            drop(dialler);
            if steps {
                assert!(
                    (0..MOST).any(|_| {
                        let _ = SessionDrive::step_once(&*listener, 0);
                        sim.stream_ends() == 0
                    }),
                    "seed {seed:#x}: the other session's steps let the closed one's stream go"
                );
                assert_eq!(
                    (heard.load(Ordering::SeqCst), listener.faces_up()),
                    (took, 0),
                    "seed {seed:#x}: every put taken, and the Close"
                );
            }
            let from_us = wz_runtime_coop::ClockSource::now_us(&clock);
            SessionDrive::close(&*listener);
            let waited_us = wz_runtime_coop::ClockSource::now_us(&clock) - from_us;
            assert!(
                waited_us < 100_000,
                "seed {seed:#x}, stepped {steps}: the last close waited {waited_us} us"
            );
            assert_eq!(sim.stream_ends(), 0, "seed {seed:#x}: every stream let go");
        });
    }
}

/// The last session to close lets the ones closed before it go: the program steps none after the
/// first close, and once the second returned no end of a stream is left and the first's memory is
/// given back. Turned red by a last close that leaves what stands to a read no session makes any
/// more (`Session::let_go_links`).
#[test]
fn the_last_to_close_lets_go_of_the_sessions_closed_before_it() {
    each_seed(|seed| {
        let memory: &'static OneBlock = Box::leak(Box::default());
        let sim = Sim::new(seed);
        sim.close_as_tcp();
        let listener = listener(&sim);
        let dialler = dialled(&sim, &listener, AnyMemory::of(memory));
        put(&dialler);
        SessionDrive::close(&*dialler);
        drop(dialler);
        assert!(
            memory.out.load(Ordering::SeqCst),
            "CONTROL seed {seed:#x}: the closed session stands"
        );
        SessionDrive::close(&*listener);
        assert_eq!(sim.stream_ends(), 0, "seed {seed:#x}: every stream let go");
        assert!(
            !memory.out.load(Ordering::SeqCst),
            "seed {seed:#x}: the first session's block given back"
        );
    });
}

/// The one session of a program waits for its peer, another process's, as long as its close gives
/// it: the peer hangs, and the close waits for its input and ends all the same, its stream let go.
/// Turned red by a close that leaves its links to a session the program has not.
#[test]
fn the_only_session_waits_for_its_peer_as_it_closes() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.close_as_tcp();
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let engine = sim.open_ip(client_config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        sim.rest(&engine);
        router.freeze();
        put(&engine);
        let ends = sim.stream_ends();
        let waited = sim.waits_on_one_stream();
        SessionDrive::close(&*engine);
        assert!(
            sim.waits_on_one_stream() > waited,
            "seed {seed:#x}: the close waited for its peer's input"
        );
        assert_eq!(
            sim.stream_ends(),
            ends - 1,
            "seed {seed:#x}: its stream let go"
        );
    });
}

/// An open whose memory a closed session still holds waits for that session's peers and is given
/// the block: the peer, which the program does not step meanwhile, ends nothing, and the wait is as
/// long as the closed session's close gave it. The CONTROL is the open while the session that holds
/// the block is open, refused at once. Turned red by an open refused for memory a closed session is
/// about to give back (`crate::image`'s `reserve_block`).
#[test]
fn an_open_waits_for_the_block_of_a_session_whose_peer_is_still_read() {
    each_seed(|seed| {
        let memory: &'static OneBlock = Box::leak(Box::default());
        let sim = Sim::new(seed);
        sim.close_as_tcp();
        let listener = listener(&sim);
        let first = dialled(&sim, &listener, AnyMemory::of(memory));
        let endpoint = super::listened(&listener).pop().expect("one port is bound");
        assert!(
            open_of(&sim, AnyMemory::of(memory), endpoint).is_err(),
            "CONTROL seed {seed:#x}: the block is an open session's"
        );
        put(&first);
        SessionDrive::close(&*first);
        drop(first);
        let waited = sim.waits_on_one_stream();
        let second = dialled(&sim, &listener, AnyMemory::of(memory));
        assert!(
            sim.waits_on_one_stream() > waited,
            "seed {seed:#x}: the open waited for the closed session's peer"
        );
        SessionDrive::close(&*second);
        SessionDrive::close(&*listener);
    });
}

/// A session in memory the program uses again as it drops the session is not left to another's
/// reads past that drop, which waits for its peers and gives the block back; its close waited for
/// none. Turned red by a last holder that leaves such a session standing (`RetiresFirst::stands_on`
/// of the session), whose block is the program's while its links still use it.
#[test]
fn a_session_in_memory_the_program_uses_again_ends_as_it_is_dropped() {
    each_seed(|seed| {
        let memory: &'static OneBlock = Box::leak(Box::new(OneBlock {
            the_programs: true,
            ..OneBlock::default()
        }));
        let sim = Sim::new(seed);
        sim.close_as_tcp();
        let listener = listener(&sim);
        let dialler = dialled(&sim, &listener, AnyMemory::of(memory));
        put(&dialler);
        let waited = sim.waits_on_one_stream();
        SessionDrive::close(&*dialler);
        assert_eq!(
            sim.waits_on_one_stream(),
            waited,
            "seed {seed:#x}: the close waited for its peer's input"
        );
        drop(dialler);
        assert!(
            !memory.out.load(Ordering::SeqCst),
            "seed {seed:#x}: the block is the program's as the drop ends"
        );
        assert_eq!(sim.stream_ends(), 1, "seed {seed:#x}: its stream let go");
        SessionDrive::close(&*listener);
    });
}

/// A memory of one block, the program's again as its session drops where `the_programs`.
#[derive(Default)]
struct OneBlock {
    out: std::sync::atomic::AtomicBool,
    the_programs: bool,
}

impl ArenaMemory for OneBlock {
    fn reserve(&self, layout: core::alloc::Layout) -> Option<core::ptr::NonNull<u8>> {
        if self.out.swap(true, Ordering::SeqCst) {
            return None;
        }
        AllocatorMemory.reserve(layout)
    }

    fn goes_back_at_the_drop(&self) -> bool {
        self.the_programs
    }

    unsafe fn release(&self, base: core::ptr::NonNull<u8>, layout: core::alloc::Layout) {
        self.out.store(false, Ordering::SeqCst);
        // SAFETY: the caller's contract: the allocator gave `base` for `layout`, given back once.
        unsafe { AllocatorMemory.release(base, layout) }
    }
}
