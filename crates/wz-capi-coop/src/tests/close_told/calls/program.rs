// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session over the links of its program's own transport, a stream and datagrams of the world the
//! program carries, and what a call beside its close is answered under every schedule: such a link
//! holds what another thread than the drive thread sends.

use std::net::SocketAddr;
use std::sync::Arc;

use wz_capi_port::SessionDrive;
use wz_host_sync::Mutex;
use wz_runtime_coop::read_right::ReadRight;
use wz_runtime_coop::stream_link::{StreamDial, StreamSocket};
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
use wz_session_core::limit_binding::Quota;

use super::super::super::sim::{
    SeededEntropy, Sim, SimStream, SimTcpDial, SimUdpSocket, SESSION_HOST, STAND_IN_AT,
};
use super::super::super::{app_links, AppLinks, CatchAll, ROUTER_ZID};
use super::{of_one_link, scene, told_over, up, Act, Call, Over, Scene, States, STEPS};

/// What the program carries a session's one link over: the world's stream or its datagrams.
enum Wire {
    Stream(SimStream),
    Datagrams(SimUdpSocket),
}

/// The program of a session whose one link is to the stand-in, over a [`Wire`].
#[derive(Default)]
struct Port(
    Mutex<Option<(LinkHandle, Wire)>>,
    /// What the test has a datagram's send do before the world takes it.
    #[cfg(feature = "lease-beside-read")]
    Mutex<Option<Arc<held::Held>>>,
);

/// [`Port`] as the session's transport calls it.
struct Calls(Arc<Port>);

impl AppPort for Calls {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, _locator: &str) -> ProgramOpen {
        let wire = match kind {
            AppLinkKind::StreamDial => Wire::Stream(
                SimTcpDial::on(SESSION_HOST)
                    .dial(STAND_IN_AT)
                    .expect("the stand-in listens"),
            ),
            AppLinkKind::Datagram => Wire::Datagrams(
                SimUdpSocket::bind(SocketAddr::new(SESSION_HOST, 0)).expect("a free port"),
            ),
            other => panic!("the session dials one link: {other:?}"),
        };
        *self.0 .0.lock() = Some((link, wire));
        ProgramOpen::Up
    }

    fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        #[cfg(feature = "lease-beside-read")]
        if self.0.is_full() {
            return ProgramSend::WouldBlock;
        }
        match &*self.0 .0.lock() {
            Some((_, Wire::Stream(stream))) => {
                ProgramSend::Wrote(stream.write(bytes).expect("the stream is up"))
            }
            Some((_, Wire::Datagrams(socket))) => {
                socket
                    .send_to(STAND_IN_AT, bytes)
                    .expect("the world takes a datagram");
                ProgramSend::Wrote(bytes.len())
            }
            None => ProgramSend::Closed,
        }
    }

    fn close(&self, _link: LinkHandle) {
        if let Some((_, Wire::Stream(stream))) = self.0 .0.lock().take() {
            stream.shutdown();
        }
    }
}

impl Port {
    /// Hand `transport` what the stand-in wrote.
    fn hands_in(&self, transport: &TransportHold) {
        let mut buf = [0; 2_048];
        loop {
            let read = match &*self.0.lock() {
                // SAFETY: the port reads its wire here alone.
                Some((link, Wire::Stream(stream))) => stream
                    .try_read_by(unsafe { ReadRight::of_one_socket() }, &mut buf)
                    .ok()
                    .flatten()
                    .map(|len| (*link, len)),
                // SAFETY: as above.
                Some((link, Wire::Datagrams(socket))) => socket
                    .try_recv_by(unsafe { ReadRight::of_one_socket() }, &mut buf)
                    .ok()
                    .flatten()
                    .map(|received| (*link, received.len)),
                None => None,
            };
            let Some((link, len @ 1..)) = read else {
                return;
            };
            transport
                .received(link, &buf[..len], None)
                .expect("room for what the stand-in wrote");
        }
    }
}

/// What another thread than the program's sends as the close comes, while the program's own call holds
/// it (`lease-beside-read`, whose orders of the search these are).
#[cfg(feature = "lease-beside-read")]
mod held {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::sync::Arc;

