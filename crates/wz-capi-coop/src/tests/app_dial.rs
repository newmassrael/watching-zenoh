// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A client over the program's transport in the builds with the dial role's one face alone, whose
//! doors take that face's send place before the session (`Session::hold_dial`, `Session::on_dial`):
//! the program carries the client's one datagram link on a socket of its own to the router stand-in.
//! The socket, the stand-in and the clock are the simulated world's.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use wz_capi_port::{
    FanoutError, ListenerAsk, Refusal, SessionApi, SessionDrive, SubscriberSink, WireKey,
};
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramOpen, ProgramSend,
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

/// The program: the socket that carries the client's link, the link once it is asked for, and what
/// it calls once from inside the next write.
struct Wire {
    socket: Mutex<SimUdpSocket>,
    link: Mutex<Option<LinkHandle>>,
    inside: Mutex<Option<Inside>>,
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
        let inside = self.0.inside.lock().unwrap().take();
        if let Some(run) = inside {
            run();
        }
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
