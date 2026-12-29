// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A client over the program's transport in the builds with the dial role's one face alone, whose
//! doors take that face's send place before the session (`Session::hold_dial`, `Session::on_dial`):
//! the program carries the client's one datagram link on a socket of its own to the router stand-in.
//! The socket, the stand-in and the clock are the simulated world's.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_port::{
    FanoutError, ListenerAsk, Refusal, SessionApi, SessionDrive, SubscriberSink, WireKey,
};
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;

use super::sim::{SeededEntropy, SetClock, Sim, SimUdpSocket, SESSION_HOST, STAND_IN_AT};
use super::{app_links, AppLinks, CatchAll};
use crate::open_source::OpenSource;
use crate::{EngineHold, Session};

type Engine = Session<AppLinks<SeededEntropy>, SetClock>;

/// The key the client puts on.
const KEY: &str = "demo/dial";

/// The seed of the world, which no test here reads.
const SEED: u64 = 0x5eed_d1a1;

/// The most turns of the world a test takes for what it waits for: past them the run stalled.
const TURNS: usize = 4_096;

/// What the program calls from inside a write.
type Inside = Box<dyn FnOnce() + Send>;

/// The program: the socket that carries the client's link, the link once it is asked for, what
/// it calls once from inside the next write, whether its stack is full, and how many datagrams it
/// was offered and took.
struct Wire {
    socket: Mutex<SimUdpSocket>,
    link: Mutex<Option<LinkHandle>>,
    inside: Mutex<Option<Inside>>,
    full: AtomicBool,
    offered: AtomicUsize,
    took: AtomicUsize,
}

struct End(Arc<Wire>);

impl AppPort for End {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, _locator: &str) -> ProgramOpen {
        if kind != AppLinkKind::Datagram {
            return ProgramOpen::Refused;
        }
        *self.0.link.lock().unwrap() = Some(link);
        ProgramOpen::Up
    }

    fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        self.0.offered.fetch_add(1, Ordering::Relaxed);
        let full = self.0.full.load(Ordering::Relaxed);
        let inside = self.0.inside.lock().unwrap().take();
        if let Some(run) = inside {
            run();
        }
        if full {
            return ProgramSend::WouldBlock;
        }
        self.0.took.fetch_add(1, Ordering::Relaxed);
        match self.0.socket.lock().unwrap().send_to(STAND_IN_AT, bytes) {
            Ok(()) => ProgramSend::Wrote(bytes.len()),
            Err(_) => ProgramSend::Closed,
        }
    }

    fn close(&self, _link: LinkHandle) {
        *self.0.link.lock().unwrap() = None;
    }
}

/// The client, its program and the transport between them.
struct Client<'w> {
    sim: &'w Sim,
    engine: EngineHold<Engine>,
    transport: TransportHold,
    wire: Arc<Wire>,
}

impl<'w> Client<'w> {
    /// A client of `sim`'s stand-in, its link up.
    fn of(sim: &'w Sim) -> Self {
        let socket = SimUdpSocket::bind(SocketAddr::new(SESSION_HOST, 0)).expect("a port");
        let wire = Arc::new(Wire {
            socket: Mutex::new(socket),
            link: Mutex::default(),
            inside: Mutex::default(),
            full: AtomicBool::new(false),
            offered: AtomicUsize::new(0),
            took: AtomicUsize::new(0),
        });
        let transport = AppTransport::over_port(
            AppLinkTable::new(),
            End(Arc::clone(&wire)),
            Some(crate::calling_thread),
        );
        let config = sim.config();
        let policy = crate::engine::resolve_policy(&config);
        let links =
            app_links(SessionTransport::new(transport.clone(), &config.limits)).waited_by_owner();
        let storage = crate::arena::OpenStorage {
            memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
            plan: crate::arena::PlanFrom::config(),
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
        let client = Self {
            sim,
            engine,
            transport,
            wire,
        };
        client.until("the client's link to come up", || {
            client.engine.faces_up() == 1
        });
        client
    }

    /// Turn the world, hand the session what the router sent and step it, until `done`.
    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let mut datagram = [0; 65_536];
        for _ in 0..TURNS {
            if done() {
                return;
            }
            self.sim.turn();
            while let Some(read) = self.receive(&mut datagram) {
                let link = *self.wire.link.lock().unwrap();
                let Some(link) = link else { break };
                let _ = self.transport.received(link, &datagram[..read], None);
            }
            self.engine
                .step_reported(0)
                .expect("a session the program drives steps");
        }
        panic!("STALL: {what} never came about in {TURNS} turns");
    }