    use wz_capi_port::SessionDrive;
    use wz_host_sync::model::{scope, stand_back_after, switch_point};
    use wz_host_sync::Parker;
    use wz_session_core::app_link_table::ProgramEvent;

    use super::super::super::super::sim::in_one_order;
    use super::super::{Call, Over, Told};
    use super::{beside_the_port, Port, States};

    /// A send of the program's transport that stands inside the program: it is told so, and goes on as
    /// the test says, finding the socket's room as that is then.
    #[derive(Default)]
    pub(super) struct Held {
        inside: Parker,
        goes_on: Parker,
        met: AtomicBool,
        full: AtomicBool,
    }

    impl Port {
        /// Whether the socket takes no datagram, a first send answered once the test lets it go on.
        pub(super) fn is_full(&self) -> bool {
            let Some(held) = self.1.lock().clone() else {
                return false;
            };
            if !held.met.swap(true, SeqCst) {
                held.inside.unpark();
                held.goes_on.park();
            }
            held.full.load(SeqCst)
        }
    }

    /// How long after the send went on the socket has room again.
    const ROOM_NS: u64 = 200_000_000;

    /// A put the program's own call holds as the close comes, and answered there that the socket has no
    /// room, leaves once it has, ahead of the Close, or is told the close. Turned red by a close that
    /// ends the link behind a batch its last send left for the room to come.
    #[test]
    fn a_put_kept_for_room_as_the_close_ends_its_link_is_heard_or_told_of_the_close() {
        let over = Over::ProgramDatagramsSent;
        let (told, heard, closed_ns) = in_one_order(move |sim| {
            beside_the_port(sim, over, States::default(), |scene, port, transport| {
                let before = scene.router.seen(|seen| seen.pushes);
                let held = Arc::<Held>::default();
                *port.1.lock() = Some(Arc::clone(&held));
                sim.waits_sleep();
                let (told, closed_ns) = scope(|threads| {
                    let put = threads.spawn(|| Call::Put.make(&scene.engine, scene.names));
                    held.inside.park();
                    let closing = threads.spawn(|| {
                        SessionDrive::close(&*scene.engine);
                        wz_host_sync::model::now_ns()
                    });
                    // Behind the close, which waits by now.
                    stand_back_after(0, 0);
                    switch_point();
                    held.full.store(true, SeqCst);
                    let from_ns = wz_host_sync::model::now_ns();
                    held.goes_on.unpark();
                    stand_back_after(0, ROOM_NS);
                    switch_point();
                    held.full.store(false, SeqCst);
                    let link = port.0.lock().as_ref().map(|(link, _)| *link);
                    if let Some(link) = link {
                        let _ = transport.event(link, ProgramEvent::Writable);
                    }
                    (put.join(), closing.join() - from_ns)
                });
                sim.turns_to_rest();
                let heard = scene.router.seen(|seen| seen.pushes) - before;
                (told, heard, closed_ns)
            })
        });
        assert_eq!(
            heard,
            usize::from(told == Told::Taken),
            "a put told {told:?}, the close {closed_ns} ns behind it"
        );
    }
}

/// What a link of the program's transport queues here: a whole batch, and more than the calls send.
const QUEUE: usize = 128 * 1024;

/// `act` on the scene of a session over `over`, one of the program's links.
pub(super) fn on_scene<A: Act>(sim: &Sim, over: Over, act: A) -> A::Out {
    let states = act.states();
    beside_the_port(sim, over, states, |scene, _, _| act.on(sim, scene, over))
}