    /// The next datagram the router sent, read into `into`.
    fn receive(&self, into: &mut [u8]) -> Option<usize> {
        let read = self.wire.socket.lock().unwrap().try_recv(into);
        read.expect("a socket of the world").map(|read| read.len)
    }

    /// What `calls` answers from inside the next write of the session's, which `write` makes.
    fn inside<T: Send + 'static>(
        &self,
        calls: impl FnOnce(&Engine) -> T + Send + 'static,
        write: impl FnOnce(&Engine),
    ) -> T {
        let said: Arc<Mutex<Option<T>>> = Arc::default();
        let into = Arc::clone(&said);
        let session = EngineHold::downgrade(&self.engine);
        *self.wire.inside.lock().unwrap() = Some(Box::new(move || {
            let engine = session.upgrade().expect("the session that sends");
            *into.lock().unwrap() = Some(calls(&engine));
        }));
        write(&self.engine);
        let said = said.lock().unwrap().take();
        said.expect("the write the calls are made inside")
    }
}

impl Drop for Client<'_> {
    fn drop(&mut self) {
        SessionDrive::close(&*self.engine);
    }
}

/// A client whose program's stack has no room for a datagram keeps it, says so of its link, and
/// is due its next step when it would be with nothing kept: the program's word that it takes bytes
/// again is what the step that sends the datagram follows, with the clock where it stood, and no
/// step before it offers the datagram again. Turned red by a link due again a tick after each
/// refusal (`StreamFlow::paced_due_us`), and by one that owes nothing meanwhile
/// (`StreamFlow::owes_write`), whose reader waits for its input alone.
#[test]
fn a_client_whose_transport_is_full_is_due_no_step_until_it_has_room() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::Held);
    let client = Client::of(&sim);
    let step = || {
        let report = client.engine.step_reported(0);
        report
            .expect("a session the program drives steps")
            .next_due_ms
    };
    let counted = || {
        let read = |count: &AtomicUsize| count.load(Ordering::Relaxed);
        (read(&client.wire.offered), read(&client.wire.took))
    };
    let quiet_ms = step();
    assert!(quiet_ms > 1, "CONTROL: nothing due within the tick");
    let (offered, took) = counted();
    client.wire.full.store(true, Ordering::Relaxed);
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    client
        .engine
        .publish_on_wire_all(KEY, &WireKey::literal(), b"kept", &remote)
        .expect("a put its link keeps");
    assert!(client.engine.owes_write(), "the datagram is owed");
    for _ in 0..2 {
        assert_eq!(step(), quiet_ms, "nothing more is due for it");
    }
    assert_eq!(counted(), (offered + 1, took), "offered once, not taken");
    client.wire.full.store(false, Ordering::Relaxed);
    let link = client.wire.link.lock().unwrap().expect("the client's link");
    client
        .transport
        .event(link, ProgramEvent::Writable)
        .unwrap();
    step();
    assert_eq!(counted(), (offered + 2, took + 1), "sent, once");
    assert!(!client.engine.owes_write(), "nothing is owed");
}

/// The program's word that it takes bytes again is heard wherever it comes from the send it
/// refused on: from inside that send, whose datagram is offered again at once, and past its answer,
/// before the session stepped, whose next step offers it, the clock where it stood in both. Turned
/// red by a refusal that forgets the word that came while it was out
/// (`AppLinkTable::send_answered`), and by a link that waits for a word that came already
/// (`StreamFlow::owes_write`).
#[test]
fn a_word_of_room_before_the_session_steps_is_not_lost() {
    for in_the_send in [true, false] {
        let sim = Sim::new(SEED);
        let _router = sim.stand_in(CatchAll::Held);
        let client = Client::of(&sim);
        client.wire.full.store(true, Ordering::Relaxed);
        let has_room = {
            let (wire, transport) = (Arc::clone(&client.wire), client.transport.clone());
            move || {
                wire.full.store(false, Ordering::Relaxed);
                let link = wire.link.lock().unwrap().expect("the client's link");
                transport.event(link, ProgramEvent::Writable).unwrap();
            }
        };
        let took = client.wire.took.load(Ordering::Relaxed);
        let put = |engine: &Engine| {
            let remote = PublishOptions::put().with_locality(Locality::Remote);
            engine
                .publish_on_wire_all(KEY, &WireKey::literal(), b"kept", &remote)
                .expect("a put its link takes or keeps");
        };
        if in_the_send {
            client.inside(move |_| has_room(), put);
        } else {
            put(&client.engine);
            assert!(client.engine.owes_write(), "CONTROL: refused and kept");
            has_room();
            client
                .engine
                .step_reported(0)
                .expect("a session the program drives steps");
        }
        let sent = client.wire.took.load(Ordering::Relaxed) - took;
        assert_eq!(sent, 1, "in the send: {in_the_send}");
        assert!(!client.engine.owes_write(), "in the send: {in_the_send}");
    }
}

/// A client whose one link has no room for a put that may be dropped tells it dropped at once, the
/// clock where it stood, and the link counts each; a blocking one is refused and counted by none.
/// Turned red by a refusal its link does not count, or by one answered as sent.
#[cfg(feature = "link-facts")]
#[test]
fn a_droppable_put_the_clients_link_has_no_room_for_is_told_and_counted() {
    use wz_runtime_coop::ClockSource;
    use wz_session_core::qos::CongestionControl;

    for (congestion, told, counts) in [
        (CongestionControl::Drop, FanoutError::HeldConduit, true),
        (CongestionControl::Block, FanoutError::NoRoom, false),
    ] {
        let sim = Sim::new(SEED);
        let _router = sim.stand_in(CatchAll::Held);
        let client = Client::of(&sim);
        client.wire.full.store(true, Ordering::Relaxed);
        let options = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion);
        let from_us = sim.clock().now_us();
        let refused = (0..TURNS)
            .filter_map(|_| {
                let sent = client.engine.publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    &[7; 512],
                    &options,
                );
                sent.err()
            })
            .take(3)
            .collect::<Vec<_>>();
        assert_eq!(refused, [told; 3], "{congestion:?}");
        assert_eq!(sim.clock().now_us(), from_us, "{congestion:?}: no wait");
        let lost = client.engine.session_link_counts().messages_lost_this_life;
        assert_eq!(lost, if counts { 3 } else { 0 }, "{congestion:?}");
    }
}

/// What a put, a put that may be dropped and a declaration answer.
type Said = (
    Result<usize, FanoutError>,
    Result<usize, FanoutError>,
    Option<Refusal>,
);

fn says(engine: &Engine) -> Said {
    let kept = PublishOptions::put().with_locality(Locality::Remote);
    let dropped = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(wz_session_core::qos::CongestionControl::Drop);
    let put = |opts: &PublishOptions| {
        engine
            .publish_on_wire_all(KEY, &WireKey::literal(), b"dial", opts)
            .map(|_| 0)
    };
    let silent = SubscriberSink::shared(|_: &SampleRef<'_>| {});
    (
        put(&kept),
        put(&dropped),
        SessionApi::declare_entity_on_wire(
            engine,
            KEY,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(Locality::Any, silent),
        )
        .err(),
    )
}

/// A client's put, a put that may be dropped and a declaration made from inside its own transport's
/// send, which holds the one face's send place, are refused there and wait for nothing: the put says
/// it had no room, never that it was sent. CONTROL: the same calls made after it are taken. Turned
/// red, or hung, by a door that waits for that place before it asks `Session::shut`
/// (`Session::place_for_door`, `Session::leg_place_of`), and by a refused put that answers as one
/// sent (`Session::taken_by_no_session`).
#[test]
fn a_client_s_doors_called_inside_its_transports_own_send_wait_for_nothing() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::Held);
    let client = Client::of(&sim);
    let write = |engine: &Engine| {
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        engine
            .publish_on_wire_all(KEY, &WireKey::literal(), b"outer", &remote)
            .expect("the put whose write makes the calls");
    };
    let refused = Err(FanoutError::NoRoom);
    let said = client.inside(says, write);
    assert_eq!((&said.0, &said.2), (&refused, &Some(Refusal::Closed)));
    assert!(said.1.is_err(), "a put dropped inside a call is told");
    assert_eq!(client.engine.shut(), None);
    assert_eq!(says(&client.engine), (Ok(0), Ok(0), None), "CONTROL: after");
}