/// `act` on the scene of a session over `over` that states `states` (`of_one_link`), with the
/// program that carries its link and the transport it does so by.
fn beside_the_port<T>(
    sim: &Sim,
    over: Over,
    states: States,
    act: impl FnOnce(Scene<AppLinks<SeededEntropy>>, &Port, &TransportHold) -> T,
) -> T {
    let config = of_one_link(sim, states);
    let (router, kind) = if !matches!(over, Over::Program) {
        (sim.stand_in(CatchAll::Held), "udp")
    } else {
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        (router, "tcp")
    };
    let mut config = config.dial(vec![format!("{kind}/{STAND_IN_AT}")]);
    // Every run lays out its link's queue: the room these calls need, where the build's own bound
    // may be stated.
    let _ = (config.limits).select_app_link_queue_bytes(Quota::at_most(QUEUE));
    let port = Arc::new(Port::default());
    let transport = AppTransport::over_port(
        AppLinkTable::new(),
        Calls(Arc::clone(&port)),
        Some(crate::calling_thread),
    );
    let links = SessionTransport::new(transport.clone(), &config.limits);
    #[cfg(feature = "lease-beside-read")]
    let driven = !matches!(over, Over::ProgramDatagramsSent);
    #[cfg(not(feature = "lease-beside-read"))]
    let driven = true;
    let links = if driven {
        links.driven_on(crate::calling_thread())
    } else {
        links
    };
    let engine = sim.open_begun_over(app_links(links).waited_by_owner(), config);
    let hands_in = || port.hands_in(&transport);
    up(sim, &engine, hands_in);
    // A session the library drives, whose close waits for the room the program's socket makes.
    #[cfg(feature = "lease-beside-read")]
    if !driven {
        engine.driven_by_the_library();
    }
    let scene = scene(router, engine, |engine| {
        let rested = (0..STEPS).any(|_| {
            let at_rest = sim.rests(engine);
            SessionDrive::step_once(engine, 0).expect("the session stands");
            sim.turn();
            hands_in();
            at_rest && sim.rests(engine)
        });
        assert!(rested, "CONTROL: the program's steps leave nothing to do");
    });
    let out = act(scene, &port, &transport);
    transport.end_drive(crate::calling_thread());
    out
}

/// `call` beside the close of a session over the program's links.
fn told_what_became_of_it(call: Call) {
    told_over([Over::Program, Over::ProgramDatagrams], call);
}

#[test]
fn a_put_beside_a_close() {
    told_what_became_of_it(Call::Put);
}

#[test]
fn a_delete_beside_a_close() {
    told_what_became_of_it(Call::Delete);
}

#[test]
fn a_publishers_put_beside_a_close() {
    told_what_became_of_it(Call::PublishersPut);
}

#[test]
fn a_get_beside_a_close() {
    told_what_became_of_it(Call::Get);
}

#[test]
fn a_reply_beside_a_close() {
    told_what_became_of_it(Call::Reply);
}

#[test]
fn a_declaration_beside_a_close() {
    told_what_became_of_it(Call::Subscriber);
}

#[test]
fn a_token_beside_a_close() {
    told_what_became_of_it(Call::Token);
}

#[test]
fn a_keys_declaration_beside_a_close() {
    told_what_became_of_it(Call::Key);
}

#[test]
fn a_retraction_beside_a_close() {
    told_what_became_of_it(Call::Retraction);
}

#[test]
fn a_queriers_get_beside_a_close() {
    told_what_became_of_it(Call::QueriersGet);
}

#[test]
fn a_queryable_beside_a_close() {
    told_what_became_of_it(Call::Queryable);
}

#[test]
fn a_write_filter_beside_a_close() {
    told_what_became_of_it(Call::WriteFilter);
}

#[test]
fn a_liveliness_subscriber_beside_a_close() {
    told_what_became_of_it(Call::LivelinessSubscriber);
}

#[cfg(feature = "key-matching-listener")]
#[test]
fn a_matching_listener_beside_a_close() {
    told_what_became_of_it(Call::MatchingListener);
}

#[cfg(feature = "liveliness-get")]
#[test]
fn a_get_of_the_tokens_beside_a_close() {
    told_what_became_of_it(Call::TokensGet);
}

#[test]
fn a_redeclaration_beside_a_close() {
    told_what_became_of_it(Call::Redeclaration);
}

#[test]
fn a_redeclaration_of_all_beside_a_close() {
    told_what_became_of_it(Call::RedeclarationOfAll);
}

#[cfg(feature = "entity-change")]
#[test]
fn a_change_beside_a_close() {
    told_what_became_of_it(Call::Change);
}

#[test]
fn a_keys_release_beside_a_close() {
    told_what_became_of_it(Call::KeyRelease);
}
